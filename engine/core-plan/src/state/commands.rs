use super::*;

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// Commands executed by committed actions (`(name, args)`).
    pub fn commands(&self) -> &[(String, Vec<Value>)] {
        self.state.as_ref().map_or(&[], |s| s.commands.as_slice())
    }
    /// Drain pending host commands executed by committed actions.
    pub fn drain_commands(&mut self) -> Vec<(String, Vec<Value>)> {
        self.state
            .as_mut()
            .map(|s| core::mem::take(&mut s.commands))
            .unwrap_or_default()
    }
    /// Drain commands whose names match `pred` in one single ordered pass, leaving all
    /// other queued commands untouched (`LLP 1258.001` D3).
    pub fn drain_matching_commands(
        &mut self,
        mut pred: impl FnMut(&str) -> bool,
    ) -> Vec<(String, Vec<Value>)> {
        self.drain_command_overloads(|name, _| pred(name))
    }
    /// An element reveal and a virtual list seek share a command name, but
    /// belong to different consumers. Keep the order of both subsequences.
    pub fn drain_command_overloads(
        &mut self,
        mut pred: impl FnMut(&str, usize) -> bool,
    ) -> Vec<(String, Vec<Value>)> {
        let Some(state) = self.state.as_mut() else {
            return Vec::new();
        };
        state
            .commands
            .extract_if(.., |(name, args)| pred(name, args.len()))
            .collect()
    }

    /// Re-prepend previously drained host commands ahead of any commands enqueued later.
    pub fn restore_commands(&mut self, mut prior: Vec<(String, Vec<Value>)>) {
        if let Some(state) = self.state.as_mut() {
            prior.append(&mut state.commands);
            state.commands = prior;
        }
    }
    /// Drain only pending host commands matching `target`, preserving all other commands
    /// (such as `close`) for the host to consume.
    pub fn drain_named_commands(&mut self, target: &str) -> Vec<Vec<Value>> {
        self.drain_matching_commands(|name| name == target)
            .into_iter()
            .map(|(_, args)| args)
            .collect()
    }
    /// Refuse `showModal` / `close` commands whose target is absent or not a dialog/popover.
    pub fn set_validate_dialog_commands(&mut self, enabled: bool) {
        if let Some(state) = self.state.as_mut() {
            state.validate_dialog_commands = enabled;
        }
    }
}
