use exact_macos::{
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};

#[test]
fn selection_links_follow_the_owner() {
    for (node, command, field, reader) in [
        (
            r#"input id="item" aria-label="Edit" selectionchange=edited"#,
            r#"setSelectionRange("item", 1, 3, "backward")"#,
            true,
            false,
        ),
        (
            r#"textarea id="item" aria-label="Edit""#,
            r#"setRangeText("item", "é", 1, 3, "select")"#,
            true,
            false,
        ),
        (
            r#"text "Read" user-select="text" selectionchange=read"#,
            "removeAllRanges()",
            false,
            true,
        ),
        (r#"text "Hello""#, "at = 1", false, false),
    ] {
        let source = format!(
            r#"component App:
  state at = 0
  action apply:
    {command}
  view:
    column:
      button press=apply:
        text at
      {node}
"#
        );
        let actions = if node.contains("edited") {
            "  action edited(e: InputEvent):\n    at = rangeFrame(\"item\", e.selectionStart, e.selectionEnd).width\n"
        } else if reader {
            "  action read(e: Selection):\n    at = e.end\n"
        } else {
            ""
        };
        let plan =
            contract::compile(&source.replace("  view:", &format!("{actions}  view:"))).unwrap();
        let selected = select_for_plan(&plan, &MacosAppConfig::defaults_for("Selection"), true);
        exact_core_link::emit_appkit(
            &plan,
            false,
            selected.archive_plan.tier2,
            selected.native_hints,
            selected.scene_admission,
        )
        .unwrap();
        assert_eq!(selected.range_frame, node.contains("edited"));
        let (_, swift) = emit_links(&selected);
        assert_eq!(swift.contains("struct MacFieldCommand {"), field);
        assert_eq!(swift.contains("class MacParagraph"), reader);
        if field || reader {
            assert!(exact_core_link::admit_ios(&plan, false).is_err());
        }
    }
}
