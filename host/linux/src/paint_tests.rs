use super::*;

#[test]
fn seeded_bitmap_batch_falls_back_in_the_middle_of_a_line() {
    let mut frame = Frame::new(40, 18, GROUND);
    let clip = Clip::to(frame.bounds());
    let mut quads = Vec::new();
    let first = Rect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    };
    assert!(solid(&mut quads, first, SQUARE, clip, INK));
    quads.resize(MAX_QUADS - 1, quads[0]);
    let mut expected = frame.clone();
    expected.fill(first, SQUARE, clip, INK);
    expected.text("AB", 2, 0, 1, clip, INK);
    let mut slot = Some(&mut quads);
    caption::<true>(&mut frame, &mut slot, "AB", (2, 0), 1, clip, INK);
    assert!(slot.is_none() && quads.is_empty());
    assert_eq!(frame, expected);
}

#[test]
fn seeded_distant_text_skips_wrap_but_keeps_visible_overflow() {
    let collect = |text: &str, limit, space, scale, top, clip_top| {
        let mut lines = Vec::new();
        wrapped_for_paint(text, limit, space, scale, top, clip_top, |line, _| {
            lines.push(line.to_owned())
        });
        lines
    };
    use WhiteSpace::*;
    let height = font::LINE as i32 * 2;
    for space in [Normal, Nowrap, Pre, PreLine, PreWrap] {
        for text in ["a b c", "\n\nA", " \n\n x  ", "ä 文 x", ""] {
            let lines = font::wrap(text, Some(1), space);
            let last = lines.len() as i32 * height;
            assert_eq!(collect(text, 1, space, 2, -last, -1), lines);
            assert!(collect(text, 1, space, 2, -400_000, 0).is_empty());
        }
    }
    assert_eq!(collect("\n\nA", 1, Pre, 2, -3 * height + 1, 0).len(), 3);
    assert!(!collect("x", 1, Pre, u32::MAX, i32::MIN, i32::MAX).is_empty());
}
