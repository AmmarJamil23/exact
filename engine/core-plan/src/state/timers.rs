//! Interval timers (`after` / `every`, gated and keyed) settled inside each core turn.
use super::*;
use alloc::rc::Rc;

const FRAME_MS: f64 = 1000.0 / 60.0;

/// Frame timer rows store `interval_ms == 0` and beat at the 60 Hz virtual frame.
pub(super) fn row_interval(row: &exact_plan::TimersRow) -> f64 {
    if row.frame {
        FRAME_MS
    } else {
        row.interval_ms as f64
    }
}

/// Virtual 60 Hz frame beat matching Lean's `virtualFrame base k = base + k * 1000 / 60`
/// (`semantics/Contract/Runtime.lean:669`, `LLP 1258.003` D3): multiply before dividing so
/// 6 frames land at exact `base + 100.0 ms` and 60 frames land at exact `base + 1000.0 ms`.
pub(super) fn virtual_frame(base: f64, k: u64) -> f64 {
    base + (k as f64) * 1000.0 / 60.0
}

#[derive(Clone)]
pub(super) struct TimerSlot {
    gate: Vec<Step>,
    key: Vec<Step>,
    pub(super) armed: bool,
    pub(super) current_key: Option<Value>,
    pub(super) next_ms: f64,
    /// Virtual-frame anchor and beat counter (`k >= 1`) for `every(frame)` timers.
    pub(super) frame_base: f64,
    pub(super) frame_k: u64,
    /// True when the last live firing re-keyed or re-armed this timer so live completion
    /// rescheduling anchors at `done + interval` rather than the discarded `nominal` phase.
    pub(super) rearmed_live: bool,
}

#[derive(Clone, Debug)]
pub(super) struct TimerUpdate {
    index: usize,
    armed: bool,
    key: Option<Value>,
    next_ms: f64,
    frame_base: f64,
}

pub(super) fn init<const DATA: bool>(
    p: &Plan,
    lower: fn(&[u8]) -> Result<Vec<Step>, String>,
    state: &mut State,
    questions: &BTreeMap<usize, exact_core_data::Question>,
) -> Result<(), String> {
    let root = &p.timers[..p.root_timers()];
    if root.is_empty() {
        return Ok(());
    }
    let now = state.now_ms;
    let mut slots = Vec::with_capacity(root.len());
    let expression = |enabled, code| {
        if enabled {
            lower(&p.code_at(code))
        } else {
            Ok(Vec::new())
        }
    };
    for row in root {
        let immediate = !(row.gated || row.keyed || row.change);
        slots.push(TimerSlot {
            gate: expression(row.gated, row.gate)?,
            key: expression(row.keyed, row.key)?,
            armed: immediate,
            current_key: None,
            next_ms: if immediate {
                if row.frame {
                    virtual_frame(now, 1)
                } else {
                    now + row_interval(row)
                }
            } else {
                f64::INFINITY
            },
            frame_base: now,
            frame_k: 1,
            rearmed_live: false,
        });
    }
    state.timers = slots;
    let changes = BTreeMap::new();
    let updates = gate_step::<DATA>(p, state, &changes, Some(questions), now)
        .map_err(|e| format!("timer boot: {e:?}"))?;
    apply(&mut state.timers, updates);
    Ok(())
}

/// Evaluate gated/keyed timers against the candidate settled state inside the turn's
/// transaction boundary. A trap or non-key value refuses the whole turn cleanly.
pub(super) fn gate_step<const DATA: bool>(
    p: &Plan,
    state: &State,
    changes: &BTreeMap<usize, Value>,
    questions: Option<&BTreeMap<usize, exact_core_data::Question>>,
    now_ms: f64,
) -> Result<Vec<TimerUpdate>, ActionError> {
    if state.timers.is_empty() {
        return Ok(Vec::new());
    }
    let mut updates = Vec::new();
    let mut scope = None;
    for (i, (row, slot)) in p.timers.iter().zip(&state.timers).enumerate() {
        if !(row.gated || row.keyed) {
            continue;
        }
        let scope = scope.get_or_insert_with(|| {
            let mut s = Image::<DATA>::new(state, changes);
            s.questions = questions;
            s
        });
        if let Some(update) = transition::<DATA>(p, state, i, slot, scope, now_ms)? {
            updates.push(update);
        }
    }
    Ok(updates)
}

/// A gated or keyed timer's next arming against `scope`, when it changes: `None` keeps
/// the slot as it is. The root's timers and each framed instance's share it.
#[allow(clippy::too_many_arguments)]
pub(super) fn transition<const DATA: bool>(
    p: &Plan,
    state: &State,
    index: usize,
    slot: &TimerSlot,
    scope: &mut Image<'_, DATA>,
    now_ms: f64,
) -> Result<Option<TimerUpdate>, ActionError> {
    let row = &p.timers[index];
    let run = state.run.ok_or(ActionError::MissingRouter)?;
    let on =
        !row.gated || run(&slot.gate, p, scope).map_err(ActionError::Trap)? == Value::Bool(true);
    let key = if row.keyed && on {
        // Scalar equality treats signed zeros alike and compares text by bytes.
        let value = run(&slot.key, p, scope).map_err(ActionError::Trap)?;
        match value {
            Value::Number(n) if !n.is_finite() => {
                return Err(ActionError::Trap(Trap::NonFiniteKey { pc: 0 }));
            }
            Value::Number(_) | Value::Bool(_) | Value::HeapStr(_) | Value::InlineStr(_) => {
                Some(value)
            }
            _ => {
                return Err(ActionError::Trap(Trap::TypeMismatch {
                    pc: 0,
                    op: Opcode::Return,
                }))
            }
        }
    } else {
        None
    };
    if slot.armed == on && slot.current_key == key {
        return Ok(None);
    }
    let next_ms = if !on {
        f64::INFINITY
    } else if row.change && row.interval_ms == 0 {
        state.change_key.unwrap_or(now_ms)
    } else if row.frame {
        virtual_frame(now_ms, 1)
    } else {
        let interval = row_interval(row);
        #[cfg(not(exact_literal_timers))]
        let interval = if row.interval_ms == 0 {
            let code = p
                .delay_for_timer(exact_plan::TimersId(index as u32))
                .ok_or(ActionError::TaskInterval)?;
            let delay = state
                .bodies
                .resolve(p, code)
                .map_err(|_| ActionError::Trap(Trap::Malformed { pc: 0 }))?;
            let Value::Number(ms) = run(&delay, p, scope).map_err(ActionError::Trap)? else {
                return Err(ActionError::TaskInterval);
            };
            if !ms.is_finite()
                || !(1.0..=u32::MAX as f64).contains(&ms)
                || ms != crate::vocab::float::floor(ms)
            {
                return Err(ActionError::TaskInterval);
            }
            ms
        } else {
            interval
        };
        now_ms + interval
    };
    Ok(Some(TimerUpdate {
        index,
        armed: on,
        key,
        next_ms,
        frame_base: now_ms,
    }))
}

pub(super) fn apply(timers: &mut [TimerSlot], updates: Vec<TimerUpdate>) {
    for u in updates {
        apply_update(&mut timers[u.index], u);
    }
}

fn apply_update(slot: &mut TimerSlot, u: TimerUpdate) {
    slot.armed = u.armed;
    slot.current_key = u.key;
    slot.next_ms = u.next_ms;
    slot.frame_base = u.frame_base;
    slot.frame_k = 1;
    slot.rearmed_live = false;
}

pub(super) fn due(timers: &[TimerSlot], plan: &Plan, pending: bool) -> Option<(f64, usize)> {
    timers
        .iter()
        .enumerate()
        .filter(|(_, t)| t.armed && t.next_ms.is_finite())
        .filter(|(i, _)| !pending || plan.timers[*i].wait != 2)
        .map(|(i, t)| (t.next_ms, i))
        .min_by(|(a, ia), (b, ib)| {
            a.total_cmp(b)
                .then((plan.timers[*ia].wait == 4).cmp(&(plan.timers[*ib].wait == 4)))
                .then(ia.cmp(ib))
        })
}

/// The first beat of a timer's phase (`beat + k * interval`) strictly after `t` and `beat`.
pub(super) fn beat_after(beat: f64, interval: f64, t: f64) -> f64 {
    let mut k = (crate::vocab::float::floor((t - beat) / interval) + 1.0).max(1.0);
    while k > 1.0 && beat + (k - 1.0) * interval > t {
        k -= 1.0;
    }
    while beat + k * interval <= t {
        k += 1.0;
    }
    beat + k * interval
}

/// The slot a step fires: the root's by row, or one mounted instance's by row and address.
type Key = (usize, Option<Rc<str>>);

fn slot_mut<'a>(state: &'a mut State, key: &Key) -> Option<&'a mut TimerSlot> {
    match &key.1 {
        None => state.timers.get_mut(key.0),
        Some(address) => {
            (state.instance_timers.get_mut(&(key.0, address.clone()))).map(|t| &mut t.slot)
        }
    }
}

/// Fire one due interval timer in its own turn. A framed def's row fires its earliest
/// due instance, its action in the instance's frame.
#[inline(never)]
pub(super) fn step<const DATA: bool, const SELECT: u32>(
    session: &mut Session<DATA, SELECT>,
    index: usize,
    live: bool,
    cutoff: f64,
) -> Result<Vec<SlotsId>, ActionError> {
    let state = session.state.as_mut().ok_or(ActionError::MissingRouter)?;
    let (key, context) = if index >= state.timers.len() {
        let Some((address, t)) = (state.instance_timers.iter())
            .filter(|((i, _), t)| *i == index && t.slot.armed && t.slot.next_ms.is_finite())
            .min_by(|(ka, a), (kb, b)| a.slot.next_ms.total_cmp(&b.slot.next_ms).then(ka.cmp(kb)))
            .map(|((_, address), t)| (address.clone(), t))
        else {
            return Ok(Vec::new());
        };
        ((index, Some(address)), t.context.clone())
    } else {
        ((index, None), Context::default())
    };
    let row = &session.plan.timers[index];
    let (once, is_frame, interval, action) = (
        row.once || row.change,
        row.frame,
        row_interval(row),
        row.action,
    );
    let old_change_key = state.change_key;
    let slot = slot_mut(state, &key).ok_or(ActionError::MissingRouter)?;
    let nominal = slot.next_ms;
    let old_key = slot.current_key.clone();
    let next_k = slot.frame_k.saturating_add(1);
    let next_ms = if once {
        f64::INFINITY
    } else if live {
        beat_after(nominal, interval, session.now_ms.max(cutoff))
    } else if is_frame {
        virtual_frame(slot.frame_base, next_k)
    } else {
        nominal + interval
    };
    if !once && (!next_ms.is_finite() || next_ms <= nominal) {
        return Err(ActionError::ClockOutOfRange);
    }
    slot.next_ms = next_ms;
    if is_frame && !live {
        slot.frame_k = next_k;
    }
    slot.rearmed_live = false;
    state.change_key = Some(nominal);
    let result = session.invoke(action, &[], context, |_, _| Ok(()));
    if let Some(state) = session.state.as_mut() {
        state.change_key = old_change_key;
    }
    if live && !once && result.is_ok() {
        let done = session.now_ms;
        if let Some(state) = session.state.as_mut() {
            if let Some(address) = &key.1 {
                if let Some(t) = state.instance_timers.get_mut(&(index, address.clone())) {
                    t.fired = Some(nominal);
                }
            }
            if let Some(slot) = slot_mut(state, &key).filter(|slot| slot.armed) {
                if slot.current_key == old_key && slot.next_ms == next_ms {
                    slot.next_ms = beat_after(nominal, interval, done.max(cutoff));
                } else {
                    slot.rearmed_live = true;
                    slot.next_ms = done + interval;
                }
            }
        }
    }
    result
}

pub(super) fn reschedule_live(
    row: &exact_plan::TimersRow,
    slot: &mut TimerSlot,
    nominal: f64,
    done: f64,
    cutoff: f64,
) {
    if !(row.once || row.change) && slot.armed {
        let interval = row_interval(row);
        slot.next_ms = if slot.rearmed_live {
            done + interval
        } else {
            beat_after(nominal, interval, done.max(cutoff))
        };
    }
}

/// One framed def's timer in one mounted instance: its slot and the context its gate,
/// key, delay and action run in (`LLP 1243.002` D1).
#[derive(Clone)]
pub(super) struct Instance {
    pub(super) slot: TimerSlot,
    pub(super) context: Context<Value>,
    /// The nominal time of a live firing that the host's completion sample reschedules.
    pub(super) fired: Option<f64>,
}

/// Each mounted instance's timers, by timer index and instance address.
pub(super) type Instances = BTreeMap<(usize, Rc<str>), Instance>;

/// The instance timers a turn leaves, staged inside it as [`gate_step`] stages the root's:
/// an instance that mounts arms its def's timers (from `now_ms`, as the root's arm at
/// boot), one that unmounts drops them, and every gated or keyed one re-reads its gate,
/// key and delay in the instance's candidate frame, so a refusal refuses the turn.
pub(super) fn reconcile<const DATA: bool>(
    p: &Plan,
    state: &State,
    live: &[&exact_core::keyed::instances::Instances<Value>],
    changes: &BTreeMap<usize, Value>,
    locals: &LocalWrites<Value>,
    questions: Option<&BTreeMap<usize, exact_core_data::Question>>,
    now_ms: f64,
) -> Result<Instances, ActionError> {
    let mut next = Instances::new();
    let malformed = |_| ActionError::Trap(Trap::Malformed { pc: 0 });
    for instances in live {
        for (address, use_id, context) in instances.component_uses(locals) {
            let def = p.component_use(exact_plan::ComponentUsesId(use_id)).def;
            let Some(row) = p.component_def_timers.iter().find(|r| r.def == def) else {
                continue;
            };
            for index in row.timers.start..row.timers.start + row.timers.len {
                let index = index as usize;
                let key = (index, Rc::<str>::from(address));
                let t = &p.timers[index];
                let mut timer = match state.instance_timers.get(&key) {
                    Some(old) => old.clone(),
                    None => {
                        let code = |on, code| match on {
                            true => state.bodies.resolve(p, code).map(|s| s.to_vec()),
                            false => Ok(Vec::new()),
                        };
                        let immediate = !(t.gated || t.keyed || t.change);
                        Instance {
                            slot: TimerSlot {
                                gate: code(t.gated, t.gate).map_err(malformed)?,
                                key: code(t.keyed, t.key).map_err(malformed)?,
                                armed: immediate,
                                current_key: None,
                                next_ms: match (immediate, t.frame) {
                                    (false, _) => f64::INFINITY,
                                    (true, true) => virtual_frame(now_ms, 1),
                                    (true, false) => now_ms + row_interval(t),
                                },
                                frame_base: now_ms,
                                frame_k: 1,
                                rearmed_live: false,
                            },
                            context: context.clone(),
                            fired: None,
                        }
                    }
                };
                timer.context = context.clone();
                if t.gated || t.keyed {
                    let mut scope = Image::<DATA>::new(state, changes);
                    scope.questions = questions;
                    scope.context = context.clone();
                    if let Some(u) =
                        transition::<DATA>(p, state, index, &timer.slot, &mut scope, now_ms)?
                    {
                        apply_update(&mut timer.slot, u);
                    }
                }
                next.insert(key, timer);
            }
        }
    }
    Ok(next)
}

/// The first due instance timer, as [`due`] orders the root's.
pub(super) fn instance_due(timers: &Instances, plan: &Plan, pending: bool) -> Option<(f64, usize)> {
    timers
        .iter()
        .filter(|(_, t)| t.slot.armed && t.slot.next_ms.is_finite())
        .filter(|((i, _), _)| !pending || plan.timers[*i].wait != 2)
        .map(|((i, _), t)| (t.slot.next_ms, *i))
        .min_by(|(a, ia), (b, ib)| a.total_cmp(b).then(ia.cmp(ib)))
}

#[cfg(test)]
mod tests;
