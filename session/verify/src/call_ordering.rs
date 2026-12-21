//! Schedules for one-shot app calls, replayed through the engine's completion door.
use crate::results::{has_effects, retired_verdict, Fault};
use crate::walk::{self, Context, Seen};
use crate::world::{same_call, CallReleases, Released, World};
use crate::{facts, Options, Seed};
use exact_engine_api::{Call, Engine, Event, Reply, Verdict};
use exact_session::{Carries, Provenance};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct Checks {
    schedules: u64,
    late: u64,
    duplicates: u64,
    pairs: u64,
    superseded: u64,
    pub violation: Option<String>,
    pub restore: Option<String>,
    pub gap: Option<String>,
    roots: BTreeMap<(u64, String, String), (String, Vec<u8>)>,
    tried_restore: bool,
    #[cfg(test)]
    pub work: (u64, u64, u64, u64),
}

impl Checks {
    pub fn coverage(&self) -> String {
        format!(
            "{} app-call schedules, {} late, {} duplicate, {} newer-first ({} superseded), {} restore pairs",
            self.schedules, self.late, self.duplicates, self.pairs, self.superseded,
            u8::from(self.tried_restore),
        )
    }

    pub fn check<E, M>(
        &mut self,
        seen: &Seen,
        calls: &CallReleases<E::Capability>,
        make: &M,
        world: &mut World,
        ctx: &Context<'_>,
        options: &Options,
    ) where
        E: Carries + Provenance,
        M: Fn() -> Result<E, String>,
    {
        for &ticket in &calls.latest {
            let call = &calls.all[&ticket];
            let earlier = calls.earlier.get(&ticket).copied();
            let name = format!(
                "app-call ordering for {} ({}) ticket {ticket} after {}",
                call.source,
                call.target,
                facts::joined(&seen.path)
            );
            let run = || -> Result<(), Fault> {
                let mut engine = make()?;
                #[cfg(test)]
                {
                    self.work.0 += 1;
                    self.work.1 += seen.path.len() as u64;
                }
                let held = CallReleases::holding(ticket, earlier);
                let mut released = walk::drive_calls(&mut engine, world, &seen.path, held)??;
                if seen.path.len() <= options.depth as usize {
                    let tick = Event::Clock { by_ms: Some(0.) };
                    if walk::post(&mut engine, tick) == Verdict::Accepted {
                        self.late += 1;
                    }
                    world.settle(&mut engine, &mut released)?;
                }
                let actual = matching(&released.calls, ticket, call)?;
                let capability = actual.capability.clone();
                let reply = world.answer(call)?;
                let mut turn = engine.turns(0).len() as u64;
                let mut fork = Arrival {
                    engine: &mut engine,
                    world,
                    released: &mut released,
                    ctx,
                    turn: &mut turn,
                    key: None,
                };
                let cancelled = fork.released.calls.cancelled.contains(&ticket);
                self.arrive(
                    &mut fork,
                    ticket,
                    (&capability, reply.clone()),
                    cancelled.then_some("cancelled"),
                )?;
                let redirect = (options.seed == Some(Seed::ResultRedirectsDuplicate))
                    .then(|| fork.released.calls.held.iter().next().copied())
                    .flatten();
                let duplicate = redirect
                    .map_or(&capability, |id| &fork.released.calls.all[&id].capability)
                    .clone();
                self.duplicates += 1;
                self.arrive(&mut fork, ticket, (&duplicate, reply.clone()), Some("duplicate"))?;
                #[cfg(test)]
                if options.seed == Some(Seed::ResultExtraArrival) {
                    self.arrive(&mut fork, ticket, (&capability, reply), Some("duplicate"))?;
                }
                if let Some(older) = earlier {
                    let older_call = matching(&fork.released.calls, older, &calls.all[&older])?;
                    let capability = older_call.capability.clone();
                    let reply = fork.world.answer(older_call)?;
                    let superseded = fork.released.calls.cancelled.contains(&older);
                    self.pairs += 1;
                    self.superseded += u64::from(superseded);
                    self.arrive(
                        &mut fork,
                        older,
                        (&capability, reply),
                        superseded.then_some("superseded"),
                    )?;
                }
                #[cfg(test)]
                {
                    self.work.2 += released.calls.answered;
                }
                self.schedules += 1;
                Ok(())
            };
            if let Err(fault) = ctx.probe(&name, run) {
                fault.record(&name, &mut self.gap, &mut self.violation);
            }
            if seen.path.len() == 1 && !self.tried_restore && !calls.cancelled.contains(&ticket) {
                let key = (ticket, call.target.clone(), call.source.clone());
                let oldest = self
                    .roots
                    .entry(key)
                    .or_insert_with(|| (seen.observed.url.clone(), call.args.clone()));
                if oldest.0 != seen.observed.url && oldest.1 != call.args {
                    self.tried_restore = true;
                    let name = format!(
                        "app-call restore for ticket {ticket} from {} to {}",
                        oldest.0, seen.observed.url
                    );
                    let run =
                        || restore(&oldest.0, &oldest.1, seen, ticket, call, make, world, options);
                    match ctx.probe(&name, run) {
                        Ok(violation) => self.restore = violation,
                        Err(why) => {
                            self.gap.get_or_insert_with(|| format!("{name}: {why}"));
                        }
                    }
                }
            }
        }
    }

    fn arrive<E>(
        &mut self,
        fork: &mut Arrival<'_, E>,
        ticket: u64,
        (capability, reply): (&E::Capability, Reply),
        retired: Option<&str>,
    ) -> Result<(), Fault>
    where
        E: Carries + Provenance,
    {
        let observe = |engine: &mut E, work: &Released<_>| {
            walk::observe(engine, work.key(), fork.ctx).map(|state| state.key)
        };
        let key = fork.key.take();
        let before = retired
            .map(|_| key.map_or_else(|| observe(fork.engine, fork.released), Ok))
            .transpose()?;
        #[cfg(test)]
        {
            self.work.3 += 1;
        }
        let verdict = fork.engine.deliver(capability, reply);
        if retired.is_none() && verdict.delivered() {
            fork.released.calls.held.remove(&ticket);
        }
        fork.world.settle(fork.engine, fork.released)?;
        let turns = fork.engine.turns(*fork.turn);
        *fork.turn += turns.len() as u64;
        if let Some((kind, before)) = retired.zip(before) {
            let after = observe(fork.engine, fork.released)?;
            if verdict.delivered() || turns.iter().any(has_effects) || after != before {
                return Err(Fault::Landed(format!(
                    "{kind} app-call reply changed the state for ticket {ticket} ({verdict:?})"
                )));
            }
            if !retired_verdict(verdict) {
                return Err(Fault::Gap(format!("{kind} app-call reply was {verdict:?}")));
            }
            fork.key = Some(after);
        } else if !verdict.delivered() {
            return Err(Fault::Gap(format!("live app-call reply was {verdict:?}")));
        }
        Ok(())
    }
}

struct Arrival<'a, E: Engine> {
    engine: &'a mut E,
    world: &'a mut World,
    released: &'a mut Released<E::Capability>,
    ctx: &'a Context<'a>,
    turn: &'a mut u64,
    /// The projection immediately after the previous unchanged retirement.
    key: Option<u64>,
}

fn matching<'a, C>(
    releases: &'a CallReleases<C>,
    ticket: u64,
    expected: &Call<C>,
) -> Result<&'a Call<C>, String> {
    releases
        .all
        .get(&ticket)
        .filter(|actual| same_call(actual, expected))
        .filter(|_| releases.held.contains(&ticket) || releases.cancelled.contains(&ticket))
        .ok_or_else(|| {
            format!("the deferred replay did not release the same call for ticket {ticket}")
        })
}

/// A restore to before launch rebuilds the engine with the same session identity.
/// The carrier's epoch guard is outside this engine probe.
fn restore<E, M>(
    old_url: &str,
    old_args: &[u8],
    seen: &Seen,
    ticket: u64,
    call: &Call<E::Capability>,
    make: &M,
    world: &mut World,
    _options: &Options,
) -> Result<Option<String>, String>
where
    E: Carries + Provenance,
    M: Fn() -> Result<E, String>,
{
    let mut older = make()?;
    let old = walk::drive_calls(
        &mut older,
        world,
        &[walk::Input::Open(old_url.into())],
        CallReleases::stop_at(ticket),
    )??;
    let captured = old
        .calls
        .all
        .get(&ticket)
        .filter(|c| c.args == old_args && c.source == call.source && c.target == call.target)
        .filter(|_| old.calls.held.contains(&ticket))
        .ok_or("the restore did not replay the earlier live call")?;
    let mut newer = make()?;
    let new = walk::drive_calls(&mut newer, world, &seen.path, CallReleases::stop_at(ticket))??;
    let _ = matching(&new.calls, ticket, call)?;
    if !new.calls.held.contains(&ticket) {
        return Err("the restore did not leave the newer call live".into());
    }
    let reply = world.answer(captured)?;
    let before = newer.turns(0).len() as u64;
    let capability = &captured.capability;
    #[cfg(test)]
    let capability = if _options.seed == Some(Seed::ResultRedirectsRetiredCall) {
        &new.calls.all[&ticket].capability
    } else {
        capability
    };
    let verdict = newer.deliver(capability, reply);
    let turns = newer.turns(before);
    if verdict.delivered() || turns.iter().any(has_effects) {
        let writes: Vec<_> = turns
            .into_iter()
            .flat_map(|t| t.writes)
            .map(|w| format!("{} = {}", w.slot, w.value))
            .collect();
        Ok(Some(format!(
            "a retired app-call reply landed after engine restore from {old_url} to {}: {} ticket {ticket} was {verdict:?}; writes: {}",
            seen.observed.url, call.target, writes.join(", "),
        )))
    } else if retired_verdict(verdict) {
        Ok(None)
    } else {
        Err(format!("the restored engine refused the old answer with {verdict:?}"))
    }
}
