use super::*;
use crate::regressions_tests::refused;

#[test]
fn a_windowed_row_reaches_live_length_selection() {
    for virtualized in [false, true] {
        let compiled = contract::compile(&format!(
            r#"component Dimensions
  state wide = false
  action toggle
    wide = !wide
  view
    column
      button press=toggle
        text "Toggle"
      list virtualized={virtualized} height=64
        for row in [0] key=row
          box width=(wide ? "60px" : "30px") height=32
"#
        ))
        .expect("the length is the row's only live style");
        let plan = Plan::new(&compiled);
        assert!(
            reachable_length(&plan),
            "virtualized={virtualized}: a mounted row's bound length must select live style"
        );
    }
}

fn width(value: &str) -> (tempfile::TempDir, crate::Build) {
    crate::regressions_tests::fixture(&format!(
        r#"component App:
  state size = 25
  action grow:
    size = size + 1
  view:
    column:
      button "Grow" press=grow
      view width=`{value}`
"#
    ))
}

#[test]
fn a_numeric_slot_takes_the_units_its_row_accepts() {
    for unit in ["em", "rem", "vw", "dvh"] {
        let (_temp, request) = width(&format!("${{size}}{unit}"));
        let site = crate::prepare(&request).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(html.contains(&format!("+'{unit};'")), "missing {unit}");
    }
    for value in ["${size}qu", "${size}vb", "${size}cqw", "${size}${size}em"] {
        let (_temp, request) = width(value);
        refused(&request, "width needs a number or a numeric slot");
    }
    let (_temp, request) = width("calc(${size}em + 25px)");
    refused(&request, "width needs numeric slots in a fixed template");
}

#[test]
fn calculated_lengths_require_whole_number_slots() {
    for (value, divisors) in [
        ("calc(${size} * 1px)", 0),
        ("min(${size}px, ${size}%)", 0),
        ("max(1px, ${size}*2px/2)", 0),
        ("clamp(0px, 100%/+${size}, 90px)", 1),
        (
            "calc(${size} * (100% - ${size}px) / ${size} + ${size}px)",
            1,
        ),
    ] {
        let (_temp, request) = width(value);
        let site = crate::prepare(&request).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert_eq!(html.matches("v<=0)throw").count(), divisors, "{value}");
    }
    for value in [
        "calc(${size}qu + 25px)",
        "calc(${size}${size}px + 25px)",
        "calc(.${size}px + 25px)",
        "calc(1e${size}px + 25px)",
        "calc(${size}px + 25px",
        "calc(100% /* ${size}px */)",
    ] {
        let (_temp, request) = width(value);
        refused(&request, "width needs numeric slots in a fixed template");
    }
    let (_temp, request) = width("calc(${size} + 25px)");
    refused(&request, "a number where a length goes");
    for value in [
        "calc(100% / (${size}))",
        "calc(100% / min(2, ${size}))",
        "calc(100% / 0 + ${size}px)",
    ] {
        let (_temp, request) = width(value);
        refused(&request, "divisor");
    }
}
