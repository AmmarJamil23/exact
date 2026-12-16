//! The failures a hostless test did not arrange, which `expect no failures` reads.
use super::call;
use crate::api::{Answer, Commit, Op, Range, TestFailure};
use crate::client::Client;
use crate::test_faults::{Faults, Hit};
use exact_engine_api::{Reply, Verdict};
use std::collections::BTreeSet;

/// A failure arrives when a reply leaves a resource or send failed, and when a turn is
/// refused. The driver looks between steps, so a failure that a later step clears is still
/// read. One that stands is read once, and again when a later reply fails it once more.
#[derive(Default)]
pub(super) struct Unarranged {
    standing: BTreeSet<TestFailure>,
    /// The turns already read.
    turns: u64,
    arrived: Vec<String>,
}

impl Unarranged {
    pub(super) fn observe(&mut self, client: &Client, faults: &Faults) -> Result<(), String> {
        let Answer::TestFailures(failed) = call(client, Op::TestFailures)? else {
            return Err("the session did not return its failures".into());
        };
        let failed: BTreeSet<TestFailure> = failed?.into_iter().collect();
        for failure in failed.difference(&self.standing) {
            if !arranged(&faults.lock().hits, failure) {
                let kind = if failure.send { "send" } else { "resource" };
                let (target, message) = (&failure.target, &failure.message);
                self.arrived
                    .push(format!("{kind} {target} failed: {message}"));
            }
        }
        self.standing = failed;

        let Answer::Turns(turns) = call(client, Op::Turns(self.turns))? else {
            return Err("the session did not list its turns".into());
        };
        let refused: Vec<u64> = (turns.iter())
            .filter(|turn| {
                matches!(
                    turn.verdict,
                    Verdict::ReplyRefused | Verdict::CommitRefused | Verdict::AppRefused
                )
            })
            .map(|turn| turn.index)
            .collect();
        self.turns = turns.last().map_or(self.turns, |turn| turn.index + 1);
        if refused.is_empty() {
            return Ok(());
        }
        let Answer::Record(record) = call(client, Op::Record(Range::Since(None)))? else {
            return Err("the session did not return the test record".into());
        };
        for turn in record {
            let refusal = matches!(
                turn.commit,
                Commit::Refused { .. } | Commit::ReplyRefused { .. }
            );
            if refusal && refused.contains(&turn.turn) {
                let (index, input, commit) = (turn.turn, &turn.input, &turn.commit);
                self.arrived
                    .push(format!("turn {index} (`{input}`): {commit}"));
            }
        }
        Ok(())
    }

    /// The failures that arrived since launch or the last take.
    pub(super) fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.arrived)
    }
}

/// Whether the test's own line failed `failure`'s target: the reply that failed it is one
/// the test gave, and is a failure, or a response whose status is no success. A response
/// the app could not read arranges nothing.
fn arranged(hits: &[Hit], failure: &TestFailure) -> bool {
    let own = (hits.iter()).find(|hit| Some(hit.work.capability.ticket) == failure.ticket);
    match own.map(|hit| &hit.reply) {
        Some(Reply::Failed { .. } | Reply::Called(Err(_))) => true,
        Some(Reply::Response { status, .. }) => !(200..300).contains(status),
        _ => false,
    }
}
