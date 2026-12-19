use super::*;
#[cfg(all(feature = "app-modules", not(exact_core_no_std)))]
mod subscriptions;
use crate::input::WindowCommit;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_core::door::DoorVerdict;
use exact_core::CoreVerdict;
use exact_core_plan::{
    host_facts::{self, HostFacts},
    kept, ActionError, Due, TicketState, WorkCapability,
};

#[derive(Clone, Debug)]
pub struct Capability {
    pub(super) record: WorkCapability,
    info: CapabilityInfo,
    stamp: reply_authority::ReplyStamp,
}

impl Capability {
    pub fn ticket(&self) -> Ticket {
        self.record.ticket()
    }

    pub fn info(&self) -> CapabilityInfo {
        self.info.clone()
    }
}

/// Products without sources link no delivery, release or replay handlers.
pub trait DataPath {
    /// Check the owner before handing queued HTTP work to a transport in the same turn.
    fn http_owner(&self, _: &Capability) -> Option<HttpOwner<'_>> {
        None
    }
    fn deliver_reply(&mut self, _: &Capability, _: Reply) -> Verdict {
        Verdict::UnknownCapability
    }
    #[cfg(feature = "ssr")]
    fn deliver_reply_unlanded(&mut self, _: &Capability, _: Reply) -> Verdict {
        Verdict::UnknownCapability
    }
    fn check_reply_admitted(&self, cap: &Capability) -> Result<(), Verdict>;
    #[cfg(not(exact_core_no_std))]
    fn replay_delivered(&mut self, _: &Capability, _: Reply, _: Option<Arrival>) -> Verdict {
        Verdict::UnknownCapability
    }
    fn issued_deadline(&self) -> Option<Deadline>;
    fn clock_due(&mut self, by_ms: Option<f64>) -> Option<Verdict>;
    #[cfg(not(exact_core_no_std))]
    fn clock_due_armed(
        &mut self,
        arm: &ArmedDeadline,
        end: f64,
        arrival: Option<Arrival>,
    ) -> (Verdict, bool);
    fn live_due(&mut self, arrival_ms: f64);
    fn released_http(&mut self) -> Vec<Work<Capability>> {
        Vec::new()
    }
    fn released_calls(&mut self) -> Vec<Call<Capability>> {
        Vec::new()
    }
    fn cancelled_work(&mut self) -> Vec<Ticket> {
        Vec::new()
    }
    fn work_events(&mut self) -> exact_core_plan::WorkEvents {
        exact_core_plan::WorkEvents::default()
    }
}

#[cfg(not(exact_core_no_std))]
fn advance_to<const DATA: bool, const SELECT: u32>(
    session: &mut exact_core_plan::Session<DATA, SELECT>,
    target: f64,
) {
    let by = (target - session.now()).max(0.);
    if by > 0. {
        let _ = session.advance(by);
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32> DataPath
    for CoreEngine<false, EDITS, ROUTES, SELECT>
{
    fn check_reply_admitted(&self, cap: &Capability) -> Result<(), Verdict> {
        Err(if cap.info.session != self.view.scene.session() {
            Verdict::WrongSession
        } else {
            Verdict::UnknownCapability
        })
    }
    fn issued_deadline(&self) -> Option<Deadline> {
        (SELECT & (exact_core_plan::TIMERS | exact_core_plan::CARRIED) != 0)
            .then(|| self.session_deadline())
            .flatten()
    }
    fn clock_due(&mut self, by_ms: Option<f64>) -> Option<Verdict> {
        (SELECT & (exact_core_plan::TIMERS | exact_core_plan::CARRIED) != 0)
            .then(|| self.run_clock_due(by_ms))
            .flatten()
    }
    #[cfg(not(exact_core_no_std))]
    fn clock_due_armed(
        &mut self,
        arm: &ArmedDeadline,
        end: f64,
        arrival: Option<Arrival>,
    ) -> (Verdict, bool) {
        if const { SELECT & (exact_core_plan::TIMERS | exact_core_plan::CARRIED) != 0 } {
            self.drive_due_with_live(end, Some((arm, arrival)), None)
        } else {
            (Verdict::Accepted, false)
        }
    }
    fn live_due(&mut self, arrival_ms: f64) {
        if const { SELECT & (exact_core_plan::TIMERS | exact_core_plan::CARRIED) != 0 } {
            self.run_live_due(arrival_ms);
        }
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32> DataPath
    for CoreEngine<true, EDITS, ROUTES, SELECT>
{
    fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        CoreEngine::deliver_reply(self, cap, reply)
    }
    #[cfg(feature = "ssr")]
    fn deliver_reply_unlanded(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        CoreEngine::deliver_reply_with_land(self, cap, reply, false)
    }
    fn check_reply_admitted(&self, cap: &Capability) -> Result<(), Verdict> {
        CoreEngine::check_reply_admitted_data(self, cap)
    }
    fn http_owner(&self, cap: &Capability) -> Option<HttpOwner<'_>> {
        self.live_http(cap)
    }
    #[cfg(not(exact_core_no_std))]
    fn replay_delivered(
        &mut self,
        cap: &Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict {
        CoreEngine::replay_deliver_reply(self, cap, reply, arrival)
    }
    fn issued_deadline(&self) -> Option<Deadline> {
        self.session_deadline()
    }
    fn clock_due(&mut self, by_ms: Option<f64>) -> Option<Verdict> {
        self.run_clock_due(by_ms)
    }
    #[cfg(not(exact_core_no_std))]
    fn clock_due_armed(
        &mut self,
        arm: &ArmedDeadline,
        end: f64,
        arrival: Option<Arrival>,
    ) -> (Verdict, bool) {
        self.drive_due_with_live(end, Some((arm, arrival)), None)
    }
    fn live_due(&mut self, arrival_ms: f64) {
        self.run_live_due(arrival_ms);
    }
    fn released_http(&mut self) -> Vec<Work<Capability>> {
        CoreEngine::released_http(self)
    }
    fn released_calls(&mut self) -> Vec<Call<Capability>> {
        Calls::take_calls(self)
    }
    fn cancelled_work(&mut self) -> Vec<Ticket> {
        let cancelled = self
            .session
            .as_mut()
            .map_or_else(Vec::new, |s| s.take_cancelled());
        if let Some(store) = self.kept.as_deref_mut() {
            for ticket in &cancelled {
                store.conditional.remove(ticket);
            }
        }
        cancelled
    }
    fn work_events(&mut self) -> exact_core_plan::WorkEvents {
        self.session
            .as_mut()
            .map_or_else(exact_core_plan::WorkEvents::default, |s| s.work_events())
    }
}

/// Outbound `postMessage(text, target)` command emitted by a committed action (`LLP 1221.000` D4.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceMessage {
    pub target: String,
    pub text: String,
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<false, EDITS, ROUTES, SELECT>
{
    pub fn set_window_page(&mut self, _focused: bool, _kept: bool, _restores: u16) -> Verdict {
        Verdict::Accepted
    }

    pub fn set_window_focus(&mut self, _focused: bool) -> Verdict {
        Verdict::Accepted
    }

    /// Data-free products carry no `exactSurface(name)` records.
    pub fn set_surface_record(&mut self, _name: &str, _json: Option<&str>) -> Verdict {
        Verdict::Dropped
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Pair the wall sample with the session's elapsed reading without advancing
    /// the session clock or spending its armed deadline.
    #[cfg(any(exact_wall_clock, feature = "development"))]
    pub fn refresh_wall_clock(&mut self) -> Result<(), &'static str> {
        let Some(session) = &self.session else {
            return Ok(());
        };
        let now = session.now();
        #[cfg(not(exact_core_no_std))]
        let now = self.read_live_now().unwrap_or(now);
        self.sample_wall_clock(now)
    }

    #[cfg(any(exact_wall_clock, feature = "development"))]
    pub(super) fn sample_wall_clock(&mut self, elapsed: f64) -> Result<(), &'static str> {
        let Some(sample) = self.timing.wall_clock else {
            return Ok(());
        };
        self.try_update_host_facts(|facts| {
            let (epoch, offset) = sample(facts)?;
            facts.epoch_at_zero = epoch - elapsed;
            facts.utc_offset = offset;
            Ok(())
        })
    }

    fn try_update_host_facts(
        &mut self,
        update: impl FnOnce(&mut HostFacts) -> Result<(), &'static str>,
    ) -> Result<(), &'static str> {
        let mut next = self
            .host
            .facts
            .as_deref()
            .or_else(|| self.session.as_ref().and_then(|s| s.host_facts()))
            .cloned()
            .unwrap_or_default();
        update(&mut next)?;
        if let Some(session) = self.session.as_mut() {
            let changed = session
                .update_host_facts(next.clone())
                .map_err(|_| "host facts refused; check the observing resources")?;
            if changed {
                self.view.status.changed(false);
            }
        }
        self.host.facts = Some(Box::new(next));
        Ok(())
    }

    /// A check has no arguments. All requests in a turn join the same transfer.
    pub fn take_delivery_check(&mut self) -> bool {
        self.session.as_mut().is_some_and(|session| {
            !session
                .drain_command_overloads(|name, n| {
                    name == exact_core_plan::DELIVERY_CHECK && n == 0
                })
                .is_empty()
        })
    }

    pub fn delivery_checked(&mut self, status: u8, seq: u64, staged: bool) -> Verdict {
        if !DATA {
            return Verdict::Accepted;
        }
        match self.try_update_host_facts(|facts| {
            facts.delivery.check_status = status;
            facts.delivery.seq = seq;
            facts.delivery.staged = staged;
            Ok(())
        }) {
            Ok(()) => Verdict::Accepted,
            Err(_) => Verdict::CommitRefused,
        }
    }

    /// Deliver each committed clipboard argument in action order.
    pub fn take_clipboard_writes(&mut self, mut write: impl FnMut(&str)) {
        if let Some(session) = self.session.as_mut() {
            let plan = &self.plan;
            let copy = |name: &str| exact_core_plan::clipboard_command(plan, name);
            for (name, args) in session.drain_matching_commands(copy) {
                let text = match (plan.module_named(&name), args.as_slice()) {
                    (None, [value]) => value.as_str(),
                    (Some(_), [exact_plan::Value::Record(fields)]) if fields.len() == 1 => {
                        fields[0].as_str()
                    }
                    _ => None,
                };
                if let Some(text) = text {
                    write(text);
                }
            }
        }
    }

    /// Deliver committed cues in action order as indices into [`exact_plan::HAPTIC_KINDS`].
    pub fn take_haptics(&mut self, mut emit: impl FnMut(u8)) {
        if let Some(session) = self.session.as_mut() {
            for args in session.drain_named_commands("haptic") {
                if let Some(kind) = (args.len() == 1).then(|| args[0].as_str()).flatten() {
                    // Computed strings can fall outside the vocabulary checked for literals.
                    if let Some(code) = exact_plan::HAPTIC_KINDS.iter().position(|&n| n == kind) {
                        emit(code as u8);
                    }
                }
            }
        }
    }

    /// Drains queued `postMessage(text, target)` commands in FIFO order (`LLP 1221.000` D4.3).
    pub fn take_surface_messages(&mut self) -> Vec<crate::SurfaceMessage> {
        core::mem::take(&mut self.window.surface_messages)
    }

    /// Pops the oldest queued `postMessage(text, target)` command in FIFO order.
    pub fn pop_surface_message(&mut self) -> Option<crate::SurfaceMessage> {
        (!self.window.surface_messages.is_empty()).then(|| self.window.surface_messages.remove(0))
    }

    fn session_deadline(&self) -> Option<Deadline> {
        let session = self.session.as_ref()?;
        let (at_ms, _) = session.due_for_clock(self.timing.clock.is_some())?;
        Some(Deadline {
            at_ms,
            now_ms: session.now(),
            tolerance_ms: 0.,
        })
    }

    fn run_clock_due(&mut self, by_ms: Option<f64>) -> Option<Verdict> {
        let first = self.session_deadline()?;
        if by_ms.is_none() && self.timing.clock.is_some() {
            return None;
        }
        #[cfg_attr(exact_core_no_std, allow(unused_mut))]
        let mut end = self.timing.cutoff(first, by_ms)?;
        #[cfg(not(exact_core_no_std))]
        let live_end = (by_ms.is_some() && self.timing.clock.is_some()).then(|| {
            end = self.read_live_now().map_or(end, |live| end.max(live));
            end
        });
        #[cfg(exact_core_no_std)]
        let live_end = None;
        if first.at_ms > end {
            return None;
        }
        let (verdict, halted) = self.drive_due_with_live(end, None, live_end);
        if !halted {
            let session = self.session.as_mut().unwrap();
            let remaining = end - session.now();
            if remaining > 0. {
                session
                    .advance(remaining)
                    .expect("validated clock interval");
                self.record(
                    Cause::Event(Event::Clock {
                        by_ms: Some(remaining),
                    }),
                    Verdict::Accepted,
                    Vec::new(),
                );
            }
        }
        Some(verdict)
    }

    fn run_live_due(&mut self, arrival_ms: f64) {
        let Some(first) = self.session_deadline() else {
            return;
        };
        #[cfg(not(exact_core_no_std))]
        if self.timing.arm.uncaptured_live && !self.timing.arm.selected {
            let is_timer = self
                .session
                .as_ref()
                .and_then(|s| s.due_for_clock(true))
                .is_some_and(|(_, due)| !due.is_mutation());
            if is_timer {
                return;
            }
        }
        if !(first.at_ms..=exact_core_plan::MAX_CLOCK).contains(&arrival_ms) {
            return;
        }
        let Some(sample) = self.timing.clock.as_mut().map(|clock| clock()) else {
            return;
        };
        let valid = (first.now_ms..=exact_core_plan::MAX_CLOCK).contains(&sample);
        self.drive_due_with_live(
            arrival_ms.min(if valid { sample } else { first.now_ms }),
            None,
            None,
        );
    }

    fn due_action(&self, due: Due) -> Option<exact_plan::ActionsId> {
        due.action(&self.plan)
    }

    pub(super) fn run_firing(
        &mut self,
        due: Due,
        live: bool,
        cutoff: f64,
        windows: &mut WindowCommit,
    ) -> (Verdict, Vec<Write>) {
        let session = self.session.as_mut().expect("open session");
        #[cfg(not(exact_core_no_std))]
        session.clear_last_write_pcs();
        match session.run_due_at(live, cutoff) {
            Ok(slots) => {
                windows.append(self.project_changes(&slots, false));
                let mut writes = Vec::new();
                self.append_writes(&slots, &mut writes);
                (Verdict::Accepted, writes)
            }
            Err(error) => {
                let (reason, verdict) = refusal::Reason::delivery(self.due_action(due), error);
                self.log.refused.push((self.recorded(), reason));
                (verdict, Vec::new())
            }
        }
    }

    pub(super) fn drive_due_with_live(
        &mut self,
        end: f64,
        armed: Option<(&ArmedDeadline, Option<Arrival>)>,
        pre_sampled_live: Option<f64>,
    ) -> (Verdict, bool) {
        let mut result = Verdict::Accepted;
        let mut halted = false;
        let live = self.timing.clock.is_some();
        #[cfg(not(exact_core_no_std))]
        let live_start = if live {
            pre_sampled_live.or_else(|| self.read_live_now())
        } else {
            None
        };
        #[cfg(exact_core_no_std)]
        let live_start: Option<f64> = {
            let _ = pre_sampled_live;
            None
        };
        let cutoff = live_start.map_or(end, |sample| end.min(sample));
        // A host presents once per batch. An authored test presents between firings.
        #[cfg(not(exact_core_no_std))]
        let mut refresh_frames = true;
        let mut windows = WindowCommit::default();
        let mut live_fired: Vec<(usize, Due, f64)> = Vec::new();
        // Bound total commits across timestamps on `Event::Clock` seeks as well as live advances,
        // while keeping armed `post_deadline` seeks resumable up to their existing per-timestamp cap.
        let limit_total = live || armed.is_none();
        let seek = self.timing.authored_seek();
        let completed = Session::visit_clock_batch_on(
            self,
            |engine| engine.session.as_mut().unwrap(),
            cutoff,
            limit_total,
            live,
            seek.map_or(0, |(_, fired)| fired),
            |engine, at, due, through| {
                #[cfg(not(exact_core_no_std))]
                if refresh_frames {
                    refresh_frames = false;
                    engine.sync_geometry_frames();
                }
                #[cfg(all(
                    feature = "development",
                    not(exact_core_no_std),
                    not(exact_core_product)
                ))]
                let details = engine.dev_snapshot_slots().map(|old| {
                    let handler = engine
                        .due_action(due)
                        .map(|a| engine.plan.str(engine.plan.action(a).name).to_owned());
                    (old, handler)
                });
                let session = engine.session.as_mut().unwrap();
                // On a seek, only the next app deadline or the destination can
                // observe the presentation. Keep the nominal deadline for replay.
                let sample_at = if !live && matches!(due, Due::LiveTime) {
                    session
                        .task_due(false)
                        .map_or(*through, |(next, _)| next.min(*through))
                } else {
                    at
                };
                let by = (sample_at - session.now()).max(0.);
                let target_now = live_start.unwrap_or(sample_at);
                let advance_by = (target_now - session.now()).max(0.);
                session
                    .advance(advance_by)
                    .expect("validated clock interval");
                let (verdict, writes) = engine.run_firing(due, live, cutoff, &mut windows);
                let (cause, arrival) = match armed {
                    Some((arm, arrival)) => (
                        Cause::ClockFired(Box::new(ClockFiring {
                            arm: *arm,
                            now_ms: target_now,
                            step: Some(ClockStep {
                                scheduled_ms: Some(at),
                                by_ms: by,
                            }),
                            live: live_start.map(|s| exact_engine_api::LiveClockStep {
                                cutoff_ms: cutoff,
                                samples: vec![s],
                            }),
                            arrival,
                        })),
                        arrival,
                    ),
                    None => (Cause::Event(Event::Clock { by_ms: Some(by) }), None),
                };
                let turn_pos = engine.log.turns.len();
                let verdict = engine.record_turn(cause, verdict, writes, arrival);
                halted |= verdict != Verdict::Accepted && matches!(due, Due::Timer(_));
                // A resize handler can release work too. Finish this deadline
                // before the test host supplies replies for the whole turn.
                if seek.is_some() && !engine.log.turns[turn_pos].released.is_empty() {
                    *through = at;
                    halted = true;
                }
                #[cfg(all(
                    feature = "development",
                    not(exact_core_no_std),
                    not(exact_core_product)
                ))]
                if let Some((old, handler)) = details {
                    engine.describe_last_turn(None, handler, old, false);
                    refresh_frames = engine.authored_test();
                }
                if verdict != Verdict::Accepted && result == Verdict::Accepted {
                    result = verdict;
                }
                #[cfg(not(exact_core_no_std))]
                engine.timing.arm.commit_arrival(arrival);
                if live && verdict == Verdict::Accepted {
                    live_fired.push((turn_pos, due, at));
                }
                verdict == Verdict::Accepted
            },
        );
        #[cfg(not(exact_core_no_std))]
        if live && !live_fired.is_empty() {
            if let (Some(done), Some(session)) = (
                pre_sampled_live.or_else(|| self.read_live_now()),
                self.session.as_mut(),
            ) {
                advance_to(session, done);
                for &(pos, due, at) in &live_fired {
                    session.reschedule_live_due(due, at, done, cutoff);
                    if let Some(Cause::ClockFired(f)) =
                        self.log.turns.get_mut(pos).map(|t| &mut t.cause)
                    {
                        if let Some(info) = f.live.as_mut() {
                            info.samples.push(done);
                        }
                    }
                }
            }
        }
        self.apply_changes(windows);
        if !completed && result == Verdict::Accepted {
            result = Verdict::CommitRefused;
        }
        (result, !completed || halted)
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn replay_single_clock_step(
        &mut self,
        firing: &ClockFiring,
        step: ClockStep,
    ) -> Verdict {
        let live = firing.live.is_some();
        let (cutoff, start_now, end_now) = match &firing.live {
            Some(info) => {
                let [start, .., end] = info.samples.as_slice() else {
                    return Verdict::StaleGeneration;
                };
                (info.cutoff_ms, *start, *end)
            }
            None => (firing.now_ms, firing.now_ms, firing.now_ms),
        };
        self.sync_geometry_frames();
        let session = self.session.as_mut().expect("open session");
        let scheduled = session.due_for_clock(live).filter(|(at, _)| *at <= cutoff);
        if scheduled.map(|(at, _)| at) != step.scheduled_ms {
            return Verdict::StaleGeneration;
        }
        advance_to(session, start_now);
        let mut windows = WindowCommit::default();
        let (verdict, writes) = match scheduled {
            Some((_, due)) => self.run_firing(due, live, cutoff, &mut windows),
            None => (Verdict::Accepted, Vec::new()),
        };
        if live && verdict == Verdict::Accepted {
            let session = self.session.as_mut().unwrap();
            advance_to(session, end_now);
            if let Some((at, due)) = scheduled {
                session.reschedule_live_due(due, at, end_now, cutoff);
            }
        }
        let verdict = self.record_turn(
            Cause::ClockFired(Box::new(firing.clone())),
            verdict,
            writes,
            firing.arrival,
        );
        self.timing.arm.commit_arrival(firing.arrival);
        self.apply_changes(windows);
        verdict
    }
}

impl<const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<true, EDITS, ROUTES, SELECT>
{
    pub(super) fn capability(&mut self, record: WorkCapability) -> Capability {
        let (info, stamp) = self
            .reply_epoch
            .as_mut()
            .expect("selected data carrier")
            .issue_for_owner(self.view.scene.session(), record.ticket(), record.ticket());
        Capability {
            record,
            info,
            stamp,
        }
    }

    /// A read-only check for hosts cancelling work as its owning screen retires.
    /// Delivery checks the capability again before applying a reply.
    pub fn accepts_reply(&self, cap: &Capability) -> bool {
        self.check_reply_admitted_data(cap).is_ok()
    }

    fn check_reply_admitted_data(&self, cap: &Capability) -> Result<(), Verdict> {
        if cap.info.session != self.view.scene.session() {
            return Err(Verdict::WrongSession);
        }
        let (Some(session), Some(epoch)) = (&self.session, &self.reply_epoch) else {
            return Err(Verdict::StaleGeneration);
        };
        let verdict = epoch.admit(self.view.scene.session(), &cap.info, &cap.stamp, |ticket| {
            let verdict = match session.work_state(cap.record) {
                TicketState::Live => Verdict::Queued,
                TicketState::Consumed => Verdict::Consumed,
                TicketState::Cancelled => Verdict::Cancelled,
                TicketState::Unknown => return None,
            };
            Some((ticket, verdict))
        });
        if verdict == Verdict::Queued {
            Ok(())
        } else {
            Err(verdict)
        }
    }

    /// Deliver a contiguous batch of ready replies in FIFO order before one projection pass.
    pub fn deliver_batch(
        &mut self,
        deliveries: impl IntoIterator<Item = (Capability, Reply)>,
    ) -> Vec<Verdict> {
        deliveries
            .into_iter()
            .map(|(c, r)| self.deliver(&c, r))
            .collect()
    }

    #[cfg(not(exact_core_no_std))]
    fn drive_live_due(&mut self, now: f64, arrival: Option<Arrival>) {
        let due = self
            .session
            .as_ref()
            .and_then(|s| s.due_for_clock(true))
            .is_some_and(|(at, d)| at <= now && !d.is_mutation());
        if due {
            if let Some(arm) = self.internal_arm() {
                let _ = self.drive_due_with_live(now, Some((&arm, arrival)), Some(now));
                self.timing.arm.retire();
            }
        }
    }

    #[cfg(exact_core_no_std)]
    pub(super) fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        let (verdict, writes) = self.land_reply_mode(cap, reply, None, true);
        self.record(Cause::Deliver(cap.record.ticket()), verdict, writes)
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn deliver_reply(&mut self, cap: &Capability, reply: Reply) -> Verdict {
        let live_now = (cap.info.session == self.view.scene.session()
            && self
                .session
                .as_ref()
                .is_some_and(|s| matches!(s.work_state(cap.record), TicketState::Live)))
        .then(|| self.read_live_now())
        .flatten();
        let arrival = live_now.and_then(|t| {
            Arrival::try_from(t)
                .ok()
                .and_then(|a| a.with_observation(t).ok())
        });
        if let Some(now) = live_now {
            self.drive_live_due(now, arrival);
        }
        let verdict = self.commit_reply(cap, reply, live_now, live_now, arrival, true);
        if verdict == Verdict::Accepted {
            if let Some(now) = live_now {
                self.drive_live_due(now, arrival);
            }
        }
        verdict
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn replay_deliver_reply(
        &mut self,
        cap: &Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict {
        let target = arrival.map(|a| a.observed_ms().unwrap_or(a.ms()));
        self.commit_reply(cap, reply, target, arrival.map(|a| a.ms()), arrival, false)
    }

    #[cfg(not(exact_core_no_std))]
    fn commit_reply(
        &mut self,
        cap: &Capability,
        reply: Reply,
        target: Option<f64>,
        change_key: Option<f64>,
        arrival: Option<Arrival>,
        apply_seeds: bool,
    ) -> Verdict {
        if let Some(session) = self.session.as_mut() {
            if let Some(now) = target {
                advance_to(session, now);
            }
            session.set_change_key(change_key);
        }
        #[cfg(all(feature = "development", not(exact_core_product)))]
        let old_slots = self.dev_snapshot_slots();
        let (verdict, writes) = self.land_reply_mode(cap, reply, target, true);
        if let Some(session) = self.session.as_mut() {
            session.set_change_key(None);
        }
        #[cfg(test)]
        if apply_seeds
            && verdict == Verdict::CommitRefused
            && self.tests.seed == crate::Seed::RefusalDropsProjection
        {
            self.view.last = None;
        }
        #[cfg(all(test, not(exact_native)))]
        if apply_seeds {
            match (self.tests.seed, verdict, &mut self.view.last) {
                (crate::Seed::RefusalForgetsRoot, Verdict::CommitRefused, Some(last)) => {
                    last.rows.remove(self.view.sites.roots[0]);
                }
                (crate::Seed::SpentDropsProjection, Verdict::Consumed, last) => *last = None,
                _ => {}
            }
        }
        #[cfg(not(test))]
        let _ = apply_seeds;
        let verdict = self.record_with_arrival(
            Cause::Deliver(cap.record.ticket()),
            verdict,
            writes,
            arrival,
        );
        #[cfg(all(feature = "development", not(exact_core_product)))]
        if let Some(old_slots) = old_slots {
            self.describe_last_turn(None, None, old_slots, false);
        }
        verdict
    }

    #[cfg(feature = "ssr")]
    pub(super) fn deliver_reply_with_land(
        &mut self,
        cap: &Capability,
        reply: Reply,
        auto_land: bool,
    ) -> Verdict {
        let ticket = cap.record.ticket();
        let (verdict, writes) = self.land_reply_mode(cap, reply, None, auto_land);
        self.record(Cause::Deliver(ticket), verdict, writes)
    }

    fn attach_conditional_headers(
        &mut self,
        ticket: Ticket,
        cap: WorkCapability,
        headers: &mut Vec<(String, String)>,
    ) -> Option<()> {
        let (session, store) = (self.session.as_ref()?, self.kept.as_deref_mut()?);
        let exact_core_plan::WorkTarget::Resource(res) = session.work_target(cap)? else {
            return None;
        };
        let has_cond = headers.iter().any(|(k, _)| {
            k.eq_ignore_ascii_case("if-none-match") || k.eq_ignore_ascii_case("if-modified-since")
        });
        if session.is_resource_current(res) || !kept::kept_declared(&self.plan, res) || has_cond {
            return None;
        }
        let account = store.image.account_key.as_deref();
        let key = kept::request_key_scoped(&self.plan, res, session.resource_asked(res)?, account)?;
        let entry = store.image.entry_by_key(&self.plan, res, key)?;
        let before = headers.len();
        if let Some(etag) = &entry.etag {
            headers.push(("If-None-Match".into(), etag.clone()));
        }
        if let Some(lm) = &entry.last_modified {
            headers.push(("If-Modified-Since".into(), lm.clone()));
        }
        if headers.len() > before {
            store.conditional.insert(ticket, (res, key));
        }
        Some(())
    }

    pub(super) fn released_http(&mut self) -> Vec<Work<Capability>> {
        let work = self
            .session
            .as_mut()
            .map_or_else(Vec::new, |s| s.take_http());
        let mut out = Vec::with_capacity(work.len());
        for mut issued in work {
            let cap = self.capability(issued.capability);
            if !issued.work.forced {
                let headers = &mut issued.work.request.headers;
                self.attach_conditional_headers(cap.info.ticket, issued.capability, headers);
            }
            let req = issued.work.request;
            out.push(Work {
                capability: cap,
                target: issued.work.target,
                method: req.method,
                url: req.url,
                headers: req.headers,
                body: req.body,
                forced: issued.work.forced,
                cacheable: issued.work.cacheable,
            });
        }
        out
    }

    fn land_reply_mode(
        &mut self,
        cap: &Capability,
        reply: Reply,
        sampled_now: Option<f64>,
        auto_land: bool,
    ) -> (Verdict, Vec<Write>) {
        let mut writes = Vec::new();
        let empty = |verdict| (verdict, Vec::new());
        if let Err(verdict) = self.check_reply_admitted_data(cap) {
            return empty(verdict);
        }
        let Some(session) = self.session.as_mut() else {
            return empty(Verdict::StaleGeneration);
        };
        let http = session.is_http(cap.record);
        #[cfg(not(exact_core_no_std))]
        if !http {
            let extra = usize::from(self.calls.keep_finished.get()) * self.calls.settled.get();
            self.calls
                .ticket_visits
                .set(self.calls.ticket_visits.get() + 1 + extra);
            self.calls.settled.set(self.calls.settled.get() + 1);
        }
        use exact_core_plan::{WorkFailure, WorkTarget};
        #[cfg(not(exact_core_no_std))]
        session.clear_last_write_pcs();
        let target = session.work_target(cap.record).expect("admitted ticket");
        let (source, resource) = session.work_source(target);
        let mut invalid_cause: Option<String> = None;
        let resp_headers: Vec<(String, String)> = match &reply {
            Reply::Response { headers, .. } if http => headers.clone(),
            _ => Vec::new(),
        };
        let forbids_keep = http && kept::forbids_keep(&resp_headers);
        let cond_kept = self
            .kept
            .as_deref_mut()
            .filter(|_| http)
            .and_then(|s| s.conditional.remove(&cap.info.ticket));
        let asked_for_kept = resource
            .filter(|&i| http && kept::kept_declared(&self.plan, i))
            .and_then(|i| session.resource_asked(i).map(|a| (i, a.to_vec())));
        let mut resolved_from_304: Option<(usize, [u8; 32])> = None;
        let answer = match (http, reply) {
            (true, Reply::Response { status, body, .. }) if (200..300).contains(&status) => {
                session.http_answer(cap.record, &body)
            }
            (true, Reply::Response { status, body, .. }) => {
                let revalidation = cond_kept.filter(|_| status == 304);
                let matched = revalidation.and_then(|(res, key)| {
                    let (_, args) = asked_for_kept.as_ref().filter(|(i, _)| *i == res)?;
                    let store = self.kept.as_deref()?;
                    let acct = store.image.account_key.as_deref();
                    let cur = kept::request_key_scoped(&self.plan, res, args, acct)?;
                    let entry =
                        (cur == key).then(|| store.image.entry_by_key(&self.plan, res, key))??;
                    Some((res, key, entry.value.clone()))
                });
                if let Some((res, key, val)) = matched {
                    resolved_from_304 = Some((res, key));
                    Ok(val)
                } else {
                    let row = self.plan.fetch_named(source).expect("declared HTTP source");
                    let origin = self.plan.str(row.origin);
                    let reason = self
                        .links
                        .fetches
                        .and_then(|link| link.failure)
                        .map_or_else(String::new, |failure| (failure.http_reason)(&body));
                    let message = format!("{source}: HTTP {status} from {origin}");
                    Err(WorkFailure::new("error", &message, &reason))
                }
            }
            (true, Reply::Failed { kind, message }) => {
                let code = match kind {
                    FailureKind::Network => "offline",
                    FailureKind::Timeout => "timeout",
                    FailureKind::Refused => "refused",
                    FailureKind::Status | FailureKind::Decode => "error",
                };
                Err(WorkFailure::new(code, &message, ""))
            }
            (false, Reply::Called(Err(error))) => {
                Err(WorkFailure::new(error.failure_code(), &error.message, ""))
            }
            (false, Reply::Called(Ok(bytes))) => {
                let ty = session
                    .call_type(cap.record)
                    .expect("live source signature");
                let decoded = match session.call_page_budget(cap.record) {
                    Some(room) => exact_plan::Value::from_bytes_bounded(&bytes, room),
                    None => exact_plan::Value::from_bytes(&bytes).map(Some),
                };
                match decoded.transpose() {
                    None => Err(WorkFailure::page_limit()),
                    Some(Ok(value)) if value.conforms(&self.plan, ty) => Ok(value),
                    Some(other) => {
                        let seen = other.map_or_else(
                            |e| e.to_string(),
                            |v| {
                                let mut text = String::new();
                                exact_core_plan::untyped(&v, &mut text);
                                text
                            },
                        );
                        let why = format!(
                            "{source} answered a value that is not its declared type: {seen}"
                        );
                        invalid_cause = Some(why.clone());
                        Err(WorkFailure::new("error", &why, ""))
                    }
                }
            }
            (_, other) => {
                let why: String = if !http {
                    format!("{source} is an app call; {other:?} is not its answer")
                } else {
                    match other {
                        Reply::Called(_) => "an app call's answer was delivered to HTTP work",
                        Reply::Durable(_) => "a durable completion was delivered to HTTP work",
                        _ => "a canvas draw's answer was delivered to HTTP work",
                    }
                    .into()
                };
                invalid_cause = Some(why.clone());
                Err(WorkFailure::new("error", &why, ""))
            }
        };
        let value = answer.as_ref().ok().cloned();
        let now = sampled_now.or_else(|| self.timing.clock.as_mut().map(|clock| clock()));
        let receipt = match if auto_land {
            session.deliver_answer_at(cap.record, answer, now)
        } else {
            session.deliver_answer_unlanded(cap.record, answer, now)
        } {
            Ok(receipt) => receipt,
            Err(error) if matches!(session.work_state(cap.record), TicketState::Live) => {
                return empty(match error {
                    ActionError::Core(CoreVerdict::Door(DoorVerdict::Suspended)) => {
                        Verdict::Suspended
                    }
                    ActionError::Core(CoreVerdict::Door(_)) => Verdict::UnknownCapability,
                    _ => Verdict::QueueFull,
                });
            }
            Err(error) => {
                let (reason, verdict) = match invalid_cause {
                    Some(why) => {
                        #[cfg(not(exact_core_no_std))]
                        self.calls.refusals.insert(cap.info.ticket, why.clone());
                        (refusal::Reason::Message(why), Verdict::ReplyRefused)
                    }
                    None => (
                        refusal::Reason::delivery(None, error).0,
                        Verdict::CommitRefused,
                    ),
                };
                self.log.refused.push((self.recorded(), reason));
                return empty(verdict);
            }
        };
        let mut resource_write = None;
        if let Some(answer) = value.as_ref().filter(|_| !http && receipt.answer_committed) {
            let landed = match target {
                WorkTarget::Member { family, .. } => {
                    session.member_call_write(family).map(|v| (family, v))
                }
                // A page reply belongs to the chain. It is never a scalar slot write.
                WorkTarget::Resource(index)
                    if SELECT & exact_core_plan::PAGINATED != 0
                        && self
                            .plan
                            .pagination(exact_plan::ResourcesId(index as u32))
                            .is_some() =>
                {
                    None
                }
                _ => resource.map(|i| (i, answer)),
            };
            if let Some((index, value)) = landed {
                let mut text = String::new();
                exact_core_plan::untyped(value, &mut text);
                resource_write = Some(Write {
                    slot: self.plan.str(self.plan.resources[index].name).into(),
                    value: text,
                    source: None,
                });
            }
        }
        if let (Some(answer), Some((res, args))) = (
            value.as_ref().filter(|_| http && receipt.answer_committed),
            asked_for_kept,
        ) {
            self.record_kept_reply(
                res,
                &args,
                answer,
                &resp_headers,
                forbids_keep,
                resolved_from_304,
            );
        }
        self.append_writes(&receipt.writes, &mut writes);
        writes.extend(resource_write);
        let windows = self.project_changes(&receipt.writes, false);
        self.apply_changes(windows);
        let verdict = if let Some(why) = invalid_cause {
            #[cfg(not(exact_core_no_std))]
            self.calls.refusals.insert(cap.info.ticket, why.clone());
            self.log
                .refused
                .push((self.recorded(), refusal::Reason::Message(why)));
            Verdict::ReplyRefused
        } else {
            receipt
                .refused
                .map_or(Verdict::Accepted, |(action, error)| {
                    let (reason, verdict) = refusal::Reason::delivery(action, error);
                    self.log.refused.push((self.recorded(), reason));
                    verdict
                })
        };
        (verdict, writes)
    }

    fn record_kept_reply(
        &mut self,
        res: usize,
        args: &[exact_plan::Value],
        answer: &exact_plan::Value,
        headers: &[(String, String)],
        forbids_keep: bool,
        resolved_from_304: Option<(usize, [u8; 32])>,
    ) {
        if forbids_keep {
            // `Cache-Control: no-store` or `Vary: *` forbids storage AND scrubs any stale
            // on-disk entry for this resource (`LLP 1240.004` D2).
            if let Some(store) = self.kept.as_deref_mut() {
                store.dirty |= store.image.remove_resource(&self.plan, res);
            }
        } else if let Some((cond_res, key)) = resolved_from_304 {
            if let Some(store) = self.kept.as_deref_mut().filter(|_| cond_res == res) {
                store.dirty |= store.image.update_validators(&self.plan, res, key, headers);
            }
        } else {
            let acct = self
                .kept
                .as_deref()
                .and_then(|s| s.image.account_key.as_deref());
            if let Some(key) = kept::request_key_scoped(&self.plan, res, args, acct) {
                let (etag, lm) = kept::extract_validators(headers);
                let store = self
                    .kept
                    .get_or_insert_with(|| Box::new(KeptStore::default()));
                store.dirty |= store.image.record_with_validators(
                    &self.plan,
                    res,
                    key,
                    answer.clone(),
                    etag,
                    lm,
                );
            }
        }
    }

    pub(super) fn window_page(&self) -> exact_plan::page::Page {
        self.host
            .facts
            .as_ref()
            .and_then(|f| f.window_page)
            .unwrap_or_default()
    }

    /// Window activation is independent of the first responder and session activity.
    /// Keep the sample across opens, including a window opened in the background.
    pub fn set_window_focus(&mut self, focused: bool) -> Verdict {
        let page = self.window_page();
        self.set_window_page(focused, page.persisted, page.restores)
    }

    /// The host sends a complete sample. A retry can arrive after several restores.
    pub fn set_window_page(&mut self, focused: bool, kept: bool, restores: u16) -> Verdict {
        let current = self.window_page();
        let page = exact_plan::page::Page {
            has_focus: focused && !kept,
            hidden: kept,
            persisted: kept,
            restores,
            ..current
        };
        if current == page {
            return Verdict::Accepted;
        }
        if let Some(session) = self.session.as_mut() {
            match session.set_window_page(page) {
                Ok(false) => return Verdict::Accepted,
                Ok(true) => self.view.status.changed(false),
                Err(_) => return Verdict::CommitRefused,
            }
        } else if !self.plan.resources.iter().any(|row| {
            exact_core_plan::host_facts::reads_window(&self.plan, row, Some((current, page)))
        }) {
            return Verdict::Accepted;
        }
        self.host
            .facts
            .get_or_insert_with(Default::default)
            .window_page = Some(page);
        Verdict::Accepted
    }

    /// Transactionally update host-owned facts (`exactTime`, `exactDelivery`,
    /// `exactActivities`, `exactSurface`, and `<time datetime=...>` context) and
    /// re-settle any observing resources or live time elements.
    pub fn update_host_facts(&mut self, update: impl FnOnce(&mut HostFacts)) -> Verdict {
        let ok = self
            .try_update_host_facts(|facts| Ok(update(facts)))
            .is_ok();
        if ok {
            Verdict::Accepted
        } else {
            Verdict::CommitRefused
        }
    }

    /// Update or clear one `exactSurface(name)` JSON record.
    ///
    /// Security invariants (LLP 1183.011 / LLP 1230 D8):
    /// - Refuses payloads over `MAX_SURFACE_BYTES` (16 MiB) before copying `json`.
    /// - When the active plan does not declare `exactSurface(name)`, ignores the update
    ///   with zero allocation / copy (unread records are not stored).
    /// - Validates JSON syntax, duplicate-key refusal, and schema conformance before storing,
    ///   preserving the previously committed record on refusal.
    pub fn set_surface_record(&mut self, name: &str, json: Option<&str>) -> Verdict {
        if json.is_some_and(|t| t.len() > host_facts::MAX_SURFACE_BYTES) {
            return Verdict::AppRefused;
        }
        if !host_facts::plan_reads_surface(self.plan.as_ref(), name) {
            return Verdict::Accepted;
        }
        if json.is_some_and(|t| !host_facts::validate_surface_record(self.plan.as_ref(), name, t)) {
            return Verdict::AppRefused;
        }
        self.update_host_facts(|facts| match json {
            Some(text) => _ = facts.surfaces.insert(name.into(), text.into()),
            None => _ = facts.surfaces.remove(name),
        })
    }

    /// Update the wall-clock origin (`exactTime`).
    pub fn set_time(&mut self, epoch_at_zero: f64, utc_offset: f64) -> Verdict {
        if !(epoch_at_zero.is_finite()
            && epoch_at_zero >= 0.0
            && utc_offset.is_finite()
            && utc_offset.abs() <= 18.0 * 60.0)
        {
            return Verdict::AppRefused;
        }
        self.update_host_facts(|facts| {
            facts.epoch_at_zero = epoch_at_zero;
            facts.utc_offset = utc_offset;
        })
    }

    /// Update locale, time zone, and launch seed (`exactTime`).
    pub fn set_place(
        &mut self,
        locale: &str,
        format_locale: &str,
        time_zone: &str,
        seed: f64,
    ) -> Verdict {
        let whole_seed = exact_core_plan::vocab::f64_fract_is_zero(seed);
        if !(seed.is_finite() && seed >= 0.0 && whole_seed) {
            return Verdict::AppRefused;
        }
        self.update_host_facts(|facts| {
            facts.locale = locale.into();
            facts.format_locale = format_locale.into();
            facts.resolved_locale = locale.into();
            facts.time_zone = time_zone.into();
            facts.seed = seed;
        })
    }

    /// Update delivery metadata (`exactDelivery`).
    pub fn set_delivery(
        &mut self,
        delivery: exact_core_plan::host_facts::DeliveryFacts,
    ) -> Verdict {
        self.update_host_facts(|facts| facts.delivery = delivery)
    }

    /// Update activity linkage and live snapshot JSON (`exactActivities`).
    pub fn set_activities(&mut self, linked: bool, json: Option<&str>) -> Verdict {
        self.update_host_facts(|facts| {
            facts.activities_linked = linked;
            facts.activities_json = json.map(Into::into);
        })
    }
}
