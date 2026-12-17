//! Markdown source stays editable at every UTF-16 offset. Empty lines
//! separate independent parses unless they lie inside a fenced block.
use crate::{Decoration, Document};
use exact_markdown as md;
use ropey::{Rope, RopeSlice};
use std::ops::Range;

const CODE: u32 = 0x126553ff;

fn style(source: &str) -> md::Styled {
    // Reveal all syntax. A hidden delimiter would change TSF hit testing.
    md::style(
        source,
        Some(md::Range::new(0, source.encode_utf16().count() as u32)),
    )
}

// One character per hard line. A newline records a safe restart after
// that line. Rope indices keep the unchanged suffix cheap to move.
#[derive(Clone, Default)]
pub(super) struct Index(Rope);

impl Index {
    pub fn new(text: &Rope) -> Self {
        let mut index = Self::default();
        index.update(text, (0, 0));
        index
    }

    fn context(&self, line: usize) -> Range<usize> {
        let i = self.0.char_to_line(line);
        self.0.line_to_char(i)..self.0.line_to_char(i + 1)
    }

    pub fn update(&mut self, text: &Rope, (first, last): (usize, usize)) {
        let start = self.context(first).start;
        let mut end = self.context(last).end;
        loop {
            let next = text.len_lines() - (self.0.len_chars() - end);
            let part = text.slice(text.line_to_char(start)..text.line_to_char(next));
            let marks = restarts(part, next - start);
            if next == text.len_lines() || marks.ends_with('\n') {
                self.0.remove(start..end);
                self.0.insert(start, &marks);
                return;
            }
            // A missing separator or a newly open fence can invalidate
            // later breaks. Double the search to bound repeated parsing.
            let probe = (end + (next - start) - 1).min(self.0.len_chars() - 1);
            end = self.context(probe).end;
        }
    }
}

fn restarts(text: RopeSlice<'_>, count: usize) -> String {
    let source = text.to_string();
    let parsed = if source.contains("```") || source.contains("~~~") {
        style(&source)
    } else {
        md::Styled::default()
    };
    let mut fences = parsed
        .paragraphs
        .iter()
        .filter(|p| p.kind == md::ParagraphKind::Fence)
        .map(|p| p.range.start as usize)
        .peekable();
    let mut inside = false;
    let mut start = 0;
    let mut cuts = String::with_capacity(count);
    for line in text.lines().take(count) {
        if fences.next_if_eq(&start).is_some() {
            inside = !inside;
        }
        start += line.len_utf16_cu();
        cuts.push(if !inside && (line == "\n" || line == "\r\n") {
            '\n'
        } else {
            ' '
        });
    }
    cuts
}

impl Document {
    pub fn with_markdown(mut self) -> Self {
        self.markdown = Some(Index::new(&self.text));
        self
    }

    pub fn markdown(&self) -> Option<Markdown> {
        Some(Markdown {
            index: self.markdown.clone()?,
            text: self.text.clone(),
            lines: 0..0,
            styled: md::Styled::default(),
        })
    }
}

/// A layout pass shares the document's rope and parses each contiguous
/// group of visible lines together, even when layout starts in the middle.
pub struct Markdown {
    index: Index,
    text: Rope,
    lines: Range<usize>,
    styled: md::Styled,
}

impl Markdown {
    pub fn context(&self, line: usize) -> Range<usize> {
        self.index.context(line)
    }

    pub fn line(&mut self, number: usize) -> Vec<Decoration> {
        if !self.lines.contains(&number) {
            self.lines = self.context(number);
            let chars =
                self.text.line_to_char(self.lines.start)..self.text.line_to_char(self.lines.end);
            self.styled = style(&self.text.slice(chars).to_string());
        }
        let position = |n| self.text.char_to_utf16_cu(self.text.line_to_char(n));
        let start = position(number) - position(self.lines.start);
        let end = start + crate::content(self.text.line(number)).len_utf16_cu();
        let mut runs = Vec::new();
        if start == end {
            return runs;
        }
        let blocks = &self.styled.paragraphs;
        let first = blocks.partition_point(|p| p.range.end as usize <= start);
        if let Some(block) = blocks.get(first).filter(|p| (p.range.start as usize) < end) {
            match block.kind {
                md::ParagraphKind::Code(_) => {
                    runs.push(Decoration {
                        range: 0..end - start,
                        rgba: CODE,
                        ..Decoration::default()
                    });
                    return runs;
                }
                md::ParagraphKind::Heading(_) if (block.content as usize) < end => {
                    runs.push(Decoration {
                        range: (block.content as usize - start)..end - start,
                        rgba: 0x203b60ff,
                        bold: true,
                        ..Decoration::default()
                    });
                }
                _ => {}
            }
        }
        let spans = &self.styled.spans;
        let first = spans.partition_point(|s| s.range.end as usize <= start);
        for span in &spans[first..] {
            let lo = start.max(span.range.start as usize);
            let hi = end.min(span.range.end as usize);
            if lo >= hi {
                break;
            }
            let rgba = match span.style {
                s if s & md::MARKER != 0 => 0x596679ff,
                s if s & md::CODE != 0 => CODE,
                s if s & (md::LINK | md::IMAGE) != 0 => 0x1558b2ff,
                _ => 0x713d97ff,
            };
            runs.push(Decoration {
                range: lo - start..hi - start,
                rgba,
                italic: span.style & md::ITALIC != 0,
                strike: span.style & md::STRIKE != 0,
                bold: span.style & md::BOLD != 0,
            });
        }
        runs
    }
}
