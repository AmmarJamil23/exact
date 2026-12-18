//! A recognized drag's hold and the samples its release velocity reads.
use super::HeldKind;
use exact_motion::{HoldStart, Value, VelocityTracker};

pub(in crate::presenter) struct Hold {
    pub(in crate::presenter) primary: Option<HoldStart>,
    pub(in crate::presenter) velocity: VelocityTracker,
    pub(in crate::presenter) kind: HeldKind,
    /// The newest sample's input time (ms) and the input's travel then, for
    /// [`Hold::sample`].
    pub(in crate::presenter) sampled: Option<(f64, Value)>,
    /// The next sample is the contact's lift.
    pub(in crate::presenter) lifting: bool,
}
impl Hold {
    /// All gestures except a shared list own a motion property at recognition.
    pub(in crate::presenter) fn motion(&self) -> HoldStart {
        self.primary.expect("gesture has taken its motion property")
    }

    /// Record the held `value` at `at_ms`, the input's own time, which the
    /// release velocity reads (LLP 1057.001 §3), after `input` of travel. A
    /// lift where the input already was, soon after, is no sample
    /// (`exact_motion::gesture::LIFT_STILL`).
    pub(in crate::presenter) fn sample(&mut self, at_ms: f64, input: Value, value: Value) {
        if let Some((at, was)) = self.sampled.filter(|_| self.lifting) {
            if !exact_motion::gesture::lift_samples(input != was, (at_ms - at) / 1000.) {
                return;
            }
        }
        self.velocity.push(at_ms / 1000., value);
        self.sampled = Some((at_ms, input));
    }
    /// The release velocity, at the newest sample's input time.
    pub(in crate::presenter) fn release_velocity(&self) -> Value {
        self.sampled
            .map_or(Value::ZERO, |(at, _)| self.velocity.estimate(at / 1000.))
    }
}

impl<D: super::DataSource> super::Presenter<D> {
    /// Record the shown position at the input time, leaving layout to the
    /// last point in the batch. A reorder and a list sharing a height drag
    /// depend on the whole path, so both need full moves.
    #[cfg(any(target_os = "android", test))]
    pub(in crate::presenter) fn hold_sample(&mut self, x: f32, y: f32, at_ms: f64) -> Option<bool> {
        let c = self.contact.as_ref()?;
        if c.hold.is_none() || c.canvas.is_some() || c.pinch.is_some() || c.group {
            return None;
        }
        if c.press.0 != self.pointer_kind || !x.is_finite() || !y.is_finite() || !at_ms.is_finite()
        {
            return Some(false);
        }
        let now = self.pointer_now();
        let mut contact = self.contact.take()?;
        let (ox, oy) = contact.origin;
        let held = contact.hold.as_mut().expect("a hold");
        let taken = match held.kind {
            HeldKind::Height { list: Some(_), .. } | HeldKind::Arrange(_) => false,
            HeldKind::Height { .. } => self.sample_height_drag(held, oy as f64 - y as f64, at_ms),
            HeldKind::Swipe { .. } => {
                let (delta, start) = (x as f64 - ox as f64, held.motion().value);
                let shown = exact_motion::gesture::swipe_displacement(start.x, delta);
                held.sample(at_ms, Value::scalar(delta), Value::new(shown, start.y));
                true
            }
            HeldKind::Transform { .. } => {
                let delta = Value {
                    x: x as f64 - ox as f64,
                    y: y as f64 - oy as f64,
                    ..Value::ZERO
                };
                matches!(
                    self.move_transform_drag(held, delta, None, now, at_ms),
                    Ok(true)
                )
            }
        };
        self.contact = Some(contact);
        Some(taken)
    }

    pub(in crate::presenter) fn pending_arrange(
        &self,
    ) -> Option<(exact_runner::ReorderBinding, (f32, f32))> {
        let c = self.contact.as_ref()?;
        if self.contact_has_gesture() || c.retained.is_some() || c.canvas.is_some() {
            return None;
        }
        c.candidate
            .into_iter()
            .chain(c.rest.iter().copied())
            .find_map(|candidate| {
                let super::Candidate::Arrange(binding) = candidate else {
                    return None;
                };
                (self.input_live(binding.handle)
                    && self.host.runner().reorder_binding(binding.handle) == Some(binding))
                .then_some((binding, c.origin))
            })
    }

    pub(in crate::presenter) fn lift_arrange(
        &mut self,
        binding: exact_runner::ReorderBinding,
        now: f64,
    ) -> bool {
        let event_ms = self.contact_event_ms(Some(now)).unwrap_or(now);
        let Some(mut contact) = self.contact.take() else {
            return false;
        };
        match self.begin_arrange(binding, now) {
            Ok(Some(mut held)) => {
                self.seed_arrange_velocity(&mut held, event_ms);
                contact.hold = Some(held);
                contact.origin = contact.position;
                contact.candidate = Some(super::Candidate::Arrange(binding));
                contact.rest.clear();
                if let Some(key) = contact.feedback.take() {
                    self.press_feedback(key, super::Edge::Cancel, now);
                }
                self.clear_pending_sheet_drag();
                self.contact = Some(contact);
                true
            }
            result => {
                if let Err(error) = result {
                    self.host.log(error);
                }
                self.contact = Some(contact);
                false
            }
        }
    }
}
