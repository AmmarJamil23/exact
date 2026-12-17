use super::*;
use crate::failure_tests::{Host, Op};

fn window(command: &str) -> Host {
    let plan = contract::compile(&format!(
        r#"component App:
  state changed = false
  action run:
    {command}
  view:
    column:
      button id="trigger" press=run testId="trigger":
        text "Open"
      column id="choices" popover="auto" testId="choices":
        text "Item"
      button id="shared" testId="first":
        text "First"
      button id="shared" testId="second":
        text "Second"
      dialog id="sheet":
        text "Sheet"
      text (changed ? "changed" : "unchanged")
"#
    ))
    .unwrap();
    let mut host = Host::new(&plan);
    assert!(host.engine.select_dialog_commands().unwrap());
    host.apply(&Op::Open("/"));
    let result = host.apply(&Op::Present);
    assert!(result.starts_with("taken"), "{result}");
    host
}

#[test]
fn popover_order_and_identity_survive_an_effect_only_revision() {
    let mut host = window(
        r#"showPopover("choices", source="trigger")
    hidePopover("choices")
    hidePopover("choices")
    showPopover("choices")"#,
    );
    let target = host.node("choices");
    let source = host.node("trigger");
    let result = host.apply(&Op::Press("trigger"));
    let revision = host.engine.take_revision().unwrap().expect(&result);
    let h = revision.header;
    assert_eq!((h.whole, h.tables), (0, 0));
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    let commands = host.engine.acknowledge_dialogs(ack).unwrap();
    assert_eq!(
        commands.iter().map(|c| c.action).collect::<Vec<_>>(),
        [DialogAction::Show, DialogAction::Hide, DialogAction::Show]
    );
    for (i, command) in commands.iter().enumerate() {
        assert_eq!(command.target, target);
        let mount = command.popover.unwrap();
        assert_eq!(
            mount.generation,
            host.scene.item(target).unwrap().node.generation
        );
        assert_eq!(
            mount.source,
            (i == 0).then_some((source, host.scene.item(source).unwrap().node.generation))
        );
    }
    assert!(host.engine.acknowledge_dialogs(ack).unwrap().is_empty());
    assert!(host.engine.take_revision().unwrap().is_none());
}

#[test]
fn popover_bad_targets_refuse_the_whole_turn() {
    for command in [
        r#"showPopover("sheet")"#,
        r#"hidePopover("trigger")"#,
        r#"showPopover("missing")"#,
        r#"showPopover("choices", source="missing")"#,
        r#"showPopover("choices", source="choices")"#,
        r#"showModal("choices")"#,
    ] {
        let mut host = window(&format!("changed = true\n    {command}"));
        let result = host.apply(&Op::Press("trigger"));
        assert!(result.contains("CommitRefused"), "{command}: {result}");
        assert!(host.engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn matching_visibility_needs_no_revision() {
    for (command, open) in [
        (r#"hidePopover("choices")"#, false),
        (r#"showPopover("choices")"#, true),
    ] {
        let mut host = window(command);
        if open {
            let node = host.node("choices");
            host.engine.set_presented_dialogs(&[node]);
        }
        host.apply(&Op::Press("trigger"));
        assert!(host.engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn an_explicit_source_uses_the_first_mounted_carrier() {
    let mut host = window(r#"showPopover("choices", source="shared")"#);
    let first = host.node("first");
    host.apply(&Op::Press("trigger"));
    let h = host.engine.take_revision().unwrap().unwrap().header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    let commands = host.engine.acknowledge_dialogs(ack).unwrap();
    assert_eq!(commands[0].popover.unwrap().source.unwrap().0, first);
}
