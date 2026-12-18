//! @exact/quick-actions on Windows (LLP 1133.023 D3, D17): the app's list
//! as the taskbar jump list's tasks after the manifest's, through the host
//! (`exact_painted::desktop`, `host/windows/src/jump_list.rs`). Each task
//! runs the app's executable with the item's location as its argument; its
//! `name` is the task's title and its `description` the tooltip. Windows
//! shows no icon of the item's own, so `icons` and `apple.symbol` are not
//! read. Pinning a shortcut is Android's alone.

use exact_painted::package::{json, Context, Json, Package, Reply};

pub struct QuickActions {
    context: Context,
}

/// Why `item` cannot be a task, or none: a location is an app path and a
/// name is not empty (D3).
fn refused(item: &Json) -> Option<&'static str> {
    if item["name"].as_str().is_none_or(str::is_empty) {
        return Some("each shortcut's name is not empty");
    }
    match item["url"].as_str() {
        Some(url) if url.starts_with('/') && !url.starts_with("//") => None,
        _ => Some("each shortcut's url is an app path, starting with one /"),
    }
}

impl Package for QuickActions {
    fn new(context: Context) -> Self {
        QuickActions { context }
    }

    fn later(&mut self, name: &str, args: &Json, _preferred: Option<&Json>, reply: Reply) {
        let items = match name {
            "setAppShortcuts" => match args["shortcuts"].as_array() {
                Some(items) => items.as_slice(),
                None => return reply.error("TypeError", Some("shortcuts must be a list")),
            },
            "clearAppShortcuts" => &[],
            _ => return reply.error("NotSupportedError", None),
        };
        // One item that is not a task refuses the whole list, which is kept.
        if let Some(why) = items.iter().find_map(refused) {
            return reply.error("TypeError", Some(why));
        }
        let Some(host) = self.context.desktop() else {
            return reply.error("NotSupportedError", None);
        };
        match host.set_shortcuts(items) {
            Ok(()) => self
                .context
                .log(format!("{name}: {} shortcuts", items.len())),
            Err(why) => return reply.error("NotSupportedError", Some(&why)),
        }
        reply.send(json!({}));
    }
}
