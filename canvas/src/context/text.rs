//! The recorder's text members (LLP 1056 D8, §3 stage 2): the text
//! attributes, `fillText`, `strokeText` and `measureText`. Measurement is
//! the environment's engine, on this thread; alignment, baselines and
//! `maxWidth` are resolved here, so the list carries a run's left end on its
//! alphabetic baseline and its squeeze.

use super::{Context2d, DomException, Inner, Spacing};
use crate::font::{self, Estimate, Font, RawMetrics, TextMetrics, TextRun};
use crate::list::Op;
use std::borrow::Cow;
use std::sync::Arc;

/// `letterSpacing`/`wordSpacing`: a CSS length with a unit (Chrome refuses a
/// bare `0` and percentages). `em`, `ex` and `ch` follow the font in force;
/// `ex` and `ch` are half an em, CSS's value where the font's own x-height
/// and `0` advance are not measured (CSS Values 4 §6.1.1).
fn spacing(v: &str) -> Option<Spacing> {
    let t = v.trim();
    let (n, unit) = t
        .find(|c: char| c.is_ascii_alphabetic())
        .map(|i| t.split_at(i))?;
    if n.is_empty() {
        return None;
    }
    let value = exact_num::parse_f64(n).ok()?;
    let (px, em) = if unit.eq_ignore_ascii_case("em") {
        (0.0, value)
    } else if unit.eq_ignore_ascii_case("ex") || unit.eq_ignore_ascii_case("ch") {
        (0.0, value / 2.0)
    } else {
        (font::length_px(t, false)?, 0.0)
    };
    if !px.is_finite() || !em.is_finite() {
        return None;
    }
    let mut text = exact_num::js(value);
    text.reserve(unit.len());
    for b in unit.bytes() {
        text.push(b.to_ascii_lowercase() as char);
    }
    Some(Spacing {
        text: Cow::Owned(text),
        px,
        em,
    })
}

impl Inner {
    fn rtl(&self) -> bool {
        match self.state.text.direction {
            0 => false,
            1 => true,
            _ => self.env.rtl,
        }
    }

    fn measure_raw(&self, text: &str) -> RawMetrics {
        let t = &self.state.text;
        let run = TextRun {
            font: &t.font,
            text,
            rtl: self.rtl(),
            letter_spacing: t.letter_spacing.used(t.font.size),
            word_spacing: t.word_spacing.used(t.font.size),
            kerning: t.kerning,
        };
        match &self.env.text {
            Some(engine) => engine.measure(&run),
            None => font::TextEngine::measure(&Estimate, &run),
        }
    }

    /// The `Font` record for the current text attributes, sent when the
    /// replayer's differs.
    fn send_font(&mut self) {
        if !self.state.font_dirty {
            return;
        }
        let t = &self.state.text;
        let f = &t.font;
        let head = [
            f.size,
            f.weight as f64,
            f.style as f64,
            f.stretch,
            f.caps as f64,
            t.kerning as f64,
            t.rendering as f64,
            t.letter_spacing.used(f.size),
            t.word_spacing.used(f.size),
        ];
        let family_chars = f.families.iter().map(|s| s.chars().count()).sum::<usize>()
            + f.families.len().saturating_sub(1);
        let total = head.len() + family_chars;
        let mut stack = [0.0; 64];
        let mut heap;
        let rec = if total <= stack.len() {
            &mut stack[..total]
        } else {
            heap = vec![0.0; total];
            &mut heap[..]
        };
        rec[..head.len()].copy_from_slice(&head);
        let mut tail = rec[head.len()..].iter_mut();
        for (i, family) in f.families.iter().enumerate() {
            if i > 0 {
                *tail.next().unwrap() = f64::from(b',');
            }
            for c in family.chars() {
                *tail.next().unwrap() = c as u32 as f64;
            }
        }
        let rec: &[f64] = rec;
        if self.state.font_sent.as_deref() != Some(rec) {
            let owned = if let Some(cached) = self.font_records.iter().find(|r| &***r == rec) {
                Arc::clone(cached)
            } else {
                let owned: Arc<[f64]> = Arc::from(rec);
                if self.font_records.len() == super::FONT_CACHE {
                    self.font_records.remove(0);
                }
                self.font_records.push(Arc::clone(&owned));
                owned
            };
            self.op(Op::Font, &owned);
            self.state.font_sent = Some(owned);
        }
        self.state.font_dirty = false;
    }

    fn draw_text(&mut self, op: Op, text: &str, x: f64, y: f64, max_width: Option<f64>) {
        if !(x.is_finite() && y.is_finite()) || !self.paints() {
            return;
        }
        if let Some(m) = max_width {
            if !m.is_finite() || m <= 0.0 {
                return;
            }
        }
        let text = font::prepare_cow(text);
        let raw = self.measure_raw(&text);
        let squeeze = max_width.filter(|m| *m < raw.width);
        let (width, scale) = match squeeze {
            Some(m) => (m, if raw.width > 0.0 { m / raw.width } else { 0.0 }),
            None => (raw.width, 1.0),
        };
        let rtl = self.rtl();
        let t = &self.state.text;
        let ox = x - width * font::align_fraction(t.align, rtl);
        let oy = y + font::baseline_shift(&raw, t.baseline);
        self.send_font();
        let prefix = [ox, oy, scale, rtl as u8 as f64];
        let char_count = if text.is_ascii() {
            text.len()
        } else {
            text.chars().count()
        };
        self.op_iter(
            op,
            4 + char_count,
            prefix
                .into_iter()
                .chain(text.chars().map(|c| c as u32 as f64)),
        );
    }
}

impl Context2d {
    /// `font = v`: an unparseable value is ignored. It also sets
    /// `fontStretch` and `fontVariantCaps`, as the shorthand does.
    pub fn set_font(&self, v: &str) {
        let mut g = self.g();
        let Some(f) = g.font_parsed(v) else {
            return;
        };
        if !Arc::ptr_eq(&g.state.text.font, &f) && g.state.text.font != f {
            Arc::make_mut(&mut g.state.text).font = f;
            g.state.font_dirty = true;
        }
    }

    /// `font`, as Chrome serialises it.
    pub fn font(&self) -> String {
        self.g().state.text.font.serialize()
    }

    /// The current font, parsed.
    pub fn font_value(&self) -> Font {
        (*self.g().state.text.font).clone()
    }

    /// `textAlign = v`.
    pub fn set_text_align(&self, v: &str) {
        if let Some(k) = font::ALIGN.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.align != k as u8 {
                Arc::make_mut(&mut g.state.text).align = k as u8;
            }
        }
    }

    /// `textAlign`.
    pub fn text_align(&self) -> String {
        font::ALIGN[self.g().state.text.align as usize].into()
    }

    /// `textBaseline = v`.
    pub fn set_text_baseline(&self, v: &str) {
        if let Some(k) = font::BASELINE.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.baseline != k as u8 {
                Arc::make_mut(&mut g.state.text).baseline = k as u8;
            }
        }
    }

    /// `textBaseline`.
    pub fn text_baseline(&self) -> String {
        font::BASELINE[self.g().state.text.baseline as usize].into()
    }

    /// `direction = v`.
    pub fn set_direction(&self, v: &str) {
        if let Some(k) = font::DIRECTION.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.direction != k as u8 {
                Arc::make_mut(&mut g.state.text).direction = k as u8;
            }
        }
    }

    /// `direction`, as set: `inherit` resolves to the canvas node's only
    /// where text is laid out (HTML, "text preparation algorithm").
    pub fn direction(&self) -> String {
        font::DIRECTION[self.g().state.text.direction as usize].into()
    }

    /// `fontKerning = v`.
    pub fn set_font_kerning(&self, v: &str) {
        if let Some(k) = font::KERNING.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.kerning != k as u8 {
                Arc::make_mut(&mut g.state.text).kerning = k as u8;
                g.state.font_dirty = true;
            }
        }
    }

    /// `fontKerning`.
    pub fn font_kerning(&self) -> String {
        font::KERNING[self.g().state.text.kerning as usize].into()
    }

    /// `textRendering = v`.
    pub fn set_text_rendering(&self, v: &str) {
        if let Some(k) = font::RENDERING.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.rendering != k as u8 {
                Arc::make_mut(&mut g.state.text).rendering = k as u8;
                g.state.font_dirty = true;
            }
        }
    }

    /// `textRendering`.
    pub fn text_rendering(&self) -> String {
        font::RENDERING[self.g().state.text.rendering as usize].into()
    }

    /// `fontVariantCaps = v`.
    pub fn set_font_variant_caps(&self, v: &str) {
        if let Some(k) = font::CAPS.iter().position(|n| *n == v) {
            let mut g = self.g();
            if g.state.text.font.caps != k as u8 {
                Arc::make_mut(&mut Arc::make_mut(&mut g.state.text).font).caps = k as u8;
                g.state.font_dirty = true;
            }
        }
    }

    /// `fontVariantCaps`.
    pub fn font_variant_caps(&self) -> String {
        font::CAPS[self.g().state.text.font.caps as usize].into()
    }

    /// `fontStretch = v`: a keyword; anything else ignored.
    pub fn set_font_stretch(&self, v: &str) {
        if let Some((_, pct)) = font::STRETCH.iter().find(|(k, _)| *k == v) {
            let mut g = self.g();
            if g.state.text.font.stretch != *pct {
                Arc::make_mut(&mut Arc::make_mut(&mut g.state.text).font).stretch = *pct;
                g.state.font_dirty = true;
            }
        }
    }

    /// `fontStretch`.
    pub fn font_stretch(&self) -> String {
        let s = self.g().state.text.font.stretch;
        font::STRETCH
            .iter()
            .find(|(_, p)| *p == s)
            .map_or("normal", |(k, _)| k)
            .into()
    }

    /// `letterSpacing = v`: a CSS length; anything else ignored.
    pub fn set_letter_spacing(&self, v: &str) {
        let mut g = self.g();
        if let Some(s) = spacing(v) {
            if g.state.text.letter_spacing != s {
                Arc::make_mut(&mut g.state.text).letter_spacing = s;
                g.state.font_dirty = true;
            }
        }
    }

    /// `letterSpacing`.
    pub fn letter_spacing(&self) -> String {
        self.g().state.text.letter_spacing.text.as_ref().to_owned()
    }

    /// `wordSpacing = v`: a CSS length; anything else ignored.
    pub fn set_word_spacing(&self, v: &str) {
        let mut g = self.g();
        if let Some(s) = spacing(v) {
            if g.state.text.word_spacing != s {
                Arc::make_mut(&mut g.state.text).word_spacing = s;
                g.state.font_dirty = true;
            }
        }
    }

    /// `wordSpacing`.
    pub fn word_spacing(&self) -> String {
        self.g().state.text.word_spacing.text.as_ref().to_owned()
    }

    /// `fillText(text, x, y)`.
    pub fn fill_text(&self, text: &str, x: f64, y: f64) -> Result<(), DomException> {
        self.g().draw_text(Op::FillText, text, x, y, None);
        Ok(())
    }

    /// `fillText(text, x, y, maxWidth)`.
    pub fn fill_text_with_max_width(
        &self,
        text: &str,
        x: f64,
        y: f64,
        max_width: f64,
    ) -> Result<(), DomException> {
        self.g()
            .draw_text(Op::FillText, text, x, y, Some(max_width));
        Ok(())
    }

    /// `strokeText(text, x, y)`.
    pub fn stroke_text(&self, text: &str, x: f64, y: f64) -> Result<(), DomException> {
        self.g().draw_text(Op::StrokeText, text, x, y, None);
        Ok(())
    }

    /// `strokeText(text, x, y, maxWidth)`.
    pub fn stroke_text_with_max_width(
        &self,
        text: &str,
        x: f64,
        y: f64,
        max_width: f64,
    ) -> Result<(), DomException> {
        self.g()
            .draw_text(Op::StrokeText, text, x, y, Some(max_width));
        Ok(())
    }

    /// `measureText(text)`: measured by the host's engine on this thread, in
    /// CSS px, relative to the alignment point and baseline, never
    /// multiplied by the drawing matrix (LLP 1056 D8).
    pub fn measure_text(&self, text: &str) -> Result<TextMetrics, DomException> {
        let g = self.g();
        let text = font::prepare_cow(text);
        let raw = g.measure_raw(&text);
        let t = &g.state.text;
        Ok(font::metrics(&raw, t.align, t.baseline, g.rtl()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list::{records, text_at};

    #[test]
    fn cached_font_records_follow_saved_text_state() {
        let ctx = Context2d::new();
        let family = "字".repeat(60);
        ctx.set_font(&format!("12px {family}, serif"));
        ctx.fill_text("a", 0., 0.).unwrap();
        ctx.save();
        ctx.set_font_variant_caps("small-caps");
        ctx.fill_text("b", 0., 0.).unwrap();
        ctx.restore();
        ctx.fill_text("c", 0., 0.).unwrap();
        let lists = ctx.take_lists();
        let fonts: Vec<_> = records(&lists[0])
            .unwrap()
            .into_iter()
            .filter(|r| r.op == Op::Font)
            .collect();
        assert_eq!(fonts.len(), 2);
        assert_eq!([fonts[0].at(4), fonts[1].at(4)], [0., 1.]);
        assert_eq!(text_at(&fonts[0], 9), format!("{family},serif"));
        assert_eq!(ctx.font_variant_caps(), "normal");
    }
}
