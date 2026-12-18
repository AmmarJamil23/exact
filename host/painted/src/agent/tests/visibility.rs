//! Page facts under an agent drive do not suspend the process.
use super::*;

fn presenter(source: &str) -> Presenter<()> {
    let plan = contract::compile(source).unwrap();
    let (presenter, error) = Presenter::boot_with(
        &plan.encode(),
        (),
        (300.0, 300.0),
        1.0,
        std::path::PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    presenter
}

fn json(presenter: &mut Presenter<()>, request: &str) -> serde_json::Value {
    serde_json::from_str(&handle(presenter, request)).unwrap()
}

fn tap(p: &mut Presenter<()>, tid: &str) {
    let k = p.host().kernel();
    let id = k.node_by_key(k.find_by_test_id(tid)[0]).unwrap().id;
    let reply = json(p, &format!(r#"{{"op":"tap","id":{id}}}"#));
    assert!(reply["error"].is_null(), "{tid}: {reply}");
}

#[test]
fn hiding_a_kept_window_runs_cleanup_once_per_restore() {
    let mut p = presenter(
        r#"shape Page
  persisted: bool
  restores: number
  visibilityState: string
component App
  resource page = exactPage() as shape Page
  state clears = 0
  task cleanUp when page.persisted key=page.restores
    change(clear)
  action clear
    clears = clears + 1
  action hide
    hideWindow()
  action show
    focus()
  view
    column
      button "Hide" press=hide testId="hide"
      button "Show" press=show testId="show"
      text `${page.visibilityState} / ${page.restores} / ${clears}`
"#,
    );
    let check = |p: &mut Presenter<()>, hidden, persisted, restores, clears: u16| {
        let settled = json(p, r#"{"op":"clock","data":true}"#);
        assert_eq!(settled["settled"], true, "{settled}");
        let page = p.host().runner().page();
        assert_eq!(
            (page.hidden, page.persisted, page.restores),
            (hidden, persisted, restores)
        );
        assert_eq!(json(p, r#"{"op":"state"}"#)["slots"]["clears"], clears);
    };
    tap(&mut p, "hide");
    check(&mut p, false, false, 0, 0);
    p.headless_keep_running = true;
    json(
        &mut p,
        r#"{"op":"prefer","page":{"visibility-state":"hidden"}}"#,
    );
    check(&mut p, true, false, 0, 0);
    json(
        &mut p,
        r#"{"op":"prefer","page":{"visibility-state":"visible"}}"#,
    );
    check(&mut p, false, false, 0, 0);
    for count in 1..=2 {
        tap(&mut p, "hide");
        tap(&mut p, "hide");
        check(&mut p, true, true, count - 1, count);
        tap(&mut p, "show");
        tap(&mut p, "show");
        check(&mut p, false, false, count, count);
    }
}

#[test]
fn hidden_and_frozen_page_facts_leave_repeating_timers_running() {
    let mut p = presenter(
        r#"shape Page
  visibilityState: string
component App
  resource page = exactPage() as shape Page
  state ticks = 0
  state visibleRuns = 0
  action tick
    ticks = ticks + 1
  action ranVisible
    visibleRuns = visibleRuns + 1
  task beat mount
    every(100, tick)
  task whileVisible when page.visibilityState == "visible"
    after(1, ranVisible)
  view
    text `${ticks} ${visibleRuns}`
"#,
    );

    let hidden = json(
        &mut p,
        r#"{"op":"prefer","page":{"frozen":true,"visibility-state":"hidden"}}"#,
    );
    assert_eq!(hidden["page"]["frozen"], true);
    assert_eq!(hidden["page"]["visibility-state"], "hidden");
    let clock = json(&mut p, r#"{"op":"clock","to":350}"#);
    assert_eq!(clock["clock"], 350);
    let state = json(&mut p, r#"{"op":"state"}"#);
    assert_eq!(state["slots"]["ticks"], 3);
    assert_eq!(state["slots"]["visibleRuns"], 0);

    json(
        &mut p,
        r#"{"op":"prefer","page":{"visibility-state":"visible"}}"#,
    );
    json(&mut p, r#"{"op":"clock","to":400}"#);
    let state = json(&mut p, r#"{"op":"state"}"#);
    assert_eq!(state["slots"]["ticks"], 4);
    assert_eq!(state["slots"]["visibleRuns"], 1);
}

#[test]
fn a_timer_armed_by_hiding_runs_while_the_page_fact_is_frozen() {
    let mut p = presenter(
        r#"shape Page
  visibilityState: string
component App
  resource page = exactPage() as shape Page
  state wasHidden = false
  action markHidden
    wasHidden = true
  task hid when page.visibilityState == "hidden"
    after(1, markHidden)
  view
    text wasHidden.toString()
"#,
    );

    json(
        &mut p,
        r#"{"op":"prefer","page":{"frozen":true,"visibility-state":"hidden"}}"#,
    );
    json(&mut p, r#"{"op":"clock","to":1}"#);
    let state = json(&mut p, r#"{"op":"state"}"#);
    assert_eq!(state["slots"]["wasHidden"], true);
}

#[test]
fn tree_reports_open_and_closed_for_popovers_and_dialogs() {
    let mut p = presenter(
        r#"component App
  action openMenu
    showPopover("menu")
  action closeMenu
    hidePopover("menu")
  action openDlg
    showModal("dlg")
  action closeDlg
    close("dlg")
  view
    column testId="page" width=300 height=300
      button "Open menu" press=openMenu testId="open-menu"
      button "Close menu" press=closeMenu testId="close-menu"
      button "Open dlg" press=openDlg testId="open-dlg"
      column id="menu" popover="manual" testId="menu"
        text "Menu body" testId="menu-text"
      dialog id="dlg" testId="dlg"
        text "Dialog body"
        button "Done" press=closeDlg testId="close-dlg"
"#,
    );
    p.serve_overlays();
    p.frame();
    let open_of = |p: &mut Presenter<()>, tid: &str| -> Option<bool> {
        let tree = json(p, r#"{"op":"tree"}"#);
        let node = tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["props"]["testId"] == tid)
            .unwrap();
        node.get("open").and_then(serde_json::Value::as_bool)
    };
    assert_eq!(open_of(&mut p, "page"), None);
    assert_eq!(open_of(&mut p, "menu-text"), None);
    assert_eq!(open_of(&mut p, "menu"), Some(false));
    assert_eq!(open_of(&mut p, "dlg"), Some(false));

    tap(&mut p, "open-menu");
    assert_eq!(open_of(&mut p, "menu"), Some(true));
    assert_eq!(open_of(&mut p, "dlg"), Some(false));

    tap(&mut p, "close-menu");
    assert_eq!(open_of(&mut p, "menu"), Some(false));

    tap(&mut p, "open-dlg");
    assert_eq!(open_of(&mut p, "dlg"), Some(true));

    tap(&mut p, "close-dlg");
    assert_eq!(open_of(&mut p, "dlg"), Some(false));
}
