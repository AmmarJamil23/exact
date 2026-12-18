//! Session-owned bounded LRU cache for immutable plain single-style
//! `Rc<PreparedCore>` paragraphs (`LLP 1186.004` D3).
//!
//! Linked only through `layout/block/src/inline.rs` (`P9`: 0 B in
//! `block_factory_without_inline`), stored on `FragmentArena` (`P12`: zero
//! global state), and retired incrementally through `FragmentArena`.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::{rc::Rc, vec::Vec};
use core::hash::BuildHasherDefault;
use exact_layout::no_std_collections::{DefaultHasher, HashMap};
use exact_layout::{Direction, Epoch, InlineCacheTable, NodeKey};
use exact_text::lines::PreparedCore;

/// Default session byte cap for cached `Rc<PreparedCore>` entries (8 MiB).
pub(crate) const DEFAULT_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Hard entry cap preventing unbounded hash-table growth on tiny paragraphs.
const MAX_ENTRIES: usize = 4096;

type Unseeded = BuildHasherDefault<DefaultHasher>;

/// Sound O(1) cache key for strictly plain single-style text runs
/// (`LLP 1186.004` D3, `1186/bounded-runs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PreparedCacheKey {
    pub(crate) block_node: NodeKey,
    pub(crate) run_index: u32,
    pub(crate) block_epoch: Epoch,
    pub(crate) text_digest: u64,
    pub(crate) source_len: usize,
    pub(crate) env_revision: u64,
    pub(crate) direction: Direction,
    pub(crate) tab_size_bits: u64,
}

struct LruSlot {
    key: PreparedCacheKey,
    core: Rc<PreparedCore>,
    bytes: usize,
    prev: Option<usize>,
    next: Option<usize>,
}

pub(crate) struct PreparedCoreCache {
    index: HashMap<(NodeKey, u32), usize, Unseeded>,
    slots: Vec<LruSlot>,
    head: Option<usize>,
    tail: Option<usize>,
    bytes: usize,
    max_bytes: usize,
    max_run_index: u32,
}

impl Default for PreparedCoreCache {
    fn default() -> Self {
        Self::with_max_bytes(DEFAULT_MAX_BYTES)
    }
}

impl PreparedCoreCache {
    pub(crate) fn with_max_bytes(max_bytes: usize) -> Self {
        Self {
            index: HashMap::default(),
            slots: Vec::new(),
            head: None,
            tail: None,
            bytes: 0,
            max_bytes,
            max_run_index: 0,
        }
    }

    fn unlink(&mut self, slot: usize) {
        let prev = self.slots[slot].prev;
        let next = self.slots[slot].next;
        match prev {
            Some(p) => self.slots[p].next = next,
            None => self.head = next,
        }
        match next {
            Some(n) => self.slots[n].prev = prev,
            None => self.tail = prev,
        }
        self.slots[slot].prev = None;
        self.slots[slot].next = None;
    }

    fn push_back(&mut self, slot: usize) {
        let old_tail = self.tail;
        self.slots[slot].prev = old_tail;
        self.slots[slot].next = None;
        match old_tail {
            Some(t) => self.slots[t].next = Some(slot),
            None => self.head = Some(slot),
        }
        self.tail = Some(slot);
    }

    fn move_to_back(&mut self, slot: usize) {
        if self.tail == Some(slot) {
            return;
        }
        self.unlink(slot);
        self.push_back(slot);
    }

    fn remove_slot(&mut self, slot: usize) -> Rc<PreparedCore> {
        self.unlink(slot);
        let removed = self.slots.swap_remove(slot);
        self.index
            .remove(&(removed.key.block_node, removed.key.run_index));
        self.bytes = self.bytes.saturating_sub(removed.bytes);
        if slot < self.slots.len() {
            let moved = &self.slots[slot];
            let (nk, run, prev, next) = (
                moved.key.block_node,
                moved.key.run_index,
                moved.prev,
                moved.next,
            );
            self.index.insert((nk, run), slot);
            match prev {
                Some(p) => self.slots[p].next = Some(slot),
                None => self.head = Some(slot),
            }
            match next {
                Some(n) => self.slots[n].prev = Some(slot),
                None => self.tail = Some(slot),
            }
        }
        removed.core
    }

    pub(crate) fn get(&mut self, key: PreparedCacheKey) -> Option<Rc<PreparedCore>> {
        let slot = *self.index.get(&(key.block_node, key.run_index))?;
        if self.slots[slot].key != key {
            return None;
        }
        self.move_to_back(slot);
        Some(self.slots[slot].core.clone())
    }

    /// Inserts `core` under `key`, returning any replaced or LRU-evicted cores
    /// so the caller can retire them via `FragmentArena::retire_values` outside
    /// the arena borrow.
    pub(crate) fn insert(
        &mut self,
        key: PreparedCacheKey,
        core: Rc<PreparedCore>,
    ) -> Vec<Rc<PreparedCore>> {
        let mut evicted = Vec::new();
        let cost = core.estimated_bytes().max(64);
        if cost > self.max_bytes {
            return evicted;
        }
        let slot_key = (key.block_node, key.run_index);
        self.max_run_index = self.max_run_index.max(key.run_index);
        if let Some(&slot) = self.index.get(&slot_key) {
            self.slots[slot].key = key;
            let prev_core = core::mem::replace(&mut self.slots[slot].core, core);
            let prev_bytes = core::mem::replace(&mut self.slots[slot].bytes, cost);
            self.bytes = self.bytes.saturating_sub(prev_bytes).saturating_add(cost);
            self.move_to_back(slot);
            evicted.push(prev_core);
        } else {
            let slot = self.slots.len();
            self.slots.push(LruSlot {
                key,
                core,
                bytes: cost,
                prev: None,
                next: None,
            });
            self.index.insert(slot_key, slot);
            self.bytes = self.bytes.saturating_add(cost);
            self.push_back(slot);
        }
        while self.bytes > self.max_bytes || self.slots.len() > MAX_ENTRIES {
            let Some(head) = self.head else {
                break;
            };
            evicted.push(self.remove_slot(head));
        }
        evicted
    }
}

impl InlineCacheTable for PreparedCoreCache {
    fn as_any_mut(&mut self) -> &mut dyn core::any::Any {
        self
    }

    fn evict_node(&mut self, node: NodeKey, arena: &exact_layout::FragmentArena) {
        for run in 0..=self.max_run_index {
            if let Some(&slot) = self.index.get(&(node, run)) {
                arena.retire_values(core::iter::once(self.remove_slot(slot)));
            }
        }
        if self.slots.is_empty() {
            self.max_run_index = 0;
        }
        if self.slots.capacity() > 64 && self.slots.len() * 4 <= self.slots.capacity() {
            let target = self.slots.len().max(64);
            self.slots.shrink_to(target);
            self.index.shrink_to(target);
        }
    }

    fn close(self: alloc::boxed::Box<Self>, arena: &exact_layout::FragmentArena) {
        let Self { index, slots, .. } = *self;
        arena.retire_values(index);
        arena.retire_values(slots);
    }
}

/// Mixes one text node's identity, epoch, and optional `TextVersion` into the
/// run's O(1) incremental digest (`1186/bounded-runs`).
#[inline]
pub(crate) fn mix_text_node(
    digest: u64,
    node: NodeKey,
    epoch: Epoch,
    version: Option<exact_layout::TextVersion>,
) -> u64 {
    const K: u64 = 0x517cc1b727220a95;
    let mut h = digest;
    h = (h.rotate_left(7) ^ u64::from(node.index)).wrapping_mul(K);
    h = (h.rotate_left(7) ^ u64::from(node.generation)).wrapping_mul(K);
    h = (h.rotate_left(7) ^ epoch.0).wrapping_mul(K);
    h = (h.rotate_left(7) ^ version.map_or(0, |v| v.0.wrapping_add(1))).wrapping_mul(K);
    h
}

#[cfg(test)]
#[path = "inline_cache_tests.rs"]
mod tests;
