use super::captured_inputs::CapturedInputs;
use std::path::PathBuf;

pub(super) fn uses_share(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::any_command(plan, |name, _| name == "share")
}

fn uses_open_url(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::any_command(plan, |name, n| name == "openURL" && n == 1)
}

type Refusal = (&'static str, &'static str);

/// The build, iOS check and resident preflight share the limits of each session.
pub(crate) fn command_refusal(
    plan: &exact_plan::Plan,
    canvas: bool,
    origin: bool,
) -> Option<Refusal> {
    select(plan, canvas, origin, false).err()
}

pub(super) fn select(
    plan: &exact_plan::Plan,
    canvas: bool,
    origin: bool,
    reloadable: bool,
) -> Result<Commands, Refusal> {
    let limited = canvas || origin;
    let captured = reloadable && !limited;
    let (mut select_text, mut replace_text) = (captured, captured);
    let unsupported_reply = exact_core_plan::any_command(plan, |name, n| {
        select_text |= name == "selectText";
        replace_text |= name == "setRangeText";
        name == "openURL" && n == 2
    });
    if unsupported_reply {
        return Err((
            "command.openURL.reply",
            "UIKit cannot report whether openURL(url, id) opened; call openURL(url)",
        ));
    }
    let share = captured || uses_share(plan);
    let open_url = captured || uses_open_url(plan);
    let field = reloadable || crate::selection::native(plan, "Field");
    let field_drain = field && (reloadable || exact_core_link::plan_uses_field_commands(plan));
    if limited && crate::selection::scroll_drag_start(plan) {
        return Err((
            "handlers.event.scrolldragstart",
            "scrolldragstart requires the captured UIKit session",
        ));
    }
    if select_text || replace_text {
        let (command, message) = if select_text {
            (
                "command.selectText",
                "selectText requires the captured UIKit session",
            )
        } else {
            (
                "command.setRangeText",
                "setRangeText requires the captured UIKit session",
            )
        };
        if limited {
            return Err((command, message));
        }
        if !field_drain {
            return Err((
                command,
                "Add an input or textarea so UIKit can deliver editor commands to a field.",
            ));
        }
    }
    if limited && share {
        return Err((
            "command.share",
            "Sharing requires the captured UIKit session",
        ));
    }
    if limited && open_url {
        return Err((
            "command.openURL",
            "openURL requires the captured UIKit session",
        ));
    }
    let mut editor_sources = Vec::new();
    if replace_text {
        editor_sources.push("apple/selection/TextReplacement.swift");
        editor_sources.push("apple/swift/ReplaceText.swift");
    }
    if select_text {
        editor_sources.push("apple/swift/SelectEditorText.swift");
    }
    Ok(Commands {
        field,
        field_drain,
        editor_sources,
        share,
        open_url,
        ..Default::default()
    })
}

pub(super) fn emit_drain(
    inputs: Option<CapturedInputs>,
    companion: bool,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
) {
    // Command-only turns share the base session. Receipts belong to the publisher.
    let root = crate::root();
    let base = inputs.map_or("exact_session_", CapturedInputs::prefix);
    let publisher = inputs.map_or(base, |_| CapturedInputs::publisher(companion));
    sources.push(root.join("apple/swift/FieldCommands.swift"));
    *header += &format!(
                "uint32_t {base}take_host_commands(void *, void *, void (*)(void *, uint32_t, uint32_t));\n\
                 uint32_t {publisher}acknowledge_host_commands(void *, const ExactSceneAcknowledgement *, void *, void (*)(void *, uint32_t, uint32_t));\n"
            );
    *swift += &format!(
        "let takeFieldCommands = {base}take_host_commands\n\
                 let acknowledgeFieldCommands = {publisher}acknowledge_host_commands\n"
    );
}

#[derive(Default)]
pub(super) struct Commands {
    pub companion: bool,
    pub field_drain: bool,
    pub field: bool,
    pub editor_sources: Vec<&'static str>,
    pub share: bool,
    pub reveal: bool,
    pub scheme: bool,
    pub open_url: bool,
}

pub(super) fn emit(
    inputs: Option<CapturedInputs>,
    commands: Commands,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    swift: &mut String,
) {
    for path in commands.editor_sources {
        sources.push(crate::root().join(path));
    }
    if !commands.field_drain
        && (commands.share || commands.reveal || commands.scheme || commands.open_url)
    {
        emit_drain(inputs, commands.companion, sources, header, swift);
    }
    if commands.scheme {
        swift.push_str(
            r#"extension SessionView {
  func applyWindowScheme(_ argument: UInt32) {
    if let style = UIUserInterfaceStyle(rawValue: Int(argument)),
      let window, window.overrideUserInterfaceStyle != style
    {
      window.overrideUserInterfaceStyle = style
    }
  }
}
"#,
        );
    }
    if commands.open_url {
        sources.push(crate::root().join("apple/swift/OpenURL.swift"));
    }
    if commands.share {
        sources.push(crate::root().join("apple/swift/ShareRequest.swift"));
        sources.push(crate::root().join("apple/swift/Share.swift"));
    }
    if commands.reveal {
        sources.push(crate::root().join("apple/swift/Reveal.swift"));
    }
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod open_url_tests;

#[cfg(test)]
#[path = "command_tests.rs"]
mod command_tests;
