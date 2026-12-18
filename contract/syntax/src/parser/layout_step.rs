//! Geometry comparisons in viewport points, using the agent's `layout` reply.

use super::*;

impl Parser {
    fn layout_dimension(&mut self) -> R<String> {
        const MEASURES: &[&str] = &[
            "width", "height", "x", "y", "left", "right", "top", "bottom", "centerX", "centerY",
            "baseline",
        ];
        if let TokenKind::Ident(word) = self.peek_kind() {
            if MEASURES.contains(&word.as_str()) {
                let word = word.clone();
                self.next();
                return Ok(word);
            }
        }
        self.err(
            "syntax-expected-step",
            format!(
                "`expect layout` needs a size (width, height), edge (left, right, top, bottom), position (x, y), center (centerX, centerY) or text baseline, found {}",
                describe(self.peek_kind())
            ),
        )
    }

    fn offset_err<T>(&self, detail: String) -> R<T> {
        let rhs = r#"`layout "<id>" <measure> + <points>` or `layout "<id>" <measure> - <points>`"#;
        let message = format!("`expect layout` {detail}; write {rhs}");
        self.err("syntax-expected-step", message)
    }

    fn layout_offset(&mut self) -> R<Option<f64>> {
        let TokenKind::Punct(op @ ("+" | "-")) = *self.peek_kind() else {
            return Ok(None);
        };
        self.next();
        let TokenKind::Number(points) = *self.peek_kind() else {
            return self.offset_err(format!(
                "offset after `{op}` needs a non-negative number, found {}",
                describe(self.peek_kind())
            ));
        };
        debug_assert!(points.is_finite() && points >= 0.0);
        self.next();
        let found = self.peek_kind();
        if matches!(found, TokenKind::Ident(unit) if unit != "within")
            || *found == TokenKind::Punct("%")
        {
            return self.offset_err(format!(
                "offset distance is in points, written bare; unexpected {}",
                describe(found)
            ));
        }
        Ok(Some(if op == "-" { 0.0 - points } else { points }))
    }

    /// After `expect layout`, read the box, comparison and optional tolerance.
    pub(super) fn expect_layout(&mut self, span: Span) -> R<Step> {
        let target = self.str_lit("a testId")?;
        let dimension = self.layout_dimension()?;
        let comparison = if self.eat_punct("==") {
            StateComparison::Equal
        } else if self.eat_punct("<=") {
            StateComparison::AtMost
        } else if self.eat_punct(">=") {
            StateComparison::AtLeast
        } else {
            return self.offset_err(format!(
                "takes `==`, `<=` or `>=`, found {}",
                describe(self.peek_kind())
            ));
        };
        let value = if self.at_ident("layout") {
            self.next();
            crate::LayoutOperand::BoxMeasure {
                target: self.str_lit("a testId")?,
                dimension: self.layout_dimension()?,
                offset: self.layout_offset()?,
            }
        } else {
            let n = self.step_number("a coordinate or size in viewport points")?;
            if n < 0. && matches!(dimension.as_str(), "width" | "height") {
                return self.err(
                    "syntax-expected-step",
                    "`expect layout` compares a size of 0 or more",
                );
            }
            crate::LayoutOperand::Points(n)
        };
        let tolerance = if self.at_ident("within") {
            self.next();
            let n = self.step_number("a nonnegative tolerance in points")?;
            if n < 0. {
                return self.err(
                    "syntax-expected-step",
                    "layout tolerance must be nonnegative",
                );
            }
            Some(n)
        } else {
            None
        };
        if let TokenKind::Punct(op @ ("+" | "-")) = *self.peek_kind() {
            let reason = match &value {
                crate::LayoutOperand::Points(_) => "does not take an offset after a bare number",
                crate::LayoutOperand::BoxMeasure {
                    offset: Some(_), ..
                } => "takes at most one offset on a box measure before `within`",
                _ => "accepts an offset before `within` on a right-hand box measure",
            };
            return self.offset_err(format!("{reason}, found `{op}`"));
        }
        if let TokenKind::Ident(unit) = self.peek_kind() {
            return self.err(
                "syntax-expected-step",
                format!("`expect layout` compares in points, written bare; unexpected `{unit}`"),
            );
        }
        Ok(Step::ExpectLayout {
            target,
            dimension,
            comparison,
            value,
            tolerance,
            span,
        })
    }
    pub(super) fn expect_sample(&mut self, span: Span) -> R<Step> {
        let target = if self.at_ident("screen") {
            self.next();
            None
        } else {
            Some(self.str_lit("a testId or the keyword `screen`")?)
        };
        self.expect_word("at")?;
        let x = self.step_number("an offset from the left in points")?;
        let y = self.step_number("an offset from the top in points")?;
        self.expect_punct("==")?;
        let color = self.str_lit("a hex color")?;
        if !color.strip_prefix('#').is_some_and(|hex| {
            matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
        }) {
            return self.err(
                "syntax-expected-step",
                "sample color takes #rrggbb or #rrggbbaa",
            );
        }
        let tolerance = if self.at_ident("within") {
            self.next();
            let n = self.step_number("a per-channel tolerance from 0 to 255")?;
            if !(0.0..=255.0).contains(&n) || n.fract() != 0.0 {
                return self.err(
                    "syntax-expected-step",
                    "sample tolerance is a whole number from 0 to 255",
                );
            }
            n as u8
        } else {
            0
        };
        Ok(Step::ExpectSample {
            target,
            x,
            y,
            color,
            tolerance,
            span,
        })
    }
}
