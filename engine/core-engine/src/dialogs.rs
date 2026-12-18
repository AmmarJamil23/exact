//! Native dialog and popover commands on [`CoreEngine`].
//! Compiled only under `#[cfg(all(exact_native, not(exact_core_no_std)))]`.
use super::*;
#[derive(Default)]
pub(super) struct DialogState {
    pub(super) selected: bool,
    pending: Vec<DialogCommand>,
    pub(super) in_flight: Option<(Acknowledgement, Vec<DialogCommand>)>,
    pub(super) presented: Vec<Node>,
}

impl DialogState {
    pub(super) fn clear_open(&mut self) {
        self.pending.clear();
        self.in_flight = None;
        self.presented.clear();
    }

    pub(super) fn discard_replay(&mut self) -> bool {
        if !self.selected {
            return false;
        }
        self.pending.clear();
        self.in_flight = None;
        true
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Select native dialog presentation when the plan uses it,
    /// and enable `navigationBack` guard dispatch whenever the plan declares back guards.
    pub fn select_dialog_commands(&mut self) -> Result<bool, String> {
        let required = exact_core_plan::dialog_commands_required(&self.plan);
        self.view.dialogs.selected = required;
        // An attached window has already selected its guards in attach_app.
        if self.window.app.is_none() {
            self.select_declared_back_guards();
        }
        if required {
            if let Some(session) = self.session.as_mut() {
                session.set_validate_dialog_commands(true);
            }
        }
        Ok(required)
    }

    pub(super) fn select_declared_back_guards(&mut self) {
        if !self.view.sites.back_guards {
            self.view.sites.back_guards = exact_core_plan::back_guards_required(&self.plan);
        }
    }

    pub(super) fn sync_dialog_open(&mut self) {
        self.view.dialogs.clear_open();
        if self.view.dialogs.selected {
            if let Some(session) = self.session.as_mut() {
                session.set_validate_dialog_commands(true);
            }
        }
    }

    pub(super) fn collect_dialog_commands(&mut self) {
        if !self.view.dialogs.selected {
            return;
        }
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let commands = session.drain_command_overloads(|name, argc| {
            matches!(name, "showModal" | "showPopover" | "hidePopover")
                || (name == "close" && argc != 0)
        });
        if commands.is_empty() {
            return;
        }
        // Pin both mounts before a later input can reuse an authored name.
        let reader = session.reader();
        let mut by_id = std::collections::BTreeMap::new();
        for (name, node, slot) in self.command_targets(&reader, &self.view.numbers) {
            by_id.entry(name).or_insert((node, slot));
        }
        let resolve = |arg: &exact_plan::Value| {
            let &(node, slot) = by_id.get(arg.as_str()?)?;
            let generation = self
                .session
                .as_ref()?
                .style_reader()
                .list_generation(slot)
                .or_else(|| reader.get(slot).map(|row| row.mount_generation))?;
            Some((node, generation))
        };
        self.view
            .dialogs
            .pending
            .extend(commands.into_iter().filter_map(|(name, args)| {
                let (target, generation) = resolve(args.first()?)?;
                let action = match name.as_str() {
                    "showModal" => DialogAction::ShowModal,
                    "showPopover" => DialogAction::Show,
                    "hidePopover" => DialogAction::Hide,
                    _ => DialogAction::Close,
                };
                let source = match args.get(1) {
                    Some(arg) if action == DialogAction::Show && arg.as_str().is_some() => {
                        Some(resolve(arg)?)
                    }
                    _ => None,
                };
                let popover = matches!(action, DialogAction::Show | DialogAction::Hide)
                    .then_some(PopoverTarget { generation, source });
                Some(DialogCommand {
                    target,
                    action,
                    popover,
                })
            }));
    }

    pub(super) fn resolve_dialog_commands(&mut self) {
        use DialogAction::{Close, Hide, Show};
        self.collect_dialog_commands();
        if !self.has_pending_dialog_commands() {
            return;
        }
        let session = self.session.as_ref().expect("mounted dialog target");
        let numbers = &self.view.numbers;
        let live = |(node, generation)| session.shown_target(numbers, node, generation).is_some();
        let scene = self.view.scene.snapshot();
        let is_sheet = |id| {
            cfg!(exact_host_appkit)
                && scene
                    .row::<exact_scene::Dialog>(id)
                    .is_some_and(|(row, _)| row.kind == 1)
        };
        let dialogs = &mut self.view.dialogs;
        // Only the host can tell whether a named anchor is visible and attached.
        // Keep a distinct fallback until a window show or a confirmed presentation.
        let mut open: Vec<_> = dialogs.presented.iter().map(|&id| (id, None)).collect();
        dialogs.pending.retain(|command| {
            let id = command.target;
            if let Some(p) = command.popover {
                if !live((id, p.generation)) || !p.source.is_none_or(live) {
                    return false;
                }
            }
            let source = command.popover.and_then(|p| p.source);
            match (
                command.action,
                open.iter().position(|&(node, _)| node == id),
            ) {
                (Close | Hide, None) => return false,
                (Show, Some(i)) => {
                    if open[i].1.is_none() || open[i].1 == source {
                        return false;
                    }
                    open[i].1 = source;
                }
                (_, None) => open.push((id, source)),
                // AppKit dismisses every presentation above a closing sheet.
                (Close, Some(i)) if is_sheet(id) => open.truncate(i),
                (Close | Hide, Some(i)) => {
                    open.remove(i);
                }
                _ => {}
            }
            true
        });
    }

    /// Resolve and take any queued native dialog commands for a companion publisher.
    pub fn take_companion_dialog_commands(&mut self) -> Vec<DialogCommand> {
        self.resolve_dialog_commands();
        core::mem::take(&mut self.view.dialogs.pending)
    }

    pub(super) fn pending_dialog_command_count(&self) -> usize {
        self.view.dialogs.pending.len()
    }

    pub(super) fn has_pending_dialog_commands(&self) -> bool {
        self.view.dialogs.selected && !self.view.dialogs.pending.is_empty()
    }

    pub(super) fn bind_dialog_revision(&mut self, revision: Option<&Revision>) {
        if let Some(rev) = revision.filter(|_| self.view.dialogs.selected) {
            let h = rev.header;
            let ack = Acknowledgement::new(h.session, h.revision, h.generation);
            let commands = core::mem::take(&mut self.view.dialogs.pending);
            self.view.dialogs.in_flight = Some((ack, commands));
        }
    }

    /// Does the host need to acknowledge this revision to receive a dialog command?
    pub fn has_in_flight_dialog_commands(&self) -> bool {
        matches!(&self.view.dialogs.in_flight, Some((_, commands)) if !commands.is_empty())
    }

    /// True when an imperative `showModal` command is staged or in flight to the host.
    pub fn has_pending_dialog_show(&self) -> bool {
        let (d, s) = (&self.view.dialogs, DialogAction::ShowModal);
        let fl = d.in_flight.as_ref().map_or(&[][..], |(_, c)| c);
        d.pending.iter().chain(fl).any(|c| c.action == s)
    }

    /// True when `Event::Back` on the live stack top will intercept through an active back guard.
    pub fn back_top_is_guarded(&self) -> bool {
        self.view.sites.back_guards && self.find_active_back_guard().is_some()
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> DialogCommands
    for CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn acknowledge_dialogs(
        &mut self,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        let verdict = self.acknowledge(shown);
        if verdict != Verdict::Accepted {
            return Err(verdict);
        }
        Ok(state::take_commands(
            &mut self.view.dialogs.in_flight,
            shown,
        ))
    }

    fn set_presented_dialogs(&mut self, open: &[Node]) {
        self.view.dialogs.presented = open.to_vec();
    }
}

#[cfg(all(test, exact_host_appkit))]
mod tests;
