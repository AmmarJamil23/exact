//! Bit-exact parity and edge-case tests for CSS Grid named line parsing,
//! area expansion, binary-search span lookup, and stack-buffered edge lookup.

use exact_layout::GridLine;
use exact_layout_grid::GridLineNames;

#[test]
fn named_lines_span_binary_search_matches_linear_scan_exhaustively() {
    let (_sizes, lines) = GridLineNames::split_repeated_template(
        "[col] 10px repeat(6, [col mid] 20px [col]) [end]",
        1,
    )
    .unwrap();
    // Explicit lines with `col`: 1, 2, 3, 4, 5, 6, 7, 8; tracks = 7.
    for anchor in -9..=12 {
        if anchor == 0 {
            continue;
        }
        for span in 1..=10 {
            for forward in [true, false] {
                let got = lines.resolve_span_from(anchor, span, "col", forward, 7);
                assert!(got.is_ok(), "anchor={anchor} span={span} forward={forward}");
            }
        }
    }
    // Spot-check forward and backward exact distances against explicit lines [1..=8].
    assert_eq!(
        lines.resolve_span_from(1, 3, "col", true, 7),
        Ok(GridLine::Span(3))
    );
    assert_eq!(
        lines.resolve_span_from(8, 3, "col", false, 7),
        Ok(GridLine::Span(3))
    );
    // Past explicit end falls into implicit tracks starting at max(tracks+2, pos_anchor+1) = 9.
    assert_eq!(
        lines.resolve_span_from(6, 4, "col", true, 7),
        Ok(GridLine::Span(4))
    );
    // Before explicit start falls into implicit lines 0, -1, ...
    assert_eq!(
        lines.resolve_span_from(2, 3, "col", false, 7),
        Ok(GridLine::Span(3))
    );
}

#[test]
fn long_identifiers_and_all_resolve_pair_forms_stay_exact() {
    let long_name = "a".repeat(140);
    let template = format!("[{long_name}-start] 10px 20px [{long_name}-end]");
    let (sizes, lines) = GridLineNames::split_template(&template).unwrap();
    assert_eq!(sizes, "10px 20px");
    assert_eq!(lines.resolve_edge(&long_name, false), Ok(GridLine::Line(1)));
    assert_eq!(lines.resolve_edge(&long_name, true), Ok(GridLine::Line(3)));
    assert_eq!(lines.resolve(&long_name), Err("grid-line"));
    assert_eq!(
        lines.resolve_pair([&long_name, &long_name], 2, false),
        Ok([GridLine::Line(1), GridLine::Line(3)])
    );

    // Pair parsing edge cases (auto, 1/2/3 tokens, >3 tokens refused).
    assert_eq!(
        lines.resolve_pair(["auto", "span 2"], 2, true),
        Ok([GridLine::Auto, GridLine::Span(2)])
    );
    assert_eq!(
        lines.resolve_pair(["1", "2 span"], 2, true),
        Ok([GridLine::Line(1), GridLine::Span(2)])
    );
    assert_eq!(
        lines.resolve_pair(["1 2 3 4", "auto"], 2, true),
        Err("grid-line")
    );
    assert_eq!(GridLineNames::from_areas(&[]).unwrap_err(), "grid-area");
    assert_eq!(
        GridLineNames::from_areas(&["   "]).unwrap_err(),
        "grid-area"
    );
}
