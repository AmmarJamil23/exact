use super::*;

fn format(factory: &IDWriteFactory, scale: f32) -> Result<IDWriteTextFormat> {
    unsafe {
        let format = factory.CreateTextFormat(
            w!("Segoe UI"),
            None,
            DWRITE_FONT_WEIGHT_NORMAL,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            16. * scale,
            w!(""),
        )?;
        format.SetWordWrapping(DWRITE_WORD_WRAPPING_EMERGENCY_BREAK)?;
        format.SetLineSpacing(
            DWRITE_LINE_SPACING_METHOD_UNIFORM,
            (22. * scale).round(),
            (17. * scale).round(),
        )?;
        Ok(format)
    }
}

fn rows(layout: &IDWriteTextLayout) -> Result<Vec<DWRITE_LINE_METRICS>> {
    unsafe {
        let mut metrics = DWRITE_TEXT_METRICS::default();
        layout.GetMetrics(&mut metrics)?;
        let mut rows = vec![DWRITE_LINE_METRICS::default(); metrics.lineCount as usize];
        let mut count = 0;
        layout.GetLineMetrics(Some(&mut rows), &mut count)?;
        assert_eq!(count, metrics.lineCount);
        Ok(rows)
    }
}

fn plain(unit: u16) -> bool {
    use exact_text_tables::{
        bidi_class, grapheme_break_class, script, BidiClass, GraphemeBreakClass, Script,
    };
    let Some(c) = char::from_u32(unit.into()) else {
        return false;
    };
    c == ' '
        || (c.is_alphabetic()
            && matches!(bidi_class(c), BidiClass::L | BidiClass::R | BidiClass::AL)
            && matches!(script(c), Script::Latin | Script::Hebrew | Script::Arabic)
            && grapheme_break_class(c) == GraphemeBreakClass::Other)
}

// A trial for the last seven visible rows. Keep an extra row
// even when the edit removes the last row. Require another word
// boundary before the edited row to isolate the first word from it.
fn restart(text: &[u16], changed: &[u16], rows: &[DWRITE_LINE_METRICS]) -> Option<(usize, usize)> {
    let last = text.len() - rows.last()?.length as usize;
    if !changed.starts_with(&text[..last])
        || !text.iter().chain(&changed[last..]).copied().all(plain)
    {
        return None;
    }
    let mut start = text.len();
    for (row, metrics) in rows.iter().enumerate().rev().take(16) {
        start -= metrics.length as usize;
        if rows.len() - row >= 9
            && start > 0
            && text[start - 1] == u16::from(b' ')
            && text[start] != u16::from(b' ')
            && text[start..last].contains(&u16::from(b' '))
        {
            return Some((row, start));
        }
    }
    None
}

// Compare draws in visual order on both sides of the restart.
fn draws(layout: &IDWriteTextLayout, start: usize, top: f32) -> Result<Vec<Draw>> {
    let capture = capture(&[]);
    unsafe {
        layout.Draw(
            None,
            &capture.to_interface::<IDWriteTextRenderer>(),
            0.,
            top,
        )?;
    }
    let mut draws = capture.draws.take();
    for draw in &mut draws {
        draw.start += start;
    }
    Ok(draws)
}

fn caret(
    layout: &IDWriteTextLayout,
    at: usize,
    trailing: bool,
    start: usize,
    top: f32,
) -> Result<(f32, f32, DWRITE_HIT_TEST_METRICS)> {
    let (mut x, mut y) = (0., 0.);
    let mut hit = DWRITE_HIT_TEST_METRICS::default();
    unsafe { layout.HitTestTextPosition((at - start) as u32, trailing, &mut x, &mut y, &mut hit)? };
    hit.textPosition += start as u32;
    hit.top += top;
    Ok((x, y + top, hit))
}

fn hit(
    layout: &IDWriteTextLayout,
    x: f32,
    y: f32,
    start: usize,
    top: f32,
) -> Result<(bool, bool, DWRITE_HIT_TEST_METRICS)> {
    let (mut hit, trailing, inside) = runs::probe(layout, x, y - top)?;
    hit.textPosition += start as u32;
    hit.top += top;
    Ok((trailing, inside, hit))
}

fn verify(
    old: &IDWriteTextLayout,
    full: &IDWriteTextLayout,
    tail: &IDWriteTextLayout,
    prefix: &[DWRITE_LINE_METRICS],
    start: usize,
    len: usize,
) -> Result<()> {
    let mut actual = prefix.to_vec();
    actual.extend(rows(tail)?);
    assert_eq!(actual, rows(full)?);
    let top: f32 = prefix.iter().map(|row| row.height).sum();
    let mut joined = draws(old, 0, 0.)?;
    joined.retain(|r| r.start < start);
    joined.extend(draws(tail, start, top)?);
    let expected = draws(full, 0, 0.)?;
    assert_eq!(joined.len(), expected.len());
    for (actual, want) in joined.iter().zip(&expected) {
        assert_eq!(actual, want, "at {}", want.start);
    }
    // A selection spanning the cut must keep every visual rectangle,
    // including ones that run right to left on the previous row.
    let bottom = actual.iter().map(|r| r.height).sum();
    let cut = start as u32;
    for from in [cut - 1, cut - prefix.last().unwrap().length] {
        for end in [cut + 1, len as u32] {
            let (mut selection, _) = runs::query(old, from..cut, 0., 0.0..top, None)?;
            let (mut rest, _) = runs::query(tail, 0..end - cut, 0., top..bottom, None)?;
            for hit in &mut rest {
                hit.textPosition += cut;
            }
            selection.extend(rest);
            let (expected, _) = runs::query(full, from..end, 0., 0.0..bottom, None)?;
            assert_eq!(selection, expected);
        }
    }
    let width = unsafe { full.GetMaxWidth() };
    let pitch = actual[0].height;
    for y in [
        top - 1.,
        top,
        top + pitch * 0.5,
        (actual.len() as f32 - 0.5) * pitch,
    ] {
        let (part, base, offset) = if y < top {
            (old, 0, 0.)
        } else {
            (tail, start, top)
        };
        for x in (-1..=width.ceil() as i32 + 1).step_by(7) {
            assert_eq!(
                hit(part, x as f32, y, base, offset)?,
                hit(full, x as f32, y, 0, 0.)?
            );
        }
    }
    for at in start - 1..=len {
        let (part, base, y) = if at < start {
            (old, 0, 0.)
        } else {
            (tail, start, top)
        };
        for trailing in [false, true] {
            assert_eq!(
                caret(part, at, trailing, base, y)?,
                caret(full, at, trailing, 0, 0.)?,
                "at {at} trailing {trailing}"
            );
        }
    }
    Ok(())
}

#[test]
fn seeded_tail_reflow_requires_a_word_boundary_and_plain_directional_text() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    let format = format(&factory, 1.)?;
    let body = "Latin עברית كتب ".repeat(100);
    for (open, close) in [
        ("(", ")"),
        ("\u{2067}", "\u{2069}"),
        ("\u{202b}", "\u{202c}"),
        ("e\u{301}", ""),
        ("🦊", ""),
        ("", "\t"),
    ] {
        let wide: Vec<_> = format!("{open}{body}{close}").encode_utf16().collect();
        let old = unsafe { factory.CreateTextLayout(&wide, &format, 144., f32::MAX)? };
        assert_eq!(
            restart(&wide, &wide, &rows(&old)?),
            None,
            "{open:?} {close:?}"
        );
    }
    let plain: Vec<_> = body.encode_utf16().collect();
    let old = unsafe { factory.CreateTextLayout(&plain, &format, 144., f32::MAX)? };
    let lines = rows(&old)?;
    let mut changed = plain.clone();
    changed[0] = b'X' as u16;
    assert_eq!(restart(&plain, &changed, &lines), None);
    changed[0] = plain[0];
    changed.push(0x2067);
    assert_eq!(restart(&plain, &changed, &lines), None);
    for input in ["W".repeat(2000), "short".into()] {
        let wide: Vec<_> = input.encode_utf16().collect();
        let old = unsafe { factory.CreateTextLayout(&wide, &format, 144., f32::MAX)? };
        assert_eq!(restart(&wide, &wide, &rows(&old)?), None);
    }
    Ok(())
}

#[test]
fn seeded_tail_reflow_matches_native_layout() -> Result<()> {
    let factory: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
    for scale in [1., 1.25, 1.5, 2.] {
        let format = format(&factory, scale)?;
        for width in [144., 219.5, 406., 572.] {
            for phrase in [
                "Latin עברית كتب ",
                "A paragraph with words and spaces ",
                "עברית كتب Latin ",
            ] {
                let text = format!("{}كتب", phrase.repeat(64));
                let wide: Vec<_> = text.encode_utf16().collect();
                let width = width * scale;
                let layout =
                    |s: &[u16]| unsafe { factory.CreateTextLayout(s, &format, width, f32::MAX) };
                let old = layout(&wide)?;
                let lines = rows(&old)?;
                for (delete, insert) in [(0, "X"), (0, "ب"), (0, " בית"), (1, ""), (1, "W")] {
                    let mut changed = wide[..wide.len() - delete].to_vec();
                    changed.extend(insert.encode_utf16());
                    let (row, start) = restart(&wide, &changed, &lines).expect("no candidate");
                    assert!(row > 0 && (9..=16).contains(&(lines.len() - row)));
                    assert_eq!(wide[start - 1], b' ' as u16);
                    let full = layout(&changed)?;
                    let tail = layout(&changed[start..])?;
                    verify(&old, &full, &tail, &lines[..row], start, changed.len())?;
                }
            }
        }
    }
    Ok(())
}
