//! A measurement names the applied site. Only the live clip fraction comes from AppKit.
use super::*;
use exact_core::SlotId;
use exact_plan::{EventKind, NodesId};
use exact_scene::{NativeEvent, Site};

fn measure(
    core: &exact_core::CoreSession,
    row: &exact_core::scene_delta::TextNode,
    site: &mut Site,
) {
    let [_, _, width, height] = core.host_frame(row);
    let [top, right, bottom, left] = core
        .layout_driver()
        .map(|layout| layout.scroll_padding(row.id).0)
        .unwrap_or_default()
        .map(|v| v as f32 / 64.);
    let [bt, br, bb, bl] = core
        .computed_style(row.id)
        .map(|style| style.painted_border())
        .unwrap_or_default();
    site.content_x = left;
    site.content_y = top;
    site.content_width = (width - left - right - bl - br).max(0.);
    site.content_height = (height - top - bottom - bt - bb).max(0.);
}

fn root_margin(plan: &Plan, node: &exact_plan::NodesRow, site: &mut Site) {
    for binding in node.bindings.iter().map(|id| plan.binding(id)) {
        if binding.kind != exact_plan::BindingKind::Prop
            || binding.id != exact_schema::PropId::IntersectMargin as u16
        {
            continue;
        }
        let Some(value) = exact_core_plan::literal_value(plan, &binding) else {
            return;
        };
        let Some(text) = value.as_str() else { return };
        let mut parts = text.split_ascii_whitespace();
        let Some(top) = parts.next() else { return };
        let right = parts.next().unwrap_or(top);
        let bottom = parts.next().unwrap_or(top);
        let left = parts.next().unwrap_or(right);
        for (i, part) in [top, right, bottom, left].iter().enumerate() {
            let number = if let Some(percent) = part.strip_suffix('%') {
                site.margin_percent |= 1 << i;
                percent
            } else {
                part.trim_end_matches("px")
            };
            site.margin[i] = number.parse::<f64>().unwrap_or_default().clamp(-1e30, 1e30) as f32;
        }
    }
}

pub(crate) fn project(
    plan: &Plan,
    declaration: u32,
    core: &exact_core::CoreSession,
    row: &exact_core::scene_delta::TextNode,
    node: u32,
    sides: &mut exact_scene::Sides,
) {
    if declaration == exact_core_plan::lists::VIEW {
        return;
    }
    let mut site = Site::new(node, declaration);
    let item = plan.node(NodesId(declaration));
    for id in item.handlers.iter() {
        match plan.handler(id).event {
            EventKind::Resize => site.resize = 1,
            EventKind::Intersect => site.intersect = 1,
            _ => {}
        }
    }
    if site.resize != 0 {
        measure(core, row, &mut site);
    }
    if site.intersect != 0 {
        root_margin(plan, &item, &mut site);
    }
    site.observer_root = u32::from(
        core.computed_style(row.id)
            .is_some_and(|s| s.overflow.iter().any(|v| matches!(v, 1..=3))),
    );
    if site.resize | site.intersect | site.observer_root != 0 {
        let entry = sides.sites.entry(node.into()).or_default();
        site.grouped_edges = entry.0.grouped_edges;
        entry.0 = site;
    }
}

fn arguments(kind: NativeEvent, site: Site, value: &str) -> Option<(EventKind, Vec<Value>)> {
    match kind {
        NativeEvent::Resize if site.resize != 0 && value.is_empty() => {
            let [x, y, w, h] = [
                site.content_x,
                site.content_y,
                site.content_width,
                site.content_height,
            ]
            .map(f64::from);
            let rect = Value::record([x, y, w, h, y, x + w, y + h, x].map(Value::Number).into());
            Some((
                EventKind::Resize,
                vec![Value::Number(w), Value::Number(h), rect],
            ))
        }
        NativeEvent::Intersect if site.intersect != 0 && value.len() <= 32 => {
            let (inside, number) = value.split_once(',')?;
            let ratio = number.parse::<f64>().ok()?;
            let inside = match inside {
                "1" => true,
                "0" if ratio == 0. => false,
                _ => return None,
            };
            (0.0..=1.0).contains(&ratio).then(|| {
                (
                    EventKind::Intersect,
                    vec![Value::record(vec![
                        Value::Bool(inside),
                        Value::Number(ratio),
                    ])],
                )
            })
        }
        _ => None,
    }
}

#[derive(Default)]
pub(crate) struct Readings {
    revision: u64,
    resized: std::collections::BTreeSet<u32>,
    feedback: std::collections::BTreeMap<u32, (u64, u32, f32, f32)>,
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn observe(
        &mut self,
        target: Target,
        kind: NativeEvent,
        request: u64,
        value: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let Some(session) = self.session.as_ref() else {
            return Verdict::Ended;
        };
        let Some(id) = session.shown_target(&self.view.numbers, target.node, target.generation)
        else {
            return Verdict::Dropped;
        };
        let site = {
            let scene = self.view.scene.snapshot();
            if self.view.status.recovering()
                || self.view.status.in_flight()
                || target.revision != scene.header.revision
                || !scene
                    .item(target.node)
                    .is_some_and(|item| item.node.generation == target.generation)
            {
                return Verdict::Dropped;
            }
            let Some((site, _)) = scene.row::<Site>(target.node) else {
                return Verdict::Dropped;
            };
            *site
        };
        let Some((event, args)) = arguments(kind, site, value) else {
            return Verdict::AppRefused;
        };
        if request != 0 || session.handler(id, event).is_none() {
            return Verdict::Dropped;
        }
        if event == EventKind::Resize && !self.receiver.readings.accept(target, site) {
            return Verdict::Dropped;
        }
        let result = self.deliver_action_args(id, event, &args, writes);
        if event == EventKind::Resize && result == Verdict::Accepted {
            self.check_feedback(target, id, site);
        }
        result
    }

    // Re-layout inside the callback can change its own box. Only suppress the exact
    // resulting size on the next revision. An intervening viewport change still wins.
    fn check_feedback(&mut self, target: Target, id: SlotId, site: Site) {
        let Some(session) = &self.session else { return };
        let Some(row) = session.reader().get(id) else {
            return;
        };
        let mut next = site;
        measure(session.core(), &row, &mut next);
        if (next.content_width, next.content_height) != (site.content_width, site.content_height) {
            self.receiver.readings.feedback.insert(
                target.node,
                (
                    target.revision.wrapping_add(1),
                    target.generation,
                    next.content_width,
                    next.content_height,
                ),
            );
        }
    }
}

impl Readings {
    fn accept(&mut self, target: Target, site: Site) -> bool {
        if self.revision != target.revision {
            self.resized.clear();
            self.feedback.retain(|_, value| value.0 == target.revision);
            self.revision = target.revision;
        }
        self.resized.insert(target.node)
            && self.feedback.remove(&target.node)
                != Some((
                    target.revision,
                    target.generation,
                    site.content_width,
                    site.content_height,
                ))
    }
}

#[cfg(test)]
#[path = "observations_tests.rs"]
mod tests;
