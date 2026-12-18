use super::*;

fn paint_slow(
    p: &Prepared,
    start: usize,
    b: BreakPoint,
    origin: f64,
    available: f64,
    shaper: &mut dyn Shaper,
) -> (Line, f64) {
    let p = p.as_ref();
    let mut job = PaintJob::new(p, start, b, LayoutUnit::ZERO, origin, available);
    job.synchronous = true;
    // Bypass fast path by stepping the state machine directly.
    while job.find_ends(p) {}
    loop {
        if job.step(p, shaper) == Poll::Ready(true) {
            return job.finish(p);
        }
    }
}

#[test]
fn fast_ltr_paint_and_intrinsic_match_full_state_machine() {
    let samples = [
        (
            Direction::Ltr,
            "The quick brown fox jumps over the lazy dog near the river bank.",
        ),
        (Direction::Ltr, "SingleWord"),
        (
            Direction::Ltr,
            "Tabs? No, plain punctuation: (hello), [world], {123.45}!",
        ),
        (
            Direction::Ltr,
            "Mixed LTR with Arabic مرحبا بالعالم and back to English 2026.",
        ),
        (
            Direction::Ltr,
            "日本語の段落も禁則処理と約物の詰めを含めて折り返されます。",
        ),
        (
            Direction::Rtl,
            "يدعم المحرك تشكيل النصوص العربية من اليمين إلى اليسار مع الحركات والروابط بدقة كاملة.",
        ),
        (
            Direction::Rtl,
            "טקסט בעברית מוצג מימין לשמאל עם סידור דו-כיווני מדויק בכל רוחב עמודה.",
        ),
    ];
    for (dir, text) in samples {
        for align in [
            TextAlign::Left,
            TextAlign::Start,
            TextAlign::Center,
            TextAlign::Right,
            TextAlign::End,
            TextAlign::Justify,
        ] {
            for indent in [LayoutUnit::ZERO, LayoutUnit::from_raw(12 * 64)] {
                let mut shaper = DeterministicShaper { em: 14. };
                let style = TextStyle {
                    text_align: align,
                    ..Default::default()
                };
                let settings = Settings {
                    width: LayoutUnit::from_raw(180 * 64),
                    indent,
                    direction: dir,
                    ..Default::default()
                };
                let p =
                    Prepared::new(&Items::plain(text), &[style], settings, &mut shaper).unwrap();
                // Verify fast `layout` lines match slow `paint_slow` bit-for-bit.
                let lines = p.layout(&mut shaper, None);
                for line in &lines {
                    let start = p.flow.index(line.bytes.start);
                    let b = *p
                        .breaks
                        .iter()
                        .find(|b| b.byte() == line.bytes.end)
                        .unwrap();
                    let line_indent = if start == 0 { indent.to_f64() } else { 0. };
                    let avail = p.settings.width.to_f64() - line_indent;
                    let (mut slow, _) = paint_slow(&p, start, b, line_indent, avail, &mut shaper);
                    slow.block = line.block;
                    assert_eq!(line, &slow, "align={align:?} indent={indent:?} text={text}");
                }
                // Verify fast `min_content_width` & `max_content_width` match slow `paint_slow`.
                for is_min in [false, true] {
                    let fast_w = if is_min {
                        p.min_content_width(&mut shaper)
                    } else {
                        p.max_content_width(&mut shaper)
                    };
                    let mut slow_max: f64 = 0.;
                    let mut start = 0;
                    for &b in &p.breaks {
                        let end = p.flow.index(b.byte());
                        let st = &p.styles[p.flow.style(end - 1)];
                        let ordinary = b.kind != BreakKind::Emergency
                            || st.overflow_wrap == OverflowWrap::Anywhere
                            || st.word_break == WordBreak::BreakWord;
                        if !(matches!(b.kind, BreakKind::Forced | BreakKind::End)
                            || is_min && ordinary)
                        {
                            continue;
                        }
                        let seg_indent = if start == 0 { indent.to_f64() } else { 0. };
                        let (ln, used) = paint_slow(&p, start, b, seg_indent, 0., &mut shaper);
                        let contrib = if is_min && unit(used, Rounding::Ceil) == ln.used {
                            p.minimum_line_width(&ln).to_f64()
                        } else {
                            used
                        };
                        slow_max = slow_max.max(seg_indent + contrib);
                        start = end;
                    }
                    assert_eq!(
                        fast_w,
                        unit(slow_max, Rounding::Ceil),
                        "intrinsic min={is_min} align={align:?} text={text}"
                    );
                }
            }
        }
    }
}

#[test]
fn forced_break_and_wide_lines_match_full_state_machine() {
    let long_line =
        "let value = compute_layout_metrics(node, available_width, cache_key); ".repeat(4);
    let multi =
        alloc::format!("fn first_line(x: usize) -> usize {{\n    {long_line}\n    x + 1\n}}\n");
    for ws in [WhiteSpace::Pre, WhiteSpace::PreWrap, WhiteSpace::PreLine] {
        for align in [
            TextAlign::Left,
            TextAlign::Center,
            TextAlign::Right,
            TextAlign::Justify,
        ] {
            for omitted in [None, Some(PlaceRule::NewlineRange)] {
                let mut shaper = DeterministicShaper { em: 13.3 };
                let style = TextStyle {
                    white_space: ws,
                    text_align: align,
                    ..Default::default()
                };
                #[allow(unused_mut)]
                let mut settings = Settings {
                    width: LayoutUnit::from_raw(3200 * 64),
                    ..Default::default()
                };
                #[cfg(debug_assertions)]
                {
                    settings.omitted = omitted;
                }
                let p =
                    Prepared::new(&Items::plain(&multi), &[style], settings, &mut shaper).unwrap();
                let lines = p.layout(&mut shaper, None);
                for line in &lines {
                    let start = p.flow.index(line.bytes.start);
                    let b = *p
                        .breaks
                        .iter()
                        .find(|b| b.byte() == line.bytes.end)
                        .unwrap();
                    let (mut slow, _) =
                        paint_slow(&p, start, b, 0., p.settings.width.to_f64(), &mut shaper);
                    slow.block = line.block;
                    assert_eq!(line, &slow, "ws={ws:?} align={align:?} omitted={omitted:?}");
                }
            }
        }
    }

    // Bounded async budgets: a 200-char line needs 2 charges and must not
    // consume the fast path when only 1 unit remains.
    let wide = "alpha beta gamma delta ".repeat(9);
    assert!(wide.len() > STEPS_PER_CHARGE && wide.len() <= 4 * STEPS_PER_CHARGE);
    let mut shaper = DeterministicShaper { em: 12. };
    let p = Prepared::new(
        &Items::plain(&wide),
        &[TextStyle::default()],
        Settings {
            width: LayoutUnit::from_raw(4000 * 64),
            ..Default::default()
        },
        &mut shaper,
    )
    .unwrap();
    let b = *p.breaks.last().unwrap();
    let mut job_tight = PaintJob::new(p.as_ref(), 0, b, LayoutUnit::ZERO, 0., 4000.);
    let mut tiny = Budget::new(1);
    assert!(job_tight
        .try_paint_simple_ltr(p.as_ref(), &mut shaper, &mut tiny)
        .is_none());
    assert_eq!(tiny.remaining, 1);

    let mut job_ok = PaintJob::new(p.as_ref(), 0, b, LayoutUnit::ZERO, 0., 4000.);
    let mut enough = Budget::new(4);
    let fast = job_ok
        .try_paint_simple_ltr(p.as_ref(), &mut shaper, &mut enough)
        .expect("fast path should run when budget covers needed charges");
    let Poll::Ready((fast_line, _)) = fast else {
        panic!("expected Ready line");
    };
    let (slow_line, _) = paint_slow(&p, 0, b, 0., 4000., &mut shaper);
    assert_eq!(fast_line, slow_line);
}
