use exact_android::{FixedMeasure, Session};
use exact_engine_api::{SafeAreaInsets, DEFAULT_VIEWPORT};

#[cfg(any(exact_list_reveals, exact_field_commands))]
mod wire;

#[cfg(any(exact_android_canvas, not(exact_list_reveals)))]
const NESTED: &str =
    include_str!("../../../engine/core-engine/tests/fixtures/nested-reveal.contract");
const CHAPTERS: &str = r#"component App:
  state selected = "none"
  action jump:
    selected = "five"
    scrollIntoView("chapters", "five", behavior="smooth")
  action instant:
    scrollIntoView("chapters", "four", block="start", behavior="instant")
  action restore:
    scrollIntoView("chapters", "four", offset=-7)
  action missing:
    scrollIntoView("chapters", "absent")
  view:
    column width=320 height="100%":
      button "Jump" press=jump testId="jump"
      button "Instant" press=instant testId="instant"
      button "Restore" press=restore testId="restore"
      button "Missing" press=missing testId="missing"
      text selected testId="target"
      list id="chapters" virtualized=true estimated-item-height=250 listStyle="none" height=350 testId="chapters":
        for chapter in ["one", "two", "three", "four", "five", "six"] key=chapter:
          column height=250:
            text chapter testId=chapter
"#;

#[cfg(all(exact_native, exact_android_canvas))]
#[test]
fn android_selects_the_presenters_its_actions_use() {
    let browse = r#"component App:
  view:
    column:
      input id="query" aria-label="Search"
      text "scrollIntoView"
      list virtualized=true estimated-item-height=250 height=350:
        for i in range(6) key=i:
          text i.toString()
"#;
    for (app, reveals, fields) in [
        (NESTED, true, false),
        (CHAPTERS, true, false),
        (SEARCH, false, true),
        (browse, false, false),
    ] {
        let plan = contract::compile(app).unwrap();
        assert_eq!(exact_core_link::plan_uses_element_scroll(&plan), reveals);
        assert_eq!(exact_core_link::plan_uses_field_commands(&plan), fields);
        let source = exact_core_link::emit(&plan).unwrap();
        let mask: u32 = source
            .lines()
            .find_map(|line| {
                line.trim()
                    .strip_prefix("property_mask: ")?
                    .strip_suffix(',')?
                    .parse()
                    .ok()
            })
            .unwrap();
        assert_eq!(
            mask & exact_core_plan::HOST_COMMANDS != 0,
            reveals || fields
        );
    }
    let relative = NESTED.replace(
        r#"scrollIntoView("item", block="nearest")"#,
        r#"scrollBy("outer", 0, 16)"#,
    );
    let error = exact_core_link::emit(&contract::compile(&relative).unwrap()).unwrap_err();
    assert!(error.contains("command.scrollBy"), "{error}");
}

fn boot_app(source: &str) -> Result<Session, String> {
    boot_plan(&contract::compile(source).unwrap())
}

fn boot_plan(plan: &exact_plan::Plan) -> Result<Session, String> {
    Session::boot(
        &plan.encode(),
        1,
        DEFAULT_VIEWPORT,
        SafeAreaInsets::default(),
        FixedMeasure,
    )
}

#[cfg(exact_list_reveals)]
fn mount(source: &str) -> (Session, wire::Mirror) {
    let mut session = boot_app(source).unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    (session, scene)
}

#[cfg(all(exact_android_canvas, exact_list_reveals))]
#[test]
fn a_press_reveals_an_offscreen_element_in_a_plain_scroll() {
    let (mut session, mut scene) = mount(NESTED);
    let port = scene.by_test_id("across").unwrap();
    let target = scene.by_test_id("leaf").unwrap();
    assert!(!scene.nodes[&port].windowed);
    let [left, _, width, _] = scene.absolute(port);
    assert!(scene.absolute(target)[0] >= left + width);

    press(&mut session, &scene, "jump");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(
        scene.reveals,
        [
            [target, 0, 0, 10 * 64, 0, 0],
            [port, 0, 0, 5 * 64, 0, 0],
            [target, 1, 1, 2, 0, 0]
        ]
    );
    assert!(session.take_delta().is_none());
}

#[cfg(not(exact_list_reveals))]
#[test]
fn an_unlinked_host_refuses_both_reveals_before_first_paint() {
    for source in [NESTED, CHAPTERS] {
        let message = boot_app(source).err().expect("unlinked reveal");
        assert!(message.contains("exact_list_reveals"), "{message}");
    }
}

#[cfg(any(exact_list_reveals, exact_field_commands))]
fn refuse_delivery(session: &mut Session) {
    let exact_android::flight::FlightState::InFlight {
        flight_seq,
        revision,
        generation,
        ..
    } = session.flight_state()
    else {
        panic!("missing flight")
    };
    assert!(!session.acknowledge_delta(flight_seq + 1, revision, generation));
    assert!(!session.refuse_delta(flight_seq + 1, revision, generation));
    assert!(session.refuse_delta(flight_seq, revision, generation));
}

#[cfg(any(exact_list_reveals, exact_field_commands))]
fn press(session: &mut Session, scene: &wire::Mirror, name: &str) {
    let id = scene.by_test_id(name).unwrap();
    assert!(session.press(scene.revision, id, scene.nodes[&id].generation, 1));
}

#[cfg(exact_list_reveals)]
#[test]
fn each_reveal_names_a_row_in_its_own_frame_even_without_a_scene_change() {
    let (mut session, mut scene) = mount(CHAPTERS);
    assert!(scene.reveals.is_empty());
    let list = scene.by_test_id("chapters").unwrap();
    for (action, key, top, mode) in [
        ("jump", "five", 1000., [1, 0, 3, 1, 0]),
        ("instant", "four", 750., [1, 0, 3, 0, 0]),
        ("restore", "four", 750., [2, (-7f32).to_bits(), 0, 0, 0]),
    ] {
        press(&mut session, &scene, action);
        let frame = scene.apply(
            session
                .take_delta()
                .expect("a reveal must reach the canvas"),
        );
        assert!(session.take_delta().is_none());
        let [[row, rest @ ..]] = scene.reveals.as_slice() else {
            panic!("expected one reveal, got {:?}", scene.reveals);
        };
        assert_eq!(*rest, mode);
        assert!(scene.texts_under(*row).iter().any(|text| text == key));
        assert_eq!(scene.absolute(*row)[1] - scene.absolute(list)[1], top);
        if action == "restore" {
            assert_eq!(frame.encoded, 0, "a mounted row needs only the command");
        }
        assert!(session.acknowledge_in_flight());
        assert!(session.take_delta().is_none());
    }
    press(&mut session, &scene, "missing");
    assert!(session.take_delta().is_none());
    assert!(session.set_dark(true));
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(
        scene.reveals.is_empty(),
        "a theme refresh cannot replay a seek"
    );
}

#[cfg(all(exact_android_canvas, exact_list_reveals))]
#[test]
fn the_canvas_receives_scroll_padding_only_for_aligned_reveals() {
    let source = CHAPTERS.replace("height=350", "height=350 scroll-padding-top=8");
    let plan = contract::compile(&source).unwrap();
    #[cfg(exact_native)]
    exact_core_link::emit(&plan).unwrap();
    let mut session = boot_plan(&plan).unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let list = scene.by_test_id("chapters").unwrap();
    assert!(scene.nodes[&list].windowed);
    press(&mut session, &scene, "instant");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let &[insets, [row, 1, 0, 3, 0, 0]] = scene.reveals.as_slice() else {
        panic!("expected padding before the reveal: {:?}", scene.reveals);
    };
    assert_eq!(insets, [list, 0, 8 * 64, 0, 0, 0]);
    press(&mut session, &scene, "restore");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert_eq!(scene.reveals, [[row, 2, (-7f32).to_bits(), 0, 0, 0]]);
}

#[cfg(exact_list_reveals)]
#[test]
fn the_first_scroll_report_keeps_the_revealed_chapter_at_the_start() {
    for (estimate, chapter) in [
        (144, "five"),
        (120, "three"),
        (120, "five"),
        (120, "nine"),
        (20, "five"),
    ] {
        let source = format!(
            r#"component App:
  state seen = "ready"
  action report(x: number, y: number):
    seen = y.toString()
  action jump:
    scrollIntoView("chapters", "{chapter}", block="start", behavior="smooth")
  view:
    column width=320 height=640:
      button "Jump" press=jump testId="jump"
      text seen testId="seen"
      list id="chapters" virtualized=true initial-item-count=5 estimated-item-height={estimate} scroll=report listStyle="none" height=240 testId="chapters":
        for chapter in ["one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve"] key=chapter:
          column height=120 padding=12:
            text chapter testId=chapter
"#
        );
        let (mut session, mut scene) = mount(&source);
        // Placement measures two 240-point viewports before the first frame.
        // Without it the list opens with the five authored rows.
        let mounted = if cfg!(exact_android_placement) {
            chapter == "three"
        } else {
            chapter != "nine"
        };
        assert_eq!(scene.by_test_id(chapter).is_some(), mounted);
        let list = scene.by_test_id("chapters").unwrap();
        press(&mut session, &scene, "jump");
        scene.apply(&session.take_and_acknowledge_delta().unwrap());
        let [[row, 1, 0, 3, 1, 0]] = scene.reveals.as_slice() else {
            panic!("expected a smooth reveal at the start");
        };
        assert!(scene.texts_under(*row).iter().any(|text| text == chapter));
        let top = scene.absolute(*row)[1] - scene.absolute(list)[1];
        let label = |scene: &wire::Mirror| {
            scene.absolute(scene.by_test_id(chapter).unwrap())[1] - scene.absolute(list)[1]
        };
        assert_eq!(label(&scene), top + 12.);
        assert!(session.scroll(list, f64::from(top), 2));
        while let Some(delta) = session.take_and_acknowledge_delta() {
            scene.apply(&delta);
        }
        assert_eq!(label(&scene), top + 12., "estimate {estimate}");
        assert_eq!(
            scene.nodes[&scene.by_test_id("seen").unwrap()].text,
            top.to_string()
        );
    }
}

#[cfg(exact_list_reveals)]
#[test]
fn a_refused_mounted_row_command_is_not_replayed_on_recovery() {
    let (mut session, mut scene) = mount(CHAPTERS);
    press(&mut session, &scene, "instant");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    press(&mut session, &scene, "restore");
    scene.apply(session.take_delta().unwrap());
    refuse_delivery(&mut session);
    let frame = scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(frame.whole && scene.reveals.is_empty());
}

const SEARCH: &str = r#"component App:
  state query = ""
  state presses = 0
  action edit(value: string):
    query = value
  action search:
    presses = presses + 1
    focus("query")
  action reset:
    blur()
    blur("missing")
    blur("query")
    focus("query")
  view:
    column:
      button "Search" press=search testId="search"
      button "Reset" press=reset testId="reset"
      input id="query" testId="field" value=query input=edit aria-label="Search" height=48
      text presses.toString() testId="count"
"#;

#[test]
fn a_valid_focus_cannot_mask_an_invalid_command_in_the_same_action() {
    let valid = r#"focus("query")"#;
    for command in [
        "focus()",
        r#"blur("query", true)"#,
        r#"focus("query", true)"#,
    ] {
        let source = SEARCH.replacen(valid, &format!("{command}\n    {valid}"), 1);
        let plan = contract::compile(&source).unwrap();
        let check = |error: String| assert!(error.contains("blur()"), "{command}: {error}");
        check(boot_plan(&plan).err().expect("invalid field command"));
        #[cfg(all(exact_native, exact_android_canvas))]
        check(exact_core_link::emit(&plan).unwrap_err());
    }
}

#[cfg(not(exact_field_commands))]
#[test]
fn an_unlinked_host_refuses_field_commands() {
    let error = boot_app(SEARCH).err().expect("no field presenter");
    assert!(error.contains("exact_field_commands"), "{error}");
}

#[cfg(exact_field_commands)]
#[test]
fn field_commands_deliver_only_live_editors_in_order() {
    #[cfg(all(exact_native, exact_android_canvas))]
    exact_core_link::emit(&contract::compile(SEARCH).unwrap()).unwrap();
    let mut session = boot_app(SEARCH).unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let editor = scene.by_test_id("field").unwrap();
    let focus = [editor, 3, 0, 0, 0, 0];
    press(&mut session, &scene, "search");
    scene.apply(session.take_delta().unwrap());
    assert_eq!(scene.nodes[&scene.by_test_id("count").unwrap()].text, "1");
    assert_eq!(scene.reveals, [focus]);
    assert!(session.take_delta().is_none());
    assert!(session.acknowledge_in_flight());
    assert!(session.take_delta().is_none());

    press(&mut session, &scene, "reset");
    let frame = scene.apply(session.take_delta().unwrap());
    assert_eq!(frame.encoded, 0);
    assert_eq!(
        scene.reveals,
        [[0, 4, 0, 0, 0, 0], [editor, 4, 0, 0, 0, 0], focus]
    );
    refuse_delivery(&mut session);
    let frame = scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(frame.whole && scene.reveals.is_empty());
}

#[cfg(all(exact_list_reveals, exact_field_commands))]
#[test]
fn the_new_editor_and_keyed_reveal_share_one_ordered_frame() {
    let mut session = boot_app(
        r#"component App:
  state editing = false
  action jump:
    editing = true
    blur()
    scrollIntoView("chapters", "five", behavior="smooth")
    focus("query")
  view:
    column width=320 height="100%":
      button "Jump" press=jump testId="jump"
      if editing:
        input id="query" aria-label="Search" testId="field" height=48
      list id="chapters" virtualized=true estimated-item-height=250 listStyle="none" height=350:
        for chapter in ["one", "two", "three", "four", "five", "six"] key=chapter:
          column height=250:
            text chapter testId=chapter
"#,
    )
    .unwrap();
    let mut scene = wire::Mirror::default();
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    assert!(scene.by_test_id("field").is_none());
    press(&mut session, &scene, "jump");
    scene.apply(&session.take_and_acknowledge_delta().unwrap());
    let editor = scene.by_test_id("field").unwrap();
    let [blur, reveal, focus] = scene.reveals.as_slice() else {
        panic!("lost command order: {:?}", scene.reveals)
    };
    assert_eq!(*blur, [0, 4, 0, 0, 0, 0]);
    assert_eq!(reveal[1..], [1, 0, 3, 1, 0]);
    assert!(scene
        .texts_under(reveal[0])
        .iter()
        .any(|text| text == "five"));
    assert_eq!(*focus, [editor, 3, 0, 0, 0, 0]);
    assert!(session.take_delta().is_none());
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
const EDITOR: &str = r#"component App:
  state edits = 0
  action edit:
    edits = edits + 1
    showModal("editor")
    focus("query")
  action done:
    close("editor")
    focus("search")
  view:
    column:
      input id="search" aria-label="Search" testId="search" height=48
      button "Edit" press=edit testId="edit"
      text edits.toString() testId="edits"
      dialog id="editor" closedby="any" testId="editor":
        column:
          input id="title" aria-label="Title" testId="title" height=48
          input id="query" aria-label="Query" testId="query" height=48
          button "Done" press=done testId="done"
"#;

/// Apply and acknowledge every frame. Return each focus command with the dialog on top of
/// the host's stack when it arrived: the host takes that dialog's fields, or the page's.
#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
fn focus_surfaces(session: &mut Session, scene: &mut wire::Mirror) -> Vec<(u32, Option<u32>)> {
    let mut out = Vec::new();
    for _ in 0..8 {
        let Some(delta) = session.take_delta() else {
            return out;
        };
        scene.apply(delta);
        let top = scene
            .dialogs
            .as_ref()
            .and_then(|t| t.open_stack.last().copied());
        out.extend(
            scene
                .reveals
                .iter()
                .filter(|r| r[1] == 3)
                .map(|r| (r[0], top)),
        );
        assert!(session.acknowledge_in_flight());
    }
    panic!("the session kept publishing");
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
#[test]
fn focus_after_show_modal_or_close_reaches_the_surface_the_action_left_on_top() {
    for source in [
        EDITOR.to_owned(),
        EDITOR.replace("    edits = edits + 1\n", ""),
    ] {
        let mut session = boot_app(&source).unwrap();
        let mut scene = wire::Mirror::default();
        assert!(focus_surfaces(&mut session, &mut scene).is_empty());
        let editor = scene.any_by_test_id("editor")[0];
        let query = scene.any_by_test_id("query")[0];
        let search = scene.by_test_id("search").unwrap();

        press(&mut session, &scene, "edit");
        assert_eq!(
            focus_surfaces(&mut session, &mut scene),
            [(query, Some(editor))],
            "the second field of the dialog opened by the same action"
        );

        let done = scene.any_by_test_id("done")[0];
        assert!(session.press(scene.revision, done, scene.nodes[&done].generation, 1));
        assert_eq!(
            focus_surfaces(&mut session, &mut scene),
            [(search, None)],
            "the page field once the same action closed the dialog"
        );
    }
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
#[test]
fn neither_a_refused_dialog_revision_nor_a_refused_command_tail_replays_focus() {
    for refuse_tail in [false, true] {
        let mut session = boot_app(EDITOR).unwrap();
        let mut scene = wire::Mirror::default();
        assert!(focus_surfaces(&mut session, &mut scene).is_empty());
        press(&mut session, &scene, "edit");
        scene.apply(session.take_delta().unwrap());
        assert!(scene.reveals.is_empty());
        if refuse_tail {
            assert!(session.acknowledge_in_flight());
            scene.apply(session.take_delta().unwrap());
            let query = scene.any_by_test_id("query")[0];
            assert_eq!(scene.reveals, [[query, 3, 0, 0, 0, 0]]);
        }
        refuse_delivery(&mut session);
        assert!(focus_surfaces(&mut session, &mut scene).is_empty());
    }
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
#[test]
fn a_dialog_invoker_and_theme_refresh_focus_the_new_surface() {
    let source = EDITOR
        .replace("    edits = edits + 1\n", "")
        .replace("    showModal(\"editor\")\n", "")
        .replace(
            "press=edit",
            r#"commandfor="editor" command="show-modal" press=edit"#,
        );
    let mut session = boot_app(&source).unwrap();
    let mut scene = wire::Mirror::default();
    assert!(focus_surfaces(&mut session, &mut scene).is_empty());
    let editor = scene.any_by_test_id("editor")[0];
    let query = scene.any_by_test_id("query")[0];
    for refresh in [true, false] {
        press(&mut session, &scene, "edit");
        if refresh {
            assert!(session.set_dark(true));
        }
        assert_eq!(
            focus_surfaces(&mut session, &mut scene),
            [(query, Some(editor))],
            "a previous close must not suppress a new open"
        );
        let done = scene.any_by_test_id("done")[0];
        assert!(session.press(scene.revision, done, scene.nodes[&done].generation, 1));
        assert_eq!(
            focus_surfaces(&mut session, &mut scene),
            [(scene.by_test_id("search").unwrap(), None)]
        );
    }
}

#[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
#[test]
fn closing_focus_precedes_the_next_revision_from_the_close_handler() {
    let source = EDITOR
        .replace("  view:", "  action closed:\n    edits = edits + 1\n    focus(\"other\")\n  view:")
        .replace("      button \"Edit\"", "      input id=\"other\" aria-label=\"Other\" testId=\"other\" height=48\n      button \"Edit\"")
        .replace("closedby=", "close=closed closedby=");
    let mut session = boot_app(&source).unwrap();
    let mut scene = wire::Mirror::default();
    assert!(focus_surfaces(&mut session, &mut scene).is_empty());
    let search = scene.by_test_id("search").unwrap();
    let other = scene.by_test_id("other").unwrap();
    press(&mut session, &scene, "edit");
    focus_surfaces(&mut session, &mut scene);
    let done = scene.any_by_test_id("done")[0];
    assert!(session.press(scene.revision, done, scene.nodes[&done].generation, 1));
    scene.apply(session.take_delta().unwrap());
    assert!(scene.reveals.is_empty());
    let revision = scene.revision;
    assert!(session.take_delta().is_none());
    assert!(session.acknowledge_in_flight());
    scene.apply(session.take_delta().unwrap());
    assert_eq!(scene.revision, revision);
    assert!(scene.dialogs.as_ref().unwrap().open_stack.is_empty());
    assert_eq!(scene.reveals, [[search, 3, 0, 0, 0, 0]]);
    assert!(session.acknowledge_in_flight());
    assert_eq!(focus_surfaces(&mut session, &mut scene), [(other, None)]);
    assert!(scene.revision > revision);
}
