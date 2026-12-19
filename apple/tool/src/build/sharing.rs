use super::add_swift;
use super::captured_inputs::CapturedInputs;
use std::path::PathBuf;

pub(super) fn uses_share(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::any_command(plan, |name, _| name == "share")
}

fn uses_replace_text(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::any_command(plan, |name, _| name == "setRangeText")
}

pub(super) fn uses_open_url(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::any_command(plan, |name, n| name == "openURL" && n == 1)
}

fn uses_select_text(plan: &exact_plan::Plan) -> bool {
    exact_core_plan::any_command(plan, |name, _| name == "selectText")
}

/// The build, iOS check and resident preflight share the limits of each session.
pub(crate) fn command_refusal(
    plan: &exact_plan::Plan,
    canvas: bool,
    origin: bool,
) -> Option<(&'static str, &'static str)> {
    if exact_core_plan::any_command(plan, |name, n| name == "openURL" && n == 2) {
        return Some((
            "command.openURL.reply",
            "UIKit cannot report whether openURL(url, id) opened; call openURL(url)",
        ));
    }
    if !canvas && !origin {
        None
    } else if crate::selection::scroll_drag_start(plan) {
        Some((
            "handlers.event.scrolldragstart",
            "scrolldragstart requires the captured UIKit session",
        ))
    } else if uses_select_text(plan) {
        Some((
            "command.selectText",
            "selectText requires the captured UIKit session",
        ))
    } else if uses_replace_text(plan) {
        Some((
            "command.setRangeText",
            "setRangeText requires the captured UIKit session",
        ))
    } else if uses_share(plan) {
        Some((
            "command.share",
            "Sharing requires the captured UIKit session",
        ))
    } else {
        uses_open_url(plan).then_some((
            "command.openURL",
            "openURL requires the captured UIKit session",
        ))
    }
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

pub(super) fn editor_sources(plan: &exact_plan::Plan, reloadable: bool) -> Vec<PathBuf> {
    let root = crate::root();
    let mut sources = Vec::new();
    if reloadable || uses_replace_text(plan) {
        sources.push(root.join("apple/selection/TextReplacement.swift"));
        sources.push(root.join("apple/swift/ReplaceText.swift"));
    }
    if reloadable || uses_select_text(plan) {
        sources.push(root.join("apple/swift/SelectEditorText.swift"));
    }
    sources
}

#[derive(Default)]
pub(super) struct Commands {
    pub companion: bool,
    pub field_drain: bool,
    pub editor_sources: Vec<PathBuf>,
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
    if commands.field_drain {
        sources.extend(commands.editor_sources);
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
    add_swift(sources, commands.open_url, "OpenURL.swift");
    if commands.share {
        sources.push(crate::root().join("apple/swift/ShareRequest.swift"));
        sources.push(crate::root().join("apple/swift/Share.swift"));
    }
    add_swift(sources, commands.reveal, "Reveal.swift");
}

#[cfg(test)]
#[path = "open_url_tests.rs"]
mod open_url_tests;

#[cfg(test)]
#[path = "command_tests.rs"]
mod command_tests;
