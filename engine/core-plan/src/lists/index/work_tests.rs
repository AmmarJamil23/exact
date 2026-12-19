#[test]
fn confirming_an_estimate_stops_at_the_first_unchanged_minimum() {
    let mut index = super::SizeIndex::new(48.).unwrap();
    index
        .replace_keys((0..1024).map(|i| i.to_string().into()).collect(), None)
        .unwrap();
    let token = index.measurement_token_at(0).unwrap();
    index.arm();
    let before = entries();
    assert!(index.set_measured_height_at(0, token, 48.).unwrap());
    let visits = entries() - before;
    assert!(
        visits <= 12,
        "{visits} entries for a single leaf and its parent"
    );
    assert!(index.range_measured(0..1));
    assert!(!index.range_measured(0..2));
    index.rollback();
    assert!(!index.range_measured(0..1));

    for i in 0..index.len() {
        let token = index.measurement_token_at(i).unwrap();
        index.set_measured_height_at(i, token, 48.).unwrap();
    }
    assert!(index.range_measured(0..1024));
    let fresh = index.invalidate_row("0").unwrap();
    assert!(!index.range_measured(0..1024));
    assert!(!index.set_measured_height_at(0, token, 0.).unwrap());
    assert!(index.set_measured_height_at(0, fresh, 0.).unwrap());
    assert_eq!(index.total_height(), 1023. * 48.);
    assert!(index.range_measured(0..1024));
}

#[test]
fn window_pins_merge_through_empty_rows() {
    let mut index = super::SizeIndex::new(48.).unwrap();
    index
        .replace_keys((0..7).map(|i| i.to_string().into()).collect(), None)
        .unwrap();
    for i in [1, 3, 4] {
        let token = index.measurement_token_at(i).unwrap();
        index.set_measured_height_at(i, token, 0.).unwrap();
    }
    let segments = |a, b| index.window(0., 400., [a, b]).unwrap().segments;
    assert_eq!(segments(None, None), [0..1, 2..3, 5..7]);
    assert_eq!(segments(Some("4"), Some("3")), [0..1, 2..7]);
    assert_eq!(segments(Some("1"), Some("1")), [0..3, 5..7]);
    assert_eq!(segments(Some("2"), Some("unknown")), [0..1, 2..3, 5..7]);
}

#[test]
fn capture_anchor_matches_prefix_bit_for_bit_in_one_tree_descent() {
    let mut index = super::SizeIndex::new(48.).unwrap();
    index
        .replace_keys((0..2048).map(|i| format!("k{i}").into()).collect(), None)
        .unwrap();
    index.set_padding(12.5, 24.25);
    for i in (0..2048).step_by(3) {
        let token = index.measurement_token_at(i).unwrap();
        let h = if i % 15 == 0 {
            0.0
        } else {
            33.125 + (i % 11) as f64 * 7.375
        };
        index.set_measured_height_at(i, token, h).unwrap();
    }

    for &follow_end in &[false, true] {
        for step in 0..80 {
            let raw = (step as f64) * 1733.375 - 10.0;
            let before = entries();
            let anchor = index.capture_anchor(raw, 640., follow_end).unwrap();
            let used = entries() - before;
            // A single O(log N) descent over 2048 leaves reads <= 32 tree slots (vs ~56 for two).
            assert!(
                used <= 38,
                "capture_anchor at raw={raw} used {used} tree entries (expected single descent)"
            );
            let clamped = raw.min(index.max_offset(640.)).max(0.0);
            let expected_row = if clamped <= 0.0 && !anchor.follows_end {
                None
            } else {
                index.row_at(clamped).unwrap()
            };
            let expected_prefix = expected_row.map_or(0.0, |i| index.prefix(i).unwrap());
            assert_eq!(anchor.row, expected_row, "row mismatch at raw={raw}");
            assert_eq!(
                anchor.prefix.to_bits(),
                expected_prefix.to_bits(),
                "prefix bits mismatch at raw={raw}"
            );
            assert_eq!(
                anchor.within.to_bits(),
                (clamped - expected_prefix).max(0.0).to_bits(),
                "within bits mismatch at raw={raw}"
            );
        }
    }
}
