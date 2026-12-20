use super::*;
use crate::regressions_tests::{fixture, refused};

#[test]
fn a_press_mounts_a_percentage_width_from_static_data() {
    use crate::component_factories::component_dom;

    let source = r#"type Item = { size: string }
data item: Item from "./sample.json"
component App:
  state opened = false
  action show:
    opened = true
  view:
    column:
      button("Open", press=show)
      if opened:
        row(width=100):
          column(width=item.size, height=8)
        text(item.size)
"#;
    let (_temp, mut request) = fixture(source);
    request.development = false;
    let data = request.app.join("sample.json");
    std::fs::write(&data, r#"{"size":"oops"}"#).unwrap();
    let range = refused(&request, "Width").range.unwrap();
    assert_eq!(&source[range.start..range.end], "width");

    std::fs::write(&data, r#"{"size":"77%"}"#).unwrap();
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    component_dom::run(
        &component_dom::extract_scripts(html),
        r#"
if (walk(root).includes('77%')) throw Error('label visible before Open');
buttons(root)[0].onclick(ev());
if (!walk(root).includes('77%')) throw Error('Open did not reveal the label');
const bar = root.firstElementChild.children[1].firstElementChild;
if (!bar.getAttribute('style').includes('width:77%;')) throw Error('lost the percentage');
"#,
    );
}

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
    fixture(&format!(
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

#[test]
fn numeric_rows_bind_a_changing_number() {
    let (_temp, request) = fixture(include_str!("../tests/numeric-rows.contract.in"));
    crate::prepare(&request).unwrap();
}

#[test]
fn numeric_style_templates_reject_invalid_literals_units_and_partial_slots() {
    for style in [
        "aspect-ratio=`${n} / ${n} / 1`",
        "aspect-ratio=`${n} / -1`",
        "aspect-ratio=`${n} / 1.`",
        "aspect-ratio=`2${n} / 1`",
        "transform-origin=`${n}em 1px`",
        "transform-origin=`${n}px 1.px`",
        "line-height=`${n}em`",
        "line-height=`${n}px${n}px`",
    ] {
        let (name, template) = style.split_once('=').unwrap();
        let initial = if name == "aspect-ratio" { "2" } else { "2px" };
        let source = format!(
            r#"component App:
  state n = 2
  action more:
    n = n + 1
  view:
    column:
      button "More" press=more
      view {name}=(n == 2 ? "{initial}" : {template})
"#
        );
        let (_temp, request) = fixture(&source);
        refused(&request, &format!("{name} needs"));
    }
}

#[test]
fn a_changing_string_cannot_supply_a_numeric_style() {
    for (view, first, next) in [
        ("text \"A\" line-height=styleValue", "10px", "20px"),
        ("view aspect-ratio=styleValue", "2", "3"),
        ("view aspect-ratio=styleValue.trim()", "2", "3"),
        ("view aspect-ratio=`${styleValue} / 1`", "2", "3"),
        ("svg:\n        circle cx=styleValue r=2", "2px", "3px"),
    ] {
        let source = format!(
            r#"component App:
  state styleValue = "{first}"
  action more:
    styleValue = "{next}"
  view:
    column:
      button "More" press=more
      {view}
"#
        );
        let (_temp, request) = fixture(&source);
        refused(&request, "needs finite constant alternatives");
    }
}
