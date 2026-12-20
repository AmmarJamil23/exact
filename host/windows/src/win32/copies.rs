//! Writes wait for the window thread and expire when focus leaves.
use std::collections::VecDeque;

#[derive(Default)]
pub(crate) struct Pending {
    interval: u64,
    writes: VecDeque<String>,
}

impl Pending {
    pub(crate) fn interval(&self) -> u64 {
        self.interval
    }

    pub(crate) fn cancel(&mut self) {
        self.interval += 1;
        self.writes.clear();
    }

    pub(crate) fn queue(
        &mut self,
        press: Option<u64>,
        text: &str,
        wake: impl FnOnce() -> bool,
    ) -> bool {
        if press != Some(self.interval)
            || text.len() > 64 * 1024
            || text.contains('\0')
            || self.writes.len() >= 16
            || !wake()
        {
            return false;
        }
        self.writes.push_back(text.to_owned());
        true
    }

    pub(crate) fn take(&mut self) -> Option<String> {
        self.writes.pop_front()
    }
}
