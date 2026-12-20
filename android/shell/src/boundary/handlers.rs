use crate::crossing::WindowRefusal;
#[cfg(any(test, target_os = "android"))]
use crate::input::MotionInput;
use crate::view::valid_extent;
use crate::*;
use std::collections::BTreeMap;
use std::sync::Arc;

pub type LaunchStatus = Arc<dyn Fn(Result<(), String>) + Send + Sync>;

#[derive(Debug, PartialEq, Eq)]
pub enum ExtentRefusal {
    Negative,
    UnsupportedExtent,
    Projection,
}

#[derive(Debug, PartialEq, Eq)]
pub enum InsetRefusal {
    Negative,
    Projection,
}

#[cfg(any(test, target_os = "android"))]
pub(crate) fn fingerprint() -> u64 {
    super::BOUNDARY_FINGERPRINT
}

#[cfg(any(test, target_os = "android"))]
macro_rules! extent_entry {
    ($entry:ident, $name:ident, $handler:ident) => {
        $entry!(
            $name,
            $handler,
            (holder: i64, _format: i32, width: i32, height: i32, density: f32),
            (holder, width, height, density)
        );
    };
}

#[cfg(target_os = "android")]
pub(crate) use extent_entry;

struct Holder {
    id: WindowId,
    extent: [u32; 2],
}

/// Activity-side holder callbacks for a shell crossing.
pub struct Surface<W: Send + 'static> {
    pub main: MainHandle<W>,
    report: Option<LaunchStatus>,
    holders: BTreeMap<i64, Holder>,
    created: Option<i64>,
    window: Option<i64>,
    // Keep reports that cannot yet be published so either callback can complete them.
    reported: RawViewFacts,
    insets_observed: bool,
    last_accepted_extent: [u32; 2],
}

impl<W: Send + 'static> Surface<W> {
    pub fn open(
        main: MainHandle<W>,
        stamps: impl FnOnce() -> (u64, u64),
        report: LaunchStatus,
        start: impl FnOnce(LaunchStatus) -> Result<(), String>,
    ) -> Option<Self> {
        if let Err(reason) = start(report.clone()) {
            let (wall, input) = stamps();
            main.lifecycle(Lifecycle::Destroy, wall, input);
            report(Err(reason));
            return None;
        }
        Some(Self {
            main,
            report: Some(report),
            holders: BTreeMap::new(),
            created: None,
            window: None,
            insets_observed: false,
            // Before the first holder, validate against the smallest supported extent.
            last_accepted_extent: [1, 1],
            reported: RawViewFacts {
                width_px: 0,
                height_px: 0,
                density: 1.0,
                status: Insets::default(),
                navigation: Insets::default(),
                caption: Insets::default(),
                cutout: Insets::default(),
            },
        })
    }

    fn publish_facts(&mut self, token: i64, reported: RawViewFacts, at_ns: u64) -> bool {
        let holder = &self.holders[&token];
        if self.created == Some(token) {
            if !self.main.publish_window(&holder.id, reported, at_ns) {
                return false;
            }
            self.window = self.created.take();
        } else if !self.main.update_facts(&holder.id, reported) {
            return false;
        }
        self.last_accepted_extent = holder.extent;
        self.reported = reported;
        true
    }

    pub fn created(&mut self, token: i64, window: Option<W>, (wall, input): (u64, u64)) {
        let refusal = match window {
            Some(owner) if self.report.is_some() => {
                match self.main.stage_window(owner, wall, input) {
                    Ok(id) => {
                        self.holders.insert(token, Holder { id, extent: [0; 2] });
                        self.created = Some(token);
                        return;
                    }
                    Err(WindowRefusal::Closed) => return,
                    Err(WindowRefusal::Capacity) => "Close and reopen the Activity after its Android display surfaces are released.",
                }
            }
            None if self.report.is_some() => {
                self.main.lifecycle(Lifecycle::Destroy, wall, input);
                self.created = None;
                "Restore the Android display surface."
            }
            _ => return,
        };
        if let Some(report) = self.report.take() {
            report(Err(refusal.into()));
        }
    }

    pub fn changed(
        &mut self,
        token: i64,
        width: i32,
        height: i32,
        density: f32,
        at_ns: u64,
    ) -> Result<(), ExtentRefusal> {
        if self.created != Some(token) && self.window != Some(token) {
            return Ok(());
        }
        let holder = self.holders.get_mut(&token).unwrap();
        let previous = holder.extent;
        let refusal = match (u32::try_from(width), u32::try_from(height)) {
            (Ok(w), Ok(h)) if valid_extent([w, h]) => {
                holder.extent = [w, h];
                None
            }
            (Ok(_), Ok(_)) => Some(ExtentRefusal::UnsupportedExtent),
            _ => Some(ExtentRefusal::Negative),
        };
        if let Some(refusal) = refusal {
            holder.extent = [0; 2];
            self.main.invalidate_facts(&holder.id);
            return Err(refusal);
        }
        let reported = RawViewFacts {
            width_px: holder.extent[0],
            height_px: holder.extent[1],
            density,
            ..self.reported
        };
        if reported.derive().is_none() {
            if holder.extent != previous {
                self.main.invalidate_facts(&holder.id);
            }
            return Err(ExtentRefusal::Projection);
        }
        if self.insets_observed {
            self.publish_facts(token, reported, at_ns);
        }
        Ok(())
    }

    /// Whether the Activity keeps its native handle after a holder or the
    /// Activity ends: while the Activity is open or a holder can still call.
    pub fn retains_handle(&self, open: bool) -> bool {
        open || !self.holders.is_empty()
    }

    /// End a holder when the wall and input clocks share one timestamp.
    pub fn destroyed(&mut self, token: i64, at_ns: u64) -> Option<WaitOutcome> {
        self.destroyed_at(token, (at_ns, at_ns))
    }

    pub(crate) fn destroyed_at(&mut self, token: i64, stamps: (u64, u64)) -> Option<WaitOutcome> {
        let (wall, input) = stamps;
        let holder = self.holders.remove(&token)?;
        if self.created == Some(token) {
            self.created = None;
        }
        if self.window == Some(token) {
            self.window = None;
            // A surface can disappear while the Activity keeps focus.
            self.main.input(Input::Cancel { at_ns: input });
        }
        Some(self.main.surface_destroyed(&holder.id, wall))
    }

    pub fn insets(
        &mut self,
        [status, navigation, caption, cutout]: [[i32; 4]; 4],
        density: f32,
        at_ns: u64,
    ) -> Result<(), InsetRefusal> {
        fn read_insets(sides: [i32; 4]) -> Result<Insets, InsetRefusal> {
            if sides.iter().any(|&side| side < 0) {
                return Err(InsetRefusal::Negative);
            }
            Ok(Insets(sides.map(|side| side as u32)))
        }
        let [width_px, height_px] = self.last_accepted_extent;
        let mut reported = RawViewFacts {
            width_px,
            height_px,
            density,
            status: read_insets(status)?,
            navigation: read_insets(navigation)?,
            caption: read_insets(caption)?,
            cutout: read_insets(cutout)?,
        };
        let mut refused_projection = false;
        let mut completed_holder = false;
        // A report can correct a staged holder whose size arrived before a
        // usable density. Otherwise the live holder still receives its insets.
        for token in [self.created, self.window].into_iter().flatten() {
            let extent = self.holders[&token].extent;
            if valid_extent(extent) {
                let facts = RawViewFacts {
                    width_px: extent[0],
                    height_px: extent[1],
                    ..reported
                };
                if facts.derive().is_none() {
                    if !self.holders[&token].id.completed() {
                        return Err(InsetRefusal::Projection);
                    }
                    refused_projection = true;
                    continue;
                }
                if self.publish_facts(token, facts, at_ns) {
                    self.insets_observed = true;
                    return Ok(());
                }
                if !self.holders[&token].id.completed() {
                    return Ok(());
                }
                completed_holder = true;
            }
        }
        if !completed_holder && (refused_projection || reported.derive().is_none()) {
            return Err(InsetRefusal::Projection);
        }
        if self.main.is_closed() {
            return Ok(());
        }
        if self
            .window
            .is_none_or(|token| self.holders[&token].id.completed())
        {
            self.main.update_input_density(density);
        }
        // Extents come only from the holder's size callback.
        [reported.width_px, reported.height_px] = [self.reported.width_px, self.reported.height_px];
        self.reported = reported;
        self.insets_observed = true;
        Ok(())
    }
}

#[cfg(any(test, target_os = "android"))]
pub(crate) struct MotionAction {
    kind: i32,
    index: usize,
    flags: u32,
}

#[cfg(any(test, target_os = "android"))]
impl MotionAction {
    pub(crate) const MOVE: Self = Self::new(2, 0, 0);
    const FLAG_CANCELED: u32 = 0x20;

    pub(crate) const fn new(kind: i32, index: usize, flags: u32) -> Self {
        Self { kind, index, flags }
    }
}

#[cfg(any(test, target_os = "android"))]
pub(crate) fn motion(
    action: MotionAction,
    at_ns: u64,
    mut pointers: impl Iterator<Item = (i32, f32, f32)>,
    mut input: impl FnMut(MotionInput) -> bool,
) -> bool {
    let sample = |(id, x_px, y_px), phase| PointerSample {
        id,
        phase,
        at_ns,
        x_px,
        y_px,
        density: 1.0,
        primary: action.kind == 0,
    };
    let phase = match action.kind {
        0 | 5 => Phase::Down,
        1 | 6 if action.flags & MotionAction::FLAG_CANCELED != 0 => Phase::Cancel,
        1 | 6 => Phase::Up,
        2 => {
            return input(MotionInput::Moves(
                pointers.map(|point| sample(point, Phase::Move)).collect(),
            ))
        }
        3 => {
            return input(MotionInput::Cancel {
                at_ns,
                samples: pointers.map(|point| sample(point, Phase::Cancel)).collect(),
            })
        }
        _ => return false,
    };
    let fresh = action.kind == 0;
    let index = if matches!(action.kind, 0 | 1) {
        0
    } else {
        action.index
    };
    match pointers.nth(index) {
        Some(point) => input(MotionInput::Sample(
            Input::Pointer(sample(point, phase)),
            fresh,
        )),
        None if fresh => input(MotionInput::Sample(Input::Cancel { at_ns }, true)),
        None => false,
    }
}

#[cfg(test)]
mod tests;
