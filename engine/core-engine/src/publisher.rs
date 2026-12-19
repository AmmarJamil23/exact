//! Revisions built from what changed (LLP 1190 C9.2). A delta carries the nodes and side
//! rows the turn rebuilt and the rows it removed, against the revision the host
//! acknowledged; a whole revision carries the projection. Nothing is compared or copied
//! beyond what the delta names. The shown snapshot, which input acceptance reads, applies
//! the deltas when it is read, as one change.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeMap;
use core::cell::{Ref, RefCell};
use exact_scene::{each_side, Header, Item, Removal, Revision, Side, Sides, Snapshot, Table};
use exact_scene::{Entry, Node, Tables, Visit};

/// Deltas published and not yet applied to the shown snapshot, at most.
const BEHIND: usize = 64;

/// The deltas published since the shown snapshot was last read. One is applied as it is.
/// Several are applied one by one, or, in a product whose plan can create, remove or move a
/// node after boot or change its route ([`Publisher::fold_behind`]), as the one change they
/// make to what input acceptance reads: for each node and each navigation entry the last
/// record or removal that names it, and the last roots. A snapshot read after a press, its
/// reply and Back then applies one change, where it applied three revisions and checked
/// each. A product whose deltas only update rows links no fold.
#[derive(Default)]
struct Behind {
    /// Each delta's shown part, in order.
    parts: Vec<Revision>,
    /// Seed: a node held at another generation is published without its removal.
    #[cfg(test)]
    forgets: bool,
}

/// What several deltas leave of each node and entry they name, and the last roots.
#[derive(Default)]
struct Folded<'a> {
    roots: &'a [u32],
    nodes: BTreeMap<u32, Option<(&'a Node, &'a [u32])>>,
    entries: BTreeMap<u64, Option<(Entry, &'a str)>>,
}

fn utf8_slice(utf8: &[u8], (at, count): (u32, u32)) -> Option<&[u8]> {
    utf8.get(at as usize..)?.get(..count as usize)
}

fn append_entry_text<R: Side>(utf8: &mut Vec<u8>, row: &mut R, text: &str) -> Result<(), String> {
    let (Ok(at), Ok(count)) = (u32::try_from(utf8.len()), u32::try_from(text.len())) else {
        return Err("a revision's text exceeds u32; split the screen".into());
    };
    row.set_text((at, count));
    utf8.extend_from_slice(text.as_bytes());
    Ok(())
}

impl<'a> Folded<'a> {
    /// Fold `r` in: its removals, then its records, as an application takes them.
    fn fold(&mut self, r: &'a Revision) -> Result<(), String> {
        let (node, entry) = (Table::Node as u32, <Entry as Side>::TABLE as u32);
        let malformed = || String::from("a published revision names rows it does not hold");
        self.roots = r
            .children
            .get(..r.header.roots as usize)
            .ok_or_else(malformed)?;
        for x in &r.removals {
            if x.table == node {
                self.nodes.insert(x.key as u32, None);
            } else if x.table == entry {
                self.entries.insert(x.key, None);
            }
        }
        for n in &r.nodes {
            let children = r
                .children
                .get(n.children_offset as usize..)
                .and_then(|c| c.get(..n.children_count as usize))
                .ok_or_else(malformed)?;
            self.nodes.insert(n.node, Some((n, children)));
        }
        for row in &r.entries {
            let bytes = utf8_slice(&r.utf8, row.text()).ok_or_else(malformed)?;
            let text = core::str::from_utf8(bytes).map_err(|_| malformed())?;
            self.entries.insert(row.key(), Some((*row, text)));
        }
        Ok(())
    }
}

fn len32(n: usize) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| "a revision table exceeds u32; split the screen".into())
}

impl Behind {
    /// Apply what is behind to `snapshot`, each delta as it is.
    fn each(&mut self, snapshot: &mut Snapshot) -> Result<(), String> {
        for part in self.parts.drain(..) {
            snapshot.apply(&part)?;
        }
        if self.parts.capacity() > 4 {
            self.parts = Vec::new();
        }
        Ok(())
    }

    /// Apply what is behind to `snapshot`. Several deltas are one change against the
    /// revision it holds: a node or an entry it holds and the deltas leave removed is
    /// removed, one they leave present is published as they last had it, a node at another
    /// generation replacing the one held, and one they made and removed again is not named.
    fn folded(&mut self, snapshot: &mut Snapshot) -> Result<(), String> {
        let parts = core::mem::take(&mut self.parts);
        let [.., last] = parts.as_slice() else {
            return Ok(());
        };
        if parts.len() == 1 {
            return snapshot.apply(last);
        }
        #[cfg(debug_assertions)]
        let one_by_one = {
            let mut check = snapshot.clone();
            for part in &parts {
                check.apply(part)?;
            }
            check
        };
        let mut folded = Folded::default();
        for part in &parts {
            folded.fold(part)?;
        }
        let mut r = Revision {
            header: Header {
                base: snapshot.header.revision,
                roots: len32(folded.roots.len())?,
                tables: 0,
                ..last.header
            },
            ..Revision::default()
        };
        let (node_count, children_len) = folded
            .nodes
            .values()
            .flatten()
            .fold((0usize, folded.roots.len()), |(n, c), (_, ch)| {
                (n + 1, c + ch.len())
            });
        r.children.reserve_exact(children_len);
        r.children.extend_from_slice(folded.roots);
        r.nodes.reserve_exact(node_count);
        for (&id, last) in &folded.nodes {
            let held = snapshot.item(id).map(|i| i.node.generation);
            let stays = |g: &u32| last.is_some_and(|(n, _)| n.generation == *g);
            #[cfg(test)]
            let held = held.filter(|_| !self.forgets || last.is_none());
            if let Some(g) = held.filter(|g| !stays(g)) {
                let key = u64::from(id) | u64::from(g) << 32;
                r.removals.push(Removal::new(key, Table::Node as u32));
                r.header.tables |= Header::table_bit(Table::Node as u32);
            }
            if let Some((n, children)) = last {
                let mut node = **n;
                node.children_offset = len32(r.children.len())?;
                node.children_count = len32(children.len())?;
                r.children.extend_from_slice(children);
                r.nodes.push(node);
                r.header.tables |= Header::table_bit(Table::Node as u32);
            }
        }
        let (entry_count, utf8_len) = folded
            .entries
            .values()
            .flatten()
            .fold((0usize, 0usize), |(n, b), (_, text)| {
                (n + 1, b + text.len())
            });
        r.entries.reserve_exact(entry_count);
        r.utf8.reserve_exact(utf8_len);
        let entry_table = <Entry as Side>::TABLE as u32;
        for (key, last) in folded.entries {
            match last {
                Some((mut row, text)) => {
                    append_entry_text(&mut r.utf8, &mut row, text)?;
                    r.entries.push(row);
                    r.header.tables |= Header::table_bit(entry_table);
                }
                None if snapshot.entry(key).is_some() => {
                    r.removals.push(Removal::new(key, entry_table));
                    r.header.tables |= Header::table_bit(entry_table);
                }
                None => {}
            }
        }
        snapshot.apply(&r)?;
        #[cfg(debug_assertions)]
        {
            let named = |s: &Snapshot| (s.header.session, s.header.generation, s.header.revision);
            assert!(
                snapshot.tables() == one_by_one.tables() && named(snapshot) == named(&one_by_one),
                "the folded change differs from its deltas applied one by one"
            );
        }
        Ok(())
    }
}

pub(super) struct Publisher {
    session: u64,
    generation: u32,
    revision: u64,
    /// The revision the host acknowledged; zero when the next is whole.
    acknowledged: u64,
    flight: Option<u64>,
    shown: RefCell<(Snapshot, Behind)>,
    /// How the deltas behind the shown snapshot are applied to it.
    settle: fn(&mut Behind, &mut Snapshot) -> Result<(), String>,
    #[cfg(all(
        feature = "development",
        not(exact_core_no_std),
        not(exact_core_product)
    ))]
    input_stamp: core::cell::Cell<bool>,
    /// Seed: the next change is refused as an encoding failure.
    #[cfg(test)]
    pub refuse: bool,
}

/// What a revision carries beyond the roots.
#[derive(Default)]
pub(super) struct Change<'a> {
    pub items: Vec<&'a Item>,
    pub rows: Sides,
    pub removals: Vec<Removal>,
}

impl Publisher {
    pub fn new(session: u64, generation: u32) -> Result<Self, String> {
        if session == 0 || generation == 0 {
            return Err("session or generation is zero; supply nonzero identities".into());
        }
        Ok(Self {
            session,
            generation,
            revision: 0,
            acknowledged: 0,
            flight: None,
            shown: RefCell::new((Snapshot::default(), Behind::default())),
            settle: Behind::each,
            #[cfg(all(
                feature = "development",
                not(exact_core_no_std),
                not(exact_core_product)
            ))]
            input_stamp: core::cell::Cell::new(false),
            #[cfg(test)]
            refuse: false,
        })
    }
    pub fn session(&self) -> u64 {
        self.session
    }

    #[cfg(not(exact_core_no_std))]
    pub(super) fn set_generation(&mut self, generation: u32) {
        if generation != 0 {
            self.generation = generation;
        }
    }
    /// Several deltas behind the shown snapshot are applied as the one change they make.
    pub fn fold_behind(mut self) -> Self {
        self.settle = Behind::folded;
        self
    }
    /// Whether the next revision is a change against an acknowledged one.
    pub fn based(&self) -> bool {
        self.acknowledged != 0 && self.flight.is_none()
    }

    /// The snapshot of the latest revision, including one in flight, as input acceptance
    /// reads it: its node records, their tree and the navigation entries.
    pub fn snapshot(&self) -> Ref<'_, Snapshot> {
        {
            let mut shown = self.shown.borrow_mut();
            let (snapshot, behind) = &mut *shown;
            (self.settle)(behind, snapshot)
                .expect("a published revision applies to the shown snapshot");
        }
        Ref::map(self.shown.borrow(), |s| &s.0)
    }

    /// A revision of `tables` against `held`, the tables of the acknowledged revision; whole
    /// when none is acknowledged. `None` when nothing changed.
    pub fn make(
        &mut self,
        held: Option<&Tables>,
        tables: &Tables,
    ) -> Result<Option<Revision>, String> {
        let held = held.filter(|_| self.based());
        let Some(held) = held else {
            return self
                .publish(
                    &tables.roots,
                    tables.items.iter(),
                    &tables.sides,
                    Vec::new(),
                    true,
                )
                .map(Some);
        };
        if held == tables {
            return Ok(None);
        }
        let change = compare(held, tables);
        self.publish(
            &tables.roots,
            change.items.into_iter(),
            &change.rows,
            change.removals,
            false,
        )
        .map(Some)
    }

    /// The revision the comparison of `tables` with `held` builds under `header`, without
    /// publishing it: what a revision built another way must equal byte for byte.
    #[cfg(test)]
    pub fn compared(
        header: Header,
        held: &Tables,
        tables: &Tables,
    ) -> Result<Option<Revision>, String> {
        if held == tables {
            return Ok(None);
        }
        let change = compare(held, tables);
        encode_iter(
            header,
            &tables.roots,
            change.items.into_iter(),
            &change.rows,
            change.removals,
        )
        .map(Some)
    }

    /// A change against the acknowledged revision; `None` when it carries nothing.
    pub fn change(
        &mut self,
        roots: &[u32],
        change: Change<'_>,
    ) -> Result<Option<Revision>, String> {
        if !self.based() {
            return Err("a change needs an acknowledged base; publish whole".into());
        }
        let mut rows = 0;
        each_side(&mut Count(&change.rows, &mut rows));
        if change.items.is_empty() && rows == 0 && change.removals.is_empty() {
            return Ok(None);
        }
        #[cfg(test)]
        if core::mem::take(&mut self.refuse) {
            return Err("seeded: the change is refused".into());
        }
        self.publish(
            roots,
            change.items.into_iter(),
            &change.rows,
            change.removals,
            false,
        )
        .map(Some)
    }

    /// Publish an empty delta revision against the acknowledged base when
    /// companion-only terminal metadata changes with identical scene tables.
    #[cfg(not(exact_core_no_std))]
    pub(crate) fn empty_delta(&mut self, roots: &[u32]) -> Result<Revision, String> {
        if !self.based() {
            return Err("a change needs an acknowledged base; publish whole".into());
        }
        self.publish(
            roots,
            core::iter::empty(),
            &Sides::default(),
            Vec::new(),
            false,
        )
    }

    #[cfg(all(
        feature = "development",
        not(exact_core_no_std),
        not(exact_core_product)
    ))]
    pub(super) fn mark_input_stamp(&self) {
        self.input_stamp.set(true);
    }

    #[cfg(all(
        feature = "development",
        not(exact_core_no_std),
        not(exact_core_product)
    ))]
    pub(super) fn forget_input_stamp(&mut self) {
        self.acknowledged = 0;
        self.input_stamp.set(false);
    }

    #[cfg(all(
        feature = "development",
        not(exact_core_no_std),
        not(exact_core_product)
    ))]
    pub(super) fn canonical_stamp(&self) -> (bool, bool, bool) {
        (
            self.acknowledged != 0 && self.acknowledged == self.revision,
            self.flight.is_some(),
            self.input_stamp.get(),
        )
    }

    fn publish<'a>(
        &mut self,
        roots: &[u32],
        items: impl ExactSizeIterator<Item = &'a Item> + Clone,
        rows: &Sides,
        removals: Vec<Removal>,
        whole: bool,
    ) -> Result<Revision, String> {
        #[cfg(all(
            feature = "development",
            not(exact_core_no_std),
            not(exact_core_product)
        ))]
        self.input_stamp.set(true);
        let revision = (self.revision.checked_add(1))
            .ok_or("revision sequence exhausted; restart the session")?;
        let base = if whole { 0 } else { self.acknowledged };
        let header = Header {
            session: self.session,
            revision,
            base,
            schema: exact_scene::SCHEMA,
            generation: self.generation,
            whole: u32::from(whole),
            ..Header::default()
        };
        let r = encode_iter(header, roots, items, rows, removals)?;
        {
            let mut shown = self.shown.borrow_mut();
            let (snapshot, behind) = &mut *shown;
            let part = shown_part(&r);
            if whole || behind.parts.len() >= BEHIND {
                (self.settle)(behind, snapshot)?;
                snapshot.apply(&part)?;
            } else {
                behind.parts.push(part);
            }
        }
        self.revision = revision;
        self.flight = Some(revision);
        Ok(r)
    }

    /// The host presented `ack.revision`, the one in flight.
    pub fn acknowledge(&mut self, ack: &exact_scene::Acknowledgement) -> Result<(), String> {
        if (ack.session, ack.generation) != (self.session, self.generation) {
            return Err("an acknowledgement from another session; restart that consumer".into());
        }
        let n = ack.revision;
        if n == self.acknowledged && n != 0 {
            return Ok(());
        }
        if self.flight != Some(n) {
            return Err(format!(
                "revision {n} was not published since the acknowledged one; acknowledge the revision presented"
            ));
        }
        self.acknowledged = n;
        self.flight = None;
        Ok(())
    }

    /// The host refused a revision: the next is whole.
    pub fn refused(&mut self) {
        self.acknowledged = 0;
        self.flight = None;
    }
}

/// The part of a revision the shown snapshot applies: the node records, the tree and the
/// navigation entries, which are all that input acceptance reads (a node's generation and
/// flags, its ancestors and the entries that cover it). Every other side table is left
/// out, so applying a change copies the entries and not the scene's side rows.
fn shown_part(r: &Revision) -> Revision {
    let (node, entry) = (
        Table::Node as u32,
        <exact_scene::Entry as Side>::TABLE as u32,
    );
    let kept = |t: u32| t == node || t == entry;
    let mut part = Revision {
        header: r.header,
        nodes: r.nodes.clone(),
        children: r.children.clone(),
        entries: r.entries.clone(),
        removals: r
            .removals
            .iter()
            .filter(|x| kept(x.table))
            .cloned()
            .collect(),
        ..Revision::default()
    };
    if !part.entries.is_empty() {
        let needed: usize = part.entries.iter().map(|row| row.text().1 as usize).sum();
        part.utf8.reserve_exact(needed);
        for row in &mut part.entries {
            let Some(slice) = utf8_slice(&r.utf8, row.text()) else {
                part.utf8.clear();
                part.utf8.extend_from_slice(&r.utf8);
                part.entries.clone_from(&r.entries);
                break;
            };
            let new_at = part.utf8.len() as u32;
            part.utf8.extend_from_slice(slice);
            row.set_text((new_at, slice.len() as u32));
        }
    }
    part.header.tables &= 1 << node | 1 << entry;
    part
}

/// What `tables` changes against `held`: the items that differ, in preorder; the side rows
/// that differ; and the removals, nodes first, then by table and key.
fn compare<'a>(held: &Tables, tables: &'a Tables) -> Change<'a> {
    let (old, new) = (Placed::of(held), Placed::of(tables));
    let mut removals = Vec::new();
    let mut wiped = alloc::collections::BTreeSet::new();
    for i in &held.items {
        let gone = new
            .get(i.node.node)
            .is_none_or(|n| n.0.node.generation != i.node.generation);
        if gone {
            wiped.insert(i.node.node);
            removals.push(Removal::new(i.node.key(), Table::Node as u32));
        }
    }
    let items = tables
        .items
        .iter()
        .filter(|i| old.get(i.node.node) != new.get(i.node.node))
        .collect();
    let mut diff = Diff {
        old: &held.sides,
        new: &tables.sides,
        wiped: &wiped,
        rows: Sides::default(),
        removals: Vec::new(),
    };
    each_side(&mut diff);
    removals.append(&mut diff.removals);
    Change {
        items,
        rows: diff.rows,
        removals,
    }
}

/// Each node's record and parent, indexed densely when ids stay compact.
enum Placed<'a> {
    Dense(Vec<Option<(&'a Item, Option<u32>)>>),
    Sparse(BTreeMap<u32, (&'a Item, Option<u32>)>),
}

impl<'a> Placed<'a> {
    fn of(t: &'a Tables) -> Self {
        let max_id = t
            .items
            .iter()
            .map(|i| i.node.node as usize)
            .max()
            .unwrap_or(0);
        if max_id <= t.items.len().saturating_mul(4).saturating_add(64) {
            let mut slots = vec![None; max_id + 1];
            for item in &t.items {
                slots[item.node.node as usize] = Some((item, None));
            }
            for item in &t.items {
                for &child in &item.children {
                    if let Some(Some((_, parent))) = slots.get_mut(child as usize) {
                        *parent = Some(item.node.node);
                    }
                }
            }
            return Self::Dense(slots);
        }
        let mut placed: BTreeMap<_, _> = t.items.iter().map(|i| (i.node.node, (i, None))).collect();
        for item in &t.items {
            for child in &item.children {
                if let Some((_, parent)) = placed.get_mut(child) {
                    *parent = Some(item.node.node);
                }
            }
        }
        Self::Sparse(placed)
    }

    #[inline]
    fn get(&self, id: u32) -> Option<(&'a Item, Option<u32>)> {
        match self {
            Self::Dense(slots) => slots.get(id as usize).copied().flatten(),
            Self::Sparse(map) => map.get(&id).copied(),
        }
    }
}

struct Diff<'a> {
    old: &'a Sides,
    new: &'a Sides,
    wiped: &'a alloc::collections::BTreeSet<u32>,
    rows: Sides,
    removals: Vec<Removal>,
}
impl Visit for Diff<'_> {
    fn side<R: Side>(&mut self) {
        let (old, new) = (R::of(self.old), R::of(self.new));
        if old.is_empty() && new.is_empty() {
            return;
        }
        let has_wiped = R::BY_NODE && !self.wiped.is_empty();
        let wiped = |k: &u64| has_wiped && self.wiped.contains(&(*k as u32));
        for (k, row) in new
            .iter()
            .filter(|(k, row)| wiped(k) || old.get(k) != Some(row))
        {
            R::of_mut(&mut self.rows).insert(*k, row.clone());
        }
        let gone = old.keys().filter(|k| !new.contains_key(k) && !wiped(k));
        let table = R::TABLE as u32;
        self.removals
            .extend(gone.map(|&key| Removal::new(key, table)));
    }
}

struct Count<'a>(&'a Sides, &'a mut usize);
impl Visit for Count<'_> {
    fn side<R: Side>(&mut self) {
        *self.1 += R::of(self.0).len();
    }
}

/// Pack the roots, the items, the side rows and the removals into one revision.
fn encode_iter<'a>(
    header: Header,
    roots: &[u32],
    items: impl ExactSizeIterator<Item = &'a Item> + Clone,
    rows: &Sides,
    removals: Vec<Removal>,
) -> Result<Revision, String> {
    let mut r = Revision {
        header,
        ..Revision::default()
    };
    r.header.roots = len32(roots.len())?;
    let children_len = roots.len() + items.clone().map(|item| item.children.len()).sum::<usize>();
    r.children.reserve_exact(children_len);
    r.children.extend_from_slice(roots);
    if items.len() > 0 {
        r.header.tables |= Header::table_bit(Table::Node as u32);
        r.nodes.reserve_exact(items.len());
        for item in items {
            let mut n = item.node;
            n.children_offset = len32(r.children.len())?;
            n.children_count = len32(item.children.len())?;
            r.children.extend_from_slice(&item.children);
            r.nodes.push(n);
        }
    }
    struct Feed<'a>(&'a mut Revision, &'a Sides, Result<(), String>);
    impl Visit for Feed<'_> {
        fn side<R: Side>(&mut self) {
            let table = R::of(self.1);
            if table.is_empty() || self.2.is_err() {
                return;
            }
            let r = &mut *self.0;
            r.header.tables |= Header::table_bit(R::TABLE as u32);
            let dst = R::rows_mut(r);
            dst.reserve_exact(table.len());
            if !R::HAS_TEXT {
                dst.extend(table.values().map(|(row, _)| *row));
                return;
            }
            let utf8_extra: usize = table.values().map(|(_, text)| text.len()).sum();
            r.utf8.reserve(utf8_extra);
            for (row, text) in table.values() {
                let mut row = *row;
                if let Err(err) = append_entry_text(&mut r.utf8, &mut row, text) {
                    self.2 = Err(err);
                    return;
                }
                R::rows_mut(r).push(row);
            }
        }
    }
    let mut feed = Feed(&mut r, rows, Ok(()));
    each_side(&mut feed);
    feed.2?;
    r.header.tables |= removals
        .iter()
        .fold(0u64, |m, x| m | Header::table_bit(x.table));
    r.removals = removals;
    Ok(r)
}

#[cfg(test)]
#[path = "publisher_tests.rs"]
mod tests;
