//! Focus recovery when a commit removes the focused member of a `roles`-table
//! group (LLP 1166.000 D6).
use super::*;
use exact_runner::Value;

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (480., 600.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();
    p
}

fn id(p: &Presenter<()>, name: &str) -> ViewId {
    let k = p.host.kernel();
    k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
}

fn log(p: &Presenter<()>) -> String {
    p.host
        .runner()
        .slot("log")
        .unwrap()
        .as_str()
        .unwrap()
        .to_owned()
}

fn slot_num(p: &Presenter<()>, name: &str) -> f64 {
    match p.host.runner().slot(name) {
        Some(Value::Number(n)) => *n,
        other => panic!("{name}: expected number, got {other:?}"),
    }
}

#[test]
fn removing_a_focused_tab_moves_focus_to_the_following_tab_after_focusout() {
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state log = ""
  state presses = 0
  action drop(name: string)
    tabs = tabs.filter(t => t != name)
    presses = presses + 1
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onBlur(name: string)
    log = `${log}blur:${name};`
  action onIn(e: FocusEvent)
    log = `${log}in:${e.target}:${match e.relatedTarget { case some(id) => id, case none => "-" }};`
  action onOut(prefix: string, e: FocusEvent)
    log = `${log}${prefix}:${e.target}:${match e.relatedTarget { case some(id) => id, case none => "-" }};`
  view
    column width=480 height=400 focusout=onOut("outer-out")
      row role="tablist" aria-label="Views" focusin=onIn focusout=onOut("out")
        for t in tabs key=t
          button t id=t role="tab" testId=t press=drop(t) focus=onFocus(t) blur=onBlur(t)
"#;
    let mut p = boot(SOURCE);
    let b = id(&p, "b");
    let c = id(&p, "c");
    assert!(p.set_focus(Some(b), 0.).is_none());
    assert_eq!(log(&p), "focus:b;in:b:-;");

    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(
        (p.focus(), log(&p), slot_num(&p, "presses")),
        (
            Some(c),
            "focus:b;in:b:-;out:b:-;outer-out:b:-;focus:c;in:c:-;".to_owned(),
            1.,
        ),
        "removal sends focusout to surviving ancestors, then focus/focusin to the next tab without pressing it"
    );
}

#[test]
fn recovery_covers_tablist_radiogroup_and_menu_neighbors_and_fallbacks() {
    // Tablist: skip disabled and zero-sized next, nearest previous when last removed,
    // None when emptied, and None when the group itself is removed.
    const TABS: &str = r#"component App
  state tabs = ["a", "b", "off", "zero", "c"]
  state showGroup = true
  action drop(name: string)
    tabs = tabs.filter(t => t != name)
  action dropGroup
    showGroup = false
  action insertAfterB
    tabs = ["a", "b", "x", "c"]
  view
    column width=480 height=400
      if showGroup
        row role="tablist" aria-label="Views"
          for t in tabs key=t
            if t == "zero"
              button t id=t role="tab" testId=t width=0 height=0 min-width=0 min-height=0 padding=0 border-width=0 overflow="hidden" press=drop(t)
            if t != "zero"
              button t id=t role="tab" testId=t disabled=(t == "off") press=drop(t)
      button "Drop group" retainFocus=true press=dropGroup testId="drop-group"
      button "Insert" retainFocus=true press=insertAfterB testId="insert"
"#;
    let mut p = boot(TABS);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "c")),
        "skips disabled and zero-sized next"
    );
    // Remove last ("c"): nearest surviving eligible previous is "a".
    p.key_down(" ", 2.);
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "a")),
        "falls back to nearest previous"
    );
    // Remove only remaining eligible tab ("a"): nothing eligible remains.
    p.key_down(" ", 3.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), None, "no eligible member left");

    let mut p = boot(TABS);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.tap(id(&p, "drop-group")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus(), None, "removing the group leaves nothing focused");

    // An intermediate commit that updates the group refreshes the recovery snapshot.
    let mut p = boot(TABS);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.tap(id(&p, "insert")).unwrap();
    p.run_commands(|| ());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "x")),
        "refreshed snapshot sees member added before removal"
    );

    // Chained recovery when a recovered tab's own focus handler removes it.
    const CHAIN: &str = r#"component App
  state tabs = ["a", "b", "c"]
  action drop(name: string)
    tabs = tabs.filter(t => t != name)
  action onFocus(name: string)
    if name == "c"
      tabs = tabs.filter(t => t != "c")
  view
    column width=480 height=400
      row role="tablist" aria-label="Chain"
        for t in tabs key=t
          button t id=t role="tab" testId=t press=drop(t) focus=onFocus(t)
"#;
    let mut p = boot(CHAIN);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "a")),
        "focus handler removing recovered tab chains to surviving neighbour"
    );

    // Radiogroup: moves focus to neighbour without pressing or checking it.
    const RADIOS: &str = r#"component App
  state items = ["a", "b", "c"]
  state checked = "b"
  state presses = 0
  action pick(name: string)
    checked = name
    presses = presses + 1
  action drop(name: string)
    items = items.filter(t => t != name)
  view
    column width=480 height=400
      row role="radiogroup" appearance="none" aria-label="Choice"
        for t in items key=t
          button t id=t role="radio" aria-checked=(checked == t) testId=t press=pick(t)
      button "Remove b" retainFocus=true press=drop("b") testId="drop-b"
      button "Remove c" retainFocus=true press=drop("c") testId="drop-c"
"#;
    let mut p = boot(RADIOS);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.tap(id(&p, "drop-b")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "c")));
    assert_eq!(
        slot_num(&p, "presses"),
        0.,
        "recovery moves focus without pressing the radio"
    );
    assert_eq!(
        p.host.runner().slot("checked"),
        Some(&Value::str("b")),
        "recovery does not change radio selection"
    );
    p.tap(id(&p, "drop-c")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "a")));
    assert_eq!(slot_num(&p, "presses"), 0.);

    // Menu painted in the page: moves to next, then nearest previous.
    const MENU: &str = r#"component App
  state items = ["a", "b", "c"]
  action drop(name: string)
    items = items.filter(t => t != name)
  view
    column width=480 height=400
      column role="menu" aria-label="Actions"
        for t in items key=t
          button t id=t role="menuitem" testId=t press=drop(t)
"#;
    let mut p = boot(MENU);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "c")));
    p.key_down(" ", 2.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "a")));
    p.key_down(" ", 3.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), None);
}

#[test]
fn one_sidedness_app_focus_blur_dialog_autofocus_and_focusout_win() {
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state dlgTabs = ["da", "db", "dc"]
  state mode = "focus"
  state showAuto = false
  state outAction = "none"
  state log = ""
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onOut
    log = `${log}out;`
    if outAction == "focus"
      focus("other")
    if outAction == "blur"
      blur()
  action removeB
    tabs = tabs.filter(t => t != "b")
    if mode == "focus"
      focus("other")
    if mode == "blur"
      blur()
    if mode == "blur-id"
      blur("b")
    if mode == "dialog"
      showModal("dlg")
    if mode == "autofocus"
      showAuto = true
  action removeAndCloseDlg
    dlgTabs = dlgTabs.filter(t => t != "db")
    close("tabdlg")
  action setMode(m: string)
    mode = m
  action setOut(m: string)
    outAction = m
  view
    column width=480 height=600
      row role="tablist" aria-label="Views" focusout=onOut
        for t in tabs key=t
          button t id=t role="tab" testId=t press=removeB focus=onFocus(t)
      button "Other" id="other" testId="other" focus=onFocus("other")
      if showAuto
        input id="auto" testId="auto" autofocus=true focus=onFocus("auto") height=30
      dialog id="dlg" testId="dlg" width=240
        button "Confirm" id="confirm" testId="confirm" focus=onFocus("confirm")
      dialog id="tabdlg" testId="tabdlg" width=240
        row role="tablist" aria-label="Dialog tabs"
          for t in dlgTabs key=t
            button t id=t role="tab" testId=t press=removeAndCloseDlg focus=onFocus(t)
      button "Open tabdlg" id="open-tabdlg" commandfor="tabdlg" command="show-modal" testId="open-tabdlg"
      button "Invoke" retainFocus=true press=removeB commandfor="dlg" command="show-modal" testId="invoke-dlg"
      row
        for m in ["focus", "blur", "blur-id", "dialog", "autofocus", "none"] key=m
          button m retainFocus=true press=setMode(m) testId=`mode-${m}`
      row
        for m in ["focus", "blur"] key=m
          button m retainFocus=true press=setOut(m) testId=`out-${m}`
"#;
    // 1. App's focus("other") wins; neighbour "c" never hears focus.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "other")));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // 2. App's blur() and blur("b") leave nothing focused; neighbour "c" never hears focus.
    for mode in ["blur", "blur-id"] {
        let mut p = boot(SOURCE);
        p.tap(id(&p, &format!("mode-{mode}"))).unwrap();
        assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
        p.key_down(" ", 1.);
        p.run_commands(|| ());
        assert_eq!(p.focus(), None, "{mode}");
        assert!(!log(&p).contains("focus:c;"), "{mode}: {}", log(&p));
    }

    // 3. A modal dialog opened by showModal("dlg") in the same action keeps its focus.
    let mut p = boot(SOURCE);
    p.tap(id(&p, "mode-dialog")).unwrap();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "confirm")));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // 4. A modal dialog invoked by commandfor on a retainFocus button keeps its focus.
    let mut p = boot(SOURCE);
    p.tap(id(&p, "mode-none")).unwrap();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.tap(id(&p, "invoke-dlg")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "confirm")));

    // 5. An autofocus element mounted by the same commit keeps its focus.
    let mut p = boot(SOURCE);
    p.tap(id(&p, "mode-autofocus")).unwrap();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "auto")));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // 6. A focusout handler calling focus("other") or blur() wins over recovery.
    for (out_mode, expected_other) in [("focus", true), ("blur", false)] {
        let mut p = boot(SOURCE);
        p.tap(id(&p, "mode-none")).unwrap();
        p.tap(id(&p, &format!("out-{out_mode}"))).unwrap();
        assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
        p.key_down(" ", 1.);
        p.run_commands(|| ());
        assert_eq!(
            p.focus(),
            expected_other.then(|| id(&p, "other")),
            "{out_mode}"
        );
        assert!(!log(&p).contains("focus:c;"), "{out_mode}: {}", log(&p));
    }

    // 7. Closing a modal dialog in the same action restores its invoker without recovering inside it.
    let mut p = boot(SOURCE);
    let open = id(&p, "open-tabdlg");
    p.tap(open).unwrap();
    p.run_commands(|| ());
    assert!(p.set_focus(Some(id(&p, "db")), 1.).is_none());
    p.key_down(" ", 2.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(open));
    assert!(!log(&p).contains("focus:dc;"), "{}", log(&p));
}

#[test]
fn route_arrival_and_route_hidden_tabs_do_not_recover_into_the_tablist() {
    const SOURCE: &str = r#"routes nav
  home "/"
    detail "/detail"
component App
  state tabs = ["a", "b", "c"]
  state log = ""
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action removeAndPush
    tabs = tabs.filter(t => t != "b")
    nav = push(nav, "/detail")
  action pushOnly
    nav = push(nav, "/detail")
  action back
    nav = back(nav)
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key = e.id
        if e.name == "home"
          column navigationKey=`${e.id}` testId="home" position="absolute" inset=0
            row role="tablist" aria-label="Home tabs"
              for item in tabs key=item
                button item id=`h-${item}` role="tab" testId=`h-${item}` press=pushOnly focus=onFocus(`h-${item}`)
            row role="tablist" aria-label="Remove tabs"
              for item in tabs key=item
                button item id=`s-${item}` role="tab" testId=`s-${item}` press=removeAndPush focus=onFocus(`s-${item}`)
        if e.name == "detail"
          column navigationKey=`${e.id}` testId="detail" position="absolute" inset=0
            header
              button "Back" id="back" press=back testId="back" height=32
              text "Detail" role="heading" testId="detail-title"
"#;
    // Removing a focused tab while pushing a route lets route arrival win.
    let mut p = boot(SOURCE);
    assert!(p.pump(0.).is_none());
    p.frame();
    assert!(p.set_focus(Some(id(&p, "s-b")), 0.).is_none());
    p.key_down("Enter", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "detail-title")));
    assert!(!log(&p).contains("focus:s-c;"), "{}", log(&p));

    // Pushing a route over a focused tab (route-inert, still live) does not recover to sibling,
    // and Back restores focus to the tab that pushed the route.
    let mut p = boot(SOURCE);
    assert!(p.pump(0.).is_none());
    p.frame();
    let hb = id(&p, "h-b");
    assert!(p.set_focus(Some(hb), 0.).is_none());
    p.key_down("Enter", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "detail-title")));
    assert!(!log(&p).contains("focus:h-c;"), "{}", log(&p));
    assert!(p.system_back(2.));
    assert!(p.pump(2.).is_none());
    assert_eq!(p.focus(), Some(hb));
}

#[test]
fn non_table_groups_and_disabled_or_hidden_members_stay_main_behavior() {
    const SOURCE: &str = r#"component App
  state plain = ["a", "b", "c"]
  state disableB = false
  state hideB = false
  state log = ""
  action dropPlain
    plain = plain.filter(t => t != "b")
  action shutB
    disableB = true
  action concealB
    hideB = true
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onBlur(name: string)
    log = `${log}blur:${name};`
  action onOut
    log = `${log}out;`
  view
    column width=480 height=400
      row focusout=onOut
        for t in plain key=t
          button t id=`p-${t}` testId=`p-${t}` press=dropPlain focus=onFocus(`p-${t}`) blur=onBlur(`p-${t}`)
      row role="tablist" aria-label="Tabs" focusout=onOut
        button "A" id="ta" role="tab" testId="ta" focus=onFocus("ta")
        button "B" id="tb" role="tab" testId="tb" disabled=disableB display=(hideB ? "none" : "flex") press=shutB focus=onFocus("tb") blur=onBlur("tb")
        button "C" id="tc" role="tab" testId="tc" focus=onFocus("tc")
      button "Hide B" retainFocus=true press=concealB testId="hide-b"
"#;
    // Outside a roles-table group: removal leaves nothing focused.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "p-b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), None);
    assert_eq!(log(&p), "focus:p-b;out;");

    // Disabling a focused tab blurs it and leaves nothing focused (no recovery).
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "tb")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), None);
    assert_eq!(log(&p), "focus:tb;blur:tb;out;");

    // Hiding a focused tab via display:none blurs it and leaves nothing focused (no recovery).
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "tb")), 0.).is_none());
    p.tap(id(&p, "hide-b")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus(), None);
    assert_eq!(log(&p), "focus:tb;blur:tb;out;");

    // A TV remote keeps focus on a disabled tab (no blur, no recovery).
    let mut p = boot(SOURCE);
    assert!(p
        .set_device(&Device {
            touch: false,
            tv: true,
            ..Device::phone()
        })
        .is_none());
    let tb = id(&p, "tb");
    assert!(p.set_focus(Some(tb), 0.).is_none());
    p.hardware_key("Select", "Enter", true, false);
    p.run_commands(|| ());
    assert_eq!(p.host.runner().slot("disableB"), Some(&Value::Bool(true)));
    assert_eq!(p.focus(), Some(tb));
    assert_eq!(log(&p), "focus:tb;");
}

fn boot_attached(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (480., 600.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    let frame = p.display_frame().unwrap();
    assert!(p.display_complete(&frame));
    p
}

#[test]
fn attached_display_resolves_autofocus_and_shrunk_candidates_against_committed_layout() {
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state showAuto = false
  state shrinkC = false
  state mode = "autofocus"
  state log = ""
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action removeB
    tabs = tabs.filter(t => t != "b")
    if mode == "autofocus"
      showAuto = true
    if mode == "shrink"
      shrinkC = true
  action setMode(m: string)
    mode = m
  view
    column width=480 height=600
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          if shrinkC and t == "c"
            button t id=t role="tab" testId=t width=0 height=0 min-width=0 min-height=0 padding=0 border-width=0 overflow="hidden" press=removeB focus=onFocus(t)
          else
            button t id=t role="tab" testId=t press=removeB focus=onFocus(t)
      if showAuto
        input id="auto" testId="auto" autofocus=true focus=onFocus("auto") height=30
      button "Shrink" retainFocus=true press=setMode("shrink") testId="mode-shrink"
"#;
    // Removing B while mounting an autofocus field focuses the field, not C.
    let mut p = boot_attached(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    let auto = id(&p, "auto");
    assert_eq!(p.focus(), Some(auto));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));
    let frame = p.display_frame().unwrap();
    assert!(p.display_complete(&frame));
    assert_eq!(p.focus(), Some(auto));

    // Removing B while shrinking C to zero size skips C and focuses A.
    let mut p = boot_attached(SOURCE);
    p.tap(id(&p, "mode-shrink")).unwrap();
    let frame = p.display_frame().unwrap();
    assert!(p.display_complete(&frame));
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "a")));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));
}

#[test]
fn retain_focus_invoker_and_noop_surface_command_defer_recovery() {
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state showInvoker = true
  state log = ""
  action onFocus(name: string)
    log = `${log}focus:${name};`
    if name == "c"
      showInvoker = false
  action removeB
    tabs = tabs.filter(t => t != "b")
  action removeAndCloseClosed
    tabs = tabs.filter(t => t != "b")
    close("dlg")
  view
    column width=480 height=600
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t press=removeAndCloseClosed focus=onFocus(t)
      dialog id="dlg" testId="dlg" width=240
        button "Confirm" id="confirm" testId="confirm" focus=onFocus("confirm")
      if showInvoker
        button "Open" retainFocus=true press=removeB commandfor="dlg" command="show-modal" testId="invoke-open"
      button "CloseClosed" retainFocus=true press=removeB commandfor="dlg" command="close" testId="invoke-close"
"#;
    // A retainFocus invoker's default dialog invocation runs before recovery,
    // so C's focus handler never removes the invoker or blocks the dialog.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.tap(id(&p, "invoke-open")).unwrap();
    p.run_commands(|| ());
    assert!(p.top_open(), "dialog should open");
    assert_eq!(p.focus(), Some(id(&p, "confirm")));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // A retainFocus invoker whose default command is a no-op (closing a closed dialog) still recovers to C.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.tap(id(&p, "invoke-close")).unwrap();
    p.run_commands(|| ());
    assert!(!p.top_open());
    assert_eq!(p.focus(), Some(id(&p, "c")));

    // Calling close("dlg") on an already closed dialog does not suppress recovery.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "c")));
}

#[test]
fn recovery_refreshes_snapshot_between_focus_and_focusin_and_resumes_past_depth_bound() {
    const REORDER: &str = r#"component App
  state tabs = ["a", "b", "c", "d"]
  action dropB
    tabs = tabs.filter(t => t != "b")
  action onFocus(name: string)
    if name == "c"
      tabs = ["c", "a", "d"]
  action onIn(e: FocusEvent)
    if e.target == "c"
      tabs = tabs.filter(t => t != "c")
  view
    column width=480 height=400
      row role="tablist" aria-label="Views" focusin=onIn
        for t in tabs key=t
          button t id=t role="tab" testId=t press=dropB focus=onFocus(t)
"#;
    let mut p = boot(REORDER);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "a")),
        "focusin removing C after C's focus reordered [c, a, d] recovers to A, not stale D"
    );

    // 16 successive self-removing neighbours hit MAX_RECOVERY_DEPTH and resume on the next turn.
    const DEEP: &str = r#"component App
  state tabs = ["t0", "t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8", "t9", "t10", "t11", "t12", "t13", "t14", "t15", "t16", "t17"]
  action drop(name: string)
    tabs = tabs.filter(t => t != name)
  action onFocus(name: string)
    if name != "t0" and name != "t17"
      tabs = tabs.filter(t => t != name)
  view
    column width=480 height=600
      row role="tablist" aria-label="Deep"
        for t in tabs key=t
          button t id=t role="tab" testId=t press=drop(t) focus=onFocus(t)
"#;
    let mut p = boot(DEEP);
    assert!(p.set_focus(Some(id(&p, "t0")), 0.).is_none());
    p.key_down(" ", 1.);
    assert_eq!(
        p.focus(),
        None,
        "synchronous recovery stops at MAX_RECOVERY_DEPTH"
    );
    assert!(p.pump(2.).is_none());
    assert_eq!(
        p.focus(),
        Some(id(&p, "t17")),
        "pending recovery resumes on the next turn"
    );
}

#[test]
fn popover_hide_stale_blur_commands_and_non_focusing_popovers_handle_recovery_accurately() {
    // 1. Removing a focused tab inside an open popover while hiding it never focuses its neighbour.
    const HIDE_POP: &str = r#"component App
  state dlgTabs = ["da", "db", "dc"]
  state useToggle = false
  state log = ""
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onBlur(name: string)
    log = `${log}blur:${name};`
  action onIn(e: FocusEvent)
    log = `${log}in:${e.target};`
  action onOut(e: FocusEvent)
    log = `${log}out:${e.target};`
  action dropAndHide(popId: string)
    dlgTabs = dlgTabs.filter(t => t != "db")
    if useToggle
      togglePopover(popId)
    else
      hidePopover(popId)
  action setToggle
    useToggle = true
  view
    column width=480 height=600
      button "Open auto" id="open-auto" popovertarget="pop-auto" testId="open-auto"
      button "Open man" id="open-man" popovertarget="pop-man" testId="open-man"
      button "Use toggle" retainFocus=true press=setToggle testId="use-toggle"
      column id="pop-auto" popover="auto" testId="pop-auto" width=240
        row role="tablist" aria-label="Auto tabs" focusin=onIn focusout=onOut
          for t in dlgTabs key=t
            button t id=`auto-${t}` role="tab" testId=`auto-${t}` press=dropAndHide("pop-auto") focus=onFocus(t) blur=onBlur(t)
      column id="pop-man" popover="manual" testId="pop-man" width=240
        row role="tablist" aria-label="Manual tabs" focusin=onIn focusout=onOut
          for t in dlgTabs key=t
            button t id=`man-${t}` role="tab" testId=`man-${t}` press=dropAndHide("pop-man") focus=onFocus(t) blur=onBlur(t)
"#;
    for (opener, member_prefix) in [("open-auto", "auto"), ("open-man", "man")] {
        for use_toggle in [false, true] {
            let mut p = boot(HIDE_POP);
            if use_toggle {
                p.tap(id(&p, "use-toggle")).unwrap();
            }
            p.tap(id(&p, opener)).unwrap();
            p.run_commands(|| ());
            assert!(p.top_open(), "{opener} toggle={use_toggle}");
            let db = id(&p, &format!("{member_prefix}-db"));
            assert!(p.set_focus(Some(db), 1.).is_none());
            p.key_down(" ", 2.);
            p.run_commands(|| ());
            assert!(!p.top_open(), "{opener} toggle={use_toggle}");
            assert_eq!(p.focus(), None, "{opener} toggle={use_toggle}");
            let events = log(&p);
            assert!(
                !events.contains("focus:dc;")
                    && !events.contains("blur:dc;")
                    && !events.contains(&format!("in:{member_prefix}-dc;"))
                    && !events.contains(&format!("out:{member_prefix}-dc;")),
                "{opener} toggle={use_toggle}: {events}"
            );
        }
    }

    // 2. Stale blur commands from an earlier focus move and non-focusing showPopover do not suppress recovery.
    const STALE_AND_TOAST: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state blurMode = "blur"
  state removeMode = "plain"
  state log = ""
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onSearchBlur
    if blurMode == "blur"
      blur("search")
    if blurMode == "toggle"
      togglePopover("suggestions")
    if blurMode == "hide"
      hidePopover("suggestions")
  action dropB
    tabs = tabs.filter(t => t != "b")
    if removeMode == "toast"
      showPopover("toast")
    if removeMode == "pop-dlg"
      showPopover("pop-dlg")
    if removeMode == "pop-toggle"
      showPopover("pop-toggle")
  action onToggleFocus(e: ToggleEvent)
    if e.newState == "open"
      focus("inside-toggle")
  action setBlurMode(m: string)
    blurMode = m
  action setRemoveMode(m: string)
    removeMode = m
  view
    column width=480 height=600
      input id="search" testId="search" blur=onSearchBlur height=30
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t press=dropB focus=onFocus(t)
      button "Open suggestions" popovertarget="suggestions" testId="open-sug"
      column id="suggestions" popover="manual" testId="suggestions" width=200
        text "Suggestion"
      row id="toast" popover="manual" testId="toast" width=200
        text "Saved"
      dialog id="pop-dlg" popover="auto" testId="pop-dlg" width=240
        button "Inside" id="inside-dlg" testId="inside-dlg" focus=onFocus("inside-dlg")
      column id="pop-toggle" popover="auto" toggle=onToggleFocus testId="pop-toggle" width=240
        button "InsideToggle" id="inside-toggle" testId="inside-toggle" focus=onFocus("inside-toggle")
      row
        for m in ["blur", "toggle", "hide"] key=m
          button m retainFocus=true press=setBlurMode(m) testId=`bm-${m}`
      row
        for m in ["plain", "toast", "pop-dlg", "pop-toggle"] key=m
          button m retainFocus=true press=setRemoveMode(m) testId=`rm-${m}`
"#;
    // Stale blur("search"), togglePopover("suggestions"), or hidePopover("suggestions") from
    // blurring the search field on click into tab B must not block tab B's recovery to C.
    for blur_mode in ["blur", "toggle", "hide"] {
        let mut p = boot(STALE_AND_TOAST);
        p.tap(id(&p, &format!("bm-{blur_mode}"))).unwrap();
        if blur_mode != "blur" {
            p.tap(id(&p, "open-sug")).unwrap();
            p.run_commands(|| ());
            assert!(p.top_open(), "{blur_mode}");
        }
        assert!(p.set_focus(Some(id(&p, "search")), 0.).is_none());
        p.tap(id(&p, "b")).unwrap();
        p.run_commands(|| ());
        assert_eq!(p.focus(), Some(id(&p, "c")), "stale {blur_mode}");
    }

    // Opening a non-focusing manual toast popover while removing B still recovers to C.
    let mut p = boot(STALE_AND_TOAST);
    p.tap(id(&p, "rm-toast")).unwrap();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert!(p.top_open(), "toast popover opened");
    assert_eq!(p.focus(), Some(id(&p, "c")));

    // Contrast: opening a dialog popover or a popover whose toggle focuses inside wins over recovery.
    for (mode, expected) in [("pop-dlg", "inside-dlg"), ("pop-toggle", "inside-toggle")] {
        let mut p = boot(STALE_AND_TOAST);
        p.tap(id(&p, &format!("rm-{mode}"))).unwrap();
        assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
        p.key_down(" ", 1.);
        p.run_commands(|| ());
        p.run_commands(|| ());
        assert_eq!(p.focus(), Some(id(&p, expected)), "{mode}");
        assert!(!log(&p).contains("focus:c;"), "{mode}: {}", log(&p));
    }
}

#[test]
fn multi_commit_clock_advance_captures_reordered_neighbor_at_removal_boundary() {
    // Reviewer A #1: 10 ms reorders [a, b, c, d] -> [a, b, d, c], 20 ms removes b.
    // Advancing directly to 20 ms must recover d, matching stepping 10 ms then 20 ms.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c", "d"]
  task reorder mount
    after(10, doReorder)
  task drop mount
    after(20, doDrop)
  action doReorder
    tabs = ["a", "b", "d", "c"]
  action doDrop
    tabs = tabs.filter(t => t != "b")
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t
"#;
    // Reference: step 10 ms then 20 ms.
    let mut stepped = boot(SOURCE);
    assert!(stepped.set_focus(Some(id(&stepped, "b")), 0.).is_none());
    assert!(stepped.advance(10.).is_none());
    assert!(stepped.advance(20.).is_none());
    assert_eq!(stepped.focus(), Some(id(&stepped, "d")), "stepped 10 -> 20");

    // Direct jump to 20 ms delivers both commits before service_commit runs.
    let mut jumped = boot(SOURCE);
    assert!(jumped.set_focus(Some(id(&jumped, "b")), 0.).is_none());
    assert!(jumped.advance(20.).is_none());
    assert_eq!(
        jumped.focus(),
        Some(id(&jumped, "d")),
        "direct advance to 20 ms must match stepped 10 -> 20"
    );
}

#[test]
fn pointerdown_removal_defers_recovery_through_default_focus_decision() {
    // Reviewer A #2: tapping or clicking a button whose pointerdown removes focused tab B
    // must let the pointer's default focus move take precedence so C's focus handler cannot
    // hide the button and cancel its press.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state showBtn = true
  state prevent = false
  state log = ""
  action onDown
    if prevent
      preventDefault()
    tabs = tabs.filter(t => t != "b")
  action onPress
    log = `${log}press:btn;`
  action onTabFocus(name: string)
    if name == "c"
      log = `${log}focus:c;`
      showBtn = false
  action onBtnFocus
    log = `${log}focus:btn;`
  action setPrevent
    prevent = true
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onTabFocus(t)
      if showBtn
        button "Remove" id="btn" testId="btn" pointerdown=onDown press=onPress focus=onBtnFocus width=120 height=40
      button "Prevent" retainFocus=true press=setPrevent testId="set-prevent"
"#;
    // 1. Addressed tap (`p.tap`): btn takes focus and runs press; C never hides it.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.tap(id(&p, "btn")).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "btn")));
    assert_eq!(log(&p), "focus:btn;press:btn;");

    // 2. Mouse pointer_down + pointer_up: btn takes focus on down and runs press on up.
    let mut p = boot(SOURCE);
    let btn = id(&p, "btn");
    let center = p.boxes().iter().find(|b| b.id == btn).unwrap().center();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.pointer_down(center.0, center.1, 1.).unwrap();
    assert_eq!(p.focus(), Some(btn), "mouse down focuses btn, not C");
    p.pointer_up(center.0, center.1, 2.).unwrap();
    p.run_commands(|| ());
    assert_eq!(log(&p), "focus:btn;press:btn;");

    // 3. When pointerdown prevents default focus, recovery still moves focus to C.
    let mut p = boot(SOURCE);
    p.tap(id(&p, "set-prevent")).unwrap();
    let btn = id(&p, "btn");
    let center = p.boxes().iter().find(|b| b.id == btn).unwrap().center();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.pointer_down(center.0, center.1, 1.).unwrap();
    assert_eq!(
        p.focus(),
        Some(id(&p, "c")),
        "prevented pointerdown recovers to C"
    );
}

#[test]
fn inline_fragment_geometry_governs_recovery_and_autofocus() {
    // Reviewer A #3:
    // 1. A link clipped beyond line-clamp=1 has no rendered fragment: both ArrowDown and
    //    removal recovery must skip it.
    const CLAMPED: &str = r#"component App
  state showA = true
  action dropA
    showA = false
  view
    column width=120 height=400
      column role="menu" aria-label="Links" width=100
        if showA
          button "A" id="a" testId="a" press=dropA
        text line-clamp=1 width=100
          text "This leading text fills line one completely before "
          text "Clamped link" id="clamped" testId="clamped" href="/b"
        button "Third" id="c" testId="c"
"#;
    // ArrowDown on A skips the clamped link and lands on C.
    let mut p = boot(CLAMPED);
    assert!(p.set_focus(Some(id(&p, "a")), 0.).is_none());
    p.key_down("ArrowDown", 1.);
    assert_eq!(p.focus(), Some(id(&p, "c")), "ArrowDown skips clamped link");

    // Removing A must likewise skip the clamped link and land on C (attached and detached).
    for attached in [false, true] {
        let mut p = if attached {
            boot_attached(CLAMPED)
        } else {
            boot(CLAMPED)
        };
        assert!(p.set_focus(Some(id(&p, "a")), 0.).is_none());
        p.key_down(" ", 1.);
        p.run_commands(|| ());
        assert_eq!(
            p.focus(),
            Some(id(&p, "c")),
            "recovery must skip link clipped by line-clamp=1 (attached={attached})"
        );
    }

    // 2. An empty inline link with horizontal padding has positive fragment geometry:
    //    recovery must focus it (even with an attached display).
    const PADDED_EMPTY: &str = r#"component App
  state showA = true
  state mountAuto = false
  action dropA
    showA = false
  action showAuto
    mountAuto = true
  view
    column width=400 height=400
      column role="menu" aria-label="Links" width=300
        if showA
          button "First" id="a" testId="a" press=dropA
        text width=300
          text "Before "
          text "" id="pad" testId="pad" href="/pad" padding-left=8 padding-right=8
          text " Third"
        button "Third" id="c" testId="c"
      if mountAuto
        text line-clamp=1 width=80
          text "Line one fills the whole width here before "
          text "Clamped auto" id="auto-clamped" testId="auto-clamped" href="/ac" autofocus=true
        text width=300
          text "Before "
          text "" id="auto-pad" testId="auto-pad" href="/ap" padding-left=8 padding-right=8 autofocus=true
      button "Mount" retainFocus=true press=showAuto testId="mount-auto"
"#;
    for attached in [false, true] {
        let mut p = if attached {
            boot_attached(PADDED_EMPTY)
        } else {
            boot(PADDED_EMPTY)
        };
        assert!(p.set_focus(Some(id(&p, "a")), 0.).is_none());
        p.key_down(" ", 1.);
        p.run_commands(|| ());
        assert_eq!(
            p.focus(),
            Some(id(&p, "pad")),
            "recovery must focus empty inline link with horizontal padding (attached={attached})"
        );
    }

    // 3. Autofocus on an attached display skips the clamped inline link and takes the padded empty one.
    let mut p = boot_attached(PADDED_EMPTY);
    p.tap(id(&p, "mount-auto")).unwrap();
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "auto-pad")),
        "autofocus uses committed inline fragment geometry"
    );
}

#[test]
fn separate_focus_and_focusin_commits_do_not_share_command_boundary() {
    // Reviewer A #4: Recovery focuses C; C's `focus` handler calls `blur("search")` on an
    // unfocused field, and the group's subsequent `focusin` handler removes C.
    // The earlier commit's no-op blur must not cancel D's recovery.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c", "d"]
  action dropB
    tabs = tabs.filter(t => t != "b")
  action onFocus(name: string)
    if name == "c"
      blur("search")
  action onIn(e: FocusEvent)
    if e.target == "c"
      tabs = tabs.filter(t => t != "c")
  view
    column width=480 height=400
      input id="search" testId="search" height=30
      row role="tablist" aria-label="Views" focusin=onIn
        for t in tabs key=t
          button t id=t role="tab" testId=t press=dropB focus=onFocus(t)
"#;
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "d")),
        "C's focus-handler no-op blur must not cancel D's recovery from focusin removal"
    );
}

#[test]
fn explicit_blur_deactivation_and_fragment_navigation_cancel_deferred_recovery() {
    // Reviewer A #5 & Reviewer B #1: explicit blur / deactivation / hardware_blur / empty-space
    // pointerdown / same-route fragment scroll must cancel pending recovery even when focus is None.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state log = ""
  action dropWithHaptic
    tabs = tabs.filter(t => t != "b")
    haptic("impact-light")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  view
    column width=480 height=400
      row role="tablist" aria-label="Views" height=40
        for t in tabs key=t
          button t id=t role="tab" testId=t press=dropWithHaptic focus=onFocus(t)
"#;
    // 1. Window deactivation cancels deferred recovery.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.set_window_active(false);
    p.run_commands(|| ());
    assert_eq!(p.focus(), None, "inactive window must not recover focus");
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // 2. Explicit `blur()` and pointer down on empty space cancel deferred recovery.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.blur();
    p.run_commands(|| ());
    assert_eq!(p.focus(), None, "blur() must cancel deferred recovery");
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.pointer_down(450., 550., 2.).unwrap();
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        None,
        "pointer_down on empty space must cancel deferred recovery"
    );
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // 3. Same-route fragment navigation (`/#notes`) queues scrollToFragment which blurs and sets
    //    focus_start; recovery must not override it.
    const FRAG: &str = r#"routes nav
  home "/"
component App
  state tabs = ["a", "b", "c"]
  state log = ""
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action dropAndJump
    tabs = tabs.filter(t => t != "b")
    nav = go(nav, "/#notes")
  action follow(url: string)
    nav = go(nav, url)
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` width=480 height=600
          row role="tablist" aria-label="Views"
            for t in tabs key=t
              button t id=t role="tab" testId=t press=dropAndJump focus=onFocus(t)
          column id="notes" testId="notes" height=40
            text "Notes"
          button "After notes" id="after-notes" testId="after-notes" focus=onFocus("after-notes")
"#;
    let mut p = boot(FRAG);
    assert!(p.pump(0.).is_none());
    p.frame();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down(" ", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), None, "scrollToFragment must leave focus empty");
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));
    p.key_down("Tab", 2.);
    assert_eq!(
        p.focus(),
        Some(id(&p, "after-notes")),
        "Tab must advance from #notes focus_start rather than being wiped by recovery"
    );
}

#[test]
fn prevent_default_and_stop_propagation_stripping_preserves_command_precedence() {
    // Reviewer B #2: stripping preventDefault or stopPropagation from self.commands must not
    // shift command sequence numbers and miss a focus("missing") issued by the removing commit.
    const PREVENT_AND_AUTO: &str = r#"component App
  state showTabs = false
  state tabs = ["a", "b", "c"]
  action onKey(k: string)
    if k == "x"
      preventDefault()
      showTabs = true
  action onBFocus
    tabs = tabs.filter(t => t != "b")
    focus("missing")
  view
    column width=480 height=400
      if not showTabs
        button "Start" id="start" testId="start" key=onKey
      if showTabs
        row role="tablist" aria-label="Views"
          for t in tabs key=t
            if t == "b"
              button t id=t role="tab" testId=t autofocus=true focus=onBFocus
            else
              button t id=t role="tab" testId=t
"#;
    let mut p = boot(PREVENT_AND_AUTO);
    assert!(p.set_focus(Some(id(&p, "start")), 0.).is_none());
    p.key_down("x", 1.);
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        None,
        "focus(\"missing\") in autofocused b's focus handler must cancel recovery after preventDefault stripping"
    );

    const STOP_BEFORE_KEY: &str = r#"component App
  state tabs = ["a", "b", "c"]
  action queueStop
    stopPropagation()
  action onKey(k: string)
    if k == "x"
      tabs = tabs.filter(t => t != "b")
      focus("missing")
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t key=onKey
      button "Queue stop" retainFocus=true press=queueStop testId="q-stop"
"#;
    let mut p = boot(STOP_BEFORE_KEY);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.tap(id(&p, "q-stop")).unwrap();
    p.key_down("x", 1.);
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        None,
        "focus(\"missing\") must cancel recovery even after earlier stopPropagation is stripped"
    );
}

#[test]
fn key_bubbling_defers_recovery_across_prevent_default_and_ancestor_handlers() {
    // Reviewer B #3:
    // 1. A key handler calling preventDefault() and removing b must flush recovery immediately
    //    once preventDefault is stripped, before key_down returns.
    // 2. When b's key handler removes b without preventDefault and an ancestor key handler calls
    //    focus("other"), C must never fire spurious focus/focusin before the ancestor runs.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state mode = "prevent"
  state log = ""
  action onTabKey(k: string)
    if k == "Delete"
      if mode == "prevent"
        preventDefault()
      tabs = tabs.filter(t => t != "b")
  action onGroupKey(k: string)
    if k == "Delete" and mode == "ancestor"
      focus("other")
  action onTabKeyUp(name: string, key: string)
    log = `${log}up:${name}:${key};`
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onIn(e: FocusEvent)
    log = `${log}in:${e.target};`
  action setAncestor
    mode = "ancestor"
  view
    column width=480 height=400
      row role="tablist" aria-label="Views" key=onGroupKey focusin=onIn
        for t in tabs key=t
          button t id=t role="tab" testId=t key=onTabKey keyup=onTabKeyUp(t) focus=onFocus(t)
      button "Other" id="other" testId="other" focus=onFocus("other")
      button "Mode" retainFocus=true press=setAncestor testId="set-ancestor"
"#;
    // 1. preventDefault() + remove b: recovery flushes before key_down returns, so key_up hits c.
    let mut p = boot(SOURCE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down("Delete", 1.);
    assert_eq!(
        p.focus(),
        Some(id(&p, "c")),
        "recovery must flush immediately after preventDefault is stripped"
    );
    p.key_up("Delete", "Delete", 2.);
    assert!(
        log(&p).contains("up:c:Delete;"),
        "keyup must reach c: {}",
        log(&p)
    );

    // 2. Ancestor key handler calls focus("other"): other wins with no spurious focus/focusin on c.
    let mut p = boot(SOURCE);
    p.tap(id(&p, "set-ancestor")).unwrap();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down("Delete", 1.);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "other")));
    assert!(
        !log(&p).contains("focus:c;") && !log(&p).contains("in:c;"),
        "ancestor key handler's focus must prevent spurious focus/focusin on c: {}",
        log(&p)
    );
}

#[test]
fn touch_press_lifted_defers_recovery_across_activate_and_follow_press_link() {
    // Reviewer B #4: touch tap on a press-feedback link that removes a focused role-group
    // member and navigates via href must not flash focus onto the sibling before navigation.
    const SOURCE: &str = r#"routes nav
  home "/"
    detail "/detail"
component App
  state tabs = ["a", "b", "c"]
  state log = ""
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onIn(e: FocusEvent)
    log = `${log}in:${e.target};`
  action dropB
    tabs = tabs.filter(t => t != "b")
  action follow(url: string)
    nav = go(nav, url)
  action back
    nav = back(nav)
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0 width=480 height=400
            row role="tablist" aria-label="Views" focusin=onIn
              for t in tabs key=t
                button t id=t role="tab" testId=t focus=onFocus(t)
            link href="/detail" width=140 height=40
              box retainFocus=true press=dropB -exact-press-scale=0.9 testId="go" width=140 height=40
                text "Go detail"
        if e.name == "detail"
          column navigationKey=`${e.id}` position="absolute" inset=0 width=480 height=400
            text "Detail" id="detail-title" testId="detail-title" tabindex=0 autofocus=true focus=onFocus("detail")
"#;
    let mut p = boot(SOURCE);
    assert!(p.pump(0.).is_none());
    p.frame();
    let go = id(&p, "go");
    let center = p.boxes().iter().find(|b| b.id == go).unwrap().center();
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(center.0, center.1, 1.).unwrap();
    p.pointer_up(center.0, center.1, 2.).unwrap();
    p.run_commands(|| ());
    assert!(
        p.host.kernel().find_by_test_id("b").is_empty(),
        "activate must have run dropB"
    );
    assert_eq!(p.focus(), Some(id(&p, "detail-title")));
    assert!(
        !log(&p).contains("focus:c;") && !log(&p).contains("in:c;"),
        "touch press_lifted must defer recovery across follow_press_link: {}",
        log(&p)
    );
}
