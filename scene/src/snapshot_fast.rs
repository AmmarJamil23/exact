//! Fast-path whole-snapshot tree validation, shared side-table commit, and in-place node deltas.
use super::{AfterNodes, IdMap, ItemStore, Upserts};
#[cfg(test)]
use super::{ApplySeed, NavigationChanges};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::sides::{validate_sides, GoneSet, Pass};
use crate::*;

const WHOLE_UNSET: u32 = u32::MAX;
const WHOLE_ROOT: u32 = u32::MAX - 1;
const IN_PLACE_LIMIT: usize = 32;

/// Validate a whole snapshot's tree structure directly using one node-id index and flat dense
/// arrays. Returns `Ok(None)` on any structural anomaly so the canonical full walker produces
/// the exact smallest-node refusal.
pub(super) fn validate_whole_tree(
    roots: &[u32],
    items: &[Item],
) -> Refused<Option<(IdMap<u32, u32>, Vec<u32>)>> {
    let mut node_idx = IdMap::<u32, u32>::default();
    #[cfg(not(exact_core_no_std))]
    node_idx.reserve(items.len());
    for (idx, item) in items.iter().enumerate() {
        if node_idx.insert(item.node.node, idx as u32).is_some() {
            return Err(format!("node {} has two records in one revision", item.node.node));
        }
    }
    let mut parent_idx = vec![WHOLE_UNSET; items.len()];
    for &r in roots {
        let Some(&idx) = node_idx.get(&r) else {
            return Ok(None);
        };
        let slot = &mut parent_idx[idx as usize];
        if *slot != WHOLE_UNSET {
            return Ok(None);
        }
        *slot = WHOLE_ROOT;
    }
    for (pi, item) in items.iter().enumerate() {
        for &c in &item.children {
            let Some(&ci) = node_idx.get(&c) else {
                return Ok(None);
            };
            let slot = &mut parent_idx[ci as usize];
            if *slot != WHOLE_UNSET {
                return Ok(None);
            }
            *slot = pi as u32;
        }
    }
    if parent_idx.contains(&WHOLE_UNSET) {
        return Ok(None);
    }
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
                    return Ok(None);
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
    Ok(Some((node_idx, parent_idx)))
}

impl Snapshot {
    /// Whether `r` updates at most `IN_PLACE_LIMIT` existing nodes at their held generations
    /// without altering roots, child lists, or duplicating any node id.
    pub(super) fn is_in_place_node_delta(&self, r: &Revision) -> bool {
        if r.nodes.is_empty() || r.nodes.len() > IN_PLACE_LIMIT {
            return false;
        }
        let mut seen = [0u32; IN_PLACE_LIMIT];
        for (i, n) in r.nodes.iter().enumerate() {
            let Ok(slice) = crate::sides::range(&r.children, n.children_offset, n.children_count)
            else {
                return false;
            };
            let Some(held) = self.items.get(&n.node) else {
                return false;
            };
            if held.node.generation != n.generation || held.children.as_slice() != slice {
                return false;
            }
            if seen[..i].contains(&n.node) {
                return false;
            }
            seen[i] = n.node;
        }
        true
    }

    /// Apply a verified in-place node delta directly into `self.items` without allocating
    /// temporary `Item` vectors, child copies, or `Upserts` maps.
    pub(super) fn apply_in_place_nodes(&mut self, r: &Revision, removal_mask: u64) -> Refusal {
        let (present_mask, entries, utf8_str) = validate_sides(r)?;
        let gone = GoneSet::from_sorted(Vec::new());
        let active_mask = present_mask | removal_mask;
        let empty_upserts = Upserts::default();
        #[cfg(any(test, exact_canvas_measure))]
        let mut touched = 0usize;
        self.check_and_commit_sides(
            r,
            &entries,
            utf8_str,
            removal_mask,
            active_mask,
            &gone,
            &empty_upserts,
            AfterNodes::Held,
            #[cfg(any(test, exact_canvas_measure))]
            &mut touched,
            #[cfg(test)]
            ApplySeed::None,
        )?;
        for n in &r.nodes {
            let (was_inert, is_inert) = self.items.update_node_in_place(n);
            self.authored_inert = self.authored_inert - u32::from(was_inert) + u32::from(is_inert);
        }
        self.header = r.header;
        #[cfg(any(test, exact_canvas_measure))]
        {
            self.copied_side_rows += touched;
            #[cfg(test)]
            self.work.count(|work| work.side_rows += touched);
        }
        Ok(())
    }

    /// Install an empty snapshot from pre-validated whole-tree arrays without temporary hash maps.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn commit_whole_tree(
        &mut self,
        r: &Revision,
        new_roots: Option<Vec<u32>>,
        roots_len: usize,
        items: Vec<Item>,
        node_idx: IdMap<u32, u32>,
        parent_idx: Vec<u32>,
        entries: &Rows<Entry>,
        utf8_str: Option<&str>,
        removal_mask: u64,
        active_mask: u64,
        gone: &GoneSet,
        #[cfg(test)] seed: ApplySeed,
    ) -> Refusal {
        let empty_upserts = Upserts::default();
        #[cfg(any(test, exact_canvas_measure))]
        let mut touched = 0usize;
        self.check_and_commit_sides(
            r,
            entries,
            utf8_str,
            removal_mask,
            active_mask,
            gone,
            &empty_upserts,
            AfterNodes::Whole(&node_idx),
            #[cfg(any(test, exact_canvas_measure))]
            &mut touched,
            #[cfg(test)]
            seed,
        )?;
        #[cfg(any(test, not(exact_core_no_std)))]
        let item_count = items.len();
        #[cfg(any(test, not(exact_core_no_std)))]
        let non_root_count = item_count.saturating_sub(roots_len);
        #[cfg(all(not(test), exact_core_no_std))]
        let _ = roots_len;
        self.authored_inert =
            items.iter().filter(|item| item.node.flags & flag::AUTHOREDINERT != 0).count() as u32;
        self.items.replace_whole_indexed(items, node_idx);
        #[cfg(test)]
        self.work.count(|work| {
            work.listings += item_count;
            work.parent_writes += non_root_count;
        });
        #[cfg(not(exact_core_no_std))]
        self.parents.reserve(non_root_count);
        for (ci, &pi) in parent_idx.iter().enumerate() {
            if pi != WHOLE_ROOT {
                self.parents.insert(self.items.node_at(ci), self.items.node_at(pi as usize));
            }
        }
        if let Some(roots) = new_roots {
            self.roots = roots;
        }
        self.header = r.header;
        #[cfg(test)]
        if seed == ApplySeed::RebuildCoverage {
            self.cover_reference();
        }
        #[cfg(any(test, exact_canvas_measure))]
        if r.header.whole == 0 {
            self.copied_side_rows += touched;
            #[cfg(test)]
            self.work.count(|work| work.side_rows += touched);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn check_and_commit_sides(
        &mut self,
        r: &Revision,
        entries: &Rows<Entry>,
        utf8_str: Option<&str>,
        removal_mask: u64,
        active_mask: u64,
        gone: &GoneSet,
        upserts: &Upserts,
        mode: AfterNodes<'_>,
        #[cfg(any(test, exact_canvas_measure))] touched: &mut usize,
        #[cfg(test)] seed: ApplySeed,
    ) -> Refusal {
        #[cfg(test)]
        let _copied = (seed == ApplySeed::CopySides).then(|| self.sides.clone());
        #[cfg(test)]
        let _texts = (seed == ApplySeed::CopyTexts).then(|| self.sides.texts.clone());
        let check_after = |items: &ItemStore, n: u32| match mode {
            AfterNodes::Held => items.contains_key(&n),
            AfterNodes::Whole(node_idx) => node_idx.contains_key(&n),
            AfterNodes::Delta(upserts) => {
                upserts.contains_key(&n) || (items.contains_key(&n) && !gone.contains(n))
            }
        };
        if active_mask != 0 {
            let items = &self.items;
            let after = |n: u32| check_after(items, n);
            let mut pass = Pass {
                held: &mut self.sides,
                revision: r,
                utf8_str,
                removals: &r.removals,
                removal_mask,
                active_mask,
                gone,
                after: &after,
                commit: false,
                result: Ok(()),
                #[cfg(any(test, exact_canvas_measure))]
                touched,
                #[cfg(test)]
                defer_label: seed == ApplySeed::DeferLabelCheckToCommit,
            };
            each_side(&mut pass);
            pass.result?;
        }
        {
            let after = |n: u32| check_after(&self.items, n);
            if let Some(visit) = self.unbound_entry(
                entries,
                &r.removals,
                removal_mask,
                gone,
                upserts,
                &after,
                #[cfg(any(test, exact_canvas_measure))]
                touched,
                #[cfg(test)]
                seed,
            ) {
                return Err(format!("entry {visit} names a node with no record; publish it"));
            }
        }
        let entry_changes = self.navigation_changes(entries, &r.removals, removal_mask);
        #[cfg(test)]
        let entry_changes =
            NavigationChanges { keep_empty_top: seed == ApplySeed::KeepEmptyTop, ..entry_changes };
        let _removed_reads = self.sides.remove_gone(gone);
        #[cfg(any(test, exact_canvas_measure))]
        {
            *touched += _removed_reads;
        }
        if active_mask != 0 {
            let items = &self.items;
            let after = |n: u32| check_after(items, n);
            let mut pass = Pass {
                held: &mut self.sides,
                revision: r,
                utf8_str,
                removals: &r.removals,
                removal_mask,
                active_mask,
                gone,
                after: &after,
                commit: true,
                result: Ok(()),
                #[cfg(any(test, exact_canvas_measure))]
                touched,
                #[cfg(test)]
                defer_label: seed == ApplySeed::DeferLabelCheckToCommit,
            };
            each_side(&mut pass);
            pass.result?;
        }
        self.update_navigation(entry_changes);
        Ok(())
    }
}
