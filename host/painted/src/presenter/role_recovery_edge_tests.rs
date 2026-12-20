//! Regression tests for round-3 role-group focus recovery review findings
//! (LLP 1166.000 D6; expo/exact#3271).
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

fn center(p: &mut Presenter<()>, name: &str) -> (f32, f32) {
    let view = id(p, name);
    p.boxes().iter().find(|b| b.id == view).unwrap().center()
}

#[test]
fn pointerup_removal_defers_recovery_through_release_click_and_touch_tap() {
    // Reviewer A #1: retainFocus button's pointerup removes focused tab B and its default
    // click opens a dialog; C's focus handler hides the button. Both pointer_down/pointer_up
    // and addressed tap must open the dialog and focus Confirm without focusing C.
    const MOUSE_DIALOG: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state showBtn = true
  state log = ""
  action dropB
    tabs = tabs.filter(t => t != "b")
  action onTabFocus(name: string)
    log = `${log}focus:${name};`
    if name == "c"
      showBtn = false
  view
    column width=480 height=600
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onTabFocus(t)
      if showBtn
        button "Open" id="open" testId="open" retainFocus=true pointerup=dropB commandfor="dlg" command="show-modal" width=120 height=40
      dialog id="dlg" testId="dlg" aria-label="Confirm"
        button "Confirm" id="confirm" testId="confirm" autofocus=true commandfor="dlg" command="close"
"#;
    let mut p = boot(MOUSE_DIALOG);
    let at = center(&mut p, "open");
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.pointer_down(at.0, at.1, 1.).unwrap();
    p.pointer_up(at.0, at.1, 2.).unwrap();
    p.run_commands(|| ());
    assert!(p.top_open(), "mouse release must still open the dialog");
    assert_eq!(p.focus(), Some(id(&p, "confirm")));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // Reviewer B #2: on touch, pointerup removes focused tab B before press_lifted focuses
    // the tapped button and runs press; C's focus handler must not fire or hide the button.
    const TOUCH_BTN: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state showBtn = true
  state log = ""
  action dropB
    tabs = tabs.filter(t => t != "b")
  action onPress
    log = `${log}press:btn;`
  action onBtnFocus
    log = `${log}focus:btn;`
  action onTabFocus(name: string)
    log = `${log}focus:${name};`
    if name == "c"
      showBtn = false
  view
    column width=480 height=600
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onTabFocus(t)
      if showBtn
        button "Act" id="btn" testId="btn" pointerup=dropB press=onPress focus=onBtnFocus width=120 height=40
"#;
    let mut p = boot(TOUCH_BTN);
    let at = center(&mut p, "btn");
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.set_pointer_kind(PointerKind::Touch);
    p.pointer_down(at.0, at.1, 1.).unwrap();
    p.pointer_up(at.0, at.1, 2.).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "btn")));
    assert!(log(&p).contains("press:btn;"), "{}", log(&p));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));
}

#[test]
fn transformed_zero_size_controls_skipped_by_recovery_and_autofocus() {
    // Reviewer A #2: transform="scale(0)" collapses a control's painted box to zero,
    // so both removal recovery and autofocus must skip it (attached and detached).
    const TABS: &str = r#"component App
  state tabs = ["a", "b", "c", "d"]
  state log = ""
  action dropB
    tabs = tabs.filter(t => t != "b")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          if t == "c"
            button t id=t role="tab" testId=t transform="scale(0)" press=dropB focus=onFocus(t)
          else
            button t id=t role="tab" testId=t press=dropB focus=onFocus(t)
"#;
    let mut p = boot(TABS);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.key_down("ArrowRight", 1.);
    assert_eq!(
        p.focus(),
        Some(id(&p, "d")),
        "ArrowRight skips scale(0) tab C"
    );

    for attached in [false, true] {
        let mut p = if attached {
            boot_attached(TABS)
        } else {
            boot(TABS)
        };
        assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
        p.key_down(" ", 1.);
        p.run_commands(|| ());
        assert_eq!(
            p.focus(),
            Some(id(&p, "d")),
            "recovery must skip scale(0) tab C (attached={attached})"
        );
        assert!(!log(&p).contains("focus:c;"), "{}", log(&p));
    }

    const AUTOFOCUS: &str = r#"component App
  state show = false
  action reveal
    show = true
  view
    column width=480 height=400
      button "Show" id="show" testId="show" retainFocus=true press=reveal
      if show
        button "Zero" id="zero" testId="zero" transform="scale(0)" autofocus=true
        button "Visible" id="visible" testId="visible" autofocus=true
"#;
    for attached in [false, true] {
        let mut p = if attached {
            boot_attached(AUTOFOCUS)
        } else {
            boot(AUTOFOCUS)
        };
        p.tap(id(&p, "show")).unwrap();
        p.run_commands(|| ());
        assert_eq!(
            p.focus(),
            Some(id(&p, "visible")),
            "autofocus must skip scale(0) control (attached={attached})"
        );
    }
}

#[test]
fn disabling_before_removing_across_multi_commit_advance_does_not_recover() {
    // Reviewer A #3: disabling focused B at 10 ms and removing it at 20 ms must leave focus
    // empty whether stepped timer-by-timer or advanced straight to 20 ms.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state bDisabled = false
  state log = ""
  task disableB mount
    after(10, doDisable)
  task dropB mount
    after(20, doDrop)
  action doDisable
    bDisabled = true
  action doDrop
    tabs = tabs.filter(t => t != "b")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t disabled=(t == "b" and bDisabled) focus=onFocus(t)
"#;
    let mut stepped = boot(SOURCE);
    assert!(stepped.set_focus(Some(id(&stepped, "b")), 0.).is_none());
    assert!(stepped.advance(10.).is_none());
    stepped.run_commands(|| ());
    assert_eq!(stepped.focus(), None);
    assert!(stepped.advance(20.).is_none());
    stepped.run_commands(|| ());
    assert_eq!(stepped.focus(), None);
    assert!(!log(&stepped).contains("focus:c;"), "{}", log(&stepped));

    let mut jumped = boot(SOURCE);
    assert!(jumped.set_focus(Some(id(&jumped, "b")), 0.).is_none());
    assert!(jumped.advance(20.).is_none());
    jumped.run_commands(|| ());
    assert_eq!(
        jumped.focus(),
        None,
        "advancing past disable + remove must not recover already-lost focus"
    );
    assert!(!log(&jumped).contains("focus:c;"), "{}", log(&jumped));
}

#[test]
fn later_unrelated_blur_command_does_not_cancel_earlier_removal_recovery() {
    // Reviewer A #4: remove B at 10 ms, then call blur("other") on an unfocused button at 20 ms.
    // Stepping and jumping straight to 20 ms must both leave C focused.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state blurTarget = "other"
  state log = ""
  task dropB mount
    after(10, doDrop)
  task laterBlur mount
    after(20, doBlur)
  action doDrop
    tabs = tabs.filter(t => t != "b")
  action doBlur
    blur(blurTarget)
  action targetC
    blurTarget = "c"
  action onFocus(name: string)
    log = `${log}focus:${name};`
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onFocus(t)
      button "Other" id="other" testId="other"
      button "BlurC" retainFocus=true press=targetC testId="target-c"
"#;
    let mut stepped = boot(SOURCE);
    assert!(stepped.set_focus(Some(id(&stepped, "b")), 0.).is_none());
    assert!(stepped.advance(10.).is_none());
    stepped.run_commands(|| ());
    assert!(stepped.advance(20.).is_none());
    stepped.run_commands(|| ());
    assert_eq!(stepped.focus(), Some(id(&stepped, "c")));

    let mut jumped = boot(SOURCE);
    assert!(jumped.set_focus(Some(id(&jumped, "b")), 0.).is_none());
    assert!(jumped.advance(20.).is_none());
    jumped.run_commands(|| ());
    assert_eq!(
        jumped.focus(),
        Some(id(&jumped, "c")),
        "later unrelated blur(\"other\") must not cancel earlier removal recovery"
    );

    // Conversely, a later blur("c") acts on C after 10 ms recovery and blurs it.
    let mut blur_c = boot(SOURCE);
    blur_c.tap(id(&blur_c, "target-c")).unwrap();
    assert!(blur_c.set_focus(Some(id(&blur_c, "b")), 0.).is_none());
    assert!(blur_c.advance(20.).is_none());
    blur_c.run_commands(|| ());
    assert_eq!(blur_c.focus(), None);
    assert!(log(&blur_c).contains("focus:c;"), "{}", log(&blur_c));
}

#[test]
fn dispatch_press_fallback_does_not_clobber_pending_recovery() {
    // Reviewer B #1: clicking surviving btn whose press mounts a tablist with autofocus=true
    // and focus=dropB on "b" must recover to "c" rather than restoring fallback focus to btn.
    const SOURCE: &str = r#"component App
  state mounted = false
  state tabs = ["a", "b", "c"]
  action mountTabs
    mounted = true
  action dropB
    tabs = tabs.filter(t => t != "b")
  view
    column width=480 height=400
      button "Mount" id="btn" testId="btn" press=mountTabs width=120 height=40
      if mounted
        row role="tablist" aria-label="Views"
          for t in tabs key=t
            if t == "b"
              button t id=t role="tab" testId=t autofocus=true focus=dropB
            else
              button t id=t role="tab" testId=t
"#;
    let mut p = boot(SOURCE);
    let at = center(&mut p, "btn");
    p.pointer_down(at.0, at.1, 1.).unwrap();
    p.pointer_up(at.0, at.1, 2.).unwrap();
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "c")),
        "dispatch_press fallback must not overwrite pending role recovery"
    );
}

#[test]
fn mouse_click_on_retain_focus_close_button_removing_tab_and_self_recovers() {
    // Reviewer B #3: mouse-clicking a retainFocus=true close button whose pointerdown removes
    // both the focused tab and itself must recover focus to the surviving neighbour C.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  action drop(name: string)
    tabs = tabs.filter(t => t != name)
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          row
            button t id=t role="tab" testId=t width=80 height=40
            button "×" id=`close-${t}` testId=`close-${t}` retainFocus=true pointerdown=drop(t) width=32 height=40
"#;
    let mut p = boot(SOURCE);
    let at = center(&mut p, "close-b");
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.pointer_down(at.0, at.1, 1.).unwrap();
    p.pointer_up(at.0, at.1, 2.).unwrap();
    p.run_commands(|| ());
    assert_eq!(
        p.focus(),
        Some(id(&p, "c")),
        "retainFocus close button removing tab and itself must recover to C"
    );
}

#[test]
fn dismissal_and_back_key_defer_recovery_across_surface_close_and_route_pop() {
    // Reviewer B #4(a) & (b): cancel or Escape key removing focused tab B inside a closing
    // modal dialog or popover="auto" must not flash focus/focusin onto C before closing.
    const DIALOG_POP: &str = r#"component App
  state dlgTabs = ["a", "b", "c"]
  state popTabs = ["pa", "pb", "pc"]
  state removeOnKey = false
  state log = ""
  action onCancel
    dlgTabs = dlgTabs.filter(t => t != "b")
  action onDlgKey(k: string)
    if k == "Escape" and removeOnKey
      dlgTabs = dlgTabs.filter(t => t != "b")
  action onPopKey(k: string)
    if k == "Escape"
      popTabs = popTabs.filter(t => t != "pb")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onIn(e: FocusEvent)
    log = `${log}in:${e.target};`
  action useKey
    removeOnKey = true
  view
    column width=480 height=600
      button "Open dlg" id="open-dlg" testId="open-dlg" commandfor="dlg" command="show-modal" width=120 height=40
      button "Open pop" id="open-pop" testId="open-pop" popovertarget="pop" width=120 height=40
      button "Use key" retainFocus=true press=useKey testId="use-key"
      dialog id="dlg" testId="dlg" closedby="any" cancel=onCancel aria-label="Tabs" width=300 height=160
        row role="tablist" aria-label="Dlg tabs" focusin=onIn
          for t in dlgTabs key=t
            button t id=t role="tab" testId=t key=onDlgKey focus=onFocus(t)
      column id="pop" popover="auto" testId="pop" width=240 height=120
        row role="tablist" aria-label="Pop tabs" focusin=onIn
          for t in popTabs key=t
            button t id=t role="tab" testId=t key=onPopKey focus=onFocus(t)
"#;
    // (a1) Modal dialog Escape -> cancel removes B -> dialog closes, invoker restored, no focus:c.
    let mut p = boot(DIALOG_POP);
    p.tap(id(&p, "open-dlg")).unwrap();
    p.run_commands(|| ());
    assert!(p.set_focus(Some(id(&p, "b")), 1.).is_none());
    p.key_down("Escape", 2.);
    p.run_commands(|| ());
    assert!(!p.top_open());
    assert_eq!(p.focus(), Some(id(&p, "open-dlg")));
    assert!(
        !log(&p).contains("focus:c;") && !log(&p).contains("in:c;"),
        "cancel dismissal must not flash C: {}",
        log(&p)
    );

    // (a2) Modal dialog backdrop click (closedby="any") -> cancel removes B -> no focus:c.
    let mut p = boot(DIALOG_POP);
    p.tap(id(&p, "open-dlg")).unwrap();
    p.run_commands(|| ());
    assert!(p.set_focus(Some(id(&p, "b")), 1.).is_none());
    p.pointer_down(470., 590., 2.).unwrap();
    p.pointer_up(470., 590., 3.).unwrap();
    p.run_commands(|| ());
    assert!(!p.top_open());
    assert_eq!(p.focus(), Some(id(&p, "open-dlg")));
    assert!(
        !log(&p).contains("focus:c;") && !log(&p).contains("in:c;"),
        "backdrop dismissal must not flash C: {}",
        log(&p)
    );

    // (b1) Modal dialog Escape key= handler removes B -> dialog closes, no focus:c.
    let mut p = boot(DIALOG_POP);
    p.tap(id(&p, "use-key")).unwrap();
    p.tap(id(&p, "open-dlg")).unwrap();
    p.run_commands(|| ());
    assert!(p.set_focus(Some(id(&p, "b")), 1.).is_none());
    p.key_down("Escape", 2.);
    p.run_commands(|| ());
    assert!(!p.top_open());
    assert_eq!(p.focus(), Some(id(&p, "open-dlg")));
    assert!(
        !log(&p).contains("focus:c;") && !log(&p).contains("in:c;"),
        "dialog Escape key removal must not flash C: {}",
        log(&p)
    );

    // (b2) Popover Escape key= handler removes pb -> popover closes, no focus:pc.
    let mut p = boot(DIALOG_POP);
    p.tap(id(&p, "open-pop")).unwrap();
    p.run_commands(|| ());
    assert!(p.set_focus(Some(id(&p, "pb")), 1.).is_none());
    p.key_down("Escape", 2.);
    p.run_commands(|| ());
    assert!(!p.top_open());
    assert!(
        !log(&p).contains("focus:pc;") && !log(&p).contains("in:pc;"),
        "popover Escape key removal must not flash pc: {}",
        log(&p)
    );

    // (c) Pushed route: Alt+ArrowLeft key= handler removes B without preventDefault -> route pops,
    // no spurious focus/focusin on C.
    const ROUTE_BACK: &str = r#"routes nav
  home "/"
    detail "/detail"
component App
  state tabs = ["a", "b", "c"]
  state log = ""
  action goDetail
    nav = go(nav, "/detail")
  action goBack
    nav = back(nav)
  action onKey(k: string)
    if k == "ArrowLeft"
      tabs = tabs.filter(t => t != "b")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onIn(e: FocusEvent)
    log = `${log}in:${e.target};`
  view
    main navigationKey=`${top(nav).id}` navigationBack="goBack" width="100%" height="100%"
      for e in stack(nav) key=e.id
        if e.name == "home"
          column navigationKey=`${e.id}` position="absolute" inset=0 width=480 height=400
            button "Go" id="go" testId="go" press=goDetail width=100 height=40
        if e.name == "detail"
          column navigationKey=`${e.id}` position="absolute" inset=0 width=480 height=400
            row role="tablist" aria-label="Detail tabs" focusin=onIn
              for t in tabs key=t
                button t id=t role="tab" testId=t key=onKey focus=onFocus(t)
"#;
    let mut p = boot(ROUTE_BACK);
    p.tap(id(&p, "go")).unwrap();
    p.run_commands(|| ());
    assert!(p.set_focus(Some(id(&p, "b")), 1.).is_none());
    p.hold_modifier("AltLeft", true);
    p.key_down("ArrowLeft", 2.);
    p.hold_modifier("AltLeft", false);
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "go")));
    assert!(
        !log(&p).contains("focus:c;") && !log(&p).contains("in:c;"),
        "Back key removal must not flash C before popping route: {}",
        log(&p)
    );
}

#[test]
fn control_click_defers_recovery_across_select_menu_and_checkbox_change() {
    // Reviewer B #5: clicking a select or checkbox while focus remains on tab B
    // (either via `pointerdown` calling `preventDefault()` or via direct `click_control`)
    // must defer recovery until the select menu opens or `change` runs.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state showSelect = true
  state pick = "one"
  state checked = false
  state log = ""
  action keepFocus
    preventDefault()
  action dropB
    tabs = tabs.filter(t => t != "b")
  action onFocus(name: string)
    log = `${log}focus:${name};`
    if name == "c"
      showSelect = false
  action onPick(v: string)
    pick = v
  action onCheck(v: bool)
    checked = v
    focus("other")
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onFocus(t)
      if showSelect
        select id="sel" testId="sel" value=pick pointerdown=keepFocus press=dropB change=onPick aria-label="Pick" width=140 height=36
          option "One" value="one"
          option "Two" value="two"
      input type="checkbox" id="chk" testId="chk" checked=checked pointerdown=keepFocus press=dropB change=onCheck aria-label="Check" width=36 height=36
      button "Other" id="other" testId="other" focus=onFocus("other")
"#;
    // (a) Pointer click on select (focus kept on B via pointerdown preventDefault):
    // menu opens and C never focuses or hides the select.
    let mut p = boot(SOURCE);
    let at = center(&mut p, "sel");
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    p.pointer_down(at.0, at.1, 1.).unwrap();
    assert_eq!(p.focus(), Some(id(&p, "b")));
    p.pointer_up(at.0, at.1, 2.).unwrap();
    p.run_commands(|| ());
    assert!(
        p.menu.is_some() || p.top_open(),
        "select menu must open instead of being hidden by C's focus handler"
    );
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // (b) Direct `click_control` on select (e.g. accessibility action path): same guarantee.
    let mut p = boot(SOURCE);
    let sel = id(&p, "sel");
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    assert!(p.click_control(sel, 1., Some(sel), true));
    p.run_commands(|| ());
    assert!(
        p.menu.is_some() || p.top_open(),
        "direct click_control must keep select menu open without flashing C"
    );
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));

    // (c) Direct `click_control` on checkbox: `change` runs focus("other") and C never focuses.
    let mut p = boot(SOURCE);
    let chk = id(&p, "chk");
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    assert!(p.click_control(chk, 1., Some(chk), true));
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "other")));
    assert!(!log(&p).contains("focus:c;"), "{}", log(&p));
}

#[test]
fn held_pointer_stop_propagation_focusout_cancel_does_not_panic_or_miss_command() {
    // Reviewer A #1 & B #1: holding a pointer on a retainFocus control (or tab B itself) while a
    // key handler calls stopPropagation() and removes focused tab B, and tablist focusout removes
    // the held control (cancelling the pointer and stripping stopPropagation inside sync_commit),
    // must neither panic nor miss a focus("other") queued by focusout.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state showHold = true
  state focusOther = false
  state log = ""
  action onHoldDown
    log = `${log}down;`
  action onKey(k: string)
    if k == "x"
      stopPropagation()
      tabs = tabs.filter(t => t != "b")
  action onOut
    showHold = false
    if focusOther
      focus("other")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action enableFocusOther
    focusOther = true
  view
    column width=480 height=400
      row role="tablist" aria-label="Views" focusout=onOut
        for t in tabs key=t
          button t id=t role="tab" testId=t pointerdown=onHoldDown key=onKey focus=onFocus(t) width=80 height=40
      if showHold
        button "Hold" id="hold" testId="hold" retainFocus=true pointerdown=onHoldDown width=80 height=40
      button "Other" id="other" testId="other" focus=onFocus("other") width=80 height=40
      button "SetOther" retainFocus=true press=enableFocusOther testId="set-other"
"#;
    for (hold_target, want_other) in [("hold", false), ("hold", true), ("b", false), ("b", true)] {
        let mut p = boot(SOURCE);
        if want_other {
            p.tap(id(&p, "set-other")).unwrap();
        }
        let at = center(&mut p, hold_target);
        assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
        p.pointer_down(at.0, at.1, 1.).unwrap();
        assert_eq!(p.focus(), Some(id(&p, "b")));
        p.key_down("x", 2.);
        p.run_commands(|| ());
        if want_other {
            assert_eq!(
                p.focus(),
                Some(id(&p, "other")),
                "hold={hold_target} want_other={want_other}"
            );
            assert!(!log(&p).contains("focus:c;"), "{}", log(&p));
        } else {
            assert_eq!(
                p.focus(),
                Some(id(&p, "c")),
                "hold={hold_target} want_other={want_other}"
            );
        }
    }
}

#[test]
fn tail_text_axis_apply_shares_commit_batch_with_removal_commands() {
    // Reviewer A #2 & B #2: removing focused tab B in the same action as a font-weight transition
    // (tail kernel apply via settle_text_axes) and a focus/blur/showModal command must keep the
    // removal and its commands in the same logical batch.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state bold = false
  state showOther = true
  state mode = "other"
  state log = ""
  action setMode(m: string)
    mode = m
  action dropB
    bold = true
    tabs = tabs.filter(t => t != "b")
    if mode == "other"
      focus("other")
    if mode == "missing"
      focus("missing")
    if mode == "blur-b"
      blur("b")
    if mode == "modal"
      showModal("dlg")
  action onFocus(name: string)
    log = `${log}focus:${name};`
    if name == "c"
      showOther = false
  view
    column width=480 height=400
      text "Axis" font-weight=(bold ? 700 : 400) transition="font-weight 200ms linear"
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t press=dropB focus=onFocus(t)
      if showOther
        button "Other" id="other" testId="other" focus=onFocus("other")
      dialog id="dlg" testId="dlg" aria-label="Confirm"
        button "Confirm" id="confirm" testId="confirm" autofocus=true
      row
        for m in ["other", "missing", "blur-b", "modal"] key=m
          button m retainFocus=true press=setMode(m) testId=`mode-${m}`
"#;
    for mode in ["other", "missing", "blur-b", "modal"] {
        let mut p = boot(SOURCE);
        p.tap(id(&p, &format!("mode-{mode}"))).unwrap();
        assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
        p.key_down(" ", 1.);
        p.run_commands(|| ());
        match mode {
            "other" => assert_eq!(p.focus(), Some(id(&p, "other")), "mode={mode}"),
            "missing" | "blur-b" => assert_eq!(p.focus(), None, "mode={mode}"),
            "modal" => {
                assert!(p.top_open(), "mode={mode}");
                assert_eq!(p.focus(), Some(id(&p, "confirm")), "mode={mode}");
            }
            _ => unreachable!(),
        }
        assert!(!log(&p).contains("focus:c;"), "mode={mode} log={}", log(&p));
    }
}

#[test]
fn clock_advance_step_size_does_not_change_focus_outcome() {
    // Reviewer A #3: removing B at 10 ms and disabling C at 20 ms must focus C, blur C, and leave
    // focus empty whether stepped 10->20 or jumped straight to 20 via advance/clock.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c", "d"]
  state cDisabled = false
  state log = ""
  task dropB mount
    after(10, doDrop)
  task disableC mount
    after(20, doDisableC)
  action doDrop
    tabs = tabs.filter(t => t != "b")
  action doDisableC
    cDisabled = true
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onBlur(name: string)
    log = `${log}blur:${name};`
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t disabled=(t == "c" and cDisabled) focus=onFocus(t) blur=onBlur(t)
"#;
    let mut stepped = boot(SOURCE);
    assert!(stepped.set_focus(Some(id(&stepped, "b")), 0.).is_none());
    assert!(stepped.advance(10.).is_none());
    assert!(stepped.advance(20.).is_none());
    assert_eq!(stepped.focus(), None);
    assert_eq!(log(&stepped), "focus:b;focus:c;blur:c;");

    let mut jumped_adv = boot(SOURCE);
    assert!(jumped_adv
        .set_focus(Some(id(&jumped_adv, "b")), 0.)
        .is_none());
    assert!(jumped_adv.advance(20.).is_none());
    assert_eq!(
        jumped_adv.focus(),
        None,
        "advance(20) log={}",
        log(&jumped_adv)
    );
    assert_eq!(log(&jumped_adv), "focus:b;focus:c;blur:c;");

    let mut jumped_clock = boot(SOURCE);
    assert!(jumped_clock
        .set_focus(Some(id(&jumped_clock, "b")), 0.)
        .is_none());
    let (landed, err) = jumped_clock.clock(20.);
    assert_eq!((landed, err), (20., None));
    assert_eq!(
        jumped_clock.focus(),
        None,
        "clock(20) log={}",
        log(&jumped_clock)
    );
    assert_eq!(log(&jumped_clock), "focus:b;focus:c;blur:c;");

    let mut jumped_req = boot(SOURCE);
    assert!(jumped_req
        .set_focus(Some(id(&jumped_req, "b")), 0.)
        .is_none());
    let (landed, err) = jumped_req.clock_until_request(20.);
    assert_eq!((landed, err), (20., None));
    assert_eq!(
        jumped_req.focus(),
        None,
        "clock_until_request(20) log={}",
        log(&jumped_req)
    );
    assert_eq!(log(&jumped_req), "focus:b;focus:c;blur:c;");
}

#[test]
fn recovery_services_focus_commit_before_focusin_matching_arrow_move() {
    // Reviewer A #4: C's focus handler disables C and tablist's focusin handler re-enables C.
    // ArrowRight blurs C and leaves focus empty; removing B must match.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state cDisabled = false
  state log = ""
  action dropB
    tabs = tabs.filter(t => t != "b")
  action onFocus(name: string)
    log = `${log}focus:${name};`
    if name == "c"
      cDisabled = true
  action onBlur(name: string)
    log = `${log}blur:${name};`
  action onIn(e: FocusEvent)
    log = `${log}in:${e.target};`
    if e.target == "c"
      cDisabled = false
  view
    column width=480 height=400
      row role="tablist" aria-label="Views" focusin=onIn
        for t in tabs key=t
          button t id=t role="tab" testId=t disabled=(t == "c" and cDisabled) press=dropB focus=onFocus(t) blur=onBlur(t)
"#;
    let mut arrow = boot(SOURCE);
    assert!(arrow.set_focus(Some(id(&arrow, "b")), 0.).is_none());
    arrow.key_down("ArrowRight", 1.);
    assert_eq!(arrow.focus(), None);
    assert!(log(&arrow).contains("blur:c;"), "{}", log(&arrow));

    let mut removed = boot(SOURCE);
    assert!(removed.set_focus(Some(id(&removed, "b")), 0.).is_none());
    removed.key_down(" ", 1.);
    removed.run_commands(|| ());
    assert_eq!(removed.focus(), None, "log={}", log(&removed));
    assert!(log(&removed).contains("blur:c;"), "{}", log(&removed));
}

#[test]
fn dispatch_press_fallback_preserved_for_non_role_autofocus_self_removal() {
    // Reviewer A #5: clicking a surviving button that mounts an autofocus input whose focus
    // handler removes itself must still restore focus to the button, as on origin/main.
    const SOURCE: &str = r#"component App
  state showInput = false
  action show
    showInput = true
  action hide
    showInput = false
  view
    column width=480 height=400
      button "Show" id="btn" testId="btn" press=show width=120 height=40
      if showInput
        input id="field" testId="field" autofocus=true focus=hide width=120 height=36
"#;
    let mut p = boot(SOURCE);
    let at = center(&mut p, "btn");
    p.pointer_down(at.0, at.1, 1.).unwrap();
    p.pointer_up(at.0, at.1, 2.).unwrap();
    p.run_commands(|| ());
    assert_eq!(p.focus(), Some(id(&p, "btn")));
}

#[test]
fn blur_removal_inside_deferred_scope_tracks_focusout_commands() {
    // Reviewer B #3: moving focus from X to tab B inside defer_role_recovery (clicking B) where
    // X's blur removes B and X's ancestor focusout calls focus("other") or focus("missing") must
    // track focusout's command batch so recovery does not focus C first.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state outTarget = "other"
  state log = ""
  action useMissing
    outTarget = "missing"
  action dropB
    tabs = tabs.filter(t => t != "b")
  action onOut
    focus(outTarget)
  action onFocus(name: string)
    log = `${log}focus:${name};`
  view
    column width=480 height=400
      row focusout=onOut
        button "X" id="x" testId="x" blur=dropB width=80 height=40
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onFocus(t) width=80 height=40
      button "Other" id="other" testId="other" focus=onFocus("other") width=80 height=40
      button "Missing" retainFocus=true press=useMissing testId="use-missing"
"#;
    for missing in [false, true] {
        let mut p = boot(SOURCE);
        if missing {
            p.tap(id(&p, "use-missing")).unwrap();
        }
        let at_b = center(&mut p, "b");
        assert!(p.set_focus(Some(id(&p, "x")), 0.).is_none());
        p.pointer_down(at_b.0, at_b.1, 1.).unwrap();
        p.pointer_up(at_b.0, at_b.1, 2.).unwrap();
        p.run_commands(|| ());
        let expected = (!missing).then(|| id(&p, "other"));
        assert_eq!(p.focus(), expected, "missing={missing} log={}", log(&p));
        assert!(
            !log(&p).contains("focus:c;"),
            "missing={missing} log={}",
            log(&p)
        );
    }
}

#[test]
fn non_contiguous_interaction_batches_do_not_swallow_intervening_commits() {
    // Reviewer B #4: (a) 10 ms removes B with focusout issuing haptic; 20 ms calls blur("c") or
    // focus("missing"). (b) 10 ms removes B and calls saveFile whose synchronous cancel handler
    // commits a later batch queuing haptic, while 20 ms calls focus("missing").
    const FOCUSOUT_HAPTIC: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state laterMode = "blur-c"
  state log = ""
  task dropB mount
    after(10, doDrop)
  task later mount
    after(20, doLater)
  action useMissing
    laterMode = "focus-missing"
  action doDrop
    tabs = tabs.filter(t => t != "b")
  action onOut
    haptic("impact-light")
  action doLater
    if laterMode == "blur-c"
      blur("c")
    else
      focus("missing")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onBlur(name: string)
    log = `${log}blur:${name};`
  view
    column width=480 height=400
      row role="tablist" aria-label="Views" focusout=onOut
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onFocus(t) blur=onBlur(t)
      button "Missing" retainFocus=true press=useMissing testId="use-missing"
"#;
    let mut blur_c = boot(FOCUSOUT_HAPTIC);
    assert!(blur_c.set_focus(Some(id(&blur_c, "b")), 0.).is_none());
    assert!(blur_c.advance(20.).is_none());
    blur_c.run_commands(|| ());
    assert_eq!(blur_c.focus(), None, "log={}", log(&blur_c));
    assert_eq!(log(&blur_c), "focus:b;focus:c;blur:c;");

    let mut focus_missing = boot(FOCUSOUT_HAPTIC);
    focus_missing
        .tap(id(&focus_missing, "use-missing"))
        .unwrap();
    assert!(focus_missing
        .set_focus(Some(id(&focus_missing, "b")), 0.)
        .is_none());
    assert!(focus_missing.advance(20.).is_none());
    focus_missing.run_commands(|| ());
    assert_eq!(
        focus_missing.focus(),
        Some(id(&focus_missing, "c")),
        "log={}",
        log(&focus_missing)
    );

    const SAVE_CANCEL: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state log = ""
  task dropB mount
    after(10, doDrop)
  task later mount
    after(20, doLater)
  action doDrop
    tabs = tabs.filter(t => t != "b")
    saveFile("out", text="hi", suggestedName="")
  action onCancel
    log = `${log}cancel;`
    haptic("impact-light")
  action doLater
    focus("missing")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  view
    column width=480 height=400
      input id="out" testId="out" display="none" cancel=onCancel
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onFocus(t)
"#;
    let mut save_p = boot(SAVE_CANCEL);
    assert!(save_p.set_focus(Some(id(&save_p, "b")), 0.).is_none());
    assert!(save_p.advance(20.).is_none());
    save_p.run_commands(|| ());
    save_p.run_commands(|| ());
    assert!(log(&save_p).contains("cancel;"), "{}", log(&save_p));
    assert_eq!(
        save_p.focus(),
        Some(id(&save_p, "c")),
        "saveFile->cancel batch must not swallow intervening focus(\"missing\"): {}",
        log(&save_p)
    );
}

#[test]
fn top_layer_dialog_under_hidden_ancestor_recovers_focus() {
    // The modal escapes the inert page. ArrowRight must reach B
    // before deleting it moves focus to its surviving neighbour C.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  action dropB
    tabs = tabs.filter(t => t != "b")
  view
    column width=480 height=400
      button "Open" id="open" testId="open" commandfor="dlg" command="show-modal" width=100 height=40
      column testId="outer" visibility="hidden" inert=true
        dialog id="dlg" testId="dlg" popover="auto" visibility="visible" aria-label="Tabs" width=300 height=160
          row role="tablist" aria-label="Dlg tabs"
            for t in tabs key=t
              button t id=t role="tab" testId=t press=dropB width=80 height=40
"#;
    let mut p = boot(SOURCE);
    p.tap(id(&p, "open")).unwrap();
    p.run_commands(|| ());
    assert!(p.top_open());
    let outer = id(&p, "outer");
    p.brush
        .placements
        .insert(outer, crate::placement::Placement::Hidden);
    assert_eq!(p.focus(), Some(id(&p, "a")));
    p.key_down("ArrowRight", 1.);
    assert_eq!(p.focus(), Some(id(&p, "b")));
    p.key_down(" ", 2.);
    p.run_commands(|| ());
    let c = id(&p, "c");
    assert_eq!(p.host.route_visibility(c), (false, false));
    assert_eq!(p.focus(), Some(c), "the remaining tab must receive focus");
}

use super::super::pump::held_work_tests::Held as HeldRequests;

fn ok_response() -> exact_runner::Outcome {
    exact_runner::Outcome::Response(exact_runner::Response {
        status: 200,
        headers: vec![],
        body: vec![],
    })
}

fn boot_held(source: &str) -> Presenter<HeldRequests> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        HeldRequests::default(),
        (480., 600.),
        1.,
        PathBuf::new(),
        PainterChoice::Cpu,
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.host.activate_data().unwrap();
    p.serve_overlays();
    p.frame();
    p
}

#[test]
fn fulfill_all_delivers_all_completions_across_role_removal() {
    // Round 5 A1 + B1: passing two completions to Host::fulfill_all where the first removes the
    // focused tab must still deliver the second completion in order instead of dropping it.
    const SOURCE: &str = r#"component App
  mutation first as shape bool
  mutation second as shape bool
  action start
    send first = run(1)
    send second = run(2)
  derive dropB = match first { case some(_) => true, case none => false }
  derive secondDone = match second { case some(_) => true, case none => false }
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        button "a" id="a" role="tab" testId="a"
        if not dropB
          button "b" id="b" role="tab" testId="b"
        button "c" id="c" role="tab" testId="c"
      button "Start" testId="start" retainFocus=true press=start
      if secondDone
        text "done" testId="done"
"#;
    let mut p = boot_held(SOURCE);
    let view = |p: &Presenter<HeldRequests>, name: &str| {
        let k = p.host.kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    assert!(p.set_focus(Some(view(&p, "b")), 0.).is_none());
    p.tap(view(&p, "start")).unwrap();
    let pending = p.host.runner().pending();
    assert_eq!(pending.len(), 2, "{pending:?}");
    let t1 = pending.iter().find(|(n, _)| n == "first").unwrap().1;
    let t2 = pending.iter().find(|(n, _)| n == "second").unwrap().1;
    let err = p.host.fulfill_all(
        vec![(t1, ok_response(), None), (t2, ok_response(), None)],
        1.,
    );
    assert!(err.is_none(), "{err:?}");
    assert!(p.after_commit().is_none());
    assert!(
        p.host.runner().pending().is_empty(),
        "second completion must not be dropped: {:?}",
        p.host.runner().pending()
    );
    assert!(
        !p.host.kernel().find_by_test_id("done").is_empty(),
        "second completion must commit"
    );
    assert_eq!(p.focus(), Some(view(&p, "c")));
}

#[test]
fn animation_frame_runs_frame_task_once_when_it_removes_focused_tab() {
    // Round 5 A2 + B2: a single animation_frame(8) must run an every(frame) task once even when
    // that task removes the focused tab, and resume remaining tasks in a multi-task frame once.
    const SINGLE: &str = r#"component App
  state tabs = ["a", "b", "c", "d"]
  state ticks = 0
  action tick
    ticks = ticks + 1
    tabs = tabs.filter(t => t != "b")
  task onFrame mount
    every(frame, tick)
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t
"#;
    let mut p = boot(SINGLE);
    assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
    assert!(p.animation_frame(8.).is_none());
    assert_eq!(p.host.runner().slot("ticks"), Some(&Value::Number(1.)));
    assert_eq!(p.focus(), Some(id(&p, "c")));

    const TWO_TASKS: &str = r#"component App
  state tabs = ["a", "b", "c", "d"]
  state disableC = false
  state t1 = 0
  state t2 = 0
  state log = ""
  action first
    t1 = t1 + 1
    tabs = tabs.filter(t => t != "b")
  action second
    t2 = t2 + 1
    disableC = true
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onBlur(name: string)
    log = `${log}blur:${name};`
  task f1 mount
    every(frame, first)
  task f2 mount
    every(frame, second)
  view
    column width=480 height=400
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t disabled=(disableC && t == "c") focus=onFocus(t) blur=onBlur(t)
"#;
    let mut p2 = boot(TWO_TASKS);
    assert!(p2.set_focus(Some(id(&p2, "b")), 0.).is_none());
    assert!(p2.animation_frame(8.).is_none());
    assert_eq!(p2.host.runner().slot("t1"), Some(&Value::Number(1.)));
    assert_eq!(p2.host.runner().slot("t2"), Some(&Value::Number(1.)));
    assert_eq!(log(&p2), "focus:b;focus:c;blur:c;");
    assert_eq!(p2.focus(), None);
}

#[test]
fn clock_until_request_stops_when_recovered_focus_or_focusout_sends_request() {
    // Round 5 A3 + B4: clock_until_request(50) must stop at 10 ms when either the recovered tab's
    // focus handler or focusout issues a request, before the 20 ms timer can supersede it.
    const SOURCE: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state mode = "focus"
  state ran20 = false
  mutation save as shape bool
  task dropB mount
    after(10, doDrop)
  task later mount
    after(20, doLater)
  action useFocusout
    mode = "focusout"
  action doDrop
    tabs = tabs.filter(t => t != "b")
  action onFocus(name: string)
    if mode == "focus" && name == "c"
      send save = keep("from-focus")
  action onOut
    if mode == "focusout"
      send save = keep("from-focusout")
  action doLater
    ran20 = true
    send save = keep("from-20ms")
  view
    column width=480 height=400
      row role="tablist" aria-label="Views" focusout=onOut
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onFocus(t)
      button "Out" testId="out" retainFocus=true press=useFocusout
"#;
    for focusout in [false, true] {
        let mut p = boot_held(SOURCE);
        let view = |p: &Presenter<HeldRequests>, name: &str| {
            let k = p.host.kernel();
            k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
        };
        if focusout {
            p.tap(view(&p, "out")).unwrap();
        }
        assert!(p.set_focus(Some(view(&p, "b")), 0.).is_none());
        let (landed, err) = p.clock_until_request(50.);
        assert!(err.is_none(), "{err:?}");
        assert_eq!(landed, 10., "focusout={focusout}");
        assert_eq!(
            p.host.runner().slot("ran20"),
            Some(&Value::Bool(false)),
            "20 ms timer must not supersede the 10 ms focus request (focusout={focusout})"
        );
        assert_eq!(p.host.runner().pending().len(), 1, "focusout={focusout}");
        assert_eq!(p.focus(), Some(view(&p, "c")));
    }
}

#[test]
fn overdue_timer_removal_and_haptic_finish_before_later_timers_and_waiting_key() {
    // Round 5 A4 + A5: B removed at 10 ms (with or without haptic) and C disabled at 20 ms must
    // produce focus B -> focus C -> blur C (-> key) and empty focus across stepped clock, jumped
    // clock/advance, and a keyboard event delivered at 20 ms.
    const BASE: &str = r#"component App
  state tabs = ["a", "b", "c", "d"]
  state disableC = false
  state log = ""
  task dropB mount
    after(10, doDrop)
  task disable mount
    after(20, doDisable)
  action doDrop
    tabs = tabs.filter(t => t != "b")
  action doDisable
    disableC = true
  action onFocus(name: string)
    log = `${log}focus:${name};`
  action onBlur(name: string)
    log = `${log}blur:${name};`
  action onKey(k: string)
    log = `${log}key:${k};`
  view
    column width=480 height=400 key=onKey
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t disabled=(disableC && t == "c") focus=onFocus(t) blur=onBlur(t)
"#;
    let with_haptic = BASE.replace(
        "tabs = tabs.filter(t => t != \"b\")",
        "tabs = tabs.filter(t => t != \"b\")\n    haptic(\"impact-light\")",
    );
    for (label, src) in [("plain", BASE), ("haptic", with_haptic.as_str())] {
        let mut stepped = boot(src);
        assert!(stepped.set_focus(Some(id(&stepped, "b")), 0.).is_none());
        assert!(stepped.clock(10.).1.is_none());
        stepped.run_commands(|| ());
        assert!(stepped.clock(20.).1.is_none());
        stepped.run_commands(|| ());
        assert_eq!(stepped.focus(), None, "{label}");
        assert_eq!(log(&stepped), "focus:b;focus:c;blur:c;", "{label}");

        let mut jumped_clock = boot(src);
        assert!(jumped_clock
            .set_focus(Some(id(&jumped_clock, "b")), 0.)
            .is_none());
        assert!(jumped_clock.clock(20.).1.is_none());
        jumped_clock.run_commands(|| ());
        assert_eq!(
            jumped_clock.focus(),
            None,
            "clock(20) {label}: {}",
            log(&jumped_clock)
        );
        assert_eq!(
            log(&jumped_clock),
            "focus:b;focus:c;blur:c;",
            "clock(20) {label}"
        );

        let mut jumped_adv = boot(src);
        assert!(jumped_adv
            .set_focus(Some(id(&jumped_adv, "b")), 0.)
            .is_none());
        assert!(jumped_adv.advance(20.).is_none());
        jumped_adv.run_commands(|| ());
        assert_eq!(
            jumped_adv.focus(),
            None,
            "advance(20) {label}: {}",
            log(&jumped_adv)
        );
        assert_eq!(
            log(&jumped_adv),
            "focus:b;focus:c;blur:c;",
            "advance(20) {label}"
        );

        let mut waiting_key = boot(src);
        assert!(waiting_key
            .set_focus(Some(id(&waiting_key, "b")), 0.)
            .is_none());
        waiting_key.key_down("x", 20.);
        waiting_key.run_commands(|| ());
        assert_eq!(
            waiting_key.focus(),
            None,
            "key(20) {label}: {}",
            log(&waiting_key)
        );
        assert_eq!(
            log(&waiting_key),
            "focus:b;focus:c;blur:c;key:x;",
            "key(20) {label}"
        );
    }
}

#[test]
fn multi_event_control_and_focus_commit_track_later_event_command_batches() {
    // Round 5 B3: checkbox/radio/select input= removes tab B and change= issues focus/blur/modal;
    // dirty text field change= removes tab B while blur= issues focus/blur/modal. Recovery must
    // track the later event's batch without prematurely focusing C.
    const CONTROLS: &str = r#"component App
  state tabs = ["a", "b", "c"]
  state mode = "focus-other"
  state checked = false
  state radio = "one"
  state sel = "one"
  state ed = ""
  state log = ""
  action setMode(m: string)
    mode = m
  action onInputBool(v: bool)
    checked = v
    tabs = tabs.filter(t => t != "b")
  action onInputStr(v: string)
    sel = v
    tabs = tabs.filter(t => t != "b")
  action onRadioInput(v: string)
    radio = v
    tabs = tabs.filter(t => t != "b")
  action onEdChange(v: string)
    ed = v
    tabs = tabs.filter(t => t != "b")
  action onLaterBool(v: bool)
    onLater()
  action onLaterStr(v: string)
    onLater()
  action onLater
    if mode == "focus-other"
      focus("other")
    else if mode == "focus-missing"
      focus("missing")
    else if mode == "blur-b"
      blur("b")
    else if mode == "modal"
      showModal("dlg")
  action onFocus(name: string)
    log = `${log}focus:${name};`
  view
    column width=480 height=600
      row role="tablist" aria-label="Views"
        for t in tabs key=t
          button t id=t role="tab" testId=t focus=onFocus(t)
      input type="checkbox" id="cb" testId="cb" checked=checked input=onInputBool change=onLaterBool
      input type="radio" name="g" value="one" checked=(radio == "one") testId="r1"
      input type="radio" name="g" value="two" checked=(radio == "two") testId="r2" input=onRadioInput change=onLaterStr
      select id="sel" testId="sel" value=sel input=onInputStr change=onLaterStr
        option "One" value="one"
        option "Two" value="two"
      input id="ed" testId="ed" value=ed change=onEdChange blur=onLater
      column focusout=onLater
        input id="ed2" testId="ed2" value=ed change=onEdChange
      button "Other" id="other" testId="other" focus=onFocus("other")
      dialog id="dlg" testId="dlg" aria-label="Dialog"
        button "Confirm" id="confirm" testId="confirm" autofocus=true commandfor="dlg" command="close"
      for m in ["focus-other", "focus-missing", "blur-b", "modal"] key=m
        button m testId=`m-${m}` retainFocus=true press=setMode(m)
"#;
    for kind in [
        "checkbox",
        "radio",
        "select",
        "dirty-field",
        "dirty-field-focusout",
    ] {
        for mode in ["focus-other", "focus-missing", "blur-b", "modal"] {
            let mut p = boot(CONTROLS);
            p.tap(id(&p, &format!("m-{mode}"))).unwrap();
            if kind == "dirty-field" || kind == "dirty-field-focusout" {
                let ed = id(&p, if kind == "dirty-field" { "ed" } else { "ed2" });
                p.type_text(ed, "hi").unwrap();
                assert!(p.set_focus(Some(id(&p, "b")), 2.).is_none());
            } else {
                assert!(p.set_focus(Some(id(&p, "b")), 0.).is_none());
                match kind {
                    "checkbox" => assert!(p.toggle_control(id(&p, "cb"), 1.)),
                    "radio" => p.check_radio(id(&p, "r2"), 1.),
                    "select" => {
                        p.set_control_value(id(&p, "sel"), "two").unwrap();
                    }
                    _ => unreachable!(),
                }
            }
            p.run_commands(|| ());
            assert!(
                !log(&p).contains("focus:c;"),
                "{kind} {mode} must not prematurely focus C: {}",
                log(&p)
            );
            let expected = match mode {
                "focus-other" => Some(id(&p, "other")),
                "focus-missing" | "blur-b" => None,
                "modal" => Some(id(&p, "confirm")),
                _ => unreachable!(),
            };
            assert_eq!(p.focus(), expected, "{kind} {mode}: {}", log(&p));
        }
    }
}
