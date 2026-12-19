//! Explicit shared numeric formatting table for Rust and Web JS (`LLP 1210.000` D3.2).
//!
//! Avoids locale- and runtime-divergent `Intl.NumberFormat` so native (`#![no_std]` + `libm`)
//! and browser outputs agree byte-for-byte on formatted numbers, currency, percentages,
//! and compact values.

use alloc::string::String;

/// Closed numeric format specifier shared verbatim with `web/src/sdui/cell-graph.mjs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NumFmt {
    Plain = 0,
    Fixed0 = 1,
    Fixed1 = 2,
    Fixed2 = 3,
    Usd = 4,
    UsdWhole = 5,
    Percent0 = 6,
    Percent1 = 7,
    Percent2 = 8,
    Compact = 9,
}

impl NumFmt {
    pub fn from_tag(tag: u8) -> Option<Self> {
        match tag {
            0 => Some(Self::Plain),
            1 => Some(Self::Fixed0),
            2 => Some(Self::Fixed1),
            3 => Some(Self::Fixed2),
            4 => Some(Self::Usd),
            5 => Some(Self::UsdWhole),
            6 => Some(Self::Percent0),
            7 => Some(Self::Percent1),
            8 => Some(Self::Percent2),
            9 => Some(Self::Compact),
            _ => None,
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        crate::vocab::CANONICAL_NUM_FMTS
            .iter()
            .find_map(|&(fmt, n)| (n == name).then_some(fmt))
            .or_else(|| {
                crate::vocab::NUM_FMT_ALIASES
                    .iter()
                    .find_map(|&(alias, fmt)| (alias == name).then_some(fmt))
            })
    }
}

/// Canonicalize `-0.0` to `+0.0` and non-finite values for deterministic formatting and equality.
#[inline]
pub fn canonical_f64(v: f64) -> f64 {
    if v == 0.0 {
        0.0
    } else if v.is_nan() {
        f64::NAN
    } else {
        v
    }
}

/// Bit-exact canonical equality (`-0.0 == +0.0`, `NaN == NaN` for early-cutoff memoization).
#[inline]
pub fn canonical_eq(a: f64, b: f64) -> bool {
    if a.is_nan() && b.is_nan() {
        true
    } else {
        canonical_f64(a).to_bits() == canonical_f64(b).to_bits()
    }
}

/// Round half away from zero at `decimals` fractional digits (deterministic across Rust and JS).
fn round_scaled(abs_val: f64, decimals: u32) -> (u128, u128) {
    let scale = match decimals {
        0 => 1.0,
        1 => 10.0,
        2 => 100.0,
        _ => 1000.0,
    };
    let scaled = libm::floor(abs_val * scale + 0.5 + 1e-12);
    let capped = if scaled >= 1e30 { 1e30 } else { scaled } as u128;
    let div = scale as u128;
    (capped / div, capped % div)
}

struct StackBuf {
    buf: [u8; 64],
    len: usize,
}

impl StackBuf {
    #[inline]
    fn new() -> Self {
        Self {
            buf: [0u8; 64],
            len: 0,
        }
    }

    #[inline]
    fn push_byte(&mut self, b: u8) {
        self.buf[self.len] = b;
        self.len += 1;
    }

    #[inline]
    fn push_bytes(&mut self, bytes: &[u8]) {
        let end = self.len + bytes.len();
        self.buf[self.len..end].copy_from_slice(bytes);
        self.len = end;
    }

    #[inline]
    fn push_u128(&mut self, mut n: u128, grouped: bool) {
        if n == 0 {
            self.push_byte(b'0');
            return;
        }
        let mut tmp = [0u8; 56];
        let mut pos = tmp.len();
        let mut count = 0usize;
        while n > 0 {
            if grouped && count > 0 && count % 3 == 0 {
                pos -= 1;
                tmp[pos] = b',';
            }
            pos -= 1;
            tmp[pos] = b'0' + (n % 10) as u8;
            n /= 10;
            count += 1;
        }
        self.push_bytes(&tmp[pos..]);
    }

    #[inline]
    fn push_fixed(&mut self, value: f64, decimals: u32, grouped: bool) {
        let v = canonical_f64(value);
        if !v.is_finite() {
            self.push_bytes("—".as_bytes());
            return;
        }
        let neg = v.is_sign_negative();
        let (whole, frac) = round_scaled(libm::fabs(v), decimals);
        if neg && (whole > 0 || frac > 0) {
            self.push_byte(b'-');
        }
        self.push_u128(whole, grouped);
        match decimals {
            0 => {}
            1 => {
                self.push_byte(b'.');
                self.push_byte(b'0' + frac as u8);
            }
            2 => {
                self.push_bytes(&[b'.', b'0' + (frac / 10) as u8, b'0' + (frac % 10) as u8]);
            }
            _ => {
                self.push_bytes(&[
                    b'.',
                    b'0' + (frac / 100) as u8,
                    b'0' + ((frac / 10) % 10) as u8,
                    b'0' + (frac % 10) as u8,
                ]);
            }
        }
    }

    #[inline]
    fn as_str(&self) -> &str {
        core::str::from_utf8(&self.buf[..self.len]).unwrap_or_default()
    }
}

fn format_into_stack(buf: &mut StackBuf, value: f64, fmt: NumFmt) {
    let v = canonical_f64(value);
    if !v.is_finite() {
        buf.push_bytes("—".as_bytes());
        return;
    }
    match fmt {
        NumFmt::Plain => {
            let abs = libm::fabs(v);
            if abs < 1e15 && libm::fabs(v - libm::trunc(v)) < 1e-12 {
                buf.push_fixed(v, 0, false);
            } else {
                let neg = v.is_sign_negative();
                let (whole, frac) = round_scaled(abs, 2);
                if neg && (whole > 0 || frac > 0) {
                    buf.push_byte(b'-');
                }
                buf.push_u128(whole, false);
                if frac != 0 {
                    buf.push_byte(b'.');
                    buf.push_byte(b'0' + (frac / 10) as u8);
                    let last = (frac % 10) as u8;
                    if last != 0 {
                        buf.push_byte(b'0' + last);
                    }
                }
            }
        }
        NumFmt::Fixed0 => buf.push_fixed(v, 0, false),
        NumFmt::Fixed1 => buf.push_fixed(v, 1, false),
        NumFmt::Fixed2 => buf.push_fixed(v, 2, false),
        NumFmt::Usd => {
            let neg = v < 0.0;
            let (whole, frac) = round_scaled(libm::fabs(v), 2);
            if neg && (whole > 0 || frac > 0) {
                buf.push_byte(b'-');
            }
            buf.push_byte(b'$');
            buf.push_u128(whole, true);
            buf.push_bytes(&[b'.', b'0' + (frac / 10) as u8, b'0' + (frac % 10) as u8]);
        }
        NumFmt::UsdWhole => {
            let neg = v < 0.0;
            let (whole, _) = round_scaled(libm::fabs(v), 0);
            if neg && whole > 0 {
                buf.push_byte(b'-');
            }
            buf.push_byte(b'$');
            buf.push_u128(whole, true);
        }
        NumFmt::Percent0 => {
            buf.push_fixed(v * 100.0, 0, false);
            buf.push_byte(b'%');
        }
        NumFmt::Percent1 => {
            buf.push_fixed(v * 100.0, 1, false);
            buf.push_byte(b'%');
        }
        NumFmt::Percent2 => {
            buf.push_fixed(v * 100.0, 2, false);
            buf.push_byte(b'%');
        }
        NumFmt::Compact => {
            let abs = libm::fabs(v);
            if abs >= 1_000_000_000.0 {
                if v < 0.0 {
                    buf.push_byte(b'-');
                }
                buf.push_fixed(abs / 1_000_000_000.0, 1, false);
                buf.push_byte(b'B');
            } else if abs >= 1_000_000.0 {
                if v < 0.0 {
                    buf.push_byte(b'-');
                }
                buf.push_fixed(abs / 1_000_000.0, 1, false);
                buf.push_byte(b'M');
            } else if abs >= 1_000.0 {
                if v < 0.0 {
                    buf.push_byte(b'-');
                }
                buf.push_fixed(abs / 1_000.0, 1, false);
                buf.push_byte(b'K');
            } else {
                buf.push_fixed(v, 0, false);
            }
        }
    }
}

/// Formats `value` directly into a caller-supplied 64-byte stack buffer.
pub(crate) fn format_number_buf(value: f64, fmt: NumFmt, out: &mut [u8; 64]) -> &str {
    let mut stack = StackBuf::new();
    format_into_stack(&mut stack, value, fmt);
    out[..stack.len].copy_from_slice(&stack.buf[..stack.len]);
    core::str::from_utf8(&out[..stack.len]).unwrap_or_default()
}

/// Formats `value` using the explicit cross-host formatting table.
/// Non-finite inputs (`NaN`, `±Inf`) deterministically yield `"—"`.
pub fn format_number(value: f64, fmt: NumFmt) -> String {
    let mut stack = StackBuf::new();
    format_into_stack(&mut stack, value, fmt);
    String::from(stack.as_str())
}
