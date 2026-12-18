//! Touch contacts in a desktop window. Winit filters emulated button events
//! on X11, but still moves the cursor with the first finger.
use super::{DataSource, Input, PointerKind, Presenter};
use exact_painted::{presenter::secondary_pointer, web_engine::pointer};
use winit::event::{DeviceId, Touch, TouchPhase};

#[derive(Default)]
pub(super) struct Touches {
    // Slot zero owns the gesture until it lifts. Never promote another finger
    // in the same stream. Slot indices fit the presenter's secondary source
    // IDs without truncating winit's per-device u64 IDs.
    slots: Vec<Option<(DeviceId, u64)>>,
    frame: bool,
    hold: Option<Hold>,
}

// GtkSettings defaults for gtk-long-press-time and gtk-dnd-drag-threshold.
const HOLD_MS: f64 = 500.;
const SLOP: f32 = 8.;

struct Hold {
    at: (f32, f32),
    deadline: f64,
    target: (u32, u32),
}

fn target<D: DataSource>(p: &mut Presenter<D>, (x, y): (f32, f32)) -> Option<(u32, u32)> {
    let hit = p.hit(x, y)?;
    let key = p.host().kernel().node(hit)?.key;
    Some((key.index, key.generation))
}

impl Touches {
    pub(super) fn wait<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        now: f64,
        mapped: bool,
    ) -> Option<f64> {
        let hold = self.hold.as_ref()?;
        if now < hold.deadline {
            return Some(hold.deadline - now);
        }
        let hold = self.hold.take()?;
        if let Some((x, y)) = p.contact_position() {
            // Timers or app actions may have replaced the node under the finger.
            if mapped && target(p, (x, y)) == Some(hold.target) {
                p.person(now, |p| p.long_press(x, y, now));
            }
        }
        None
    }

    pub(super) fn active(&self) -> bool {
        !self.slots.is_empty()
    }

    pub(super) fn clear<D: DataSource>(&mut self, p: &mut Presenter<D>) {
        if self.active() {
            self.slots.clear();
            self.frame = false;
            self.hold = None;
            p.touches_released();
            p.set_touching(false);
        }
    }

    fn slot(&mut self, touch: Touch) -> Option<usize> {
        let key = Some((touch.device_id, touch.id));
        let known = self.slots.iter().position(|&k| k == key);
        if touch.phase != TouchPhase::Started {
            return known;
        }
        if known.is_some() {
            return None;
        }
        if let Some((i, slot)) = self
            .slots
            .iter_mut()
            .enumerate()
            .skip(1)
            .find(|(_, k)| k.is_none())
        {
            *slot = key;
            return Some(i);
        }
        self.slots.push(key);
        Some(self.slots.len() - 1)
    }
}

impl Input {
    pub(in crate::window) fn touch_wait<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        window: &super::Window,
    ) -> Option<f64> {
        self.touches.hold.as_ref()?;
        let now = p.host().now();
        let mapped = super::pointer_mapped(p, window);
        self.touches.wait(p, now, mapped)
    }

    pub(in crate::window) fn cancel_touches<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
    ) -> Result<(), String> {
        if self.touches.active() {
            self.touches.clear(p);
            p.pointer_lost(p.host().now())?;
        }
        Ok(())
    }

    pub(super) fn touch<D: DataSource>(
        &mut self,
        p: &mut Presenter<D>,
        touch: Touch,
        scale: f64,
        mapped: bool,
        now: f64,
    ) -> Result<(), String> {
        use TouchPhase::*;
        if self.buttons != 0 {
            return Ok(());
        }
        let fingers = &mut self.touches;
        if !mapped {
            // A lift in an unacknowledged viewport cannot complete a press.
            if fingers.active() {
                fingers.clear(p);
                return p.pointer_lost(now);
            }
            return Ok(());
        }
        let Some(slot) = fingers.slot(touch) else {
            return Ok(());
        };
        self.previous_click = None;
        let at = touch.location.to_logical::<f32>(scale);
        let (x, y) = (at.x, at.y);
        let phase = touch.phase;
        if phase == Started && slot == 0 {
            p.set_touching(true);
        }
        if phase == Cancelled && slot == 0 {
            // Wayland cancels the seat's stream. A frame also needs a
            // release outside its bounds so this cannot become a click.
            fingers.clear(p);
            return p.pointer_lost(now);
        }
        if slot != 0
            || fingers
                .hold
                .as_ref()
                .is_some_and(|h| (h.at.0 - x).abs() > SLOP || (h.at.1 - y).abs() > SLOP)
        {
            fingers.hold = None;
        }
        if phase == Ended {
            fingers.wait(p, now, mapped);
            fingers.hold = None;
        }
        let result = p.person_if(now, phase != Cancelled, |p| {
            if slot != 0 {
                let action = match phase {
                    Started => 0,
                    Ended => 1,
                    Moved => 2,
                    Cancelled => 3,
                };
                secondary_pointer(p, slot as i32, action, x, y, PointerKind::Touch, now);
                return Ok(());
            }
            p.set_pointer_kind(PointerKind::Touch);
            match phase {
                Started => {
                    fingers.frame = p.web_pointer(pointer::DOWN, x, y, 1, 1);
                    if !fingers.frame {
                        let at = (x, y);
                        let hit = target(p, at);
                        p.pointer_down_device(at, now, Some(PointerKind::Touch))?;
                        fingers.hold = hit.map(|target| Hold {
                            at,
                            deadline: now + HOLD_MS,
                            target,
                        });
                    }
                }
                Moved if fingers.frame => {
                    p.web_pointer(pointer::MOVE, x, y, 0, 0);
                }
                Ended if fingers.frame => {
                    p.web_pointer(pointer::UP, x, y, 1, 1);
                }
                Moved => {
                    p.pointer_move(x, y, now)?;
                }
                Ended => {
                    p.pointer_up(x, y, now)?;
                }
                Cancelled => unreachable!(),
            }
            Ok(())
        });
        if matches!(phase, Ended | Cancelled) {
            fingers.slots[slot] = None;
            if fingers.slots.iter().all(Option::is_none) {
                fingers.clear(p);
            }
        }
        result
    }
}
