//! AppKit wheel and swipe samples in Contract field order.
use exact_plan::{EventKind, Value};
use exact_scene::wheel_payload::{HistorySwipePayload, WheelPayload};
use exact_scene::NativeEvent;

pub(super) fn parse(kind: NativeEvent, value: &str) -> Option<(EventKind, Vec<Value>)> {
    let (event, record) = match kind {
        NativeEvent::Wheel => {
            let w = WheelPayload::parse(value)?;
            (
                EventKind::Wheel,
                vec![
                    Value::Number(w.x),
                    Value::Number(w.y),
                    Value::Number(w.dx),
                    Value::Number(w.dy),
                    Value::Number(w.mode.into()),
                    Value::Bool(w.flags & 1 != 0),
                    Value::Bool(w.flags & 2 != 0),
                    Value::Bool(w.flags & 4 != 0),
                    Value::Bool(w.flags & 8 != 0),
                    Value::str(w.phase),
                    Value::Bool(w.momentum),
                ],
            )
        }
        NativeEvent::HistorySwipe => {
            let swipe = HistorySwipePayload::parse(value)?;
            (
                EventKind::Historyswipe,
                vec![
                    Value::str(swipe.phase),
                    Value::str(swipe.direction),
                    Value::Number(swipe.amount),
                    Value::Number(swipe.x),
                    Value::Number(swipe.y),
                ],
            )
        }
        _ => return None,
    };
    Some((event, vec![Value::record(record)]))
}

use crate::{CoreEngine, DataPath};
use exact_core::scene_delta::{columns, ReaderProjection};
use exact_engine_api::{Verdict, Write};
use exact_scene::Target;

const BACK: u32 = 1;
const FORWARD: u32 = 2;

/// Only Core sees every committed stack change. The last location ahead
/// is the next Forward destination, including after a multi-visit pop.
pub(crate) struct History {
    stack: Vec<(u64, String)>,
    ahead: Vec<String>,
    active: Option<u32>,
}

impl History {
    pub(crate) fn new(router: &exact_route::Router) -> Self {
        Self {
            stack: exact_route::stack(router)
                .iter()
                .map(|e| (e.id, e.location()))
                .collect(),
            ahead: Vec::new(),
            active: None,
        }
    }

    pub(crate) fn follow(&mut self, mut before: Self) {
        if self
            .stack
            .iter()
            .zip(&before.stack)
            .any(|(a, b)| a.0 != b.0)
        {
            return;
        }
        let n = self.stack.len();
        if n == before.stack.len() {
            self.active = before.active;
        } else if n < before.stack.len() {
            before
                .ahead
                .extend(before.stack.drain(n..).rev().map(|(_, url)| url));
        } else if n == before.stack.len() + 1
            && before.ahead.last() == self.stack.last().map(|e| &e.1)
        {
            before.ahead.pop();
        } else {
            return;
        }
        self.ahead = before.ahead;
    }

    fn offered(&self, reader: &ReaderProjection, id: exact_core::SlotId) -> u32 {
        let Some(root) = reader.get(id) else { return 0 };
        let columns = root.properties.carried();
        let allowed = match columns
            .as_ref()
            .and_then(|c| c.get(exact_schema::PropId::NavigationHistory as u16))
        {
            Some(columns::Value::Str(word)) => word.with_str(|s| match s {
                "back" => BACK,
                "forward" => FORWARD,
                "back forward" => BACK | FORWARD,
                _ => 0,
            }),
            _ => BACK | FORWARD,
        };
        allowed
            & (u32::from(self.stack.len() > 1) * BACK | u32::from(!self.ahead.is_empty()) * FORWARD)
    }

    pub(crate) fn publish<const DATA: bool, const SELECT: u32>(
        &self,
        tables: &mut exact_scene::Tables,
        numbers: &exact_core::scene_names::NodeNumbers,
        session: &exact_core_plan::Session<DATA, SELECT>,
    ) {
        let Some(&node) = tables.roots.first() else {
            return;
        };
        let Some((target, _)) = tables.sides.pointer_targets.get_mut(&u64::from(node)) else {
            return;
        };
        let Some(id) = numbers.id(node) else { return };
        let follows_router = session.handler(id, EventKind::Navigate).is_some()
            || tables
                .sides
                .entries
                .values()
                .any(|(entry, _)| entry.outlet != 0);
        target.history = if follows_router {
            self.offered(&session.reader(), id)
        } else {
            0
        };
        target.history_visit = self.stack.last().map_or(0, |e| e.0);
    }

    pub(crate) fn unchanged<const DATA: bool, const SELECT: u32>(
        &self,
        tables: &exact_scene::Tables,
        pending: &exact_scene::Sides,
        numbers: &exact_core::scene_names::NodeNumbers,
        session: &exact_core_plan::Session<DATA, SELECT>,
    ) -> bool {
        let Some(&node) = tables.roots.first() else {
            return true;
        };
        let key = u64::from(node);
        if pending.pointer_targets.contains_key(&key) {
            return false;
        }
        let Some((target, _)) = tables.sides.pointer_targets.get(&key) else {
            return true;
        };
        let Some(id) = numbers.id(node) else {
            return false;
        };
        let follows_router = session.handler(id, EventKind::Navigate).is_some()
            || tables
                .sides
                .entries
                .values()
                .any(|(entry, _)| entry.outlet != 0);
        let history = if follows_router {
            self.offered(&session.reader(), id)
        } else {
            0
        };
        target.history == history && target.history_visit == self.stack.last().map_or(0, |e| e.0)
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn history_swipe(
        &mut self,
        target: Target,
        visit: u64,
        value: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let Some((event, args)) = parse(NativeEvent::HistorySwipe, value) else {
            return Verdict::AppRefused;
        };
        let Some(id) = self.live_native_slot(target, true) else {
            return Verdict::Dropped;
        };
        let session = self.session.as_ref().expect("mounted root");
        let Some(history) = &mut self.view.entries.history else {
            return Verdict::Dropped;
        };
        if session.handler(id, event).is_none() || history.stack.last().map(|e| e.0) != Some(visit)
        {
            return Verdict::Dropped;
        }
        let Value::Record(fields) = &args[0] else {
            unreachable!()
        };
        let direction = if fields[1].as_str() == Some("back") {
            BACK
        } else {
            FORWARD
        };
        let phase = fields[0].as_str().unwrap();
        let offered = history.offered(&session.reader(), id) & direction != 0;
        match phase {
            "began" if offered && history.active.is_none() => history.active = Some(direction),
            "changed" if history.active == Some(direction) => {}
            "cancelled" | "ended" if history.active == Some(direction) => history.active = None,
            _ => return Verdict::Dropped,
        }
        let navigate = session.handler(id, EventKind::Navigate).is_some();
        let result = self.deliver_action_args(id, event, &args, writes);
        if phase != "ended" || !offered {
            return result;
        }
        // A reporting action may itself have left the original visit.
        let Some(history) = &self.view.entries.history else {
            return result;
        };
        if history.stack.last().map(|e| e.0) != Some(visit) {
            return result;
        }
        if direction == BACK && !navigate {
            return self.dispatch_back_guard(writes);
        }
        let location = if direction == BACK {
            &history.stack[history.stack.len() - 2].1
        } else {
            let Some(url) = history.ahead.last() else {
                return result;
            };
            url
        }
        .clone();
        if navigate {
            self.deliver_action(id, EventKind::Navigate, Some(Value::str(&location)), writes)
        } else {
            self.go(&location, writes)
        }
    }
}

#[cfg(test)]
#[path = "wheel_tests.rs"]
mod tests;
