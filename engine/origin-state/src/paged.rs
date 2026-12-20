//! A paged served collection's window between pages (LLP 1172.026 §1.2). Every function
//! here is reached through [`PageLinks`], which only a product with a paged collection
//! selects, so a product without one links none of it.
use super::answers::{DiffKey, KeyPart};
use super::*;

/// Entries for a paged served collection: whether a page's answer fits, its application
/// to the window shown, the shown rows' index, and whether the window shown is the
/// store's at the settled head.
pub struct PageLinks {
    fits: fn(&OriginState, Head) -> Result<(), &'static str>,
    answer: PageAnswer,
    index: fn(&mut OriginState, Head, usize),
    exact: fn(&OriginState) -> bool,
}

type PageAnswer =
    fn(&mut OriginState, Head, bool, &[Value], bool, &mut Writes) -> (bool, &'static str);
type Writes = Vec<(SlotsId, Value)>;

impl PageLinks {
    /// The product entry for a paged served collection.
    pub const PAGED: Self = Self {
        fits: OriginState::page_fits,
        answer: OriginState::answer_page,
        index: OriginState::index_window,
        exact: OriginState::window_exact,
    };

    pub(super) fn fits(&self, state: &OriginState, head: Head) -> Result<(), &'static str> {
        (self.fits)(state, head)
    }

    /// Apply a committed page's answer: its writes, and whether a read is owed and the
    /// journal word.
    pub(super) fn answer(
        &self,
        state: &mut OriginState,
        (head, more, rows): (Head, bool, &[Value]),
        shown_current: bool,
        writes: &mut Writes,
    ) -> (bool, &'static str) {
        (self.answer)(state, head, more, rows, shown_current, writes)
    }

    pub(super) fn index(&self, state: &mut OriginState, head: Head, asked: usize) {
        (self.index)(state, head, asked)
    }

    pub(super) fn exact(&self, state: &OriginState) -> bool {
        (self.exact)(state)
    }
}

/// What a committed page did to the window shown: nothing it shows, an edit of rows it
/// shows in place, or a change only a read of the window can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageWindow {
    /// The page changed no row shown: nothing is read or published for it.
    Unchanged,
    /// The page edited or added rows shown, in place.
    Delta,
    /// A read of the window at the page's head shows it.
    Reset,
}

/// The defect a paging check is seeded with (tests only).
#[cfg(debug_assertions)]
#[doc(hidden)]
#[allow(missing_docs)]
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum PageSeed {
    #[default]
    None,
    /// A page that edits the window shows it by folding the whole window again.
    Refold,
    /// A page that changes nothing shown is published all the same.
    Publishes,
    /// A page's answer at the head shown is refused.
    StrictHead,
    /// An exact page with more to come leaves `current` as it was, unrestored.
    Strands,
    /// A paged load's final answer by head leaves `current` set while its read is out.
    KeepsCurrent,
}

type KeyRef<'a> = (DiffKey<'a>, Option<DiffKey<'a>>);
const EMPTY: u32 = u32::MAX;

#[inline]
fn hash_key(k: KeyRef<'_>) -> usize {
    let mut h = 0xcbf29ce484222325u64;
    for p in [Some(k.0), k.1].into_iter().flatten() {
        match p {
            DiffKey::Text(s) => s
                .bytes()
                .for_each(|b| h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3)),
            DiffKey::Number(n) => h = (h ^ 2 ^ n).wrapping_mul(0x100000001b3),
        }
    }
    (h ^ (h >> 33)) as usize
}

#[derive(Default)]
pub(super) struct Paged {
    exact: Option<(u64, usize)>,
    buckets: Vec<u32>,
}

impl Paged {
    fn rebuild(&mut self, state: &OriginState) {
        let rows = &state.base.rows;
        let want = (rows.len().max(8) * 2).next_power_of_two();
        self.buckets.clear();
        if self.buckets.capacity() > want * 2 {
            self.buckets.shrink_to(want);
        }
        self.buckets.resize(want, EMPTY);
        for (slot, row) in rows.iter().enumerate() {
            let Some(key) = state.identity_ref(row) else {
                continue;
            };
            let mut idx = hash_key(key) & (want - 1);
            while self.buckets[idx] != EMPTY {
                idx = (idx + 1) & (want - 1);
            }
            self.buckets[idx] = slot as u32;
        }
    }
}

impl OriginState {
    fn page_fits(&self, head: Head) -> Result<(), &'static str> {
        #[cfg(debug_assertions)]
        let strict = self.page_seed == PageSeed::StrictHead;
        #[cfg(not(debug_assertions))]
        let strict = false;
        if self.ask != Ask::Replacing {
            Err("no page of the source's rows is out")
        } else if head.last_op.is_some() {
            Err("a source's head names no operation")
        } else if self
            .head
            .is_none_or(|h| head.seq < h.seq || strict && head.seq == h.seq)
        {
            Err("a page's commit follows the head the collection stands at")
        } else {
            Ok(())
        }
    }

    /// Whether the base is the store's window at the settled head, read with the limit
    /// shown, and no read is live.
    fn window_exact(&self) -> bool {
        let paged = self
            .paged
            .as_deref()
            .and_then(<dyn std::any::Any>::downcast_ref::<Paged>);
        self.reading.is_none()
            && self
                .head
                .zip(paged)
                .is_some_and(|(h, p)| p.exact == Some((h.seq, self.limit)))
    }

    fn answer_page(
        &mut self,
        head: Head,
        more: bool,
        rows: &[Value],
        shown_current: bool,
        writes: &mut Writes,
    ) -> (bool, &'static str) {
        let current = self.declaration.current;
        let window = self.apply_page_window(head, rows);
        self.head = Some(head);
        let exact = window != PageWindow::Reset;
        match window {
            PageWindow::Reset if shown_current => writes.push((current, Value::Bool(false))),
            PageWindow::Delta => writes.push(self.page_list()),
            _ => {}
        }
        #[cfg(debug_assertions)]
        let strands = self.page_seed == PageSeed::Strands;
        #[cfg(not(debug_assertions))]
        let strands = false;
        if more {
            (self.ask, self.fence) = (Ask::Out, self.reads);
            if exact && !shown_current && !self.read_failed && !strands {
                writes.push((current, Value::Bool(true)));
            }
            return (!exact, "collection page committed");
        }
        if !exact {
            (self.ask, self.fence) = (Ask::Landed(head.seq), self.reads);
            return (true, "collection served");
        }
        writes.push((self.declaration.pending, Value::Bool(false)));
        writes.push((self.declaration.failure, Value::Option(None)));
        if !shown_current {
            writes.push((current, Value::Bool(true)));
        }
        (self.ask, self.retake, self.read_failed) = (Ask::None, Retake::None, false);
        (false, "collection served")
    }

    /// The window slot's list after a page edited the window in place. A list value is
    /// one shared slice that no publication changes in place, so the list holds a new
    /// reference to each row shown, counted as copied, as every window publication is.
    fn page_list(&mut self) -> (SlotsId, Value) {
        #[cfg(debug_assertions)]
        if self.page_seed == PageSeed::Refold {
            return self.refold();
        }
        self.count(|c| c.updates += 1);
        (self.window, self.presented_value())
    }

    #[inline]
    fn identity_ref<'a>(&self, row: &'a Value) -> Option<KeyRef<'a>> {
        if self.window_links.is_some() {
            let part = |p: KeyPart<'a>| match p {
                KeyPart::Text(t) => DiffKey::Text(t),
                KeyPart::Number(n) => DiffKey::Number(n as u64),
            };
            let (a, b) = self.window_key()(row)?;
            return Some((part(a), b.map(part)));
        }
        Some(match self.row_key(row)? {
            RowKey::Text(t) => (DiffKey::Text(t), None),
            RowKey::Number(n) => (DiffKey::Number(n.to_bits()), None),
        })
    }

    fn place(&self, row: &Value) -> Option<Result<usize, usize>> {
        use std::cmp::Ordering;
        let mut probes = 0;
        let mut search = |cmp: &dyn Fn(&Value) -> Option<Ordering>| {
            let at = self.base.rows.partition_point(|s| {
                probes += 1;
                cmp(s) == Some(Ordering::Less)
            });
            match self.base.rows.get(at).and_then(cmp) {
                Some(Ordering::Equal) => Ok(at),
                _ => Err(at),
            }
        };
        let place = if self.window_links.is_some() {
            let (key, wanted) = (self.window_key(), self.window_key()(row)?);
            search(&|s| key(s).and_then(|k| k.partial_cmp(&wanted)))
        } else {
            let wanted = self.row_key(row)?;
            search(&|s| self.row_key(s).and_then(|k| k.partial_cmp(&wanted)))
        };
        self.count(|c| c.probes += probes);
        Some(place)
    }

    fn take_paged(&mut self) -> Option<Box<Paged>> {
        self.paged.take().and_then(|p| p.downcast().ok())
    }

    #[inline(never)]
    fn apply_page_window(&mut self, head: Head, rows: &[Value]) -> PageWindow {
        let prior = self.head.map(|head| head.seq);
        let exact = self.window_exact()
            && self.projected.is_none()
            && self.presented.rows.len() == self.base.rows.len()
            && self.admitted.iter().all(|edit| edit.covered);
        let ok = exact
            && (prior == Some(head.seq)
                || (prior.and_then(|p| p.checked_add(1)) == Some(head.seq)
                    && rows.iter().all(|r| self.identity_ref(r).is_some())));
        if !ok {
            if let Some(p) = self
                .paged
                .as_deref_mut()
                .and_then(<dyn std::any::Any>::downcast_mut::<Paged>)
            {
                p.exact = None;
            }
            return PageWindow::Reset;
        }
        if prior == Some(head.seq) {
            return PageWindow::Unchanged;
        }
        let served = self.declaration.is_in_served_order();
        let mut paged = self.take_paged().expect("an exact window is indexed");
        let (mut changed, mut entering, mut shifted, mut leaving) = (0, 0, 0, 0);
        for row in rows {
            let mut insert_bucket = None;
            let at = if served {
                let key = self.identity_ref(row).expect("keyed");
                let mask = paged.buckets.len() - 1;
                let mut idx = hash_key(key) & mask;
                loop {
                    let slot = paged.buckets[idx];
                    if slot == EMPTY {
                        break (self.base.rows.len() < self.limit).then(|| {
                            insert_bucket = Some(idx);
                            Err(self.base.rows.len())
                        });
                    }
                    if self.identity_ref(&self.base.rows[slot as usize]) == Some(key) {
                        break Some(Ok(slot as usize));
                    }
                    idx = (idx + 1) & mask;
                }
            } else {
                Some(self.place(row).expect("keyed"))
            };
            match at {
                Some(Ok(slot)) if !exact_core_eval::equivalent(&self.base.rows[slot], row) => {
                    (self.base.rows[slot], self.presented.rows[slot]) = (row.clone(), row.clone());
                    changed += 1;
                }
                Some(Err(at)) if at < self.limit => {
                    shifted += self.base.rows.len() - at;
                    self.base.rows.insert(at, row.clone());
                    self.presented.rows.insert(at, row.clone());
                    entering += 1;
                    if let Some(bucket) = insert_bucket {
                        if self.base.rows.len() * 2 > paged.buckets.len() {
                            paged.rebuild(self);
                        } else {
                            paged.buckets[bucket] = at as u32;
                        }
                    }
                    if self.base.rows.len() > self.limit {
                        (self.base.rows.pop(), self.presented.rows.pop());
                        leaving += 1;
                    }
                }
                _ => {}
            }
        }
        if !served {
            let shape = self.shape();
            shape.reframe(&mut self.base, self.limit);
            shape.reframe(&mut self.presented, self.limit);
        }
        paged.exact = Some((head.seq, self.limit));
        self.paged = Some(paged);
        self.count(|c| {
            c.diffed += rows.len();
            c.changed += changed;
            c.entering += entering;
            c.leaving += leaving;
            c.copied += 2 * (changed + entering);
            c.shifts += 2 * shifted;
        });
        match changed + entering {
            0 => PageWindow::Unchanged,
            _ => PageWindow::Delta,
        }
    }

    #[inline(never)]
    fn index_window(&mut self, head: Head, asked: usize) {
        let mut paged = self.take_paged().unwrap_or_default();
        if self.declaration.is_in_served_order() {
            paged.rebuild(self);
        } else {
            paged.buckets = Vec::new();
        }
        paged.exact = Some((head.seq, asked));
        self.paged = Some(paged);
    }
}
