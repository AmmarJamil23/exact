//! CSS `clip-path`: basic shapes relative to the border box, `none`,
//! `path([<fill-rule>,]? <string>)` in CSS pixels, or an SVG `clipPath` reference,
//! `url(#id)` (LLP 1055.000 D10). A box's clip is read by the grammar
//! `@keyframes` share ([`ClipValue::parse`]), and a `path()`'s string by the
//! SVG path parser in full (LLP 1055.000 addendum A); the parsed commands
//! (absolute `M L C Z`) cross the Apple batch, so presenters parse no CSS.
//! A `path()` also keeps its authored commands made absolute, each kept as
//! its kind, which a `clip-path` transition or keyframes interpolate as a `d`
//! does (LLP 1003.003 D2) and which its CSS text carries.

mod basic;
use crate::generated::FillRule;
use crate::svg::{Paint, PaintFallback, Seg};
use exact_motion::clip::ClipValue;

/// A validated clipping path. The initial value has no clipping.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClipPath {
    commands: Vec<(char, Vec<f32>)>,
    rule: FillRule,
    url: Option<Box<str>>,
    shape: Option<Box<ClipValue>>,
    absolute: Option<std::sync::Arc<exact_motion::PathValue>>,
}

/// Drawing segments as the commands the Apple batch carries.
fn seg_commands(segs: Vec<Seg>) -> Vec<(char, Vec<f32>)> {
    segs.into_iter()
        .map(|seg| match seg {
            Seg::Move(x, y) => ('M', vec![x, y]),
            Seg::Line(x, y) => ('L', vec![x, y]),
            Seg::Cubic(a, b, c, d, x, y) => ('C', vec![a, b, c, d, x, y]),
            Seg::Close => ('Z', Vec::new()),
        })
        .collect()
}

impl ClipPath {
    /// Basic shapes in px or %, `none`, `url(#id)`, or `path()`: a fill rule, then
    /// SVG path data in a quoted string. Data with any error is refused
    /// whole, as CSS refuses the declaration; so is data that draws nothing.
    /// Once linked ([`crate::style::link_clip_path`]).
    pub fn parse(css: &str) -> Option<Self> {
        crate::style::effects::clip_path(css)
    }

    /// [`Self::parse`]'s grammar: `url(#id)` for SVG elements, else
    /// [`ClipValue::parse`]'s one shared box-clip parser.
    pub(crate) fn grammar(css: &str) -> Option<Self> {
        let css = css.trim();
        if let Some(Paint::Url(id, PaintFallback::Default)) = Paint::parse(css) {
            return Some(Self {
                url: Some(id),
                ..Self::default()
            });
        }
        let clip = ClipValue::parse(css)?;
        Self::from_motion(&clip)
    }

    /// The value a transition or `@keyframes` move (LLP 1003.003 D2): `none`, a
    /// basic shape, or a `path()`'s fill rule and authored commands made
    /// absolute. `None` for `url()`, an SVG element's alone, and for a basic
    /// shape already resolved at a size ([`ClipPath::resolved`]).
    pub fn motion(&self) -> Option<ClipValue> {
        if self.url.is_some() {
            return None;
        }
        if let Some(shape) = &self.shape {
            return Some((**shape).clone());
        }
        if let Some(abs) = &self.absolute {
            return Some(ClipValue::Path {
                even_odd: self.rule == FillRule::Evenodd,
                path: (**abs).clone(),
            });
        }
        self.commands.is_empty().then_some(ClipValue::None)
    }

    /// The clip a transition or `@keyframes` present, as the kernel draws it.
    /// Built from the value, never from CSS text, so an artifact that links
    /// no `clip-path` grammar (no `effects` capability: a plan whose rows
    /// never clip) draws a clip its keyframes move.
    pub fn from_motion(clip: &ClipValue) -> Option<Self> {
        if !clip.is_finite() {
            return None;
        }
        let rule = |even_odd: bool| {
            if even_odd {
                FillRule::Evenodd
            } else {
                FillRule::Nonzero
            }
        };
        Some(match clip {
            ClipValue::None => Self::default(),
            ClipValue::Path { even_odd, path } => Self {
                commands: seg_commands(exact_motion::path::flatten(path)?),
                rule: rule(*even_odd),
                absolute: Some(std::sync::Arc::new(path.clone())),
                ..Self::default()
            },
            ClipValue::Polygon { points, .. } if points.is_empty() => return None,
            ClipValue::Polygon { even_odd, .. } => Self {
                rule: rule(*even_odd),
                shape: Some(Box::new(clip.clone())),
                ..Self::default()
            },
            ClipValue::Inset { .. } | ClipValue::Circle { .. } | ClipValue::Ellipse { .. } => {
                Self {
                    shape: Some(Box::new(clip.clone())),
                    ..Self::default()
                }
            }
        })
    }

    /// Whether the path draws no area, only moves (an arc whose ends meet
    /// draws none), so it clips the whole box, as an empty clipping region
    /// does (CSS Masking 1 §5): a value a transition passes through between
    /// two that draw, or a stylesheet's.
    pub fn draws_nothing(&self) -> bool {
        self.shape.is_none()
            && !self.commands.is_empty()
            && self.commands.iter().all(|(c, _)| matches!(c, 'M' | 'Z'))
    }

    /// Which points are inside: CSS's `nonzero` unless the value said
    /// `evenodd`.
    pub fn rule(&self) -> FillRule {
        self.rule
    }

    /// The `clipPath` a `url(#id)` names, if this is one.
    pub fn url(&self) -> Option<&str> {
        self.url.as_deref()
    }

    /// Pixel path commands. For a basic shape, call `resolved` at the box size first.
    pub fn commands(&self) -> &[(char, Vec<f32>)] {
        &self.commands
    }

    /// A path or basic shape, including one whose resolved area is empty.
    pub fn has_path(&self) -> bool {
        self.shape.is_some() || !self.commands.is_empty()
    }

    /// The resolved pixel outline, also used for native SVG clips and pointer hits.
    pub fn path(&self) -> crate::svg::Path {
        crate::svg::Path(
            self.commands
                .iter()
                .map(|(op, v)| match op {
                    'M' => Seg::Move(v[0], v[1]),
                    'L' => Seg::Line(v[0], v[1]),
                    'C' => Seg::Cubic(v[0], v[1], v[2], v[3], v[4], v[5]),
                    'Z' => Seg::Close,
                    _ => unreachable!("canonical clip path"),
                })
                .collect(),
        )
    }

    /// The numeric host payload's length, without allocating it.
    pub fn shape_value_count(&self) -> usize {
        self.shape.as_deref().map_or(0, basic::value_count)
    }

    /// A basic shape's typed host payload: name and length pairs [px, percent].
    /// Polygon: x/y pairs; inset: edges, horizontal radii, vertical radii;
    /// circle/ellipse: center x/y, radii x/y. A radius [-1, 0] is closest-side,
    /// [-2, 0] farthest-side. All other radii are nonnegative.
    pub fn shape_data(&self) -> Option<(&'static str, Vec<f32>)> {
        self.shape.as_deref().and_then(basic::data)
    }

    /// Resolve a basic shape at the current border-box size; pixel paths borrow.
    pub fn resolved(&self, width: f32, height: f32) -> std::borrow::Cow<'_, Self> {
        let Some(shape) = self.shape.as_deref() else {
            return std::borrow::Cow::Borrowed(self);
        };
        std::borrow::Cow::Owned(Self {
            commands: seg_commands(basic::path(shape, width, height).0),
            rule: self.rule,
            ..Self::default()
        })
    }

    /// Canonical, validated CSS (also the wire representation).
    pub fn css(&self) -> String {
        if let Some(shape) = &self.shape {
            return shape.to_css();
        }
        if let Some(id) = &self.url {
            return format!("url(#{id})");
        }
        if self.commands.is_empty() {
            return "none".into();
        }
        use std::fmt::Write as _;
        let mut text = String::from("path(");
        if self.rule == FillRule::Evenodd {
            text.push_str("evenodd, ");
        }
        text.push('"');
        // The authored commands, absolute, so the browser and a transition
        // compare what was written (LLP 1003.003 D2, D7), each number as the
        // `f32` the parser read, at its shortest
        if let Some(absolute) = &self.absolute {
            for c in &absolute.0 {
                text.push(c.verb as char);
                let n = exact_motion::path::arity(c.verb).unwrap_or(0);
                for (i, a) in c.args[..n].iter().enumerate() {
                    if i > 0 {
                        text.push(' ');
                    }
                    let flag = c.verb == b'A' && (i == 3 || i == 4);
                    if flag {
                        text.push(if *a != 0.0 { '1' } else { '0' });
                    } else {
                        let _ = write!(text, "{}", exact_num::Shortest32(*a as f32));
                    }
                }
            }
            text.push_str("\")");
            return text;
        }
        for (i, (command, values)) in self.commands.iter().enumerate() {
            if i > 0 {
                text.push(' ');
            }
            text.push(*command);
            for value in values {
                let _ = write!(text, " {}", exact_num::Shortest32(*value));
            }
        }
        text.push_str("\")");
        text
    }
}

/// `-exact-lift-shape` (LLP 1077 D20, LLP 1094.000 D4), the outline UIKit lifts
/// the node in. `none` and `url()` are `clip-path`'s alone: a lift has an
/// outline, and an SVG clip path has no box to lift.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum LiftShape {
    /// The node's own outline
    #[default]
    Auto,
    /// The outline of what the node and what it holds draw
    Painted,
    /// One of `clip-path`'s shapes on the border box, not cut to it
    Shape(ClipPath),
}

impl LiftShape {
    /// `auto`, `painted`, or a basic shape or `path()` by [`ClipPath::parse`]'s grammar.
    pub fn parse(css: &str) -> Option<Self> {
        Self::check(css).ok()
    }

    /// [`Self::parse`], or why `css` is not a lift's outline, where a word
    /// says it better than the grammar does.
    pub fn check(css: &str) -> Result<Self, Option<&'static str>> {
        let css = css.trim();
        if css.eq_ignore_ascii_case("auto") {
            return Ok(Self::Auto);
        }
        if css.eq_ignore_ascii_case("painted") {
            return Ok(Self::Painted);
        }
        if css.eq_ignore_ascii_case("none") {
            return Err(Some("`none` is `clip-path`'s: a lift always has an outline, so write `auto` for the node's own, `painted` for what it draws, or a shape"));
        }
        let shape = ClipPath::parse(css).ok_or(None)?;
        if shape.url().is_some() {
            return Err(Some("`url()` names an SVG clip path, which a lift can't take: write the shape as `inset()`, `circle()`, `ellipse()`, `polygon()` or `path()`"));
        }
        if !shape.has_path() {
            return Err(None);
        }
        Ok(Self::Shape(shape))
    }

    /// The canonical text, which [`Self::parse`] reads back.
    pub fn css(&self) -> String {
        match self {
            Self::Auto => "auto".into(),
            Self::Painted => "painted".into(),
            Self::Shape(shape) => shape.css(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ClipPath;
    use crate::{
        wire::codec::{Reader, Writer},
        DecodeError, StyleId, StyleMask, StyleProps, StyleValue,
    };

    #[test]
    fn generated_patch_codec_preserves_curves_and_refuses_bad_wire_data() {
        let mut style = StyleProps::default();
        style
            .set_dynamic(
                StyleId::ClipPath,
                &StyleValue::Text("path('M 0 0 C 1 2 3 4 5 6 Z')".into()),
            )
            .unwrap();
        let mut bytes = Writer::new();
        style.encode_patch(&mut bytes);
        assert_eq!(
            StyleProps::decode_patch(&mut Reader::new(bytes.as_slice())).unwrap(),
            style
        );
        assert!(!StyleId::ClipPath.affects_layout());
        let mut bad = Writer::new();
        bad.style_mask(StyleMask::of(StyleId::ClipPath));
        bad.style_mask(StyleMask::EMPTY);
        bad.string("path('M 0 NaN')");
        assert_eq!(
            StyleProps::decode_patch(&mut Reader::new(bad.as_slice())),
            Err(DecodeError::BadClipPath)
        );
    }

    /// LLP 1003.003 D2: a value between two ends that draws nothing (an
    /// arc whose ends meet) clips everything; and a clip's text keeps each
    /// number as the `f32` the parser read, at its shortest.
    #[test]
    fn a_moving_value_that_draws_nothing_clips_all_and_text_keeps_f32_numbers() {
        let a = ClipPath::parse("path('M10 30 A20 20 0 0 1 50 30')")
            .unwrap()
            .motion()
            .unwrap();
        let b = ClipPath::parse("path('M50 30 A20 20 0 0 1 10 30')")
            .unwrap()
            .motion()
            .unwrap();
        let half = ClipPath::from_motion(&a.lerp(&b, 0.5)).unwrap();
        assert!(
            half.has_path() && half.draws_nothing(),
            "{:?}",
            half.commands()
        );
        assert!(!ClipPath::from_motion(&a.lerp(&b, 0.25))
            .unwrap()
            .draws_nothing());
        assert!(ClipPath::parse("path('M10 30 A20 20 0 0 1 10 30')")
            .unwrap()
            .draws_nothing());
        let tenths = ClipPath::parse("path('M0 0 C0.1 0.2 0.3 0.4 0.6 0.7 Z')").unwrap();
        assert_eq!(tenths.css(), "path(\"M0 0C0.1 0.2 0.3 0.4 0.6 0.7Z\")");
    }

    /// LLP 1003.003 D2: an easing that overshoots far moves a sample's
    /// numbers no further than the motion limit, so a smooth command's
    /// reflection of them, which the parser computes, stays finite.
    #[test]
    fn a_far_overshooting_sample_parses_to_finite_points() {
        let motion = |d: &str| {
            ClipPath::parse(&format!("path('M0 0H20V20H0Z {d}')"))
                .unwrap()
                .motion()
                .unwrap()
        };
        let (a, b) = (
            motion("M0 0C0 0 1 0 1 0S1 0 1 0"),
            motion("M0 0C0 0 3 0 3 0S3 0 3 0"),
        );
        let far = ClipPath::from_motion(&a.lerp(&b, 2e38)).unwrap();
        assert!(
            (far.commands().iter()).all(|(_, v)| v.iter().all(|n| n.is_finite())),
            "{:?}",
            far.commands()
        );
    }

    /// CSS keywords and function names are ASCII case-insensitive; the
    /// quoted path data is not, since `m` and `M` are different commands.
    #[test]
    fn none_path_and_fill_rule_are_case_insensitive_but_path_data_is_not() {
        assert_eq!(ClipPath::grammar("None"), ClipPath::grammar("none"));
        assert_eq!(ClipPath::grammar("NONE"), Some(ClipPath::default()));
        let lower = ClipPath::grammar("path('M0 0 L10 0 L0 10 Z')");
        assert!(lower.is_some());
        assert_eq!(ClipPath::grammar("PATH('M0 0 L10 0 L0 10 Z')"), lower);
        assert_eq!(ClipPath::grammar("Path('M0 0 L10 0 L0 10 Z')"), lower);
        assert_eq!(
            ClipPath::grammar("PATH(EvenOdd, 'M0 0 L10 0 L0 10 Z')"),
            ClipPath::grammar("path(evenodd, 'M0 0 L10 0 L0 10 Z')")
        );
        let relative = ClipPath::grammar("PATH('m5 5 l10 0 l0 10 z')").unwrap();
        assert_eq!(relative.css(), "path(\"M5 5L15 5L15 15Z\")");
        assert!(ClipPath::grammar("PATH('m5 5 l10 0 l0 10 z'").is_none());
        assert!(ClipPath::grammar("PAT('M0 0 L1 1')").is_none());
    }

    #[test]
    fn curves_round_trip_and_invalid_paths_are_refused() {
        // Quadratics (and arcs) arrive as cubics: presenters draw four verbs.
        // The text keeps the authored commands, absolute (LLP 1003.003 D2).
        let path = ClipPath::parse("path('M0,0 C0,10 5,18 20,18 Q14,15 14,0 Z')").unwrap();
        let verbs: String = path.commands().iter().map(|(c, _)| *c).collect();
        assert_eq!(verbs, "MCCZ");
        assert_eq!(path.commands()[2].1, [16.0, 16.0, 14.0, 10.0, 14.0, 0.0]);
        assert_eq!(path.css(), "path(\"M0 0C0 10 5 18 20 18Q14 15 14 0Z\")");
        assert_eq!(ClipPath::parse(&path.css()), Some(path));
        assert_eq!(ClipPath::default().css(), "none");
        // SVG path data in full, relative and implicit commands included, and
        // a fill rule before it.
        let full = ClipPath::parse("path(evenodd, 'm10 10 h20 v20 h-20 z M0 0 l5 5')").unwrap();
        assert_eq!(full.rule(), crate::generated::FillRule::Evenodd);
        assert_eq!(full.css(), "path(evenodd, \"M10 10H30V30H10ZM0 0L5 5\")");
        let motion = full.motion().unwrap();
        assert!(matches!(
            &motion,
            exact_motion::ClipValue::Path { even_odd: true, path }
                if path.to_d() == "M10 10H30V30H10ZM0 0L5 5"
        ));
        assert_eq!(ClipPath::from_motion(&motion), Some(full.clone()));
        assert_eq!(
            ClipPath::default().motion(),
            Some(exact_motion::ClipValue::None),
            "none is ClipValue::None"
        );
        assert!(matches!(
            ClipPath::parse("inset(10px)").unwrap().motion(),
            Some(exact_motion::ClipValue::Inset { .. })
        ));
        assert_eq!(
            ClipPath::parse("url(#c)").unwrap().motion(),
            None,
            "SVG url() clips are not box motion values"
        );
        assert_eq!(ClipPath::parse(&full.css()), Some(full));
        for data in [
            "path('M12 2a10 10 0 1 1 0 20a10 10 0 1 1 0-20Z')",
            "path('m2 2h20v20h-20z')",
        ] {
            let path = ClipPath::parse(data).unwrap();
            assert_eq!(ClipPath::parse(&path.css()), Some(path));
        }
        for bad in [
            "path('')",
            "path('M0 0 Z 1')",
            "path('M0 0 z 1')",
            "path('L 0 0')",
            "path('M 0 NaN')",
            "path('M 0 0 C 1 2')",
            "path('M 0 0 L 1 1,')",
            "path(winding, 'M 0 0 L 1 1')",
            "path('M 0 0');color:red",
        ] {
            assert!(ClipPath::parse(bad).is_none(), "{bad}");
        }
    }
}

#[cfg(test)]
mod basic_tests {
    use super::*;
    #[test]
    fn basic_shapes_keep_percentages_through_css_and_wire() {
        for css in [
            "polygon(0% 2%, 50% 0%, 100% 3%, 100% 97%, 50% 100%, 0% 98%)",
            "polygon(evenodd, 0 0, 100% 0, 0 100%)",
            "inset(4px round 8px)",
            "inset(10% 20% 30% 5px round 8px 20% 3px / 10% 5px)",
            "circle()",
            "circle(30% at right bottom)",
            "ellipse(closest-side farthest-side at 25% 60%)",
        ] {
            let path = ClipPath::parse(css).unwrap_or_else(|| panic!("{css}"));
            assert_eq!(ClipPath::parse(&path.css()), Some(path.clone()));
            let mut style = crate::StyleProps::default();
            style
                .set_dynamic(
                    crate::StyleId::ClipPath,
                    &crate::StyleValue::Text(css.into()),
                )
                .unwrap();
            let mut wire = crate::wire::codec::Writer::new();
            style.encode_patch(&mut wire);
            assert_eq!(
                crate::StyleProps::decode_patch(&mut crate::wire::codec::Reader::new(
                    wire.as_slice()
                ))
                .unwrap(),
                style
            );
            assert!(path
                .resolved(100., 80.)
                .commands()
                .iter()
                .flat_map(|(_, v)| v)
                .all(|v| v.is_finite()));
        }
    }
    #[test]
    fn basic_shapes_refuse_malformed_or_unsupported_values() {
        for css in [
            "polygon()",
            "polygon(0 0,)",
            "polygon(1 0,0 0)",
            "polygon(winding,0 0)",
            "polygon(NaN% 0)",
            "inset()",
            "inset(0 round)",
            "inset(0 round -1px)",
            "inset(0 round 1px / 2px / 3px)",
            "circle(-10%)",
            "ellipse(10%)",
            "circle(10% at)",
            "circle(10% at left right)",
            "polygon(0 0) padding-box",
            "circle(1em)",
            "circle(inf%)",
        ] {
            assert!(ClipPath::parse(css).is_none(), "{css}");
        }
    }
    #[test]
    fn a_lift_shape_is_auto_or_a_clip_paths_shape_and_never_none_or_a_url() {
        use super::LiftShape;
        // Its keywords are CSS keywords, in any ASCII case (CSS Values 4 §3.1).
        for auto in ["auto", "AUTO", "Auto"] {
            assert_eq!(LiftShape::parse(auto), Some(LiftShape::default()), "{auto}");
        }
        assert_eq!(LiftShape::default().css(), "auto");
        for painted in ["painted", "PAINTED", " Painted "] {
            let shape = LiftShape::parse(painted).unwrap_or_else(|| panic!("{painted}"));
            assert_eq!(
                (&shape, shape.css().as_str()),
                (&LiftShape::Painted, "painted"),
                "{painted}"
            );
        }
        for css in [
            "inset(-12px round 20px)",
            "inset(-5% -12px round 20px 8px)",
            "circle(60% at 50% 50%)",
            "ellipse(55% 60%)",
            "polygon(0 0, 100% 0, 50% 100%)",
            "path('M0 0 L10 0 L10 10 Z')",
        ] {
            let shape = LiftShape::parse(css).unwrap_or_else(|| panic!("{css}"));
            assert!(
                matches!(&shape, LiftShape::Shape(p) if p.has_path()),
                "{css}"
            );
            assert_eq!(
                LiftShape::parse(&shape.css()),
                Some(shape),
                "{css} round-trips through its text"
            );
        }
        for none in ["none", "NONE", "None"] {
            assert!(
                matches!(LiftShape::check(none), Err(Some(why)) if why.contains("`auto`")),
                "{none}"
            );
        }
        assert!(
            matches!(LiftShape::check("url(#clip)"), Err(Some(why)) if why.contains("SVG clip path"))
        );
        for css in [
            "",
            "inset()",
            "inset(0 round -1px)",
            "square",
            "inset(0) padding-box",
        ] {
            assert!(matches!(LiftShape::check(css), Err(None)), "{css}");
        }
    }

    #[test]
    fn finite_large_radii_reduce_without_overflow() {
        let large = ClipPath::parse("inset(0 round 2e38px)").unwrap();
        let reduced = ClipPath::parse("inset(0 round 50px)").unwrap();
        assert_eq!(large.resolved(100., 100.), reduced.resolved(100., 100.));
    }
    #[test]
    fn polygon_resolves_each_axis_at_each_size() {
        let shape = ClipPath::parse("polygon(0% 20%, 100% 0%, 25% 100%)").unwrap();
        for (w, h) in [(100., 80.), (240., 160.)] {
            assert_eq!(
                shape.resolved(w, h).commands(),
                &[
                    ('M', vec![0., h * 0.2]),
                    ('L', vec![w, 0.]),
                    ('L', vec![w * 0.25, h]),
                    ('Z', vec![]),
                ]
            );
        }
    }
    #[test]
    fn empty_shapes_still_clip_and_circles_use_the_normalized_diagonal() {
        for css in ["inset(75% 0 50%)", "circle(0)", "ellipse(0 10px)"] {
            assert!(ClipPath::parse(css).unwrap().resolved(100., 80.).has_path());
        }
        let circle = ClipPath::parse("circle(50% at 0 0)").unwrap();
        let resolved = circle.resolved(60., 80.);
        let radius = 50. / std::f32::consts::SQRT_2;
        assert!((resolved.commands()[0].1[0] - radius).abs() < 0.001);
    }
}
