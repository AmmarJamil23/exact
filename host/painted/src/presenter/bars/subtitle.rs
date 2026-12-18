use super::{look::Item, Shown, Top, ViewId};
use exact_motion::Easing;

const DURATION_MS: f64 = 250.0;

/// The single line the reader showed, kept until the subtitle finishes appearing.
pub(super) struct Heading {
    route: ViewId,
    node: ViewId,
    y: f32,
    started: Option<f64>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Reveal {
    pub title_y: f32,
    pub opacity: f32,
}

impl Heading {
    pub(super) fn moving(&self) -> bool {
        self.started.is_some()
    }

    pub(super) fn sample(
        previous: &mut Option<Self>,
        top: Option<&Shown<Top>>,
        now: f64,
        still: bool,
    ) -> Option<Reveal> {
        let last = previous.take();
        let top = top?;
        let route = top.plan.route;
        let node = top.plan.heading?;
        let y = top.layout.items.iter().find_map(|item| match item {
            Item::Text(_, at, _, id, _) if *id == node => Some(at.1),
            _ => None,
        })?;
        if top.plan.subtitle_node.is_none() {
            *previous = Some(Self {
                route,
                node,
                y,
                started: None,
            });
            return None;
        }
        let mut heading = last.filter(|h| !still && h.route == route && h.node == node)?;
        let start = *heading.started.get_or_insert(now);
        if now >= start + DURATION_MS {
            return None;
        }
        let progress = Easing::EaseInOut.progress((now - start) / DURATION_MS) as f32;
        let title_y = heading.y + (y - heading.y) * progress;
        *previous = Some(heading);
        Some(Reveal {
            title_y,
            opacity: progress,
        })
    }
}
