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

pub(super) fn ascii_key<'a>(text: &str, buffer: &'a mut [u8]) -> Option<&'a [u8]> {
    let key = buffer.get_mut(..text.len())?;
    key.copy_from_slice(text.as_bytes());
    key.make_ascii_lowercase();
    Some(key)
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

const HEX: [u8; 256] = {
    let mut t = [0xFF; 256];
    let mut i = 0;
    while i < 10 {
        t[(b'0' + i) as usize] = i;
        i += 1;
    }
    let mut j = 0;
    while j < 6 {
        t[(b'a' + j) as usize] = 10 + j;
        t[(b'A' + j) as usize] = 10 + j;
        j += 1;
    }
    t
};

pub(super) fn hex_color(hex: &str) -> Option<Rgba8> {
    let b = hex.as_bytes();
    let (r, g, b, a) = match *b {
        [r, g, b] => {
            let (r, g, b) = (HEX[r as usize], HEX[g as usize], HEX[b as usize]);
            if (r | g | b) >= 16 {
                return None;
            }
            (r * 17, g * 17, b * 17, 255)
        }
        [r, g, b, a] => {
            let (r, g, b, a) = (
                HEX[r as usize],
                HEX[g as usize],
                HEX[b as usize],
                HEX[a as usize],
            );
            if (r | g | b | a) >= 16 {
                return None;
            }
            (r * 17, g * 17, b * 17, a * 17)
        }
        [r0, r1, g0, g1, b0, b1] => {
            let (r0, r1, g0, g1, b0, b1) = (
                HEX[r0 as usize],
                HEX[r1 as usize],
                HEX[g0 as usize],
                HEX[g1 as usize],
                HEX[b0 as usize],
                HEX[b1 as usize],
            );
            if (r0 | r1 | g0 | g1 | b0 | b1) >= 16 {
                return None;
            }
            ((r0 << 4) | r1, (g0 << 4) | g1, (b0 << 4) | b1, 255)
        }
        [r0, r1, g0, g1, b0, b1, a0, a1] => {
            let (r0, r1, g0, g1, b0, b1, a0, a1) = (
                HEX[r0 as usize],
                HEX[r1 as usize],
                HEX[g0 as usize],
                HEX[g1 as usize],
                HEX[b0 as usize],
                HEX[b1 as usize],
                HEX[a0 as usize],
                HEX[a1 as usize],
            );
            if (r0 | r1 | g0 | g1 | b0 | b1 | a0 | a1) >= 16 {
                return None;
            }
            (
                (r0 << 4) | r1,
                (g0 << 4) | g1,
                (b0 << 4) | b1,
                (a0 << 4) | a1,
            )
        }
        _ => return None,
    };
    Some(Rgba8 {
        r,
        g,
        b,
        a: if a == 255 { 1.0 } else { f64::from(a) / 255.0 },
    })
}

const POW10: [f64; 16] = [
    1.0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15,
];

/// Single-pass bit-exact fast path for plain CSS numbers (integers and simple decimals
/// up to 15 significant digits); falls back to `exact_num::css_f64` for scientific
/// notation or longer digit strings.
#[inline]
pub(super) fn css_number(word: &str) -> Option<f64> {
    let b = word.as_bytes();
    if b.is_empty() {
        return None;
    }
    let mut i = 0;
    let neg = match b[0] {
        b'-' => {
            i = 1;
            true
        }
        b'+' => {
            i = 1;
            false
        }
        _ => false,
    };
    let mut mantissa: u64 = 0;
    let mut digits: usize = 0;
    let mut int_digits: usize = 0;
    while i < b.len() {
        let d = b[i].wrapping_sub(b'0');
        if d < 10 {
            if digits >= 15 {
                return number(word);
            }
            mantissa = mantissa * 10 + u64::from(d);
            digits += 1;
            int_digits += 1;
            i += 1;
        } else {
            break;
        }
    }
    if i == b.len() {
        if int_digits == 0 {
            return None;
        }
        let v = mantissa as f64;
        return Some(if neg { -v } else { v });
    }
    if b[i] != b'.' {
        return number(word);
    }
    i += 1;
    let mut frac_digits: usize = 0;
    while i < b.len() {
        let d = b[i].wrapping_sub(b'0');
        if d < 10 {
            if digits >= 15 {
                return number(word);
            }
            mantissa = mantissa * 10 + u64::from(d);
            digits += 1;
            frac_digits += 1;
            i += 1;
        } else {
            return number(word);
        }
    }
    if frac_digits == 0 {
        return None;
    }
    let v = (mantissa as f64) / POW10[frac_digits];
    Some(if neg { -v } else { v })
}

/// A component; an angle is in degrees. Only a hue takes an angle (Chrome
/// drops `rgb(90deg 0 0)`).
#[derive(Debug, Clone, Copy)]
pub(super) enum Arg {
    None,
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
    let last = *t.as_bytes().last()?;
    if last == b'%' {
        return css_number(&t[..t.len() - 1]).map(Arg::Pct);
    }
    if last.is_ascii_alphabetic() {
        if t.len() == 4 && t.eq_ignore_ascii_case("none") {
            return Some(Arg::None);
        }
        let (unit, per_degree) = match last | 0x20 {
            b'g' => ("deg", 1.0),
            b'd' if t.len() >= 4 && (t.as_bytes()[t.len() - 4] | 0x20) == b'g' => ("grad", 0.9),
            b'd' => ("rad", 180.0 / core::f64::consts::PI),
            b'n' => ("turn", 360.0),
            _ => return None,
        };
        let v = strip_suffix_ascii_ci(t, unit)?;
        return css_number(v).map(|v| Arg::Angle(v * per_degree));
    }
    css_number(t).map(Arg::Num)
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
    let s = trim_start(s);
    let mut end = s.len();
    while end > 0 && is_css_space(s.as_bytes()[end - 1]) {
        end -= 1;
    }
    &s[..end]
}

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

pub(super) fn alpha_arg(t: Option<&str>) -> Option<(f64, bool)> {
    let (a, missing) = match t.map(component) {
        None => (1.0, false),
        Some(Some(Arg::None)) => (0.0, true),
        Some(Some(Arg::Num(v))) => (v, false),
        Some(Some(Arg::Pct(p))) => (p / 100.0, false),
        Some(Some(Arg::Angle(_)) | None) => return None,
    };
    Some((a.clamp(0.0, 1.0), missing))
}

#[allow(dead_code)]
pub(super) fn alpha_value(t: Option<&str>) -> Option<f64> {
    alpha_arg(t).map(|(a, _)| a)
}

pub(super) fn channel(v: f64) -> u8 {
    super::round(v.clamp(0.0, 255.0)) as u8
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LegacySpace {
    Srgb,
    Hsl,
    Hwb,
}

/// The 8-bit colour and the colour as written.
#[allow(dead_code)]
pub(super) fn function(
    name: &str,
    body: &str,
) -> Option<(Rgba8, [f64; 3], [bool; 4], LegacySpace)> {
    let space = if name.eq_ignore_ascii_case("rgb") || name.eq_ignore_ascii_case("rgba") {
        LegacySpace::Srgb
    } else if name.eq_ignore_ascii_case("hsl") || name.eq_ignore_ascii_case("hsla") {
        LegacySpace::Hsl
    } else if name.eq_ignore_ascii_case("hwb") {
        LegacySpace::Hwb
    } else {
        return None;
    };
    function_in_space(space, body)
}

pub(super) fn function_in_space(
    space: LegacySpace,
    body: &str,
) -> Option<(Rgba8, [f64; 3], [bool; 4], LegacySpace)> {
    let (parts, alpha, legacy) = args_kind(body)?;
    let c = [
        component(parts[0])?,
        component(parts[1])?,
        component(parts[2])?,
    ];
    let (a, alpha_missing) = alpha_arg(alpha)?;
    let missing = [
        matches!(c[0], Arg::None),
        matches!(c[1], Arg::None),
        matches!(c[2], Arg::None),
        alpha_missing,
    ];
    match space {
        LegacySpace::Srgb => {
            // Legacy syntax: all numbers or all percentages.
            if legacy {
                let pct = c.iter().filter(|x| matches!(x, Arg::Pct(_))).count();
                if pct != 0 && pct != 3 {
                    return None;
                }
            }
            let v = |x: Arg| match x {
                Arg::None => Some(0.0),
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
                space,
            ))
        }
        LegacySpace::Hsl | LegacySpace::Hwb => {
            let h = match c[0] {
                Arg::None => 0.0,
                Arg::Num(h) | Arg::Angle(h) => h,
                Arg::Pct(_) => return None,
            };
            // hsl() clamps its saturation and lightness to 100%; hwb()'s
            // whiteness and blackness have no upper bound, `hwb()` scaling a
            // sum over 100% down (CSS Color 4 §7, §8).
            let is_hwb = space == LegacySpace::Hwb;
            let top = if is_hwb { f64::INFINITY } else { 1.0 };
            let frac = |x: Arg| match x {
                Arg::None => Some(0.0),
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
                space,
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
    let h30 = degrees(h) / 30.0;
    let a = s * l.min(1.0 - l);
    let f = |n: f64| {
        let k = (n + h30) % 12.0;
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
