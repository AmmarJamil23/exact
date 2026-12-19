//! CSS sRGB shared by colour folding and the no_std open style reader.
#[path = "named.rs"]
mod named;

use exact_num::css_f64 as number;

/// A legacy colour: sRGB channels 0–255 and alpha 0–1, non-premultiplied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba8 {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha, 0–1.
    pub a: f64,
}

/// A colour written without a function.
pub(super) fn simple(s: &str) -> Option<Rgba8> {
    if let Some(hex) = s.strip_prefix('#') {
        return hex_color(hex);
    }
    if s.eq_ignore_ascii_case("transparent") {
        return Some(Rgba8 {
            r: 0,
            g: 0,
            b: 0,
            a: 0.0,
        });
    }
    named::named(s).map(|[r, g, b]| Rgba8 { r, g, b, a: 1.0 })
}

#[inline]
fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[inline]
fn hex_pair(hi: u8, lo: u8) -> Option<u8> {
    Some((hex_nibble(hi)? << 4) | hex_nibble(lo)?)
}

fn hex_color(hex: &str) -> Option<Rgba8> {
    let b = hex.as_bytes();
    let (r, g, b, a) = match *b {
        [r, g, b] => (
            hex_nibble(r)? * 17,
            hex_nibble(g)? * 17,
            hex_nibble(b)? * 17,
            255,
        ),
        [r, g, b, a] => (
            hex_nibble(r)? * 17,
            hex_nibble(g)? * 17,
            hex_nibble(b)? * 17,
            hex_nibble(a)? * 17,
        ),
        [r0, r1, g0, g1, b0, b1] => (hex_pair(r0, r1)?, hex_pair(g0, g1)?, hex_pair(b0, b1)?, 255),
        [r0, r1, g0, g1, b0, b1, a0, a1] => (
            hex_pair(r0, r1)?,
            hex_pair(g0, g1)?,
            hex_pair(b0, b1)?,
            hex_pair(a0, a1)?,
        ),
        _ => return None,
    };
    Some(Rgba8 {
        r,
        g,
        b,
        a: a as f64 / 255.0,
    })
}

/// A component; an angle is in degrees. Only a hue takes an angle (Chrome
/// drops `rgb(90deg 0 0)`).
#[derive(Debug, Clone, Copy)]
pub(super) enum Arg {
    Num(f64),
    Pct(f64),
    Angle(f64),
}

#[inline]
fn strip_suffix_ascii_ci<'a>(s: &'a str, suffix: &str) -> Option<&'a str> {
    let start = s.len().checked_sub(suffix.len())?;
    s.as_bytes()[start..]
        .eq_ignore_ascii_case(suffix.as_bytes())
        .then(|| &s[..start])
}

pub(super) fn component(t: &str) -> Option<Arg> {
    if t.eq_ignore_ascii_case("none") {
        return Some(Arg::Num(0.0));
    }
    if let Some(p) = t.strip_suffix('%') {
        return number(p).map(Arg::Pct);
    }
    if t.as_bytes().last().is_some_and(u8::is_ascii_alphabetic) {
        for (unit, per_degree) in [
            ("deg", 1.0),
            ("grad", 0.9),
            ("rad", 180.0 / core::f64::consts::PI),
            ("turn", 360.0),
        ] {
            if let Some(v) = strip_suffix_ascii_ci(t, unit) {
                return number(v).map(|v| Arg::Angle(v * per_degree));
            }
        }
        return None;
    }
    number(t).map(Arg::Num)
}

/// CSS's white space: a space, a tab or a newline, of which `\r` and `\f`
/// are two (CSS Syntax 3 §3.3, §4.2), not every Unicode space.
#[allow(dead_code)]
pub(super) const SPACE: [char; 5] = [' ', '\t', '\n', '\r', '\x0c'];

#[inline]
const fn is_css_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\x0c')
}

#[inline]
pub(super) fn trim(s: &str) -> &str {
    let b = s.as_bytes();
    let mut start = 0;
    let mut end = b.len();
    while start < end && is_css_space(b[start]) {
        start += 1;
    }
    while end > start && is_css_space(b[end - 1]) {
        end -= 1;
    }
    &s[start..end]
}

#[allow(dead_code)]
#[inline]
pub(super) fn trim_start(s: &str) -> &str {
    let b = s.as_bytes();
    let mut start = 0;
    while start < b.len() && is_css_space(b[start]) {
        start += 1;
    }
    &s[start..]
}

/// The words of `s` between CSS's white space.
pub(super) fn words(s: &str) -> impl Iterator<Item = &str> {
    let bytes = s.as_bytes();
    let mut i = 0;
    core::iter::from_fn(move || {
        while i < bytes.len() && is_css_space(bytes[i]) {
            i += 1;
        }
        if i >= bytes.len() {
            return None;
        }
        let start = i;
        while i < bytes.len() && !is_css_space(bytes[i]) {
            i += 1;
        }
        Some(&s[start..i])
    })
}

/// `a, b, c[, d]` or `a b c [/ d]`, plus whether comma-separated legacy syntax was used.
pub(super) fn args_kind(body: &str) -> Option<([&str; 3], Option<&str>, bool)> {
    let body = trim(body);
    if body.as_bytes().contains(&b',') {
        let mut parts = body.split(',').map(trim);
        let channels = [parts.next()?, parts.next()?, parts.next()?];
        let alpha = parts.next();
        // Comma-separated syntax takes no `none` or slash (CSS Color 4 §4.1.2).
        if parts.next().is_some()
            || channels.into_iter().chain(alpha).any(|p| {
                let pb = p.as_bytes();
                pb.is_empty()
                    || pb.contains(&b' ')
                    || pb.contains(&b'/')
                    || p.eq_ignore_ascii_case("none")
            })
        {
            return None;
        }
        return Some((channels, alpha, true));
    }
    let (main, alpha) = match body.split_once('/') {
        Some((m, a)) => (m, Some(trim(a))),
        None => (body, None),
    };
    let mut parts = words(main);
    let channels = [parts.next()?, parts.next()?, parts.next()?];
    (parts.next().is_none() && alpha != Some("")).then_some((channels, alpha, false))
}

/// `a, b, c[, d]` or `a b c [/ d]`.
#[allow(dead_code)]
pub(super) fn args(body: &str) -> Option<([&str; 3], Option<&str>)> {
    let (channels, alpha, _) = args_kind(body)?;
    Some((channels, alpha))
}

pub(super) fn alpha_value(t: Option<&str>) -> Option<f64> {
    let a = match t.map(component) {
        None => 1.0,
        Some(Some(Arg::Num(v))) => v,
        Some(Some(Arg::Pct(p))) => p / 100.0,
        Some(Some(Arg::Angle(_)) | None) => return None,
    };
    Some(a.clamp(0.0, 1.0))
}

pub(super) fn channel(v: f64) -> u8 {
    super::round(v.clamp(0.0, 255.0)) as u8
}

#[allow(dead_code)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LegacySpace {
    Srgb,
    Hsl,
    Hwb,
}

/// The 8-bit colour and the colour as written.
#[allow(dead_code)]
pub(super) fn function(name: &str, body: &str) -> Option<(Rgba8, [f64; 3], [bool; 4])> {
    let space = if name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba") {
        LegacySpace::Srgb
    } else if name.eq_ignore_ascii_case("hsl") || name.eq_ignore_ascii_case("hsla") {
        LegacySpace::Hsl
    } else if name.eq_ignore_ascii_case("hwb") {
        LegacySpace::Hwb
    } else {
        return None;
    };
    function_in(space, body)
}

/// The 8-bit colour and the colour as written for an already-dispatched legacy function space.
pub(super) fn function_in(space: LegacySpace, body: &str) -> Option<(Rgba8, [f64; 3], [bool; 4])> {
    let (parts, alpha, legacy) = args_kind(body)?;
    let [x, y, z] = parts.map(component);
    let c = [x?, y?, z?];
    let a = alpha_value(alpha)?;
    let mut missing = [false; 4];
    for (i, part) in parts.iter().enumerate() {
        missing[i] = part.eq_ignore_ascii_case("none");
    }
    missing[3] = alpha.is_some_and(|t| t.eq_ignore_ascii_case("none"));
    match space {
        LegacySpace::Srgb => {
            // Legacy syntax: all numbers or all percentages.
            let pct = c.iter().filter(|x| matches!(x, Arg::Pct(_))).count();
            if legacy && pct != 0 && pct != 3 {
                return None;
            }
            let v = |x: Arg| match x {
                Arg::Num(n) => Some(n.clamp(0.0, 255.0)),
                Arg::Pct(p) => Some((p * 255.0 / 100.0).clamp(0.0, 255.0)),
                Arg::Angle(_) => None,
            };
            let v = [v(c[0])?, v(c[1])?, v(c[2])?];
            Some((
                Rgba8 {
                    r: channel(v[0]),
                    g: channel(v[1]),
                    b: channel(v[2]),
                    a,
                },
                v.map(|x| x / 255.0),
                missing,
            ))
        }
        LegacySpace::Hsl | LegacySpace::Hwb => {
            let (Arg::Num(h) | Arg::Angle(h)) = c[0] else {
                return None;
            };
            // hsl() clamps its saturation and lightness to 100%; hwb()'s
            // whiteness and blackness have no upper bound, `hwb()` scaling a
            // sum over 100% down (CSS Color 4 §7, §8).
            let is_hwb = space == LegacySpace::Hwb;
            let top = if is_hwb { f64::INFINITY } else { 1.0 };
            let frac = |x: Arg| match x {
                Arg::Pct(p) => Some((p / 100.0).clamp(0.0, top)),
                Arg::Num(n) if !legacy => Some((n / 100.0).clamp(0.0, top)),
                Arg::Num(_) | Arg::Angle(_) => None,
            };
            let (s, l) = (frac(c[1])?, frac(c[2])?);
            let (r, g, b) = if is_hwb {
                if legacy {
                    return None;
                }
                hwb(h, s, l)
            } else {
                hsl(h, s, l)
            };
            Some((
                Rgba8 {
                    r: channel(r * 255.0),
                    g: channel(g * 255.0),
                    b: channel(b * 255.0),
                    a,
                },
                [degrees(h), s * 100.0, l * 100.0],
                missing,
            ))
        }
    }
}

fn degrees(h: f64) -> f64 {
    let h = h % 360.0;
    if h < 0.0 {
        h + 360.0
    } else {
        h
    }
}

pub(crate) fn hsl(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    let h = degrees(h);
    let f = |n: f64| {
        let k = (n + h / 30.0) % 12.0;
        let a = s * l.min(1.0 - l);
        l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    (f(0.0), f(8.0), f(4.0))
}

pub(crate) fn hwb(h: f64, w: f64, b: f64) -> (f64, f64, f64) {
    if w + b >= 1.0 {
        let g = w / (w + b);
        return (g, g, g);
    }
    let (r, g, bl) = hsl(h, 1.0, 0.5);
    let f = |c: f64| c * (1.0 - w - b) + w;
    (f(r), f(g), f(bl))
}
