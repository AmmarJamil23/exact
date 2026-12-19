//! Android directional focus and TV remote actions (LLP 1115.001.003 D3, D4).
use super::*;

/// Buttons placed by hand: `x` is right of `a` in its row, `y` is nearer but
/// below the row, `minus` (a negative `tabindex`) and `hidden` sit between
/// `a` and `z`, below it.
const PLACED: &str = r#"component App
  state log = ""
  state on = false
  action pressA
    log = `${log}a;`
  action flip(checked: bool)
    on = checked
  action goBack
    log = `${log}back;`
  action heard(key: string)
    log = `${log}${key};`
    if key == "ArrowUp"
      preventDefault()
  view
    box position="relative" width=600 height=400
      button "A" press=pressA key=heard testId="a" position="absolute" left=0 top=0 width=100 height=40
      button "X" testId="x" position="absolute" left=300 top=0 width=100 height=40
      button "Y" testId="y" position="absolute" left=160 top=60 width=100 height=40
      box tabindex=-1 testId="minus" position="absolute" left=0 top=60 width=100 height=40
      box tabindex=0 display="none" testId="hidden" position="absolute" left=0 top=120 width=100 height=40
      button "Z" key=heard testId="z" position="absolute" left=0 top=180 width=100 height=40
      input type="checkbox" checked=on change=flip aria-label="On" testId="check" position="absolute" left=300 top=180
      text log testId="log" position="absolute" left=0 top=360
      button "Back" press=goBack aria-keyshortcuts="Escape" testId="back" position="absolute" left=500 top=340 width=80 height=40
"#;

fn boot(tv: bool) -> Presenter<()> {
    boot_device(PLACED, tv)
}

fn desktop(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (600., 400.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.advance(16.);
    p
}

fn boot_device(source: &str, tv: bool) -> Presenter<()> {
    let mut p = desktop(source);
    let device = Device {
        touch: !tv,
        tv,
        ..Device::phone()
    };
    assert!(p.set_device(&device).is_none());
    p.advance(16.);
    p
}

fn id(p: &Presenter<()>, test_id: &str) -> ViewId {
    let k = p.host().kernel();
    k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap().id
}

fn focused(p: &Presenter<()>) -> String {
    let k = p.host().kernel();
    p.focus()
        .and_then(|f| k.node(f))
        .and_then(|n| n.props.str(PropId::TestId).map(str::to_owned))
        .unwrap_or_default()
}

fn text(p: &Presenter<()>, test_id: &str) -> String {
    let k = p.host().kernel();
    let node = k.node_by_key(k.find_by_test_id(test_id)[0]).unwrap();
    node.props.str(PropId::Text).unwrap_or_default().to_owned()
}

/// A remote's key, down and up, as the reader sends it.
fn press(p: &mut Presenter<()>, code: &str, key: &str) {
    p.hardware_key(code, key, true, false);
    p.hardware_key(code, key, false, false);
    p.advance(16.);
}

fn arrow(p: &mut Presenter<()>, key: &str) -> String {
    press(p, key, key);
    focused(p)
}

#[test]
fn a_tv_reports_no_pointer_and_no_hover() {
    let p = boot(true);
    let viewport = p.host().runner().viewport().preferences;
    assert_eq!(viewport.pointer, exact_runner::Pointer::None);
    assert_eq!(viewport.hover, exact_runner::Hover::None);
}

#[test]
fn arrows_follow_the_beam_and_respect_prevention_on_phone_and_tv() {
    for tv in [false, true] {
        let mut p = boot(tv);
        assert_eq!(p.focus(), None);
        assert_eq!(arrow(&mut p, "ArrowDown"), "a");
        assert_eq!(arrow(&mut p, "ArrowLeft"), "a", "no wrap");
        assert_eq!(arrow(&mut p, "ArrowRight"), "x", "the beam wins across");
        assert_eq!(arrow(&mut p, "ArrowLeft"), "a");
        // Down weighs distance. The diagonal beats Z after skipping the
        // hidden and negative-tabindex stops.
        assert_eq!(arrow(&mut p, "ArrowDown"), "y");
        p.set_focus(Some(id(&p, "z")), 0.);
        assert_eq!(arrow(&mut p, "ArrowUp"), "z", "prevented");
        assert!(text(&p, "log").ends_with("ArrowUp;"));
    }
}

#[test]
fn select_presses_the_focus_and_toggles_a_checkbox() {
    let mut p = boot(true);
    p.set_focus(Some(id(&p, "a")), 0.);
    press(&mut p, "Select", "Enter");
    assert!(text(&p, "log").ends_with("Enter;a;"), "{}", text(&p, "log"));
    p.set_focus(Some(id(&p, "check")), 0.);
    press(&mut p, "Select", "Enter");
    let k = p.host().kernel();
    let check = k.node_by_key(k.find_by_test_id("check")[0]).unwrap();
    assert_eq!(check.props.bool(PropId::Checked), Some(true));
}

#[test]
fn desktop_arrows_leave_plain_buttons_alone() {
    let mut p = desktop(PLACED);
    p.set_focus(Some(id(&p, "a")), 0.);
    for key in ["ArrowRight", "ArrowDown", "ArrowLeft", "ArrowUp"] {
        assert_eq!(arrow(&mut p, key), "a");
        assert_eq!(p.page(), (0., 0.));
    }
}

#[test]
fn a_tvs_back_presses_the_button_that_answers_escape() {
    let mut p = boot(true);
    assert!(
        p.back_goes(),
        "the reader takes Back while that button shows"
    );
    assert!(p.system_back(0.));
    p.advance(16.);
    assert!(text(&p, "log").ends_with("back;"), "{}", text(&p, "log"));
}

#[test]
fn a_phones_back_leaves_that_button_alone() {
    let mut p = boot(false);
    assert!(!p.back_goes());
    assert!(!p.system_back(0.));
    assert!(!text(&p, "log").contains("back;"));
}

/// Two radios of one group in a row, then a button.
const RADIOS: &str = r#"component App
  state pick = "a"
  action choose(value: string)
    pick = value
  view
    row width=600 height=100 gap=20
      input type="radio" name="g" value="a" checked=(pick == "a") change=choose testId="ra" width=40 height=40
      input type="radio" name="g" value="b" checked=(pick == "b") change=choose testId="rb" width=40 height=40
      button "Go" testId="go" width=100 height=40
"#;

#[test]
fn the_remote_reaches_every_radio_of_a_group_and_select_checks_one() {
    let mut p = boot_tv(RADIOS);
    p.set_focus(Some(id(&p, "ra")), 0.);
    press(&mut p, "Select", "Enter");
    assert_eq!(arrow(&mut p, "ArrowRight"), "rb", "the unchecked option");
    press(&mut p, "Select", "Enter");
    let k = p.host().kernel();
    let rb = k.node_by_key(k.find_by_test_id("rb")[0]).unwrap();
    assert_eq!(rb.props.bool(PropId::Checked), Some(true));
    assert_eq!(arrow(&mut p, "ArrowRight"), "go");
}

#[test]
fn a_held_select_presses_once_and_toggles_once() {
    let mut p = boot(true);
    let held = |p: &mut Presenter<()>| {
        // Three repeats: an unguarded checkbox would end unchecked.
        p.hardware_key("Select", "Enter", true, false);
        for _ in 0..3 {
            p.hardware_key("Select", "Enter", true, true);
        }
        p.hardware_key("Select", "Enter", false, false);
        p.advance(16.);
    };
    p.set_focus(Some(id(&p, "a")), 0.);
    held(&mut p);
    assert_eq!(
        text(&p, "log").matches("a;").count(),
        1,
        "{}",
        text(&p, "log")
    );
    p.set_focus(Some(id(&p, "check")), 0.);
    held(&mut p);
    let k = p.host().kernel();
    let check = k.node_by_key(k.find_by_test_id("check")[0]).unwrap();
    assert_eq!(
        check.props.bool(PropId::Checked),
        Some(true),
        "toggled once"
    );
}

#[test]
fn a_held_arrow_keeps_moving_the_focus() {
    let mut p = boot(true);
    p.set_focus(Some(id(&p, "a")), 0.);
    p.hardware_key("ArrowRight", "ArrowRight", true, false);
    assert_eq!(focused(&p), "x");
    p.hardware_key("ArrowLeft", "ArrowLeft", true, true);
    assert_eq!(focused(&p), "a", "a repeat moves too");
}

/// With nothing focused the root's `key` hears a remote's arrow first, as
/// it hears any key (LLP 1005, "Keys with nothing focused"); a root that
/// prevents it keeps the arrow from taking the first stop. The root is no
/// stop itself (`focusable`).
#[test]
fn with_nothing_focused_the_root_hears_the_arrow_and_may_keep_it() {
    const ROOT: &str = r#"component App
  state log = ""
  action heard(key: string)
    log = `${log}${key};`
    if key == "ArrowUp"
      preventDefault()
  view
    column key=heard width=600 height=400
      button "A" testId="a" width=100 height=40
      text log testId="log"
"#;
    let mut p = boot_tv(ROOT);
    assert_eq!(arrow(&mut p, "ArrowUp"), "", "prevented: no stop taken");
    assert_eq!(arrow(&mut p, "ArrowDown"), "a");
    assert_eq!(text(&p, "log"), "ArrowUp;ArrowDown;");
}

/// Boot `source` on a TV.
fn boot_tv(source: &str) -> Presenter<()> {
    boot_device(source, true)
}

/// A column with a `key` handler is focusable, and none of its controls
/// lies beyond its edges: the remote reaches the controls, not the column.
#[test]
fn the_remote_reaches_the_controls_in_a_focusable_column() {
    let mut p = boot_tv(
        r#"component App
  state log = ""
  action heard(key: string)
    log = `${log}${key};`
  view
    column key=heard testId="page" width=600 height=400
      button "One" testId="one" width=100 height=40
      button "Two" testId="two" width=100 height=40
      text log testId="log"
"#,
    );
    assert_eq!(arrow(&mut p, "ArrowDown"), "one");
    assert_eq!(arrow(&mut p, "ArrowDown"), "two");
    p.set_focus(Some(id(&p, "page")), 0.);
    assert_eq!(
        arrow(&mut p, "ArrowDown"),
        "one",
        "from the column, into it"
    );
}

/// A button that disables itself when pressed keeps the focus; the
/// remote's arrows still move it off.
#[test]
fn the_remote_leaves_a_control_disabled_under_the_focus() {
    let mut p = boot_tv(
        r#"component App
  state done = false
  action finish
    done = true
  view
    column width=600 height=400
      button "Go" press=finish disabled=done testId="go" width=100 height=40
      button "Next" testId="next" width=100 height=40
"#,
    );
    p.set_focus(Some(id(&p, "go")), 0.);
    press(&mut p, "Select", "Enter");
    assert_eq!(focused(&p), "go");
    assert_eq!(arrow(&mut p, "ArrowDown"), "next");
}

/// Back with no route presses the first enabled button that answers
/// Escape, as a page shortcut finds it (a column that declares the chord is
/// no button), and the reader is told Back is taken only when there is one.
#[test]
fn a_tvs_back_skips_a_disabled_escape_button_and_a_column() {
    let mut p = boot_tv(
        r#"component App
  state log = ""
  action goBack
    log = `${log}back;`
  view
    column width=600 height=400
      column aria-keyshortcuts="Escape" testId="box" width=100 height=40
      button "Off" aria-keyshortcuts="Escape" disabled=true testId="off" width=100 height=40
      button "Back" press=goBack aria-keyshortcuts="Escape" testId="back" width=100 height=40
      text log testId="log"
"#,
    );
    assert!(p.back_goes());
    assert!(p.system_back(0.));
    p.advance(16.);
    assert_eq!(text(&p, "log"), "back;");
}

/// A pressable row with a control in it is a control, not a container: the
/// remote stops on it.
#[test]
fn a_pressable_row_holding_a_control_is_a_stop() {
    let mut p = boot_tv(
        r#"component App
  state log = ""
  action go
    log = `${log}go;`
  view
    column width=600 height=400
      row press=go testId="row" width=300 height=60
        input type="checkbox" aria-label="On" testId="inner"
      button "Next" testId="next" width=100 height=40
      text log testId="log"
"#,
    );
    assert_eq!(arrow(&mut p, "ArrowDown"), "row");
    press(&mut p, "Select", "Enter");
    assert_eq!(text(&p, "log"), "go;");
    assert_eq!(arrow(&mut p, "ArrowDown"), "next");
}

/// Boot `source` on a touch device (off a TV, as an Android phone or tablet).
fn boot_touch(source: &str) -> Presenter<()> {
    boot_device(source, false)
}

/// Off a TV (touch device), an arrow key reaches `key=` handlers, and
/// `preventDefault()` cancels the focused control's or role group's default
/// (LLP 1115.001.003 D3, #3271).
#[test]
fn on_a_touch_device_key_handlers_hear_arrows_and_prevent_stops_the_default() {
    let mut p = boot(false);
    p.set_focus(Some(id(&p, "a")), 0.);
    assert_eq!(arrow(&mut p, "ArrowRight"), "x");
    assert_eq!(text(&p, "log"), "ArrowRight;");

    let mut prevented = boot_touch(
        r#"component App
  state level = 4
  state log = ""
  action moved(v: number)
    level = v
  action heard(k: string)
    log = `${log}${k};`
    if k == "ArrowRight"
      preventDefault()
  view
    column width=600 height=400
      input type="range" min=0 max=10 step=2 value=level input=moved change=moved key=heard testId="range" width=200
      text `${level}` testId="level"
      text log testId="log"
"#,
    );
    prevented.set_focus(Some(id(&prevented, "range")), 0.);
    press(&mut prevented, "ArrowRight", "ArrowRight");
    assert_eq!(text(&prevented, "log"), "ArrowRight;");
    assert_eq!(
        text(&prevented, "level"),
        "4",
        "preventDefault stops range step"
    );
    press(&mut prevented, "ArrowLeft", "ArrowLeft");
    assert_eq!(text(&prevented, "log"), "ArrowRight;ArrowLeft;");
    assert_eq!(
        text(&prevented, "level"),
        "2",
        "unprevented arrow steps range"
    );
}

/// Off a TV, a painted `radiogroup` and `tablist` follow the `roles` table
/// (wrapping, skipping disabled members, and mirroring right to left), and a
/// range steps and a text field moves its caret.
#[test]
fn on_a_touch_device_arrows_work_role_groups_ranges_and_text_fields() {
    let mut p = boot_touch(
        r#"component App
  state pick = "r1"
  state tabPresses = 0
  state level = 4
  action choose(v: string)
    pick = v
  action pressTab
    tabPresses = tabPresses + 1
  action moved(v: number)
    level = v
  view
    column width=600 height=400 gap=8
      row role="radiogroup" aria-label="Choice"
        button "R1" role="radio" aria-checked=(pick == "r1") press=choose("r1") testId="r1" width=60 height=30
        button "R2" role="radio" aria-checked=(pick == "r2") disabled=true press=choose("r2") testId="r2" width=60 height=30
        button "R3" role="radio" aria-checked=(pick == "r3") press=choose("r3") testId="r3" width=60 height=30
      row role="tablist" aria-label="Tabs" direction="rtl"
        button "T1" role="tab" aria-selected=true press=pressTab testId="t1" width=60 height=30
        button "T2" role="tab" aria-selected=false disabled=true press=pressTab testId="t2" width=60 height=30
        button "T3" role="tab" aria-selected=false press=pressTab testId="t3" width=60 height=30
      input type="range" min=0 max=10 step=2 value=level input=moved change=moved testId="range" width=200
      input value="abcd" testId="field" width=200 height=30
      text pick testId="pick"
      text `${tabPresses}` testId="tabPresses"
      text `${level}` testId="level"
"#,
    );
    // Radiogroup: ArrowRight skips disabled r2 and presses r3, then wraps to r1.
    p.set_focus(Some(id(&p, "r1")), 0.);
    assert_eq!(arrow(&mut p, "ArrowRight"), "r3");
    assert_eq!(text(&p, "pick"), "r3");
    assert_eq!(arrow(&mut p, "ArrowRight"), "r1");
    assert_eq!(text(&p, "pick"), "r1");

    // RTL tablist: ArrowLeft moves forward past disabled t2 without pressing, then wraps.
    p.set_focus(Some(id(&p, "t1")), 0.);
    assert_eq!(arrow(&mut p, "ArrowLeft"), "t3");
    assert_eq!(arrow(&mut p, "ArrowLeft"), "t1");
    assert_eq!(text(&p, "tabPresses"), "0");

    // Range: horizontal and vertical arrows step by `step`.
    p.set_focus(Some(id(&p, "range")), 0.);
    press(&mut p, "ArrowRight", "ArrowRight");
    assert_eq!(text(&p, "level"), "6");
    press(&mut p, "ArrowDown", "ArrowDown");
    assert_eq!(text(&p, "level"), "4");

    // Text field: arrows move the caret.
    let field = id(&p, "field");
    p.set_focus(Some(field), 0.);
    let end = exact_runner::FieldSelection::caret(4);
    assert_eq!(p.field_selection(field), end);
    press(&mut p, "ArrowLeft", "ArrowLeft");
    assert_eq!(
        p.field_selection(field),
        exact_runner::FieldSelection::caret(3)
    );
    press(&mut p, "ArrowRight", "ArrowRight");
    assert_eq!(p.field_selection(field), end);
}

#[test]
fn phone_arrows_move_between_buttons_then_snap_without_chaining() {
    let mut p = boot_touch(
        r#"component App
  view
    column width=600 height=800
      scroll testId="list" width=600 height=200 scroll-snap-type="y mandatory" overscroll-behavior-y="contain"
        column width=600
          column height=200 scroll-snap-align="start"
            button "First" testId="first" width=120 height=40
            button "Second" testId="second" width=120 height=40
          box height=200 scroll-snap-align="start"
"#,
    );
    let list = id(&p, "list");
    p.set_focus(Some(id(&p, "first")), 0.);
    assert_eq!(arrow(&mut p, "ArrowDown"), "second");
    assert_eq!(p.scroll_of(list), (0., 0.));
    for _ in 0..2 {
        assert_eq!(arrow(&mut p, "ArrowDown"), "second");
        assert_eq!(p.scroll_of(list), (0., 200.));
        assert_eq!(p.page(), (0., 0.));
    }
}

#[test]
fn phone_enters_a_newly_populated_column_from_below() {
    let mut p = boot_touch(
        r#"component App
  state shown = false
  action show
    shown = true
  action hide
    shown = false
  view
    column width=400 height=300
      column tabindex=0 testId="holder" width=200 height=100 focus=show
        if shown
          button "First" width=100 height=40 testId="first"
          button "Last" width=100 height=40 testId="last"
      button "Below" width=100 height=40 testId="below" focus=hide
"#,
    );
    let tablet = Device {
        touch: false,
        ..Device::phone()
    };
    assert!(p.set_device(&tablet).is_none());
    assert_eq!(arrow(&mut p, "ArrowDown"), "first");
    p.set_focus(Some(id(&p, "below")), 0.);
    assert_eq!(arrow(&mut p, "ArrowUp"), "last");
    p.set_focus(Some(id(&p, "holder")), 0.);
    assert_eq!(arrow(&mut p, "ArrowDown"), "below");
}

#[test]
fn tv_remote_reaches_inline_link_inside_focusable_container() {
    let source = r#"component App
  view
    column width=400 height=300 gap=12 padding=16
      button "Above" testId="above" width=120 height=40
      column tabindex=0 testId="holder" width=240 height=40
        text
          text "See "
          text "Docs" href="https://example.com" testId="inline-link"
      button "Below" testId="below" width=120 height=40
"#;
    let mut p = boot_tv(source);
    p.set_focus(Some(id(&p, "above")), 0.);
    assert_eq!(arrow(&mut p, "ArrowDown"), "inline-link");
    assert_eq!(arrow(&mut p, "ArrowDown"), "below");
    assert_eq!(arrow(&mut p, "ArrowUp"), "inline-link");
    assert_eq!(arrow(&mut p, "ArrowUp"), "above");
}
