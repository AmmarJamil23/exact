//! Globally ordered resource reservations, subset-bounded reentrant lease dispatch,
//! lease-free cancellation, and registered host OS coordinators
//! (LLP 1172.008 E2, LLP 1172.017 E2).

use crate::DoorError;
use exact_module_schema::{ContentionPolicy, CoordinatorPolicy, ResourceKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct LeaseId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WaiterId(pub u64);

pub type WokenWaiter = (WaiterId, u64, LeaseId);

/// Snapshot token captured when a non-reentrant operation suspends and releases its lease.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SuspendedLeaseToken {
    pub request_id: u64,
    pub resources: BTreeSet<ResourceKey>,
    pub epochs: BTreeMap<ResourceKey, u64>,
}

/// Active lease held by a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveLease {
    pub id: LeaseId,
    pub session_id: u64,
    pub request_id: u64,
    pub operation_name: String,
    pub resources: BTreeSet<ResourceKey>,
    pub retain_across_callbacks: bool,
    pub allowed_reentrant_ops: BTreeSet<String>,
    pub depth: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueuedWaiter {
    pub waiter_id: WaiterId,
    pub session_id: u64,
    pub request_id: u64,
    pub operation_name: String,
    pub resources: BTreeSet<ResourceKey>,
    pub retain_across_callbacks: bool,
    pub allowed_reentrant_ops: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Admission {
    Acquired(LeaseId),
    Inherited(LeaseId),
    Queued(WaiterId),
}

/// Explicit checked registry of process-global OS facilities (LLP 1172.017 E2, LLP 1172.008 E2).
/// Zero process-wide mutable statics: instances live on the host process and key all state by `SessionId`.
#[derive(Clone, Debug, Default)]
pub struct HostCoordinatorRegistry {
    policies: BTreeMap<ResourceKey, CoordinatorPolicy>,
    /// Active holders per coordinator resource, keyed by `SessionId`.
    holders: BTreeMap<ResourceKey, BTreeSet<u64>>,
}

impl HostCoordinatorRegistry {
    pub fn register(&mut self, key: ResourceKey, policy: CoordinatorPolicy) {
        self.policies.insert(key, policy);
    }

    pub fn policy(&self, key: &ResourceKey) -> Option<CoordinatorPolicy> {
        self.policies.get(key).copied()
    }

    pub fn can_acquire(&self, key: &ResourceKey, session_id: u64) -> Result<bool, DoorError> {
        let Some(policy) = self.policies.get(key).copied() else {
            return Ok(true);
        };
        let holders = self.holders.get(key);
        let held_by_other = holders.is_some_and(|h| h.iter().any(|&s| s != session_id));
        match policy {
            CoordinatorPolicy::Share => Ok(true),
            CoordinatorPolicy::ExclusiveLease => Ok(!held_by_other),
            CoordinatorPolicy::RefuseSecond => {
                if held_by_other {
                    Err(DoorError::Busy {
                        resource: format!("{}:{}", key.package_id, key.resource_name),
                    })
                } else {
                    Ok(true)
                }
            }
        }
    }

    pub fn mark_acquired(&mut self, key: &ResourceKey, session_id: u64) {
        if self.policies.contains_key(key) {
            self.holders
                .entry(key.clone())
                .or_default()
                .insert(session_id);
        }
    }

    pub fn mark_released(&mut self, key: &ResourceKey, session_id: u64) {
        if let Some(set) = self.holders.get_mut(key) {
            set.remove(&session_id);
            if set.is_empty() {
                self.holders.remove(key);
            }
        }
    }

    pub fn destroy_session(&mut self, session_id: u64) {
        let empty_keys: Vec<ResourceKey> = self
            .holders
            .iter_mut()
            .filter_map(|(k, set)| {
                set.remove(&session_id);
                set.is_empty().then(|| k.clone())
            })
            .collect();
        for k in empty_keys {
            self.holders.remove(&k);
        }
    }

    pub fn active_holders(&self, key: &ResourceKey) -> usize {
        self.holders.get(key).map_or(0, BTreeSet::len)
    }
}

/// Manages globally ordered resource leases, reentrant subset inheritance, and lease-free cancellation.
#[derive(Clone, Debug, Default)]
pub struct LeaseManager {
    next_lease: u64,
    next_waiter: u64,
    active: BTreeMap<LeaseId, ActiveLease>,
    /// Owner lease currently holding each resource (sorted deterministically by `ResourceKey`).
    resource_owner: BTreeMap<ResourceKey, LeaseId>,
    /// Monotonic mutation epoch per resource for `StaleLease` detection on non-reentrant resume.
    resource_epoch: BTreeMap<ResourceKey, u64>,
    queue: VecDeque<QueuedWaiter>,
    /// Cancelled requests recorded without acquiring any resource lease (E2).
    cancelled_requests: BTreeSet<u64>,
}

impl LeaseManager {
    /// Closed four-way door admission (LLP 1172.008 E2):
    /// 1. `parent_lease = Some(L)` active + declared reentrant edge + resources ⊆ L.resources → Inherit(L)
    /// 2. `parent_lease = Some(L)` already released → `StaleLease`
    /// 3. `parent_lease = Some(L)` active + (undeclared edge OR resources ⊈ L.resources) → `ReentrancyError`
    /// 4. `parent_lease = None` → all-at-once acquisition in global `(package_id, resource_name)` order,
    ///    or `Queue` / `Busy` on contention.
    #[allow(clippy::too_many_arguments)]
    pub fn admit(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        session_id: u64,
        request_id: u64,
        operation_name: &str,
        resources: &BTreeSet<ResourceKey>,
        contention: ContentionPolicy,
        retain_across_callbacks: bool,
        allowed_reentrant_ops: BTreeSet<String>,
        parent_lease: Option<LeaseId>,
    ) -> Result<Admission, DoorError> {
        self.admit_owned(
            coordinators,
            session_id,
            request_id,
            operation_name,
            resources.clone(),
            contention,
            retain_across_callbacks,
            allowed_reentrant_ops,
            parent_lease,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn admit_owned(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        session_id: u64,
        request_id: u64,
        operation_name: &str,
        resources: BTreeSet<ResourceKey>,
        contention: ContentionPolicy,
        retain_across_callbacks: bool,
        allowed_reentrant_ops: BTreeSet<String>,
        parent_lease: Option<LeaseId>,
    ) -> Result<Admission, DoorError> {
        if self.cancelled_requests.contains(&request_id) {
            return Err(DoorError::Cancelled { request_id });
        }

        // Cases 1–3: nested call carrying `parent_lease = Some(L)`.
        if let Some(parent_id) = parent_lease {
            if let Some(outer) = self.active.get_mut(&parent_id) {
                if !outer.retain_across_callbacks
                    || !outer.allowed_reentrant_ops.contains(operation_name)
                {
                    return Err(DoorError::ReentrancyError {
                        reason: format!(
                            "operation {operation_name:?} is not a declared reentrant edge of lease {}",
                            parent_id.0
                        ),
                    });
                }
                if !resources.is_subset(&outer.resources) {
                    let extra: Vec<String> = resources
                        .difference(&outer.resources)
                        .map(|r| format!("{}:{}", r.package_id, r.resource_name))
                        .collect();
                    return Err(DoorError::ReentrancyError {
                        reason: format!(
                            "reentrant call {operation_name:?} requests resources outside lease {}: {}",
                            parent_id.0,
                            extra.join(", ")
                        ),
                    });
                }
                outer.depth += 1;
                return Ok(Admission::Inherited(parent_id));
            }
            return Err(DoorError::StaleLease {
                lease_id: parent_id.0,
            });
        }

        // Case 4: top-level or non-reentrant call (`parent_lease = None`).
        // Check all resources and coordinators in deterministic `BTreeSet<ResourceKey>` order.
        let mut conflict_idx: Option<usize> = None;
        for (i, key) in resources.iter().enumerate() {
            if !coordinators.can_acquire(key, session_id)? || self.resource_owner.contains_key(key)
            {
                conflict_idx = Some(i);
                break;
            }
        }

        if let Some(idx) = conflict_idx {
            return match contention {
                ContentionPolicy::Busy => {
                    let conflict = resources.iter().nth(idx).expect("conflict index in bounds");
                    Err(DoorError::Busy {
                        resource: format!("{}:{}", conflict.package_id, conflict.resource_name),
                    })
                }
                ContentionPolicy::Queue => {
                    self.next_waiter += 1;
                    let waiter_id = WaiterId(self.next_waiter);
                    self.queue.push_back(QueuedWaiter {
                        waiter_id,
                        session_id,
                        request_id,
                        operation_name: operation_name.to_string(),
                        resources,
                        retain_across_callbacks,
                        allowed_reentrant_ops,
                    });
                    Ok(Admission::Queued(waiter_id))
                }
            };
        }

        let lease_id = self.grant_all(
            coordinators,
            session_id,
            request_id,
            operation_name.to_string(),
            resources,
            retain_across_callbacks,
            allowed_reentrant_ops,
        );
        Ok(Admission::Acquired(lease_id))
    }

    #[allow(clippy::too_many_arguments)]
    fn grant_all(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        session_id: u64,
        request_id: u64,
        operation_name: String,
        resources: BTreeSet<ResourceKey>,
        retain_across_callbacks: bool,
        allowed_reentrant_ops: BTreeSet<String>,
    ) -> LeaseId {
        self.next_lease += 1;
        let lease_id = LeaseId(self.next_lease);
        for key in &resources {
            coordinators.mark_acquired(key, session_id);
            self.resource_owner.insert(key.clone(), lease_id);
        }
        self.active.insert(
            lease_id,
            ActiveLease {
                id: lease_id,
                session_id,
                request_id,
                operation_name,
                resources,
                retain_across_callbacks,
                allowed_reentrant_ops,
                depth: 1,
            },
        );
        lease_id
    }

    /// Completes a nested inherited step or releases an outer lease, waking eligible queued waiters.
    pub fn release(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        lease_id: LeaseId,
        mutated: bool,
    ) -> Vec<WokenWaiter> {
        let Some(lease) = self.active.get_mut(&lease_id) else {
            return vec![];
        };
        if lease.depth > 1 {
            lease.depth -= 1;
            if mutated {
                for key in &lease.resources {
                    *self.resource_epoch.entry(key.clone()).or_insert(0) += 1;
                }
            }
            return vec![];
        }
        let lease = self.active.remove(&lease_id).unwrap();
        for key in &lease.resources {
            self.resource_owner.remove(key);
            coordinators.mark_released(key, lease.session_id);
            if mutated {
                *self.resource_epoch.entry(key.clone()).or_insert(0) += 1;
            }
        }
        self.drain_queue(coordinators)
    }

    /// Releases a non-reentrant lease before suspension, recording resource epochs for resume validation (E2).
    pub fn suspend_non_reentrant(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        lease_id: LeaseId,
    ) -> Result<(SuspendedLeaseToken, Vec<WokenWaiter>), DoorError> {
        let Some(lease) = self.active.get(&lease_id) else {
            return Err(DoorError::StaleLease {
                lease_id: lease_id.0,
            });
        };
        let epochs = lease
            .resources
            .iter()
            .map(|k| (k.clone(), self.resource_epoch.get(k).copied().unwrap_or(0)))
            .collect();
        let token = SuspendedLeaseToken {
            request_id: lease.request_id,
            resources: lease.resources.clone(),
            epochs,
        };
        let woken = self.release(coordinators, lease_id, false);
        Ok((token, woken))
    }

    /// Reacquires a suspended non-reentrant operation's resources if no resource epoch changed.
    /// If any resource mutated while suspended, fails cleanly with `StaleLease` (E2).
    pub fn resume_non_reentrant(
        &mut self,
        coordinators: &mut HostCoordinatorRegistry,
        session_id: u64,
        operation_name: &str,
        token: &SuspendedLeaseToken,
        contention: ContentionPolicy,
    ) -> Result<Admission, DoorError> {
        for (key, expected_epoch) in &token.epochs {
            let current = self.resource_epoch.get(key).copied().unwrap_or(0);
            if current != *expected_epoch {
                return Err(DoorError::StaleLease { lease_id: 0 });
            }
        }
        self.admit(
            coordinators,
            session_id,
            token.request_id,
            operation_name,
            &token.resources,
            contention,
            false,
            BTreeSet::new(),
            None,
        )
    }

    /// Lease-free cancellation (LLP 1172.008 E2):
    /// removes queued waiters and records cancellation immediately WITHOUT acquiring any held lease.
    pub fn cancel_without_lease(&mut self, request_id: u64) -> bool {
        self.cancelled_requests.insert(request_id);
        let before = self.queue.len();
        self.queue.retain(|w| w.request_id != request_id);
        self.queue.len() != before
    }

    pub fn is_cancelled(&self, request_id: u64) -> bool {
        self.cancelled_requests.contains(&request_id)
    }

    pub fn is_active(&self, lease_id: LeaseId) -> bool {
        self.active.contains_key(&lease_id)
    }

    pub fn queued_len(&self) -> usize {
        self.queue.len()
    }

    fn drain_queue(&mut self, coordinators: &mut HostCoordinatorRegistry) -> Vec<WokenWaiter> {
        if self.queue.is_empty() {
            return Vec::new();
        }
        let mut woken = Vec::new();
        let mut remaining = VecDeque::new();
        while let Some(waiter) = self.queue.pop_front() {
            if self.cancelled_requests.contains(&waiter.request_id) {
                continue;
            }
            let can_grant = waiter.resources.iter().all(|key| {
                !self.resource_owner.contains_key(key)
                    && coordinators
                        .can_acquire(key, waiter.session_id)
                        .unwrap_or(false)
            });
            if can_grant {
                let lease_id = self.grant_all(
                    coordinators,
                    waiter.session_id,
                    waiter.request_id,
                    waiter.operation_name,
                    waiter.resources,
                    waiter.retain_across_callbacks,
                    waiter.allowed_reentrant_ops,
                );
                woken.push((waiter.waiter_id, waiter.request_id, lease_id));
            } else {
                remaining.push_back(waiter);
            }
        }
        self.queue = remaining;
        woken
    }

    pub fn destroy_session(&mut self, coordinators: &mut HostCoordinatorRegistry, session_id: u64) {
        let doomed: Vec<LeaseId> = self
            .active
            .values()
            .filter(|l| l.session_id == session_id)
            .map(|l| l.id)
            .collect();
        self.queue.retain(|w| w.session_id != session_id);
        for lease_id in doomed {
            if let Some(lease) = self.active.remove(&lease_id) {
                for key in &lease.resources {
                    self.resource_owner.remove(key);
                }
            }
        }
        coordinators.destroy_session(session_id);
    }
}
