//! The authored shape in LLP 1215.004 D3. Layout comes from the lexer.
//! Check literal kinds against the source because a hex colour also lexes as a string.

use crate::lex_raw::{RawKind, RawToken};
use crate::{Span, Token, TokenKind};

/// The parameters the typed tree must reproduce, in source order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SectionView {
    /// Shared list and grip identifier.
    pub id: String,
    /// Grouped sheet.
    pub style: String,
    /// Height of the list.
    pub height: f64,
    /// Height of the repeated row.
    pub row_height: f64,
    /// Literal tags and loop keyword, including their source identities.
    pub elements: Vec<(&'static str, Span)>,
}

struct Line<'a> {
    depth: usize,
    tokens: std::collections::VecDeque<&'a Token>,
    raw: &'a [RawToken],
}

fn word(t: &Token) -> &str {
    match &t.kind {
        TokenKind::Ident(w) => w,
        TokenKind::Punct(p) => p,
        _ => "",
    }
}

impl<'a> Line<'a> {
    fn take(&mut self) -> Option<&'a Token> {
        self.tokens.pop_front()
    }

    fn string(&mut self) -> Option<&'a str> {
        let t = self.take()?;
        let TokenKind::Str(s) = &t.kind else {
            return None;
        };
        (self.raw.get(t.raw_idx? as usize)?.kind == RawKind::Str).then_some(s)
    }

    fn number(&mut self) -> Option<f64> {
        let t = self.take()?;
        let TokenKind::Number(n) = t.kind else {
            return None;
        };
        (self.raw.get(t.raw_idx? as usize)?.kind == RawKind::Number && n.is_finite()).then_some(n)
    }

    // Contract checks the expressions. An attribute boundary or disabled
    // syntax cannot be part of the expression that precedes it.
    fn expression(&mut self) -> Option<()> {
        let before = self.tokens.len();
        while !self.tokens.is_empty() && !self.tokens.get(1).is_some_and(|t| word(t) == "=") {
            if matches!(word(self.take()?), "=" | "/-") {
                return None;
            }
        }
        (before > self.tokens.len()).then_some(())
    }

    fn attrs(
        &mut self,
        tag: &str,
        required: &[&str],
        optional: &[&str],
        view: &mut SectionView,
    ) -> Option<()> {
        let mut seen = Vec::new();
        while !self.tokens.is_empty() {
            let name = word(self.take()?);
            if (!required.contains(&name) && !optional.contains(&name))
                || seen.contains(&name)
                || word(self.take()?) != "="
            {
                return None;
            }
            seen.push(name);
            match name {
                "id" => {
                    view.id = self.string()?.to_owned();
                    if view.id.trim().is_empty() {
                        return None;
                    }
                }
                "listStyle" => {
                    view.style = self.string()?.to_owned();
                    if !matches!(view.style.as_str(), "inset-grouped" | "grouped") {
                        return None;
                    }
                }
                "height" if tag == "list" => {
                    view.height = self.number()?;
                    (view.height >= 44.).then_some(())?
                }
                "height" if tag == "row" => view.row_height = self.number()?,
                "height" | "width" => {
                    let side = if tag == "box" { 44. } else { 18. };
                    (self.number()? == side).then_some(())?
                }
                "touch-action" => (self.string()? == "none").then_some(())?,
                "reorderFor" => (self.string()? == view.id).then_some(())?,
                _ => self.expression()?,
            }
        }
        required
            .iter()
            .all(|name| seen.contains(name))
            .then_some(())
    }
}

struct View<'a> {
    lines: std::vec::IntoIter<Line<'a>>,
    shape: SectionView,
}

impl<'a> View<'a> {
    fn at(&self, depth: usize, tag: &str) -> bool {
        self.lines.as_slice().first().is_some_and(|line| {
            line.depth == depth && line.tokens.front().is_some_and(|t| word(t) == tag)
        })
    }

    fn node(&mut self, depth: usize, tag: &'static str) -> Option<()> {
        if !self.at(depth, tag) {
            return None;
        }
        let mut line = self.lines.next()?;
        let span = line.take()?.span;
        let repeated = self
            .shape
            .elements
            .last()
            .is_some_and(|(name, _)| *name == "for");
        let (required, optional): (&[_], &[_]) = match tag {
            "list" => (&["id", "height", "listStyle", "reorderdrop"], &[]),
            "box" => (
                &["reorderFor", "width", "height", "touch-action"],
                &["aria-label", "aria-disabled", "testId"],
            ),
            "image" => {
                (line.string()? == "symbol:reorder").then_some(())?;
                (&["width", "height"], &[])
            }
            "row" if repeated => (&["height"], &[]),
            "text" => {
                line.expression()?;
                (&[], &["testId"])
            }
            "for" => {
                let TokenKind::Ident(var) = &line.take()?.kind else {
                    return None;
                };
                if line.tokens.front().is_some_and(|t| word(t) == ",") {
                    line.take()?;
                    (matches!(line.take()?.kind, TokenKind::Ident(_))).then_some(())?;
                }
                (word(line.take()?) == "in").then_some(())?;
                line.expression()?;
                (word(line.take()?) == "key"
                    && word(line.take()?) == "="
                    && word(line.take()?) == var)
                    .then_some(())?;
                (&[], &[])
            }
            _ => (&[], &[]),
        };
        self.shape.elements.push((tag, span));
        line.attrs(tag, required, optional, &mut self.shape)
    }

    fn parse(mut self) -> Option<(Span, SectionView)> {
        let column = self.at(0, "column");
        if column {
            self.node(0, "column")?
        }
        let d = usize::from(column);
        let leading = column && self.at(d, "text");
        if leading {
            self.node(d, "text")?
        }
        let site = self.lines.as_slice().first()?.tokens.front()?.span;
        self.node(d, "list")?;
        let mut keyed = false;
        while self.at(d + 1, "section") {
            self.node(d + 1, "section")?;
            if self.at(d + 2, "header") {
                self.node(d + 2, "header")?;
                self.node(d + 3, "text")?;
            }
            if !keyed && self.at(d + 2, "for") {
                keyed = true;
                self.node(d + 2, "for")?;
                self.node(d + 3, "row")?;
                self.node(d + 4, "box")?;
                if self.at(d + 5, "image") {
                    self.node(d + 5, "image")?
                }
                self.node(d + 4, "text")?;
            } else {
                loop {
                    self.node(d + 2, "row")?;
                    self.node(d + 3, "text")?;
                    if !self.at(d + 2, "row") {
                        break;
                    }
                }
            }
        }
        if column && !leading && self.at(d, "text") {
            self.node(d, "text")?
        }
        (keyed && self.shape.row_height >= 44. && self.lines.len() == 0)
            .then_some((site, self.shape))
    }
}

/// Recognize complete views from the two streams of [`crate::Lexer::tokenize_with_raw`].
pub fn section_views(tokens: &[Token], raw: &[RawToken]) -> Vec<(Span, SectionView)> {
    let mut result = Vec::new();
    let mut lines: Vec<Line> = Vec::new();
    let mut depth = 0usize;
    let mut view = false;
    for mut line in tokens.split(|t| t.kind == TokenKind::Newline) {
        while let Some((t, tail)) = line.split_first() {
            match t.kind {
                TokenKind::Indent => depth += 1,
                TokenKind::Dedent => depth = depth.saturating_sub(1),
                _ => break,
            }
            line = tail;
        }
        if view && depth < 2 {
            let input = View {
                lines: std::mem::take(&mut lines).into_iter(),
                shape: SectionView::default(),
            };
            result.extend(input.parse());
            view = false;
        }
        if line.last().is_some_and(|t| word(t) == ":") {
            line = &line[..line.len() - 1];
        }
        if depth == 1 {
            view = matches!(line, [tag] if word(tag) == "view");
        } else if view {
            let level = depth - 2;
            if line.get(1).is_some_and(|t| word(t) == "=") {
                if let Some(parent) = lines.last_mut().filter(|l| l.depth + 1 == level) {
                    parent.tokens.extend(line);
                    continue;
                }
            }
            lines.push(Line {
                depth: level,
                tokens: line.iter().collect(),
                raw,
            });
        }
    }
    result
}
