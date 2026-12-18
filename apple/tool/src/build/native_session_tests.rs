use super::Host;

#[test]
fn seeded_authored_opacity_keeps_the_fallback_until_the_host_links_its_renderer() {
    let plan =
        contract::compile("component App:\n  view:\n    text \"Quiet\" opacity=0.6\n").unwrap();
    for (host, fallback) in [
        (Host::default(), true),
        (Host::default().visual_effects(), false),
    ] {
        let bindings = host.emit(&plan);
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
        let bindings = host.emit(&plan);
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
        let bindings = host.emit(&plan);
        let entry = "exact_clock_shown_acknowledge_host_commands";
        assert_eq!(bindings.header.contains(entry), command_drain);
        assert_eq!(bindings.swift.contains(entry), command_drain);
        let file = crate::root().join("apple/swift/FieldCommands.swift");
        assert_eq!(bindings.required_sources.contains(&file), command_drain);
    }
}

#[test]
fn seeded_capture_keys_can_select_a_named_field() {
    let plan = contract::compile(
        r#"component App:
  action find(key: string):
    if key=="f":
      selectText("query")
  view:
    column keycapture=find:
      input id="query" aria-label="Search"
"#,
    )
    .unwrap();
    let field = Host::default().field().field_keys();
    let source = crate::root().join("apple/swift/SelectEditorText.swift");
    assert!(!Host::default()
        .emit(&plan)
        .required_sources
        .contains(&source));
    let bindings = field.command_drain().emit(&plan);
    let receiver = "exact_clock_shown_install_key_receiver";
    assert!(bindings.header.contains(receiver));
    assert!(bindings.swift.contains(receiver));
    assert!(bindings.required_sources.contains(&source));
}
