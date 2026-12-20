//! Reuse the node index for a whole tree and child storage for frame changes.
use super::compact_map::CompactMap;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

const WHOLE_UNSET: u32 = u32::MAX;
const WHOLE_ROOT: u32 = u32::MAX - 1;
const IN_PLACE_LIMIT: usize = 32;

/// Leave malformed trees to the full walker so it reports the same first refusal.
pub(super) fn validate_whole_tree(roots: &[u32], items: &[Item]) -> Option<(CompactMap, Vec<u32>)> {
    if items.len() > WHOLE_ROOT as usize {
        return None;
    }
    let mut node_idx = CompactMap::default();
    node_idx.reset_for_whole(items.len(), items.iter().map(|i| i.node.node));
    for (idx, item) in items.iter().enumerate() {
        if node_idx.insert(item.node.node, idx as u32).is_some() {
            return None;
        }
    }
    let mut parent_idx = vec![WHOLE_UNSET; items.len()];
    let mut list = |node: u32, parent: u32| {
        let slot = &mut parent_idx[*node_idx.get(&node)? as usize];
        if *slot != WHOLE_UNSET {
            return None;
        }
        *slot = parent;
        Some(())
    };
    for &root in roots {
        list(root, WHOLE_ROOT)?;
    }
    for (parent, item) in items.iter().enumerate() {
        for &child in &item.children {
            list(child, parent as u32)?;
        }
    }
    if parent_idx.contains(&WHOLE_UNSET) {
        return None;
    }
    // Each node now has exactly one listing. Following parent links must reach
    // a root or a path already proved to reach one, never the same walk again.
    let mut seen_from = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if item.children.is_empty() || parent_idx[i] == WHOLE_ROOT {
            continue;
        }
        if seen_from.is_empty() {
            seen_from.resize(items.len(), WHOLE_UNSET);
        }
        let start = i as u32;
        let mut at = i;
        loop {
            let mark = seen_from[at];
            if mark != WHOLE_UNSET {
                if mark == start {
                    return None;
                }
                break;
            }
            seen_from[at] = start;
            let p = parent_idx[at];
            if p == WHOLE_ROOT {
                break;
            }
            at = p as usize;
        }
    }
    Some((node_idx, parent_idx))
}

pub(super) enum InPlace {
    Inline([u32; IN_PLACE_LIMIT]),
    Dynamic,
}

impl Snapshot {
    pub(super) fn install_parents(
        &mut self,
        items: &[Item],
        parents: &[u32],
        roots: usize,
        index: &CompactMap,
    ) {
        #[cfg(test)]
        self.work.count(|work| {
            work.listings += items.len();
            work.parent_writes += items.len() - roots;
        });
        let count = items.len() - roots;
        let links = items.iter().zip(parents).filter_map(|(item, &parent)| {
            (parent != WHOLE_ROOT).then(|| (item.node.node, items[parent as usize].node.node))
        });
        // A fully dense index rules out the empty marker as a parent number.
        if let Some(len) = index.dense_span(count) {
            let mut dense = vec![u32::MAX; len];
            for (id, parent) in links {
                dense[id as usize] = parent;
            }
            self.parents = CompactMap::from_dense(dense, count);
        } else {
            let eligible = links.clone().filter_map(|(id, p)| (p != u32::MAX).then_some(id));
            self.parents.reset_for_whole(count, eligible);
            for (id, parent) in links {
                self.parents.insert(id, parent);
            }
        }
    }

    #[inline(always)]
    fn match_in_place(&self, r: &Revision, node: &Node) -> Option<u32> {
        let idx = *self.items.index.get(&node.node)?;
        let held = &self.items.dense[idx as usize];
        if held.node.generation != node.generation {
            return None;
        }
        let children =
            crate::sides::range(&r.children, node.children_offset, node.children_count).ok()?;
        (held.children == children).then_some(idx)
    }

    /// Only unchanged edges at held generations can skip tree validation. Keep
    /// the dense positions until side-table validation has also succeeded.
    pub(super) fn in_place_indices(&self, r: &Revision) -> Option<InPlace> {
        if r.nodes.len() <= IN_PLACE_LIMIT {
            let mut indices = [0; IN_PLACE_LIMIT];
            for (i, node) in r.nodes.iter().enumerate() {
                let idx = self.match_in_place(r, node)?;
                if indices[..i].contains(&idx) {
                    return None;
                }
                indices[i] = idx;
            }
            return Some(InPlace::Inline(indices));
        }
        let mut prev = None::<u32>;
        let mut stack_bits = [0u64; 64];
        let mut heap_bits = Vec::<u64>::new();
        let mut using_bits = false;
        let words = self.items.dense.len().div_ceil(64);
        for (i, node) in r.nodes.iter().enumerate() {
            let idx = self.match_in_place(r, node)?;
            if !using_bits {
                if prev.is_none_or(|p| idx > p) {
                    prev = Some(idx);
                    continue;
                }
                using_bits = true;
                let bits: &mut [u64] = if words <= stack_bits.len() {
                    &mut stack_bits[..words]
                } else {
                    heap_bits.resize(words, 0);
                    &mut heap_bits
                };
                for prior in &r.nodes[..i] {
                    let p = *self.items.index.get(&prior.node)? as usize;
                    bits[p >> 6] |= 1u64 << (p & 63);
                }
            }
            let bits: &mut [u64] =
                if heap_bits.is_empty() { &mut stack_bits } else { &mut heap_bits };
            let w = &mut bits[idx as usize >> 6];
            let bit = 1u64 << (idx as usize & 63);
            if *w & bit != 0 {
                return None;
            }
            *w |= bit;
        }
        Some(InPlace::Dynamic)
    }

    pub(super) fn update_nodes(&mut self, nodes: &[Node], in_place: &InPlace) {
        let mut apply_one = |node: &Node, idx: u32| {
            let held = &mut self.items.dense[idx as usize].node;
            self.authored_inert -= u32::from(held.flags & flag::AUTHOREDINERT != 0);
            self.authored_inert += u32::from(node.flags & flag::AUTHOREDINERT != 0);
            *held = Node { children_offset: 0, children_count: 0, ..*node };
        };
        match in_place {
            InPlace::Inline(indices) => {
                for (node, &idx) in nodes.iter().zip(indices) {
                    apply_one(node, idx);
                }
            }
            InPlace::Dynamic => {
                for node in nodes {
                    let idx = *self.items.index.get(&node.node).expect("validated in-place node");
                    apply_one(node, idx);
                }
            }
        }
    }
}
