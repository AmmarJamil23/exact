use super::Host;

#[test]
fn seeded_authored_opacity_keeps_the_fallback_until_the_host_links_its_renderer() {
    let plan =
        contract::compile("component App:\n  view:\n    text \"Quiet\" opacity=0.6\n").unwrap();
    for (host, fallback) in [
        (Host::default(), true),
        (Host::default().visual_effects(), false),
    ] {
        let bindings = host.emit(&plan).unwrap();
        let constructor = "exact_clock_shown_create_styled_inputs_dialogs(";
        assert!(bindings.swift.contains(constructor));
        assert_eq!(
            bindings.swift.contains("func applyNativeAppearances("),
            fallback
        );
    }
}

#[test]
fn seeded_password_capture_uses_the_same_entry_in_c_and_swift() {
    let plan = contract::compile(
        "component App:\n  view:\n    input type=\"password\" aria-label=\"Password\"\n",
    )
    .unwrap();
    let entry = "exact_clock_shown_text_with_capture(";
    for (host, fields) in [(Host::default(), false), (Host::default().field(), true)] {
        let bindings = host.emit(&plan).unwrap();
        assert_eq!(bindings.header.contains(entry), fields);
        assert_eq!(bindings.swift.contains(entry), fields);
        assert_eq!(bindings.swift.contains("composingFields"), fields);
    }
}

#[test]
fn seeded_host_commands_work_with_a_plan_that_has_no_commands_yet() {
    let plan = contract::compile("component App:\n  view:\n    text \"Ready\"\n").unwrap();
    for (host, command_drain) in [
        (Host::default(), false),
        (Host::default().command_drain(), true),
    ] {
        let bindings = host.emit(&plan).unwrap();
        let entry = "exact_clock_shown_acknowledge_host_commands";
        assert_eq!(bindings.header.contains(entry), command_drain);
        assert_eq!(bindings.swift.contains(entry), command_drain);
        let file = crate::root().join("apple/swift/FieldCommands.swift");
        assert_eq!(bindings.required_sources.contains(&file), command_drain);
    }
}

#[test]
fn seeded_capture_keys_can_select_and_replace_text_in_a_named_field() {
    let plan = contract::compile(
        r#"component App:
  state text = "Draft"
  action edit(value: string):
    text = value
  action find(key: string):
    if key=="f":
      selectText("query")
      setRangeText("query", "New")
  view:
    column keycapture=find:
      input id="query" aria-label="Search" value=text input=edit
"#,
    )
    .unwrap();
    let field = Host::default().field().field_keys();
    for partial in [Host::default().field(), Host::default().command_drain()] {
        assert!(partial.emit(&plan).is_err());
    }
    let bindings = field.command_drain().emit(&plan).unwrap();
    let receiver = "exact_clock_shown_install_key_receiver";
    assert!(bindings.header.contains(receiver));
    assert!(bindings.swift.contains(receiver));
    let expected = [
        "apple/selection/TextReplacement.swift",
        "apple/swift/ReplaceText.swift",
        "apple/swift/SelectEditorText.swift",
        "apple/swift/FieldCommands.swift",
    ];
    assert_eq!(
        bindings.required_sources,
        expected.map(|p| crate::root().join(p))
    );
}

#[test]
fn seeded_gesture_commits_require_a_bridge_even_before_the_first_handler() {
    let plan = contract::compile("component App:\n  view:\n    text \"Ready\"\n").unwrap();
    assert!(Host::default().gesture_commits().emit(&plan).is_err());
    let linked = Host::default()
        .native_hints()
        .gestures()
        .gesture_commits()
        .emit(&plan)
        .unwrap();
    assert!(linked.swift.contains("func dispatchGestureCommit("));
    assert!(!linked.gesture_header.is_empty());
    let cues = crate::root().join("apple/haptics/HapticFeedback.swift");
    assert!(linked.required_sources.contains(&cues));
}

#[test]
fn seeded_a_long_press_needs_a_native_receiver() {
    let plan = contract::compile(
        r#"component App:
  state holds = 0
  action hold:
    holds = holds + 1
  view:
    column gesture="long-press" longpress=hold:
      text "Hold"
"#,
    )
    .unwrap();
    let bridge = || Host::default().gestures().native_hints();
    assert!(bridge().emit(&plan).is_err());
    assert!(bridge().gesture_commits().emit(&plan).is_ok());
}
