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
pub(super) fn validate_whole_tree(
    roots: &[u32],
    items: &[Item],
) -> Option<(CompactMap, Vec<u32>, u32)> {
    if items.len() > WHOLE_ROOT as usize {
        return None;
    }
    let max_id = items.iter().map(|item| item.node.node).max().unwrap_or(0);
    let mut duplicate = false;
    let node_idx = CompactMap::build_indexed(items.len(), max_id, |index| {
        for (idx, item) in items.iter().enumerate() {
            if index.insert(item.node.node, idx as u32).is_some() {
                duplicate = true;
                break;
            }
        }
    });
    if duplicate {
        return None;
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
    Some((node_idx, parent_idx, max_id))
}

impl Snapshot {
    pub(super) fn install_parents(
        &mut self,
        items: &[Item],
        parents: &[u32],
        _roots: usize,
        max_id: u32,
    ) {
        #[cfg(test)]
        self.work.count(|work| {
            work.listings += items.len();
            work.parent_writes += items.len() - _roots;
        });
        let count = items.len().saturating_sub(_roots);
        if count > 0
            && max_id < u32::MAX
            && (max_id as usize) <= count.saturating_mul(4).saturating_add(64)
        {
            let mut dense = vec![u32::MAX; max_id as usize + 1];
            let mut installed = 0usize;
            for (item, &parent) in items.iter().zip(parents) {
                if parent != WHOLE_ROOT {
                    let parent_id = items[parent as usize].node.node;
                    dense[item.node.node as usize] = parent_id;
                    installed += 1;
                }
            }
            self.parents = CompactMap::from_dense(dense, installed);
            return;
        }
        self.parents = CompactMap::build_indexed(count, max_id, |map| {
            for (item, &parent) in items.iter().zip(parents) {
                if parent != WHOLE_ROOT {
                    map.insert(item.node.node, items[parent as usize].node.node);
                }
            }
        });
    }

    /// Only unchanged edges at held generations can skip tree validation. Keep
    /// the dense positions until side-table validation has also succeeded.
    pub(super) fn in_place_indices(&self, r: &Revision) -> Option<[u32; IN_PLACE_LIMIT]> {
        if r.nodes.len() > IN_PLACE_LIMIT {
            return None;
        }
        let mut indices = [0; IN_PLACE_LIMIT];
        for (i, node) in r.nodes.iter().enumerate() {
            let idx = *self.items.index.get(&node.node)?;
            let held = &self.items.dense[idx as usize];
            if held.node.generation != node.generation || indices[..i].contains(&idx) {
                return None;
            }
            let children =
                crate::sides::range(&r.children, node.children_offset, node.children_count).ok()?;
            if held.children != children {
                return None;
            }
            indices[i] = idx;
        }
        Some(indices)
    }

    pub(super) fn update_nodes(&mut self, nodes: &[Node], indices: &[u32; IN_PLACE_LIMIT]) {
        for (node, &idx) in nodes.iter().zip(indices) {
            let held = &mut self.items.dense[idx as usize].node;
            self.authored_inert -= u32::from(held.flags & flag::AUTHOREDINERT != 0);
            self.authored_inert += u32::from(node.flags & flag::AUTHOREDINERT != 0);
            *held = Node { children_offset: 0, children_count: 0, ..*node };
        }
    }
}
