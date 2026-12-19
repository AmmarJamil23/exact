//! Canvas text (LLP 1056 D8): the CSS `font` shorthand as the canvas parses
//! and serialises it, the text engine each host supplies, and the metrics
//! `measureText` returns.
//!
//! @ref LLP 1056 D8 (text through each host's engine, measured where the
//! module's code runs)
//!
//! The recorder resolves alignment and baselines itself from one
//! measurement ([`RawMetrics`]: the run at `textAlign = "left"`,
//! `textBaseline = "alphabetic"`), with Chrome's formulas
//! (`TextMetrics::Update`, `GetFontBaseline`), so a replayer only draws a run
//! from its left end on its alphabetic baseline. The engine is the host's:
//! Core Text on Apple, Parley on Linux, the browser's own context on
//! the web; the replayer draws with the same engine, so what was measured is
//! what is drawn.

use std::borrow::Cow;
use std::fmt::Write as _;

/// `fontVariantCaps`'s values; the list's `caps` operand is the index.
pub const CAPS: [&str; 7] = [
    "normal",
    "small-caps",
    "all-small-caps",
    "petite-caps",
    "all-petite-caps",
    "unicase",
    "titling-caps",
];
/// `fontKerning`'s values.
pub const KERNING: [&str; 3] = ["auto", "normal", "none"];
/// `textRendering`'s values.
pub const RENDERING: [&str; 4] = [
    "auto",
    "optimizeSpeed",
    "optimizeLegibility",
    "geometricPrecision",
];
/// `fontStretch`'s keywords and their percentages.
pub const STRETCH: [(&str, f64); 9] = [
    ("ultra-condensed", 50.0),
    ("extra-condensed", 62.5),
    ("condensed", 75.0),
    ("semi-condensed", 87.5),
    ("normal", 100.0),
    ("semi-expanded", 112.5),
    ("expanded", 125.0),
    ("extra-expanded", 150.0),
    ("ultra-expanded", 200.0),
];
/// `textAlign`'s values.
pub const ALIGN: [&str; 5] = ["start", "end", "left", "right", "center"];
/// `textBaseline`'s values.
pub const BASELINE: [&str; 6] = [
    "top",
    "hanging",
    "middle",
    "alphabetic",
    "ideographic",
    "bottom",
];
/// `direction`'s values.
pub const DIRECTION: [&str; 3] = ["ltr", "rtl", "inherit"];

/// The generic families: written unquoted, resolved by each host.
pub const GENERIC: [&str; 13] = [
    "serif",
    "sans-serif",
    "monospace",
    "cursive",
    "fantasy",
    "system-ui",
    "ui-serif",
    "ui-sans-serif",
    "ui-monospace",
    "ui-rounded",
    "math",
    "emoji",
    "fangsong",
];

/// The size relative units resolve against: a detached canvas's default
/// font, which is what Chrome uses for `em`, `rem`, `%`, `larger` and
/// `smaller` on a canvas outside a document (LLP 1056 §8.2).
pub const BASE_SIZE: f64 = 10.0;

/// A canvas font: the `font` shorthand's result, with `fontStretch` and
/// `fontVariantCaps` (which the shorthand also sets) folded in.
#[derive(Debug, Clone, PartialEq)]
pub struct Font {
    /// 0 normal, 1 italic, 2 oblique.
    pub style: u8,
    /// 1–1000.
    pub weight: u16,
    /// A fraction visible at Chrome's quarter-step precision keeps 400
    /// and 700 numeric when the shorthand is read back.
    pub fractional_weight: bool,
    /// A percentage: 100 is normal.
    pub stretch: f64,
    /// Index into [`CAPS`].
    pub caps: u8,
    /// CSS px.
    pub size: f64,
    /// The family list, unquoted, in order.
    pub families: Vec<String>,
}

impl Default for Font {
    /// `10px sans-serif`.
    fn default() -> Self {
        Font {
            style: 0,
            weight: 400,
            fractional_weight: false,
            stretch: 100.0,
            caps: 0,
            size: 10.0,
            families: vec!["sans-serif".into()],
        }
    }
}

/// Chrome rounds a single-precision number to six significant digits.
/// Only exponential notation keeps trailing zeros.
pub(crate) fn push_number(out: &mut String, value: f64) {
    let mut n = f64::from((value as f32).clamp(-f32::MAX, f32::MAX));
    if n.fract() == 0.0 && n.abs() < 1e6 {
        return exact_num::push_js(n, out);
    }
    let mut exponent = 5;
    while n.abs() < 1e5 {
        n *= 10.0;
        exponent -= 1;
    }
    while n.abs() >= 1e6 {
        n /= 10.0;
        exponent += 1;
    }
    n = n.round();
    if n.abs() == 1e6 {
        n /= 10.0;
        exponent += 1;
    }
    if (-6..6).contains(&exponent) {
        return exact_num::push_js(n / 10_f64.powi(5 - exponent), out);
    }
    let digits = n as i32;
    let _ = write!(
        out,
        "{}.{:05}e{exponent:+}",
        digits / 100000,
        digits.abs() % 100000
    );
}

impl Font {
    /// Chrome's serialisation: `[italic] [weight] [small-caps] <size>px
    /// <families>`, `bold` for 700, nothing for the defaults and for
    /// `fontStretch` (Chrome omits it).
    pub fn serialize(&self) -> String {
        let mut s = String::new();
        if self.style == 1 {
            s.push_str("italic ");
        }
        match self.weight {
            400 if !self.fractional_weight => {}
            700 if !self.fractional_weight => s.push_str("bold "),
            w => {
                let _ = write!(s, "{w} ");
            }
        }
        if self.caps == 1 {
            s.push_str("small-caps ");
        }
        push_number(&mut s, self.size);
        s.push_str("px ");
        for (i, f) in self.families.iter().enumerate() {
            if i > 0 {
                s.push_str(", ");
            }
            push_quoted_family(&mut s, f);
        }
        s
    }

    /// The families joined by commas, as the list's `Font` record carries
    /// them.
    pub fn family_list(&self) -> String {
        self.families.join(",")
    }
}

fn push_quoted_family(out: &mut String, f: &str) {
    let plain = !f.is_empty()
        && !f.starts_with(|c: char| c.is_ascii_digit())
        && f.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii());
    if plain {
        out.push_str(f);
    } else {
        out.push('"');
        for ch in f.chars() {
            if ch == '"' {
                out.push_str("\\\"");
            } else {
                out.push(ch);
            }
        }
        out.push('"');
    }
}

fn tokens(s: &str) -> Option<Vec<&str>> {
    // Whitespace-separated slices, with quoted strings and `/` / `,` kept whole.
    let mut out = Vec::with_capacity(8);
    let mut chars = s.char_indices();
    let mut start: Option<usize> = None;
    while let Some((i, c)) = chars.next() {
        match c {
            '"' | '\'' => {
                start.get_or_insert(i);
                loop {
                    let (_, d) = chars.next()?;
                    if d == c {
                        break;
                    }
                }
            }
            c if c.is_whitespace() => {
                if let Some(a) = start.take() {
                    out.push(&s[a..i]);
                }
            }
            '/' | ',' => {
                if let Some(a) = start.take() {
                    out.push(&s[a..i]);
                }
                out.push(&s[i..i + 1]);
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(a) = start {
        out.push(&s[a..]);
    }
    Some(out)
}

/// Chrome bounds CSS numbers to the float range before applying units.
/// Keep the precision of ordinary lengths for measurement and drawing.
pub(crate) fn num(t: &str) -> Option<f64> {
    if !exact_num::is_css_number(t) {
        return None;
    }
    let value = exact_num::parse_f64(t).ok()?;
    Some(value.clamp(f64::from(f32::MIN), f64::from(f32::MAX)))
}

fn strip_suffix_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let split = s.len().checked_sub(suffix.len())?;
    let (number, unit) = s.split_at_checked(split)?;
    unit.eq_ignore_ascii_case(suffix).then_some(number)
}

/// A CSS length in px, with relative units against [`BASE_SIZE`].
pub fn length_px(t: &str, allow_percent: bool) -> Option<f64> {
    let units: [(&str, f64); 11] = [
        ("px", 1.0),
        ("pt", 4.0 / 3.0),
        ("pc", 16.0),
        ("in", 96.0),
        ("cm", 96.0 / 2.54),
        ("mm", 96.0 / 25.4),
        ("q", 96.0 / 101.6),
        ("rem", BASE_SIZE),
        ("em", BASE_SIZE),
        ("ex", BASE_SIZE / 2.0),
        ("ch", BASE_SIZE / 2.0),
    ];
    if allow_percent {
        if let Some(n) = t.strip_suffix('%') {
            return num(n).map(|v| v * BASE_SIZE / 100.0);
        }
    }
    for (u, per) in units {
        if let Some(n) = strip_suffix_ci(t, u) {
            // `rem` before `em`: the order above.
            return num(n).map(|v| v * per);
        }
    }
    None
}

fn font_size(t: &str) -> Option<f64> {
    const KEYWORDS: [(&str, f64); 10] = [
        ("xx-small", 9.0),
        ("x-small", 10.0),
        ("small", 13.0),
        ("medium", 16.0),
        ("large", 18.0),
        ("x-large", 24.0),
        ("xx-large", 32.0),
        ("xxx-large", 48.0),
        ("larger", BASE_SIZE * 1.2),
        ("smaller", BASE_SIZE / 1.2),
    ];
    // A zero needs no unit.
    if num(t) == Some(0.0) {
        return Some(0.0);
    }
    let keyword = if t.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
        KEYWORDS
            .iter()
            .find(|(k, _)| t.eq_ignore_ascii_case(k))
            .map(|(_, v)| *v)
    } else {
        None
    };
    let v = keyword.or_else(|| length_px(t, true))?;
    (v >= 0.0).then_some(v)
}

fn families(toks: &[&str]) -> Option<Vec<String>> {
    let mut out = Vec::with_capacity(2);
    let mut cur: Vec<&str> = Vec::new();
    let mut quoted: Option<&str> = None;
    let mut finish = |cur: &mut Vec<&str>, quoted: &mut Option<&str>| -> Option<()> {
        if let Some(q) = quoted.take() {
            if !cur.is_empty() {
                return None;
            }
            out.push(q.to_string());
            return Some(());
        }
        if cur.is_empty() {
            return None;
        }
        for w in cur.iter() {
            if w.starts_with(|c: char| c.is_ascii_digit())
                || ["inherit", "initial", "unset", "default", "revert"]
                    .iter()
                    .any(|kw| w.eq_ignore_ascii_case(kw))
            {
                return None;
            }
        }
        if cur.len() == 1 {
            let word = cur[0];
            if let Some(&generic) = GENERIC.iter().find(|g| word.eq_ignore_ascii_case(g)) {
                out.push(generic.to_string());
            } else {
                out.push(word.to_string());
            }
        } else {
            let name = cur.join(" ");
            if let Some(&generic) = GENERIC.iter().find(|g| name.eq_ignore_ascii_case(g)) {
                out.push(generic.to_string());
            } else {
                out.push(name);
            }
        }
        cur.clear();
        Some(())
    };
    for &t in toks {
        if t == "," {
            finish(&mut cur, &mut quoted)?;
            continue;
        }
        if t.starts_with('"') || t.starts_with('\'') {
            if !cur.is_empty() || quoted.is_some() || t.len() < 2 {
                return None;
            }
            quoted = Some(t[1..].strip_suffix(&t[..1])?);
            continue;
        }
        if quoted.is_some() || t == "/" {
            return None;
        }
        cur.push(t);
    }
    finish(&mut cur, &mut quoted)?;
    Some(out)
}

/// Parse the CSS `font` shorthand as a canvas `font` assignment does, or
/// `None` when it does not parse (the assignment is then ignored).
pub fn parse(input: &str) -> Option<Font> {
    let toks = tokens(input.trim())?;
    let mut font = Font {
        style: 0,
        weight: 400,
        fractional_weight: false,
        stretch: 100.0,
        caps: 0,
        size: 10.0,
        families: Vec::new(),
    };
    let (mut style, mut variant, mut weight, mut stretch) = (false, false, false, false);
    let mut i = 0;
    // Up to four optional properties, in any order, each at most once.
    while i < toks.len() && i < 4 {
        let t = toks[i];
        if t.eq_ignore_ascii_case("normal") {
            i += 1;
            continue;
        }
        if !style && (t.eq_ignore_ascii_case("italic") || t.eq_ignore_ascii_case("oblique")) {
            style = true;
            let is_italic = t.eq_ignore_ascii_case("italic");
            font.style = if is_italic { 1 } else { 2 };
            i += 1;
            // `oblique <angle>`.
            if !is_italic {
                if let Some(&next) = toks.get(i) {
                    if ["deg", "grad", "rad", "turn"]
                        .iter()
                        .any(|u| strip_suffix_ci(next, u).and_then(num).is_some())
                    {
                        i += 1;
                    }
                }
            }
            continue;
        }
        if !variant && t.eq_ignore_ascii_case("small-caps") {
            variant = true;
            font.caps = 1;
            i += 1;
            continue;
        }
        if !weight {
            let w = if t.eq_ignore_ascii_case("bold") || t.eq_ignore_ascii_case("bolder") {
                Some(700.0)
            } else if t.eq_ignore_ascii_case("lighter") {
                Some(100.0)
            } else {
                num(t).filter(|v| (1.0..=1000.0).contains(v))
            };
            if let Some(w) = w {
                weight = true;
                font.weight = w as u16;
                font.fractional_weight = w.fract() >= 0.25;
                i += 1;
                continue;
            }
        }
        if !stretch {
            if let Some((_, pct)) = STRETCH.iter().find(|(k, _)| t.eq_ignore_ascii_case(k)) {
                stretch = true;
                font.stretch = *pct;
                i += 1;
                continue;
            }
        }
        break;
    }
    font.size = font_size(*toks.get(i)?)?;
    i += 1;
    if toks.get(i).copied() == Some("/") {
        let &lh = toks.get(i + 1)?;
        if !lh.eq_ignore_ascii_case("normal") && num(lh).or_else(|| length_px(lh, true))? < 0.0 {
            return None;
        }
        i += 2;
    }
    font.families = families(toks.get(i..)?)?;
    Some(font)
}

/// One run to measure: a font, the text (whitespace already normalised),
/// and the text attributes that change its shape.
#[derive(Debug, Clone, Copy)]
pub struct TextRun<'a> {
    /// The font.
    pub font: &'a Font,
    /// The text.
    pub text: &'a str,
    /// Right-to-left base direction.
    pub rtl: bool,
    /// `letterSpacing` in px.
    pub letter_spacing: f64,
    /// `wordSpacing` in px.
    pub word_spacing: f64,
    /// Index into [`KERNING`].
    pub kerning: u8,
}

/// A run's measurement at `textAlign = "left"`, `textBaseline =
/// "alphabetic"`, in CSS px: what each host's engine answers.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RawMetrics {
    /// The advance.
    pub width: f64,
    /// `actualBoundingBoxLeft`: the ink's reach left of the start.
    pub left: f64,
    /// `actualBoundingBoxRight`.
    pub right: f64,
    /// `actualBoundingBoxAscent`: the ink above the baseline.
    pub ascent: f64,
    /// `actualBoundingBoxDescent`.
    pub descent: f64,
    /// The font's ascent (`fontBoundingBoxAscent`).
    pub font_ascent: f64,
    /// The font's descent.
    pub font_descent: f64,
    /// The em box's top above the baseline: the typographic ascent
    /// normalised to the em (Chrome's `NormalizedTypoAscent`).
    pub em_ascent: f64,
    /// The em box's bottom below it.
    pub em_descent: f64,
    /// The hanging baseline above the alphabetic one.
    pub hanging: f64,
    /// The ideographic baseline above it (negative: below).
    pub ideographic: f64,
}

impl RawMetrics {
    /// The eleven numbers in field order, as a seam carries them.
    pub fn to_array(self) -> [f64; 11] {
        [
            self.width,
            self.left,
            self.right,
            self.ascent,
            self.descent,
            self.font_ascent,
            self.font_descent,
            self.em_ascent,
            self.em_descent,
            self.hanging,
            self.ideographic,
        ]
    }

    /// From [`RawMetrics::to_array`]'s order; non-finite values are 0.
    pub fn from_slice(v: &[f64]) -> RawMetrics {
        let at = |i: usize| v.get(i).copied().filter(|x| x.is_finite()).unwrap_or(0.0);
        RawMetrics {
            width: at(0),
            left: at(1),
            right: at(2),
            ascent: at(3),
            descent: at(4),
            font_ascent: at(5),
            font_descent: at(6),
            em_ascent: at(7),
            em_descent: at(8),
            hanging: at(9),
            ideographic: at(10),
        }
    }
}

/// A host's text engine, callable from the executor's thread (LLP 1056 D8:
/// never a synchronous call into the UI thread).
pub trait TextEngine: Send + Sync {
    /// Measure one run.
    fn measure(&self, run: &TextRun<'_>) -> RawMetrics;
}

/// The engine when a host supplies none (tests, bake): half an em per
/// character, Helvetica-like vertical metrics. Its alignment is right for
/// the runs it measures; its widths are not a font's.
#[derive(Debug, Default, Clone, Copy)]
pub struct Estimate;

impl TextEngine for Estimate {
    fn measure(&self, run: &TextRun<'_>) -> RawMetrics {
        let size = run.font.size;
        let n = run.text.chars().count() as f64;
        let spaces = run.text.chars().filter(|c| *c == ' ').count() as f64;
        let width = n * size * 0.5 + n * run.letter_spacing + spaces * run.word_spacing;
        RawMetrics {
            width,
            left: 0.0,
            right: width,
            ascent: if n > 0.0 { size * 0.7 } else { 0.0 },
            descent: 0.0,
            font_ascent: size,
            font_descent: size * 0.2,
            em_ascent: size * 0.8,
            em_descent: size * 0.2,
            hanging: size * 0.8,
            ideographic: -size * 0.2,
        }
    }
}

/// `TextMetrics`, as `measureText` returns it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextMetrics {
    /// `width`.
    pub width: f64,
    /// `actualBoundingBoxLeft`.
    pub actual_bounding_box_left: f64,
    /// `actualBoundingBoxRight`.
    pub actual_bounding_box_right: f64,
    /// `fontBoundingBoxAscent`.
    pub font_bounding_box_ascent: f64,
    /// `fontBoundingBoxDescent`.
    pub font_bounding_box_descent: f64,
    /// `actualBoundingBoxAscent`.
    pub actual_bounding_box_ascent: f64,
    /// `actualBoundingBoxDescent`.
    pub actual_bounding_box_descent: f64,
    /// `emHeightAscent`.
    pub em_height_ascent: f64,
    /// `emHeightDescent`.
    pub em_height_descent: f64,
    /// `hangingBaseline`.
    pub hanging_baseline: f64,
    /// `alphabeticBaseline`.
    pub alphabetic_baseline: f64,
    /// `ideographicBaseline`.
    pub ideographic_baseline: f64,
}

/// Where the alphabetic baseline sits relative to the `textBaseline` point
/// (Chrome's `GetFontBaseline`): `y + baseline_shift` is the baseline.
pub fn baseline_shift(raw: &RawMetrics, baseline: u8) -> f64 {
    match baseline {
        0 => raw.em_ascent,                          // top
        1 => raw.hanging,                            // hanging
        2 => (raw.em_ascent - raw.em_descent) / 2.0, // middle
        4 => raw.ideographic,                        // ideographic
        5 => -raw.em_descent,                        // bottom
        _ => 0.0,                                    // alphabetic
    }
}

/// How far left of the alignment point the run starts, as a fraction of its
/// width: 0 for left, 1 for right, ½ for center; `start` and `end` by the
/// direction.
pub fn align_fraction(align: u8, rtl: bool) -> f64 {
    match (align, rtl) {
        (4, _) => 0.5,
        (3, _) | (0, true) | (1, false) => 1.0,
        _ => 0.0,
    }
}

/// `measureText`'s answer for a run measured as `raw`.
pub fn metrics(raw: &RawMetrics, align: u8, baseline: u8, rtl: bool) -> TextMetrics {
    let dx = raw.width * align_fraction(align, rtl);
    let b = baseline_shift(raw, baseline);
    TextMetrics {
        width: raw.width,
        actual_bounding_box_left: raw.left + dx,
        actual_bounding_box_right: raw.right - dx,
        font_bounding_box_ascent: raw.font_ascent - b,
        font_bounding_box_descent: raw.font_descent + b,
        actual_bounding_box_ascent: raw.ascent - b,
        actual_bounding_box_descent: raw.descent + b,
        em_height_ascent: raw.em_ascent - b,
        em_height_descent: raw.em_descent + b,
        hanging_baseline: raw.hanging - b,
        alphabetic_baseline: -b,
        ideographic_baseline: raw.ideographic - b,
    }
}

/// The spec's text preparation, borrowing when no ASCII whitespace needs rewriting.
pub(crate) fn prepare_cow(text: &str) -> Cow<'_, str> {
    if !text
        .bytes()
        .any(|b| matches!(b, b'\t' | b'\n' | 0x0c | b'\r'))
    {
        return Cow::Borrowed(text);
    }
    Cow::Owned(prepare(text))
}

/// The spec's text preparation: every ASCII whitespace character becomes a
/// space, and nothing collapses.
pub fn prepare(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        out.push(if matches!(c, '\t' | '\n' | '\u{c}' | '\r') {
            ' '
        } else {
            c
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shorthand_serialises_as_chrome_does() {
        let s = |v: &str| parse(v).map(|f| f.serialize());
        assert_eq!(s("bold 20px Arial").as_deref(), Some("bold 20px Arial"));
        assert_eq!(
            s("italic small-caps 700 15px/2 serif").as_deref(),
            Some("italic bold small-caps 15px serif")
        );
        assert_eq!(
            s("12pt Georgia, 'Times New Roman', serif").as_deref(),
            Some("16px Georgia, \"Times New Roman\", serif")
        );
        assert_eq!(s("2em serif").as_deref(), Some("20px serif"));
        assert_eq!(s("larger serif").as_deref(), Some("12px serif"));
        assert_eq!(
            s("bold italic 1.5rem \"Inter\"").as_deref(),
            Some("italic bold 15px Inter")
        );
        assert_eq!(
            s("condensed 12px sans-serif").as_deref(),
            Some("12px sans-serif")
        );
        assert_eq!(s("oblique 10deg 12px x").as_deref(), Some("12px x"));
        assert_eq!(
            s("normal normal 400 normal 12px a").as_deref(),
            Some("12px a")
        );
        assert_eq!(s("12px"), None);
        assert_eq!(s("bad"), None);
        assert_eq!(s("大 serif"), None);
        assert_eq!(s("12px 'serif'大"), None);
        assert_eq!(s("100 12px a").as_deref(), Some("100 12px a"));
        assert_eq!(s("x-small serif").as_deref(), Some("10px serif"));
        assert_eq!(s("12.5px a").as_deref(), Some("12.5px a"));
        assert_eq!(
            s("italic 12px 'My Font'").as_deref(),
            Some("italic 12px \"My Font\"")
        );
        assert_eq!(parse("condensed 12px a").unwrap().stretch, 75.0);
    }

    /// What Chrome 159 reads back. CSS Syntax 3 §4.3.13 gives a number's
    /// grammar, and a length of zero needs no unit (CSS Values 4 §6).
    #[test]
    fn the_shorthand_reads_and_writes_numbers_as_chrome_does() {
        for (font, want) in [
            ("0 serif", Some("0px serif")),
            ("-0 serif", Some("0px serif")),
            ("5 serif", None),
            ("1e2 12px a", Some("100 12px a")),
            ("500.6 12px a", Some("500 12px a")),
            ("1000.4 12px a", None),
            ("1.px a", None),
            ("100. 12px a", None),
            ("12px/1. a", None),
            ("oblique 10.deg 12px a", None),
            // Six significant digits of a float, a tie rounding up.
            ("10pt a", Some("13.3333px a")),
            ("smaller a", Some("8.33333px a")),
            ("100.0625px a", Some("100.063px a")),
            ("10.00005px a", Some("10px a")),
            ("9999.995px a", Some("10000px a")),
            ("0.00001234567px a", Some("0.0000123457px a")),
        ] {
            let got = parse(font).map(|f| f.serialize());
            assert_eq!(got.as_deref(), want, "{font}");
        }
        // The font still draws at the size given.
        assert!((parse("10pt a").unwrap().size - 40.0 / 3.0).abs() < 1e-12);
    }

    #[test]
    fn metrics_follow_chrome_for_top_and_center() {
        // Chrome's 10px sans-serif on this Mac, "Hi there".
        let raw = RawMetrics {
            width: 23.0146484375,
            left: -0.7861328125 + 0.0,
            right: 24.080078125,
            ascent: 7.197265625,
            descent: 0.185546875,
            font_ascent: 10.0,
            font_descent: 2.0,
            em_ascent: 8.15625,
            em_descent: 1.84375,
            hanging: 8.0,
            ideographic: -2.0,
        };
        let m = metrics(&raw, 4, 0, false);
        assert!((m.font_bounding_box_ascent - 1.84375).abs() < 1e-9);
        assert!((m.alphabetic_baseline + 8.15625).abs() < 1e-9);
        assert!((m.hanging_baseline + 0.15625).abs() < 1e-9);
        assert!((m.ideographic_baseline + 10.15625).abs() < 1e-9);
        assert!((m.actual_bounding_box_right - (24.080078125 - 23.0146484375 / 2.0)).abs() < 1e-9);
    }
}
