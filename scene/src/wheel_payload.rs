//! Native wheel samples shared by worker admission and Contract delivery.
use alloc::{format, string::String, vec::Vec};

fn number(field: &str) -> Option<f64> {
    let n = field.parse::<f64>().ok()?;
    (n as f32).is_finite().then_some(n)
}

fn phase(field: &str) -> Option<&str> {
    matches!(field, "began" | "changed" | "ended" | "cancelled").then_some(field)
}

pub struct HistorySwipePayload<'a> {
    pub x: f64,
    pub y: f64,
    pub amount: f64,
    pub phase: &'a str,
    pub direction: &'a str,
}

impl<'a> HistorySwipePayload<'a> {
    pub fn parse(value: &'a str) -> Option<Self> {
        if value.len() > 256 {
            return None;
        }
        let mut fields = value.split(',');
        let sample = Self {
            x: number(fields.next()?)?,
            y: number(fields.next()?)?,
            amount: number(fields.next()?)?,
            phase: phase(fields.next()?)?,
            direction: fields.next()?,
        };
        (fields.next().is_none()
            && (0.0..=1.0).contains(&sample.amount)
            && matches!(sample.direction, "back" | "forward"))
        .then_some(sample)
    }
}

pub struct WheelPayload<'a> {
    pub x: f64,
    pub y: f64,
    pub dx: f64,
    pub dy: f64,
    pub mode: u8,
    pub flags: u8,
    pub phase: &'a str,
    pub momentum: bool,
}

impl<'a> WheelPayload<'a> {
    pub fn parse(value: &'a str) -> Option<Self> {
        if value.len() > 256 {
            return None;
        }
        let mut fields = value.split(',');
        let sample = Self {
            x: number(fields.next()?)?,
            y: number(fields.next()?)?,
            dx: number(fields.next()?)?,
            dy: number(fields.next()?)?,
            mode: match fields.next()? {
                "0" => 0,
                "1" => 1,
                _ => return None,
            },
            flags: fields.next()?.parse::<u8>().ok().filter(|n| *n < 16)?,
            phase: match fields.next()? {
                "none" => "none",
                field => phase(field)?,
            },
            momentum: match fields.next()? {
                "0" => false,
                "1" => true,
                _ => return None,
            },
        };
        fields.next().is_none().then_some(sample)
    }

    fn repeatable(&self) -> Option<WheelKind> {
        let discrete = self.phase == "none" && self.mode == 1 && !self.momentum;
        (self.phase == "changed" || discrete).then_some(WheelKind {
            discrete,
            mode: self.mode,
            flags: self.flags,
            momentum: self.momentum,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct WheelKind {
    discrete: bool,
    mode: u8,
    flags: u8,
    momentum: bool,
}

/// All listeners for a physical tick share the same run and wheel settings.
#[derive(Default)]
pub struct WheelRun {
    key: Option<(u64, WheelKind)>,
    listeners: Vec<(u32, u32)>,
    limit: Option<usize>,
}

impl WheelRun {
    /// Bound remembered identities even if a pending frame sees a succession
    /// of different hit targets. A longer run waits for ordinary publication.
    pub fn bounded(capacity: usize) -> Self {
        Self { limit: Some(capacity), ..Self::default() }
    }

    pub fn include(&mut self, request: u64, value: &str) -> Option<()> {
        let key = (request, WheelPayload::parse(value)?.repeatable()?);
        (*self.key.get_or_insert(key) == key).then_some(())
    }

    /// A listener can differ from the scroll owner, but it cannot be replaced
    /// between an executed tick and the queued tail that releases the refill.
    pub fn follows(
        &mut self,
        scroll: &crate::Observation,
        target: crate::Target,
        kind: crate::NativeEvent,
    ) -> bool {
        if target.revision < scroll.revision
            || (kind == crate::NativeEvent::Wheel && scroll.phase != crate::Phase::Changed as u32)
        {
            return false;
        }
        if target.node == scroll.node {
            return target.generation == scroll.node_generation;
        }
        if let Some((_, generation)) = self.listeners.iter().find(|(node, _)| *node == target.node)
        {
            return *generation == target.generation;
        }
        if self.limit == Some(self.listeners.len()) {
            return false;
        }
        self.listeners.push((target.node, target.generation));
        true
    }

    /// A look ahead must not turn a queued sample into an executed one.
    pub fn preview(&mut self, check: impl FnOnce(&mut Self) -> bool) -> bool {
        let saved = (self.key, self.listeners.len());
        let result = check(self);
        self.key = saved.0;
        self.listeners.truncate(saved.1);
        result
    }
}

/// Only rewrite the incoming sample. A failed clock read must leave the tail intact.
pub fn accumulate_wheel(previous: &str, incoming: &mut String) -> bool {
    let (Some(a), Some(b)) = (WheelPayload::parse(previous), WheelPayload::parse(incoming)) else {
        return false;
    };
    let Some(kind) = b.repeatable() else { return false };
    if a.repeatable() != Some(kind) {
        return false;
    }
    let (dx, dy) = (a.dx + b.dx, a.dy + b.dy);
    if !(dx as f32).is_finite() || !(dy as f32).is_finite() {
        return false;
    }
    // Debug formatting round-trips binary64 and bounds the length of tiny fractions.
    *incoming = format!(
        "{:?},{:?},{dx:?},{dy:?},{},{},{},{}",
        b.x,
        b.y,
        b.mode,
        b.flags,
        b.phase,
        u8::from(b.momentum)
    );
    true
}
