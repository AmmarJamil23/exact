//! The formatters in a locale other than `en-US`, from the format data the
//! compiler bakes for each strings table (LLP 1054.000.003 D6). The record's fields and template syntax are documented in
//! `contract/lower/src/formats.rs`; the JS target's `format-locale.js` reads the
//! same record the same way. Each entry's rules are the `en-US` ones of
//! [`super`], with the locale's symbols, digits, grouping, templates and
//! names.

use super::{js_digits_shortest, rounded, CURRENCIES};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::fmt::Write as _;
use exact_num::date::civil;
use exact_plan::{Stdlib, Value};
use exact_stdlib::time::wall_ms;

/// The record's fields, in `contract_lower::formats::FIELDS`' order.
#[derive(Clone, Copy)]
enum Field {
    Digits,
    Decimal,
    Group,
    Grouping,
    DecimalStyle,
    Percent,
    CurrencyTemplates,
    Currencies,
    Compact,
    Plurals,
    Medium,
    MediumNames,
    MonthYear,
    MonthYearNames,
    Short,
    ShortNames,
    Weekdays,
    Time,
    TimePeriods,
    Time12,
    Time12Periods,
    Time23,
    Time23Periods,
    DateTime,
    Days,
    WeekdayDate,
    WeekdayDateNames,
    WeekdayYear,
    WeekdayYearNames,
    WeekdayLabels,
    MonthDay,
    MonthDayNames,
    Time2Digit,
    Time2DigitPeriods,
    Time2Digit12,
    Time2Digit12Periods,
    Time2Digit23,
    Time2Digit23Periods,
}

const FIELD_COUNT: usize = Field::Time2Digit23Periods as usize + 1;
type Digits<'a> = [&'a str; 10];
type Symbols<'a> = (&'a str, &'a str, &'a str);

struct RawBuf([u8; 48], usize);

impl core::fmt::Write for RawBuf {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let b = s.as_bytes();
        if self.1 <= 48 && b.len() <= 48 - self.1 {
            self.0[self.1..self.1 + b.len()].copy_from_slice(b);
            self.1 += b.len();
        } else {
            self.1 = 49;
        }
        Ok(())
    }
}

fn push_digits(table: &Digits<'_>, slice: &[u8], out: &mut String) {
    if table[0].is_empty() {
        out.push_str(core::str::from_utf8(slice).expect("ascii"));
    } else {
        for &d in slice {
            out.push_str(table[usize::from(d - b'0')]);
        }
    }
}

fn push_u32(table: &Digits<'_>, mut v: u32, width: usize, out: &mut String) {
    let (mut buf, mut pos) = ([b'0'; 10], 10);
    while pos > 0 {
        pos -= 1;
        buf[pos] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    push_digits(table, &buf[pos.min(10 - width.min(10))..], out);
}

#[inline]
fn floor(x: f64) -> f64 {
    #[cfg(not(exact_core_no_std))]
    {
        x.floor()
    }
    #[cfg(exact_core_no_std)]
    {
        libm::floor(x)
    }
}

/// Stack-backed equivalent of [`super::rounded`] for finite values in `0 | 1e-6..1e21`
/// with `< 16` shortest digits (where `exact_num::Shortest` matches `exact_num::push_js`).
fn try_rounded_stack(
    n: f64,
    shift: usize,
    min: usize,
    max: usize,
    buf: &mut [u8; 64],
) -> Option<(usize, usize, usize)> {
    let (x, cut) = (n.abs(), shift.checked_add(max)?);
    if cut > 24 || max > 24 || (x != 0.0 && !(1e-6..1e21).contains(&x)) {
        return None;
    }
    let mut raw = RawBuf([0; 48], 0);
    let _ = write!(raw, "{}", exact_num::Shortest(x));
    let s = (raw.1 <= 48).then(|| core::str::from_utf8(&raw.0[..raw.1]).ok())??;
    let (a, b) = s.split_once('.').unwrap_or((s, ""));
    let (ib, fb) = (a.as_bytes(), b.as_bytes());
    let total = ib.len() + cut;
    if ib.len() + fb.len() >= 16 || total >= 64 || !ib.iter().chain(fb).all(u8::is_ascii_digit) {
        return None;
    }
    let up = fb.get(cut).is_some_and(|&d| d >= b'5');
    let (mut start, end, nf) = (1usize, 1 + total, fb.len().min(cut));
    buf[..end].fill(b'0');
    buf[1..1 + ib.len()].copy_from_slice(ib);
    buf[1 + ib.len()..1 + ib.len() + nf].copy_from_slice(&fb[..nf]);
    if up {
        if let Some(rel) = buf[1..end].iter().rposition(|&d| d != b'9') {
            buf[1 + rel] += 1;
            buf[2 + rel..end].fill(b'0');
        } else {
            buf[..end].fill(b'0');
            (start, buf[0]) = (0, b'1');
        }
    }
    let ie = end - max;
    let lead = buf[start..ie]
        .iter()
        .position(|&d| d != b'0')
        .unwrap_or(ie - start - 1);
    let kept = buf[ie..end]
        .iter()
        .rposition(|&d| d != b'0')
        .map_or(0, |i| i + 1);
    Some((start + lead, ie, ie + kept.max(min)))
}

struct Record<'a> {
    rest: &'a str,
    done: bool,
    parsed: usize,
    fields: [&'a str; FIELD_COUNT],
}

impl<'a> Record<'a> {
    fn get(&mut self, f: Field) -> &'a str {
        let target = f as usize;
        while self.parsed <= target && !self.done {
            let (head, tail) = self.rest.split_once('\u{1e}').unwrap_or_else(|| {
                self.done = true;
                (self.rest, "")
            });
            (self.fields[self.parsed], self.rest) = (head, tail);
            self.parsed += 1;
        }
        self.fields[target]
    }

    fn item(&mut self, f: Field, i: usize) -> &'a str {
        self.get(f).split('\u{1f}').nth(i).unwrap_or("")
    }

    fn symbols(&mut self) -> Symbols<'a> {
        (
            self.get(Field::Decimal),
            self.get(Field::Group),
            self.get(Field::Grouping),
        )
    }

    fn digits(&mut self) -> Digits<'a> {
        let (mut table, digits) = ([""; 10], self.get(Field::Digits));
        if !digits.is_empty() {
            for (slot, (i, ch)) in table.iter_mut().zip(digits.char_indices()) {
                *slot = &digits[i..i + ch.len_utf8()];
            }
        }
        table
    }

    fn write_body_in(
        digits: &Digits<'_>,
        int: &[u8],
        frac: &[u8],
        least: usize,
        (decimal, group, grouping): Symbols<'_>,
        out: &mut String,
    ) {
        let g = grouping.as_bytes();
        let size = |i: usize| g.get(i).map_or(3, |b| usize::from(b - b'0'));
        let (primary, secondary) = (size(0), size(1));
        let grouped = int.len() >= primary + least.max(size(2));
        for (i, &d) in int.iter().enumerate() {
            let left = int.len() - i;
            if i > 0 && grouped && left >= primary && (left - primary).is_multiple_of(secondary) {
                out.push_str(group);
            }
            push_digits(digits, &[d], out);
        }
        if !frac.is_empty() {
            out.push_str(decimal);
            push_digits(digits, frac, out);
        }
    }

    fn signed(pair: &'a str, negative: bool) -> &'a str {
        pair.split(['\u{1f}', '\u{1d}'])
            .nth(usize::from(negative))
            .unwrap_or("{#}")
    }
}

fn write_pair(
    mut tpl: &str,
    a: &str,
    b: &str,
    out: &mut String,
    mut f: impl FnMut(bool, &mut String),
) {
    while let Some(pos) = tpl.find('{') {
        out.push_str(&tpl[..pos]);
        let rest = &tpl[pos..];
        if let Some(after) = rest.strip_prefix(a) {
            f(false, out);
            tpl = after;
        } else if !b.is_empty() && rest.starts_with(b) {
            f(true, out);
            tpl = &rest[b.len()..];
        } else {
            out.push('{');
            tpl = &rest[1..];
        }
    }
    out.push_str(tpl);
}

/// A localized entry's value from the record `data`, in the hour cycle
/// `cycle` forces; `None` where [`super::formatting`] would refuse.
pub(super) fn formatting(
    f: Stdlib,
    args: &[Value],
    data: &str,
    cycle: Option<&str>,
) -> Option<Value> {
    use Field as F;
    let mut r = Record {
        rest: data,
        done: false,
        parsed: 0,
        fields: [""; FIELD_COUNT],
    };
    let num = |i: usize| args.get(i).and_then(Value::as_number);
    let style = |i: usize| args.get(i).and_then(Value::as_str);
    let mut out = String::new();
    match f {
        Stdlib::FormatTime => {
            let two_digit = match style(2)? {
                "short" => false,
                "2-digit" => true,
                _ => return None,
            };
            if let Some(w) = wall_ms(num(0)?, num(1)?) {
                write_time(&mut r, w, cycle, two_digit, &mut out);
            }
        }
        Stdlib::FormatDate => {
            let pair = match style(2)? {
                "medium" => Some((F::Medium, F::MediumNames)),
                "month-year" => Some((F::MonthYear, F::MonthYearNames)),
                "month-day" => Some((F::MonthDay, F::MonthDayNames)),
                "iso" => None,
                _ => return None,
            };
            if let Some(w) = super::date_wall(args.first()?, num(1)?) {
                match pair {
                    Some(p) => write_date(&mut r, w, p, &mut out),
                    None => {
                        let (y, m, d) = civil(floor(w / 86_400_000.0) as i64);
                        let _ = write!(out, "{y:04}-{m:02}-{d:02}");
                    }
                }
            }
        }
        Stdlib::FormatDay => {
            let mode = style(3)?;
            if !matches!(mode, "day" | "day-time" | "list" | "section") {
                return None;
            }
            return Some(day(&mut r, num(0)?, num(1)?, num(2)?, mode, cycle));
        }
        Stdlib::FormatNumber => {
            let (n, s) = (num(0)?, style(1)?);
            match (s, num(2)) {
                ("compact", _) => compact(&mut r, n, &mut out),
                ("decimal", Some(d)) => {
                    let d = super::digits(d, 100)? as usize;
                    styled(&mut r, n, "decimal", "", Some(d), &mut out)?;
                }
                _ => styled(&mut r, n, s, style(2).unwrap_or(""), None, &mut out)?,
            }
        }
        _ => return None,
    }
    Some(Value::str(&out))
}

fn take_symbols<'a>(it: &mut impl Iterator<Item = &'a str>) -> Option<Symbols<'a>> {
    Some((it.next()?, it.next()?, it.next()?))
}

fn styled(
    r: &mut Record<'_>,
    n: f64,
    style: &str,
    code: &str,
    exact_digits: Option<usize>,
    out: &mut String,
) -> Option<()> {
    let (pair, symbol, min, max, shift, symbols) = match style {
        "decimal" => {
            let (min, max) = exact_digits.map_or((0, 3), |d| (d, d));
            let s = r.symbols();
            (r.get(Field::DecimalStyle), None, min, max, 0, s)
        }
        "percent" => {
            let pct = r.get(Field::Percent);
            let syms = take_symbols(&mut pct.split('\u{1f}').skip(2))?;
            (pct, Some(""), 0, 0, 2, syms)
        }
        "currency" => {
            let i = CURRENCIES.iter().position(|c| c.0 == code)?;
            let mut item = r.item(Field::Currencies, i).split('\u{1d}');
            let (template, symbol, s) = (item.next()?, item.next()?, take_symbols(&mut item)?);
            let pair = r.item(Field::CurrencyTemplates, template.parse().ok()?);
            let digits = CURRENCIES[i].2 as usize;
            (pair, Some(symbol), digits, digits, 0, s)
        }
        _ => return None,
    };
    if !n.is_finite() {
        return Some(());
    }
    let (digit_map, tpl) = (r.digits(), Record::signed(pair, n.is_sign_negative()));
    let sym_tag = if symbol.is_some() { "{¤}" } else { "" };
    let mut stack = [0u8; 64];
    let owned;
    let (int, frac) = match try_rounded_stack(n, shift, min, max, &mut stack) {
        Some((is, ie, fe)) => (&stack[is..ie], &stack[ie..fe]),
        None => {
            owned = rounded(n, shift, min, max);
            (&owned.0[..], &owned.1[..])
        }
    };
    out.reserve(int.len() + frac.len() + 16);
    write_pair(tpl, "{#}", sym_tag, out, |is_sym, out| {
        if is_sym {
            out.push_str(symbol.unwrap_or(""));
        } else {
            Record::write_body_in(&digit_map, int, frac, 1, symbols, out);
        }
    });
    Some(())
}

fn compact(r: &mut Record<'_>, n: f64, out: &mut String) {
    if !n.is_finite() {
        return;
    }
    let (mut raw, mut spill) = (RawBuf([0; 48], 0), Vec::new());
    let _ = write!(raw, "{}", exact_num::Shortest(n.abs()));
    let (int_len, digits): (usize, &[u8]) = if raw.1 <= 48 {
        let s = &mut raw.0[..raw.1];
        if let Some(dot) = s.iter().position(|&b| b == b'.') {
            s.copy_within(dot + 1.., dot);
            if dot == 1 && s[0] == b'0' {
                (0, &s[1..raw.1 - 1])
            } else {
                (dot, &s[..raw.1 - 1])
            }
        } else if s == b"0" {
            (0, b"")
        } else {
            (s.len(), s)
        }
    } else {
        let (ib, fb) = js_digits_shortest(n.abs());
        spill.extend_from_slice(&ib);
        spill.extend_from_slice(&fb);
        (ib.len(), &spill)
    };
    let (magnitude, entry) = int_len.checked_sub(1).map_or((None, ""), |want| {
        r.get(Field::Compact)
            .split('\u{1f}')
            .take(want + 1)
            .enumerate()
            .last()
            .map_or((None, ""), |(i, e)| (Some(i), e))
    });
    let mut parts = entry.split('\u{1d}');
    let shown: Option<usize> = parts.next().and_then(|z| z.parse().ok());
    let cut = match (shown, magnitude) {
        (Some(z), Some(m)) => int_len - (m + 1).saturating_sub(z),
        _ => int_len,
    };
    let (shown_int, frac) = digits.split_at(cut);
    let kept = match shown_int.len() {
        0 => {
            &frac
                [..(frac.iter().position(|&d| d != b'0').unwrap_or(frac.len()) + 2).min(frac.len())]
        }
        1 => &frac[..1.min(frac.len())],
        _ => &[],
    };
    let kept = &kept[..kept.iter().rposition(|&d| d != b'0').map_or(0, |i| i + 1)];
    let int = if shown_int.is_empty() {
        &b"0"[..]
    } else {
        shown_int
    };
    let template = match shown {
        Some(_) => {
            let (other, cat) = (parts.next().unwrap_or("{#}"), category(r, int, kept));
            parts.find_map(|p| p.strip_prefix(cat)).unwrap_or(other)
        }
        None => "{#}",
    };
    let (digit_map, symbols) = (r.digits(), r.symbols());
    let outer = (n < 0.0)
        .then(|| Record::signed(r.get(Field::DecimalStyle), true))
        .unwrap_or("{#}");
    out.reserve(int.len() + kept.len() + 16);
    write_pair(outer, "{#}", "", out, |_, out| {
        write_pair(template, "{#}", "", out, |_, out| {
            Record::write_body_in(&digit_map, int, kept, 2, symbols, out);
        });
    });
}

fn category(r: &mut Record<'_>, int: &[u8], kept: &[u8]) -> char {
    let mut tables = r.get(Field::Plurals).split('\u{1f}');
    let (whole, tenths) = (tables.next().unwrap_or(""), tables.next().unwrap_or(""));
    let val = |ds: &[u8]| {
        ds.iter()
            .fold(0usize, |v, &d| v * 10 + usize::from(d - b'0'))
    };
    let letter = match kept.first() {
        Some(&d) => tenths
            .as_bytes()
            .get(val(&int[int.len().saturating_sub(1)..]) * 10 + usize::from(d - b'0') - 10),
        None => {
            let last = val(&int[int.len().saturating_sub(3)..]);
            let i = if int.len() <= 3 && last < 200 {
                last
            } else {
                100 + last % 100
            };
            whole.as_bytes().get(i)
        }
    };
    letter.map_or('x', |&b| char::from(b))
}

fn fill_into(
    digits: &Digits<'_>,
    mut rest: &str,
    wall: f64,
    names: &str,
    periods: &str,
    out: &mut String,
) {
    let days = floor(wall / 86_400_000.0) as i64;
    let (year, month, day) = civil(days);
    #[cfg(not(exact_core_no_std))]
    let rem = wall.rem_euclid(86_400_000.0);
    #[cfg(exact_core_no_std)]
    let rem = {
        let r = libm::fmod(wall, 86_400_000.0);
        if r < 0.0 {
            r + 86_400_000.0
        } else {
            r
        }
    };
    let minutes = floor((if rem >= 86_400_000.0 { 0.0 } else { rem }) / 60_000.0) as u32;
    let (hour, minute) = (minutes / 60, minutes % 60);
    out.reserve(rest.len() + 16);
    while let Some(open) = rest.find('{') {
        let Some(close) = rest[open..].find('}') else {
            break;
        };
        out.push_str(&rest[..open]);
        let field = &rest[open + 1..open + close];
        rest = &rest[open + close + 1..];
        match field {
            "y" => push_u32(digits, year as u32, 1, out),
            "yy" => push_u32(digits, year.rem_euclid(100) as u32, 2, out),
            "M" | "MM" => push_u32(digits, month, field.len(), out),
            "d" | "dd" => push_u32(digits, day, field.len(), out),
            "h" | "hh" => push_u32(digits, (hour + 11) % 12 + 1, field.len(), out),
            "H" | "HH" => push_u32(digits, hour, field.len(), out),
            "K" | "KK" => push_u32(digits, hour % 12, field.len(), out),
            "k" | "kk" => push_u32(digits, (hour + 23) % 24 + 1, field.len(), out),
            "m" | "mm" => push_u32(digits, minute, field.len(), out),
            "N" => out.push_str(names.split('\u{1f}').nth(month as usize - 1).unwrap_or("")),
            "E" => {
                let idx = 12 + (days + 4).rem_euclid(7) as usize;
                out.push_str(names.split('\u{1f}').nth(idx).unwrap_or(""));
            }
            "a" => out.push_str(
                periods
                    .split('\u{1f}')
                    .filter_map(|p| p.split_once('\u{1d}'))
                    .take_while(|(from, _)| from.parse::<u32>().is_ok_and(|from| from <= minutes))
                    .last()
                    .map_or("", |(_, name)| name),
            ),
            other => _ = write!(out, "{{{other}}}"),
        }
    }
    out.push_str(rest);
}

fn write_date(r: &mut Record<'_>, wall: f64, (t, n): (Field, Field), out: &mut String) {
    let (digits, tpl, names) = (r.digits(), r.get(t), r.get(n));
    fill_into(&digits, tpl, wall, names, "", out);
}

fn write_time(r: &mut Record<'_>, wall: f64, cycle: Option<&str>, two: bool, out: &mut String) {
    use Field as F;
    let (t, p) = match (cycle, two) {
        (Some("h12"), false) => (F::Time12, F::Time12Periods),
        (Some("h23"), false) => (F::Time23, F::Time23Periods),
        (_, false) => (F::Time, F::TimePeriods),
        (Some("h12"), true) => (F::Time2Digit12, F::Time2Digit12Periods),
        (Some("h23"), true) => (F::Time2Digit23, F::Time2Digit23Periods),
        (_, true) => (F::Time2Digit, F::Time2DigitPeriods),
    };
    let (digits, tpl, periods) = (r.digits(), r.get(t), r.get(p));
    fill_into(&digits, tpl, wall, "", periods, out);
}

fn day(
    r: &mut Record<'_>,
    then: f64,
    now: f64,
    offset: f64,
    mode: &str,
    cycle: Option<&str>,
) -> Value {
    use Field as F;
    let (Some(wall), Some(today)) = (wall_ms(then, offset), wall_ms(now, offset)) else {
        return Value::str("");
    };
    let day_idx = |w: f64| floor(w / 86_400_000.0) as i64;
    let (days, today_days) = (day_idx(wall), day_idx(today));
    let (apart, wd) = (days - today_days, (days + 4).rem_euclid(7) as usize);
    let mut out = String::new();
    if mode == "section" {
        match apart {
            0 => return Value::str(r.item(F::Days, 0)),
            -1 => return Value::str(r.item(F::Days, 1)),
            1 => return Value::str(r.item(F::Days, 2)),
            -6..=6 => return Value::str(r.item(F::WeekdayLabels, wd)),
            _ if civil(days).0 == civil(today_days).0 => {
                write_date(r, wall, (F::WeekdayDate, F::WeekdayDateNames), &mut out)
            }
            _ => write_date(r, wall, (F::WeekdayYear, F::WeekdayYearNames), &mut out),
        }
        return Value::str(&out);
    }
    if mode == "list" {
        match apart {
            0 => write_time(r, wall, cycle, false, &mut out),
            -1 => return Value::str(r.item(F::Days, 1)),
            -6..=-2 => return Value::str(r.item(F::Weekdays, wd)),
            _ => write_date(r, wall, (F::Short, F::ShortNames), &mut out),
        }
        return Value::str(&out);
    }
    let write_day = |r: &mut Record<'_>, out: &mut String| match apart {
        0 => out.push_str(r.item(F::Days, 0)),
        -1 => out.push_str(r.item(F::Days, 1)),
        1 => out.push_str(r.item(F::Days, 2)),
        _ => write_date(r, wall, (F::Medium, F::MediumNames), out),
    };
    if mode == "day" {
        write_day(r, &mut out);
    } else {
        write_pair(r.get(F::DateTime), "{T}", "{D}", &mut out, |is_day, out| {
            if is_day {
                write_day(r, out)
            } else {
                write_time(r, wall, cycle, false, out)
            }
        });
    }
    Value::str(&out)
}
