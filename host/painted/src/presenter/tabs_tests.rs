use super::*;
use exact_runner::Value;

const APP: &str = r#"component App
  state presses = 0
  action press
    presses = presses + 1
  view
    column width=480 height=400
      button "Before" testId="before"
      row role="tablist" aria-label="Views" testId="tabs"
        button "One" role="tab" aria-selected="true" press=press testId="one"
        button "Two" role="tab" press=press testId="two"
        button "Three" role="tab" press=press testId="three"
      button "After" testId="after"
"#;

fn boot(source: &str) -> Presenter<()> {
    let (mut p, error) = Presenter::boot_with(
        &crate::test_plan(source),
        (),
        (480., 400.),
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

fn focus(p: &mut Presenter<()>, name: &str) {
    assert!(p.set_focus(Some(id(p, name)), 0.).is_none());
    assert_eq!(p.focus, Some(id(p, name)));
}

fn keys(p: &mut Presenter<()>, steps: &[(&str, &str)]) {
    for (key, next) in steps {
        p.key_down(key, 0.);
        p.run_commands(|| ());
        assert_eq!(p.focus, Some(id(p, next)), "{key}: expected {next}");
    }
}

fn arrows(source: &str, forward: &str, backward: &str, other: &str) {
    let mut p = boot(source);
    focus(&mut p, "one");
    keys(
        &mut p,
        &[
            (other, "one"),
            (forward, "two"),
            (forward, "three"),
            ("End", "three"),
            ("Home", "one"),
            (backward, "three"),
            (forward, "one"),
        ],
    );
    assert_eq!(p.host.runner().slot("presses"), Some(&Value::Number(0.)));
    keys(&mut p, &[("Enter", "one"), (" ", "one")]);
    assert_eq!(p.host.runner().slot("presses"), Some(&Value::Number(2.)));
}

#[test]
fn horizontal_tabs_rove_without_pressing() {
    arrows(APP, "ArrowRight", "ArrowLeft", "ArrowDown");
}

#[test]
fn vertical_tabs_rove_without_pressing() {
    arrows(
        &APP.replace("row role=", "column aria-orientation=\"vertical\" role="),
        "ArrowDown",
        "ArrowUp",
        "ArrowRight",
    );
}

#[test]
fn horizontal_tabs_follow_inherited_rtl_direction() {
    arrows(
        &APP.replace("column width=", "column direction=\"rtl\" width="),
        "ArrowLeft",
        "ArrowRight",
        "ArrowDown",
    );
}

#[test]
fn tab_navigation_skips_unavailable_members_and_falls_back_without_a_selection() {
    for unavailable in [
        "disabled=true",
        "aria-disabled=true",
        "display=\"none\"",
        "visibility=\"hidden\"",
        "inert=true",
    ] {
        let source = APP.replace("testId=\"one\"", &format!("testId=\"one\" {unavailable}"));
        let mut p = boot(&source);
        keys(
            &mut p,
            &[("Tab", "before"), ("Tab", "two"), ("Tab", "after")],
        );
        focus(&mut p, "two");
        keys(
            &mut p,
            &[
                ("End", "three"),
                ("ArrowRight", "two"),
                ("ArrowLeft", "three"),
                ("Home", "two"),
            ],
        );
    }
    let mut p = boot(&APP.replace("aria-selected=\"true\"", ""));
    keys(
        &mut p,
        &[("Tab", "before"), ("Tab", "one"), ("Tab", "after")],
    );
    let source = APP
        .replace("aria-selected=\"true\"", "")
        .replace("testId=\"two\"", "testId=\"two\" aria-selected=true");
    let mut p = boot(&source);
    keys(
        &mut p,
        &[("Tab", "before"), ("Tab", "two"), ("Tab", "after")],
    );
}

#[test]
fn tabs_under_wrappers_belong_to_their_nearest_tablist() {
    let source = APP.replace(
        "        button \"Two\" role=\"tab\" press=press testId=\"two\"",
        r#"        column
          button "Two" role="tab" press=press testId="two"
          row role="tablist"
            button "Inner one" role="tab" testId="inner-one"
            button "Inner two" role="tab" testId="inner-two""#,
    );
    let mut p = boot(&source);
    focus(&mut p, "one");
    keys(
        &mut p,
        &[
            ("ArrowRight", "two"),
            ("ArrowRight", "three"),
            ("ArrowRight", "one"),
        ],
    );
    focus(&mut p, "inner-one");
    keys(
        &mut p,
        &[("ArrowRight", "inner-two"), ("ArrowRight", "inner-one")],
    );
}

#[test]
fn authored_key_handlers_can_prevent_or_redirect_tab_navigation() {
    let source = APP
        .replace(
            "  action press",
            r#"  action intercept(k: string)
    if k == "ArrowRight"
      preventDefault()
    if k == "End"
      focus("after")
  action press"#,
        )
        .replace("testId=\"tabs\"", "testId=\"tabs\" key=intercept")
        .replace("testId=\"after\"", "testId=\"after\" id=\"after\"");
    let mut p = boot(&source);
    focus(&mut p, "one");
    keys(
        &mut p,
        &[
            ("ArrowRight", "one"),
            ("ArrowLeft", "three"),
            ("End", "after"),
        ],
    );
    assert_eq!(p.host.runner().slot("presses"), Some(&Value::Number(0.)));
}

#[test]
fn a_tablist_has_one_stop_and_tab_leaves_the_roved_tab() {
    let mut p = boot(APP);
    keys(
        &mut p,
        &[
            ("Tab", "before"),
            ("Tab", "one"),
            ("Tab", "after"),
            ("Tab", "before"),
            ("Tab", "one"),
            ("ArrowRight", "two"),
            ("Tab", "after"),
        ],
    );
    p.hardware_key("ShiftLeft", "Shift", true, false);
    keys(
        &mut p,
        &[("Tab", "one"), ("ArrowRight", "two"), ("Tab", "before")],
    );
    p.hardware_key("ShiftLeft", "Shift", false, false);
}

#[test]
fn negative_tabindex_excludes_tab_entry_but_not_arrow_navigation() {
    for selected in ["aria-selected=\"true\"", ""] {
        let source = APP
            .replace("aria-selected=\"true\"", selected)
            .replace("testId=\"one\"", "testId=\"one\" tabindex=-1");
        let mut p = boot(&source);
        keys(
            &mut p,
            &[("Tab", "before"), ("Tab", "two"), ("Tab", "after")],
        );
        p.hold_modifier("ShiftLeft", true);
        keys(&mut p, &[("Tab", "two"), ("Tab", "before")]);
        p.hold_modifier("ShiftLeft", false);
        keys(
            &mut p,
            &[
                ("Tab", "two"),
                ("ArrowLeft", "one"),
                ("ArrowLeft", "three"),
                ("Home", "one"),
                ("Tab", "after"),
            ],
        );
        p.hold_modifier("ShiftLeft", true);
        keys(
            &mut p,
            &[("Tab", "two"), ("ArrowLeft", "one"), ("Tab", "before")],
        );
        p.hold_modifier("ShiftLeft", false);
        assert_eq!(p.host.runner().slot("presses"), Some(&Value::Number(0.)));
    }
    let mut p = boot(&APP.replace("role=\"tab\"", "role=\"tab\" tabindex=-1"));
    keys(&mut p, &[("Tab", "before"), ("Tab", "after")]);
    focus(&mut p, "one");
    keys(
        &mut p,
        &[("ArrowRight", "two"), ("End", "three"), ("Tab", "after")],
    );
    focus(&mut p, "two");
    p.hold_modifier("ShiftLeft", true);
    keys(&mut p, &[("Home", "one"), ("Tab", "before")]);
    p.hold_modifier("ShiftLeft", false);
}

#[test]
fn tab_leaves_a_focused_aria_disabled_tab_in_either_direction() {
    for tabindex in ["", "tabindex=-1"] {
        let source = APP.replace(
            "testId=\"two\"",
            &format!("testId=\"two\" aria-disabled=true {tabindex}"),
        );
        let mut p = boot(&source);
        focus(&mut p, "two");
        keys(&mut p, &[("Tab", "after")]);
        focus(&mut p, "two");
        p.hold_modifier("ShiftLeft", true);
        keys(&mut p, &[("Tab", "before")]);
        p.hold_modifier("ShiftLeft", false);
        keys(
            &mut p,
            &[
                ("Tab", "one"),
                ("ArrowRight", "three"),
                ("ArrowLeft", "one"),
            ],
        );
        focus(&mut p, "two");
        keys(&mut p, &[("ArrowRight", "three")]);
        assert_eq!(p.host.runner().slot("presses"), Some(&Value::Number(0.)));
    }
}

#[test]
fn modified_navigation_keys_do_not_rove_tabs() {
    for vertical in [false, true] {
        let source = if vertical {
            APP.replace("row role=", "column aria-orientation=\"vertical\" role=")
        } else {
            APP.to_string()
        };
        let mut p = boot(&source);
        focus(&mut p, "two");
        for modifier in ["ControlLeft", "AltLeft", "MetaLeft"] {
            p.hold_modifier(modifier, true);
            keys(
                &mut p,
                &[
                    ("ArrowLeft", "two"),
                    ("ArrowRight", "two"),
                    ("ArrowUp", "two"),
                    ("ArrowDown", "two"),
                    ("Home", "two"),
                    ("End", "two"),
                ],
            );
            p.hold_modifier(modifier, false);
        }
        keys(&mut p, &[("Home", "one"), ("End", "three")]);
        assert_eq!(p.host.runner().slot("presses"), Some(&Value::Number(0.)));
    }
}

#[test]
fn a_modal_tablist_reports_its_tabs_and_takes_their_keys() {
    const SOURCE: &str = r#"component App
  view
    column width=480 height=400
      row role="tablist" aria-label="Page views"
        button "P one" role="tab"
        button "P two" role="tab"
      button "Open" testId="open" commandfor="box" command="show-modal"
      dialog id="box" width=280
        row role="tablist" aria-label="Views"
          button "One" role="tab" aria-selected="true" autofocus=true testId="one"
          button "Two" role="tab" testId="two"
        button "Close" testId="close" commandfor="box" command="close"
"#;
    let mut p = boot(SOURCE);
    let sets = |p: &mut Presenter<()>| {
        p.access_tree()
            .0
            .into_iter()
            .filter(|n| matches!(n.role, access::role::TABLIST | access::role::TAB))
            .map(|n| (n.name, n.set))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sets(&mut p),
        [
            ("Page views".into(), (0, 2)),
            ("P one".into(), (1, 2)),
            ("P two".into(), (2, 2))
        ]
    );
    p.tap(id(&p, "open")).unwrap();
    p.run_commands(|| ());
    p.frame();
    assert_eq!(
        sets(&mut p),
        [
            ("Views".into(), (0, 2)),
            ("One".into(), (1, 2)),
            ("Two".into(), (2, 2))
        ]
    );
    keys(
        &mut p,
        &[("ArrowRight", "two"), ("Tab", "close"), ("Tab", "one")],
    );
}

/// Home and End go to the first and last tab this host can focus by key
/// (LLP 1166.000 D1), which the kernel's eligibility cannot tell: a tab with
/// no box is focused by an action and passed over by the keys. From the
/// first such tab Home reaches the second; from the last, End the one before.
#[test]
fn home_and_end_pass_a_tab_this_host_cannot_focus_by_key() {
    let zero =
        "width=0 height=0 min-width=0 min-height=0 padding=0 border-width=0 overflow=\"hidden\"";
    let source = APP
        .replace("testId=\"one\"", &format!("testId=\"one\" {zero}"))
        .replace("testId=\"three\"", &format!("testId=\"three\" {zero}"));
    let mut p = boot(&source);
    let boxed = p.shown_boxes();
    assert!(!boxed.contains(&id(&p, "one")) && !boxed.contains(&id(&p, "three")));
    assert!(boxed.contains(&id(&p, "two")));
    focus(&mut p, "one");
    keys(&mut p, &[("Home", "two"), ("Home", "two")]);
    focus(&mut p, "three");
    keys(&mut p, &[("End", "two"), ("End", "two")]);
    assert_eq!(p.host.runner().slot("presses"), Some(&Value::Number(0.)));
}

fn guide_toolbar_source() -> &'static str {
    include_str!("../../../../docs/contract-for-agents.md")
        .split_once("# A hand-painted group\n")
        .expect("guide heading")
        .1
        .split_once("```contract\n")
        .expect("contract fence")
        .1
        .split_once("\n```")
        .expect("closing fence")
        .0
}

fn boot_as(plan: &[u8], size: (f32, f32), platform: exact_runner::page::Platform) -> Presenter<()> {
    let (mut p, error) = exact_runner::time::launching_with(
        exact_runner::time::Launch {
            platform: Some(platform),
            ..exact_runner::time::Launch::NONE
        },
        || Presenter::boot_with(plan, (), size, 1., PathBuf::new(), PainterChoice::Cpu),
    )
    .unwrap();
    assert!(error.is_none(), "{error:?}");
    p.serve_overlays();
    p.frame();
    p
}

/// Hand-painted composite group (#3271): drives the exact `Toolbar` example
/// from `docs/contract-for-agents.md` on the shared painted presenter for
/// roving `tabindex`, `exactPage().dir` RTL mirroring, multi-instance ID
/// isolation, `android` roving `tabindex` vs `tvos` all-stops `tabindex`, focused and unfocused
/// removal, wrapper-box `key=` Tab stop, and unprojected `toolbarPlacement`.
#[test]
fn hand_painted_toolbar_guide_example_roves_mirrors_rtl_and_recovers_focus() {
    use exact_runner::page::Platform;
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let toolbar = guide_toolbar_source();
    let dir = TempDir(std::env::temp_dir().join(format!(
        "exact-painted-toolbar-guide-{}",
        std::process::id()
    )));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(dir.0.join("strings")).unwrap();
    std::fs::write(dir.0.join("strings/en.json"), r#"{"ok":"ok"}"#).unwrap();
    std::fs::write(dir.0.join("strings/ar.json"), r#"{"ok":"حسنا"}"#).unwrap();
    std::fs::write(
        dir.0.join("app.json"),
        r#"{"name":"ToolbarGuide","lang":"en","strings":{"base":"en"},"app":{"id":"test.toolbar.guide","name":"ToolbarGuide"}}"#,
    )
    .unwrap();
    let host = format!(
        "component Host\n  action rtl\n    setLocale(\"ar\")\n  action ltr\n    setLocale(\"en\")\n  view\n    column width=480 height=600\n      button \"RTL\" testId=\"rtl\" press=rtl\n      button \"LTR\" testId=\"ltr\" press=ltr\n      App()\n      Toolbar(prefix=\"more\")\n\n{toolbar}\n"
    );
    let entry = dir.0.join("app.contract");
    std::fs::write(&entry, &host).unwrap();
    let plan = contract::compile_path_source(&entry, &host)
        .unwrap()
        .encode();
    let mut p = boot_as(&plan, (480., 600.), Platform::Linux);

    // Forward Tab enters at tools-Cut (skipping toolbar wrapper), ArrowRight skips tools-Off,
    // Tab leaves to tools-out, and both Shift+Tab and forward Tab re-enter at tools-Copy.
    focus(&mut p, "tools-prev");
    keys(
        &mut p,
        &[
            ("Tab", "tools-Cut"),
            ("ArrowRight", "tools-Copy"),
            ("Tab", "tools-out"),
        ],
    );
    p.hold_modifier("ShiftLeft", true);
    keys(&mut p, &[("Tab", "tools-Copy")]);
    p.hold_modifier("ShiftLeft", false);
    focus(&mut p, "tools-prev");
    keys(
        &mut p,
        &[
            ("Tab", "tools-Copy"),
            ("Home", "tools-Cut"),
            ("End", "tools-Pin"),
        ],
    );

    // Switching the page's resolved locale to Arabic flips exactPage().dir to "rtl".
    p.tap(id(&p, "rtl")).unwrap();
    p.run_commands(|| ());
    p.frame();
    focus(&mut p, "tools-Cut");
    keys(
        &mut p,
        &[("ArrowLeft", "tools-Copy"), ("ArrowRight", "tools-Cut")],
    );
    p.tap(id(&p, "ltr")).unwrap();
    p.run_commands(|| ());
    p.frame();

    // Second mounted instance ("more") keeps focus and removal recovery inside its own IDs
    // while the first instance's ("tools") buttons are still mounted.
    focus(&mut p, "more-prev");
    keys(
        &mut p,
        &[
            ("Tab", "more-Cut"),
            ("ArrowRight", "more-Copy"),
            (" ", "more-Pin"),
            (" ", "more-Cut"),
            (" ", "more-out"),
        ],
    );

    // Removing the focused member in the first instance focuses Pin, then Cut, then tools-out.
    focus(&mut p, "tools-Cut");
    keys(
        &mut p,
        &[
            ("ArrowRight", "tools-Copy"),
            (" ", "tools-Pin"),
            (" ", "tools-Cut"),
            (" ", "tools-out"),
        ],
    );

    // On android, arrows reach key=, so the toolbar keeps one roving Tab stop.
    {
        let mut pa = boot_as(&plan, (480., 600.), Platform::Android);
        for (name, expected) in [
            ("tools-Cut", Some(0)),
            ("tools-Off", Some(-1)),
            ("tools-Copy", Some(-1)),
            ("tools-Pin", Some(-1)),
        ] {
            let tab_index = pa
                .host
                .kernel()
                .node(id(&pa, name))
                .and_then(|n| n.props.get(PropId::TabIndex).and_then(|v| v.as_int()));
            assert_eq!(tab_index, expected, "Android {name} tabindex");
        }
        focus(&mut pa, "tools-prev");
        keys(
            &mut pa,
            &[
                ("Tab", "tools-Cut"),
                ("ArrowRight", "tools-Copy"),
                ("Tab", "tools-out"),
            ],
        );
    }

    // On tvos, enabled members keep tabindex=0 (disabled Off stays -1) so focus
    // reaches every enabled control without arrow keys.
    {
        let mut pp = boot_as(&plan, (480., 600.), Platform::Tvos);
        for (name, expected) in [
            ("tools-Cut", Some(0)),
            ("tools-Off", Some(-1)),
            ("tools-Copy", Some(0)),
            ("tools-Pin", Some(0)),
        ] {
            let tab_index = pp
                .host
                .kernel()
                .node(id(&pp, name))
                .and_then(|n| n.props.get(PropId::TabIndex).and_then(|v| v.as_int()));
            assert_eq!(tab_index, expected, "Tvos {name} tabindex");
        }
        focus(&mut pp, "tools-prev");
        keys(
            &mut pp,
            &[
                ("Tab", "tools-Cut"),
                ("Tab", "tools-Copy"),
                ("Tab", "tools-Pin"),
                ("Tab", "tools-out"),
            ],
        );
    }

    // Removing the remembered stop while focus is elsewhere updates the stop without stealing focus.
    let unfocused = toolbar.replace(
        "      button \"Out\" id=`${prefix}-out` testId=`${prefix}-out`",
        "      button \"Out\" id=`${prefix}-out` testId=`${prefix}-out`\n      button \"Drop\" testId=\"drop\" retainFocus=true press=rm(\"Copy\")",
    );
    let mut p2 = boot_as(
        &crate::test_plan(&unfocused.replace("    column\n", "    column width=480 height=400\n")),
        (480., 400.),
        Platform::Linux,
    );
    focus(&mut p2, "tools-prev");
    keys(
        &mut p2,
        &[
            ("Tab", "tools-Cut"),
            ("ArrowRight", "tools-Copy"),
            ("Tab", "tools-out"),
        ],
    );
    p2.tap(id(&p2, "drop")).unwrap();
    p2.run_commands(|| ());
    p2.frame();
    assert_eq!(p2.focus, Some(id(&p2, "tools-out")));
    p2.hold_modifier("ShiftLeft", true);
    keys(&mut p2, &[("Tab", "tools-Pin")]);
    p2.hold_modifier("ShiftLeft", false);

    // Putting key= on the toolbar wrapper instead of member buttons makes the wrapper a Tab stop.
    let wrapped = toolbar
        .replace("    column\n", "    column width=480 height=400\n")
        .replace(
            "row role=\"toolbar\" aria-label=\"Tools\"",
            "row role=\"toolbar\" aria-label=\"Tools\" testId=\"bar\" key=keys",
        )
        .replace(" key=keys focus=on(t)", " focus=on(t)");
    let mut p3 = boot_as(&crate::test_plan(&wrapped), (480., 400.), Platform::Linux);
    focus(&mut p3, "tools-prev");
    keys(&mut p3, &[("Tab", "bar")]);

    // Unprojected toolbarPlacement stays authored with no built-in arrow keys on Linux.
    for placement in ["bottom", "window", "keyboard"] {
        let placed = format!(
            "component App\n  view\n    main navigationKey=\"home\"\n      column navigationKey=\"home\" position=\"absolute\" inset=0\n        scroll flex=1 min-height=0\n          box height=800\n        row role=\"toolbar\" toolbarPlacement=\"{placement}\"\n          button \"One\" testId=\"one\"\n          button \"Two\" testId=\"two\"\n"
        );
        let mut p4 = boot_as(&crate::test_plan(&placed), (480., 400.), Platform::Linux);
        focus(&mut p4, "one");
        keys(&mut p4, &[("ArrowRight", "one"), ("Tab", "two")]);
    }
}
