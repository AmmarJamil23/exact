//! Compact ordered storage for side-table rows keyed by `u64`.
//!
//! Empty tables hold zero heap allocations. Small tables (up to `CHUNK_CAP` rows) store a
//! single sorted `Vec`. Larger tables partition entries into contiguous sorted chunks of up
//! to `CHUNK_CAP` rows so lookups, insertions, and removals stay `O(log N)` while slashing
//! heap allocation counts and per-row overhead compared with a small-node B-tree.
use alloc::{boxed::Box, string::String, vec::Vec};
use core::fmt;
use core::ops::Index;
use serde::de::{MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

const CHUNK_CAP: usize = 64;
const MERGE_TRIGGER: usize = CHUNK_CAP / 3;
const MERGE_LIMIT: usize = CHUNK_CAP;

type Pair<R> = (u64, (R, String));

struct Chunk<R> {
    max_key: u64,
    entries: Vec<Pair<R>>,
}

impl<R: Clone> Clone for Chunk<R> {
    fn clone(&self) -> Self {
        let mut entries = Vec::with_capacity(self.entries.len());
        entries.extend(self.entries.iter().cloned());
        Self { max_key: self.max_key, entries }
    }
}

struct Chunked<R> {
    len: usize,
    chunks: Vec<Chunk<R>>,
}

impl<R: Clone> Clone for Chunked<R> {
    fn clone(&self) -> Self {
        let mut chunks = Vec::with_capacity(self.chunks.len());
        chunks.extend(self.chunks.iter().cloned());
        Self { len: self.len, chunks }
    }
}

#[derive(Default)]
enum Repr<R> {
    #[default]
    Empty,
    Flat(Vec<Pair<R>>),
    Chunked(Box<Chunked<R>>),
}

/// Ordered side-table rows keyed by node or visit id.
pub struct Rows<R> {
    repr: Repr<R>,
    #[cfg(test)]
    work: crate::apply_work::Counter,
}

impl<R> Default for Rows<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R> Rows<R> {
    pub fn new() -> Self {
        Self {
            repr: Repr::Empty,
            #[cfg(test)]
            work: crate::apply_work::Counter::default(),
        }
    }

    #[cfg(test)]
    pub(crate) fn set_work(&mut self, work: crate::apply_work::Counter) {
        self.work = work;
    }

    #[cfg(test)]
    pub(crate) fn count(&self, update: impl FnOnce(&mut crate::apply_work::Work)) {
        self.work.count(update);
    }

    #[inline]
    pub fn len(&self) -> usize {
        match &self.repr {
            Repr::Empty => 0,
            Repr::Flat(v) => v.len(),
            Repr::Chunked(c) => c.len,
        }
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        matches!(self.repr, Repr::Empty)
    }

    #[inline]
    pub fn clear(&mut self) {
        self.repr = Repr::Empty;
    }

    #[inline]
    pub fn get(&self, key: &u64) -> Option<&(R, String)> {
        let k = *key;
        match &self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => v.binary_search_by_key(&k, |p| p.0).ok().map(|i| &v[i].1),
            Repr::Chunked(c) => {
                let ci = c.chunks.partition_point(|ch| ch.max_key < k);
                let ch = c.chunks.get(ci)?;
                ch.entries.binary_search_by_key(&k, |p| p.0).ok().map(|i| &ch.entries[i].1)
            }
        }
    }

    #[inline]
    pub fn get_mut(&mut self, key: &u64) -> Option<&mut (R, String)> {
        let k = *key;
        match &mut self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => v.binary_search_by_key(&k, |p| p.0).ok().map(|i| &mut v[i].1),
            Repr::Chunked(c) => {
                let ci = c.chunks.partition_point(|ch| ch.max_key < k);
                let ch = c.chunks.get_mut(ci)?;
                ch.entries.binary_search_by_key(&k, |p| p.0).ok().map(|i| &mut ch.entries[i].1)
            }
        }
    }

    #[inline]
    pub fn contains_key(&self, key: &u64) -> bool {
        self.get(key).is_some()
    }

    pub fn insert(&mut self, key: u64, value: (R, String)) -> Option<(R, String)> {
        match &mut self.repr {
            Repr::Empty => {
                let mut v = Vec::with_capacity(1);
                v.push((key, value));
                self.repr = Repr::Flat(v);
                None
            }
            Repr::Flat(v) => {
                if let Some(&(last_key, _)) = v.last() {
                    if key > last_key {
                        if v.len() < CHUNK_CAP {
                            v.push((key, value));
                            return None;
                        }
                        let first = core::mem::take(v);
                        let mut second = Vec::with_capacity(4);
                        second.push((key, value));
                        let mut chunks = Vec::with_capacity(4);
                        chunks.push(Chunk { max_key: last_key, entries: first });
                        chunks.push(Chunk { max_key: key, entries: second });
                        self.repr = Repr::Chunked(Box::new(Chunked { len: CHUNK_CAP + 1, chunks }));
                        return None;
                    }
                    if key == last_key {
                        return Some(core::mem::replace(&mut v.last_mut().unwrap().1, value));
                    }
                }
                match v.binary_search_by_key(&key, |p| p.0) {
                    Ok(i) => Some(core::mem::replace(&mut v[i].1, value)),
                    Err(i) => {
                        if v.len() < CHUNK_CAP {
                            v.insert(i, (key, value));
                            return None;
                        }
                        let mut left = core::mem::take(v);
                        let mut right = left.split_off(CHUNK_CAP / 2);
                        if i <= left.len() {
                            left.insert(i, (key, value));
                        } else {
                            right.insert(i - left.len(), (key, value));
                        }
                        let left_max = left.last().unwrap().0;
                        let right_max = right.last().unwrap().0;
                        let mut chunks = Vec::with_capacity(4);
                        chunks.push(Chunk { max_key: left_max, entries: left });
                        chunks.push(Chunk { max_key: right_max, entries: right });
                        self.repr = Repr::Chunked(Box::new(Chunked { len: CHUNK_CAP + 1, chunks }));
                        None
                    }
                }
            }
            Repr::Chunked(c) => {
                let last_idx = c.chunks.len() - 1;
                let last_max = c.chunks[last_idx].max_key;
                if key > last_max {
                    if c.chunks[last_idx].entries.len() < CHUNK_CAP {
                        c.chunks[last_idx].entries.push((key, value));
                        c.chunks[last_idx].max_key = key;
                    } else {
                        let mut entries = Vec::with_capacity(4);
                        entries.push((key, value));
                        c.chunks.push(Chunk { max_key: key, entries });
                    }
                    c.len += 1;
                    return None;
                }
                if key == last_max {
                    let tail = c.chunks[last_idx].entries.last_mut().unwrap();
                    return Some(core::mem::replace(&mut tail.1, value));
                }
                let ci = c.chunks.partition_point(|ch| ch.max_key < key);
                let ch = &mut c.chunks[ci];
                match ch.entries.binary_search_by_key(&key, |p| p.0) {
                    Ok(i) => Some(core::mem::replace(&mut ch.entries[i].1, value)),
                    Err(i) => {
                        if ch.entries.len() < CHUNK_CAP {
                            ch.entries.insert(i, (key, value));
                            if i + 1 == ch.entries.len() {
                                ch.max_key = key;
                            }
                        } else {
                            let mut right = ch.entries.split_off(CHUNK_CAP / 2);
                            if i <= ch.entries.len() {
                                ch.entries.insert(i, (key, value));
                            } else {
                                right.insert(i - ch.entries.len(), (key, value));
                            }
                            ch.max_key = ch.entries.last().unwrap().0;
                            let right_max = right.last().unwrap().0;
                            c.chunks.insert(ci + 1, Chunk { max_key: right_max, entries: right });
                        }
                        c.len += 1;
                        None
                    }
                }
            }
        }
    }

    /// Update an existing row in place reusing its `String` capacity, or insert a new row.
    pub(crate) fn upsert_text(&mut self, key: u64, row: R, text: &str) {
        if self.can_append_tail(key) {
            let owned = if text.is_empty() { String::new() } else { String::from(text) };
            self.push_tail(key, (row, owned));
            return;
        }
        if let Some(slot) = self.get_mut(&key) {
            slot.0 = row;
            if text.is_empty() {
                if slot.1.capacity() > 0 {
                    slot.1 = String::new();
                } else {
                    slot.1.clear();
                }
            } else {
                slot.1.clear();
                slot.1.push_str(text);
                if slot.1.capacity() > 256 && slot.1.capacity() > text.len().saturating_mul(4) {
                    slot.1.shrink_to(text.len());
                }
            }
            return;
        }
        let owned = if text.is_empty() { String::new() } else { String::from(text) };
        self.insert(key, (row, owned));
    }

    /// Update an existing row without a text payload in place, or insert a new row.
    pub(crate) fn upsert_plain(&mut self, key: u64, row: R) {
        if self.can_append_tail(key) {
            self.push_tail(key, (row, String::new()));
            return;
        }
        if let Some(slot) = self.get_mut(&key) {
            slot.0 = row;
            if slot.1.capacity() > 0 {
                slot.1 = String::new();
            }
            return;
        }
        self.insert(key, (row, String::new()));
    }

    #[inline]
    fn can_append_tail(&self, key: u64) -> bool {
        match &self.repr {
            Repr::Empty => true,
            Repr::Flat(v) => v.last().is_none_or(|p| key > p.0),
            Repr::Chunked(c) => c.chunks.last().is_none_or(|ch| key > ch.max_key),
        }
    }

    #[inline]
    fn push_tail(&mut self, key: u64, value: (R, String)) {
        match &mut self.repr {
            Repr::Empty => {
                let mut v = Vec::with_capacity(1);
                v.push((key, value));
                self.repr = Repr::Flat(v);
            }
            Repr::Flat(v) => {
                if v.len() < CHUNK_CAP {
                    v.push((key, value));
                } else {
                    let last_key = v.last().unwrap().0;
                    let first = core::mem::take(v);
                    let mut second = Vec::with_capacity(4);
                    second.push((key, value));
                    let mut chunks = Vec::with_capacity(4);
                    chunks.push(Chunk { max_key: last_key, entries: first });
                    chunks.push(Chunk { max_key: key, entries: second });
                    self.repr = Repr::Chunked(Box::new(Chunked { len: CHUNK_CAP + 1, chunks }));
                }
            }
            Repr::Chunked(c) => {
                let last_idx = c.chunks.len() - 1;
                if c.chunks[last_idx].entries.len() < CHUNK_CAP {
                    c.chunks[last_idx].entries.push((key, value));
                    c.chunks[last_idx].max_key = key;
                } else {
                    let mut entries = Vec::with_capacity(4);
                    entries.push((key, value));
                    c.chunks.push(Chunk { max_key: key, entries });
                }
                c.len += 1;
            }
        }
    }

    /// Populate an empty table from an exact-length iterator of strictly ascending keys,
    /// allocating tightly packed chunks once without intermediate growth or searches.
    pub(crate) fn populate_sorted<I>(&mut self, iter: I)
    where
        I: ExactSizeIterator<Item = (u64, (R, String))>,
    {
        debug_assert!(self.is_empty());
        let total = iter.len();
        if total == 0 {
            return;
        }
        if total <= CHUNK_CAP {
            let mut v = Vec::with_capacity(total);
            v.extend(iter);
            self.repr = Repr::Flat(v);
            return;
        }
        let num_chunks = total.div_ceil(CHUNK_CAP);
        let mut chunks = Vec::with_capacity(num_chunks);
        let mut it = iter;
        let mut remaining = total;
        while remaining > 0 {
            let take = remaining.min(CHUNK_CAP);
            let mut entries = Vec::with_capacity(take);
            for _ in 0..take {
                entries.push(it.next().unwrap());
            }
            let max_key = entries.last().unwrap().0;
            chunks.push(Chunk { max_key, entries });
            remaining -= take;
        }
        self.repr = Repr::Chunked(Box::new(Chunked { len: total, chunks }));
    }

    /// Visit each contiguous chunk slice in ascending key order.
    #[inline]
    pub(crate) fn for_each_slice(&self, mut f: impl FnMut(&[Pair<R>])) {
        match &self.repr {
            Repr::Empty => {}
            Repr::Flat(v) => f(v),
            Repr::Chunked(c) => {
                for ch in &c.chunks {
                    f(&ch.entries);
                }
            }
        }
    }

    /// Compare two tables, skipping equal aligned chunks in one slice comparison before
    /// falling back to element-wise sorted diffing.
    pub(crate) fn diff_aligned<E>(
        old: &Self,
        new: &Self,
        mut on_diff: impl FnMut(RowDiff<'_, R>) -> Result<(), E>,
    ) -> Result<(), E>
    where
        R: PartialEq,
    {
        if let (Repr::Chunked(oc), Repr::Chunked(nc)) = (&old.repr, &new.repr) {
            if oc.chunks.len() == nc.chunks.len()
                && oc
                    .chunks
                    .iter()
                    .zip(&nc.chunks)
                    .all(|(a, b)| a.max_key == b.max_key && a.entries.len() == b.entries.len())
            {
                for (a, b) in oc.chunks.iter().zip(&nc.chunks) {
                    if a.entries == b.entries {
                        continue;
                    }
                    merge_slice_diff(&a.entries, &b.entries, &mut on_diff)?;
                }
                return Ok(());
            }
        } else if let (Repr::Flat(ov), Repr::Flat(nv)) = (&old.repr, &new.repr) {
            if ov == nv {
                return Ok(());
            }
            return merge_slice_diff(ov, nv, &mut on_diff);
        }
        let mut oi = old.iter();
        let mut ni = new.iter();
        let mut cur_o = oi.next();
        let mut cur_n = ni.next();
        while let (Some((&ok, ov)), Some((&nk, nv))) = (cur_o, cur_n) {
            if ok < nk {
                on_diff(RowDiff::Removed(ok))?;
                cur_o = oi.next();
            } else if nk < ok {
                on_diff(RowDiff::Upsert(nv))?;
                cur_n = ni.next();
            } else {
                if ov != nv {
                    on_diff(RowDiff::Upsert(nv))?;
                }
                cur_o = oi.next();
                cur_n = ni.next();
            }
        }
        while let Some((&ok, _)) = cur_o {
            on_diff(RowDiff::Removed(ok))?;
            cur_o = oi.next();
        }
        while let Some((_, nv)) = cur_n {
            on_diff(RowDiff::Upsert(nv))?;
            cur_n = ni.next();
        }
        Ok(())
    }

    pub fn remove(&mut self, key: &u64) -> Option<(R, String)> {
        let k = *key;
        match &mut self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => {
                let i = v.binary_search_by_key(&k, |p| p.0).ok()?;
                let (_, val) = v.remove(i);
                if v.is_empty() {
                    self.repr = Repr::Empty;
                } else if v.capacity() > 16 && v.len().saturating_mul(4) <= v.capacity() {
                    v.shrink_to(v.len().max(4));
                }
                Some(val)
            }
            Repr::Chunked(c) => {
                let ci = c.chunks.partition_point(|ch| ch.max_key < k);
                let ch = c.chunks.get_mut(ci)?;
                let i = ch.entries.binary_search_by_key(&k, |p| p.0).ok()?;
                let (_, val) = ch.entries.remove(i);
                c.len -= 1;
                if ch.entries.is_empty() {
                    c.chunks.remove(ci);
                } else {
                    if i == ch.entries.len() {
                        ch.max_key = ch.entries.last().unwrap().0;
                    }
                    rebalance_chunk(&mut c.chunks, ci);
                }
                self.normalize_chunked();
                Some(val)
            }
        }
    }

    pub fn pop_last(&mut self) -> Option<(u64, (R, String))> {
        match &mut self.repr {
            Repr::Empty => None,
            Repr::Flat(v) => {
                let entry = v.pop()?;
                if v.is_empty() {
                    self.repr = Repr::Empty;
                } else if v.capacity() > 16 && v.len().saturating_mul(4) <= v.capacity() {
                    v.shrink_to(v.len().max(4));
                }
                Some(entry)
            }
            Repr::Chunked(c) => {
                let last_ci = c.chunks.len().checked_sub(1)?;
                let ch = &mut c.chunks[last_ci];
                let entry = ch.entries.pop()?;
                c.len -= 1;
                if ch.entries.is_empty() {
                    c.chunks.pop();
                } else {
                    ch.max_key = ch.entries.last().unwrap().0;
                    rebalance_chunk(&mut c.chunks, last_ci);
                }
                self.normalize_chunked();
                Some(entry)
            }
        }
    }

    /// Remove all entries whose keys lie in `first..=last` in O(log N + removed).
    pub(crate) fn remove_range(&mut self, first: u64, last: u64) {
        if first > last {
            return;
        }
        match &mut self.repr {
            Repr::Empty => {}
            Repr::Flat(v) => {
                let lo = v.partition_point(|p| p.0 < first);
                let hi = v.partition_point(|p| p.0 <= last);
                if lo < hi {
                    v.drain(lo..hi);
                    if v.is_empty() {
                        self.repr = Repr::Empty;
                    } else if v.capacity() > 16 && v.len().saturating_mul(4) <= v.capacity() {
                        v.shrink_to(v.len().max(4));
                    }
                }
            }
            Repr::Chunked(c) => {
                let start_ci = c.chunks.partition_point(|ch| ch.max_key < first);
                if start_ci >= c.chunks.len() {
                    return;
                }
                let mut end_ci = start_ci;
                while end_ci < c.chunks.len() && c.chunks[end_ci].entries[0].0 <= last {
                    end_ci += 1;
                }
                if start_ci == end_ci {
                    return;
                }
                let mut removed = 0usize;
                let mut drop_start = start_ci;
                let mut drop_end = end_ci;
                if start_ci + 1 == end_ci {
                    let ch = &mut c.chunks[start_ci];
                    let lo = ch.entries.partition_point(|p| p.0 < first);
                    let hi = ch.entries.partition_point(|p| p.0 <= last);
                    if lo < hi {
                        removed += hi - lo;
                        ch.entries.drain(lo..hi);
                        if ch.entries.is_empty() {
                            c.chunks.remove(start_ci);
                        } else {
                            ch.max_key = ch.entries.last().unwrap().0;
                            rebalance_chunk(&mut c.chunks, start_ci);
                        }
                    }
                } else {
                    // Trim start boundary chunk if it keeps a prefix below `first`.
                    let first_ch = &mut c.chunks[start_ci];
                    let lo = first_ch.entries.partition_point(|p| p.0 < first);
                    if lo > 0 {
                        removed += first_ch.entries.len() - lo;
                        first_ch.entries.truncate(lo);
                        first_ch.max_key = first_ch.entries.last().unwrap().0;
                        drop_start = start_ci + 1;
                    }
                    // Trim end boundary chunk if it keeps a suffix above `last`.
                    let last_ci = end_ci - 1;
                    let last_ch = &mut c.chunks[last_ci];
                    let hi = last_ch.entries.partition_point(|p| p.0 <= last);
                    if hi < last_ch.entries.len() {
                        removed += hi;
                        last_ch.entries.drain(..hi);
                        drop_end = last_ci;
                    }
                    for ch in &c.chunks[drop_start..drop_end] {
                        removed += ch.entries.len();
                    }
                    if drop_start < drop_end {
                        c.chunks.drain(drop_start..drop_end);
                    }
                    if drop_start > 0 && drop_start - 1 < c.chunks.len() {
                        rebalance_chunk(&mut c.chunks, drop_start - 1);
                    }
                    if drop_start < c.chunks.len() {
                        rebalance_chunk(&mut c.chunks, drop_start);
                    }
                }
                c.len -= removed;
                self.normalize_chunked();
            }
        }
    }

    pub fn retain<F>(&mut self, mut f: F)
    where
        F: FnMut(&u64, &mut (R, String)) -> bool,
    {
        match &mut self.repr {
            Repr::Empty => {}
            Repr::Flat(v) => {
                v.retain_mut(|(k, val)| f(k, val));
                if v.is_empty() {
                    self.repr = Repr::Empty;
                } else if v.capacity() > 16 && v.len().saturating_mul(4) <= v.capacity() {
                    v.shrink_to(v.len().max(4));
                }
            }
            Repr::Chunked(c) => {
                let mut new_len = 0usize;
                c.chunks.retain_mut(|ch| {
                    ch.entries.retain_mut(|(k, val)| f(k, val));
                    if let Some(last) = ch.entries.last() {
                        ch.max_key = last.0;
                        if ch.entries.capacity() > 16
                            && ch.entries.len().saturating_mul(4) <= ch.entries.capacity()
                        {
                            ch.entries.shrink_to(ch.entries.len().max(8));
                        }
                        new_len += ch.entries.len();
                        true
                    } else {
                        false
                    }
                });
                c.len = new_len;
                let mut i = 0;
                while i + 1 < c.chunks.len() {
                    if c.chunks[i].entries.len() <= MERGE_TRIGGER
                        && c.chunks[i].entries.len() + c.chunks[i + 1].entries.len() <= MERGE_LIMIT
                    {
                        let next = c.chunks.remove(i + 1);
                        c.chunks[i].entries.extend(next.entries);
                        c.chunks[i].max_key = next.max_key;
                    } else {
                        i += 1;
                    }
                }
                self.normalize_chunked();
            }
        }
    }

    fn normalize_chunked(&mut self) {
        let state = match &mut self.repr {
            Repr::Chunked(c) => {
                if c.len == 0 || c.chunks.is_empty() {
                    0
                } else if c.chunks.len() == 1 {
                    1
                } else {
                    if c.chunks.capacity() > 8
                        && c.chunks.len().saturating_mul(4) <= c.chunks.capacity()
                    {
                        c.chunks.shrink_to(c.chunks.len().max(4));
                    }
                    2
                }
            }
            _ => 2,
        };
        if state == 0 {
            self.repr = Repr::Empty;
        } else if state == 1 {
            if let Repr::Chunked(mut c) = core::mem::take(&mut self.repr) {
                let mut entries = c.chunks.pop().unwrap().entries;
                if entries.capacity() > 16 && entries.len().saturating_mul(4) <= entries.capacity()
                {
                    entries.shrink_to(entries.len().max(4));
                }
                self.repr = Repr::Flat(entries);
            }
        }
    }

    pub fn entry(&mut self, key: u64) -> Entry<'_, R> {
        if self.contains_key(&key) {
            Entry::Occupied(OccupiedEntry { rows: self, key })
        } else {
            Entry::Vacant(VacantEntry { rows: self, key })
        }
    }

    #[inline]
    pub fn iter(&self) -> Iter<'_, R> {
        match &self.repr {
            Repr::Empty => Iter { chunks: &[], cur: [].iter(), len: 0 },
            Repr::Flat(v) => Iter { chunks: &[], cur: v.iter(), len: v.len() },
            Repr::Chunked(c) => {
                let (first, rest) = c.chunks.split_first().unwrap();
                Iter { chunks: rest, cur: first.entries.iter(), len: c.len }
            }
        }
    }

    #[inline]
    pub fn iter_mut(&mut self) -> IterMut<'_, R> {
        match &mut self.repr {
            Repr::Empty => IterMut { chunks: &mut [], cur: [].iter_mut(), len: 0 },
            Repr::Flat(v) => {
                let len = v.len();
                IterMut { chunks: &mut [], cur: v.iter_mut(), len }
            }
            Repr::Chunked(c) => {
                let len = c.len;
                let (first, rest) = c.chunks.split_first_mut().unwrap();
                IterMut { chunks: rest, cur: first.entries.iter_mut(), len }
            }
        }
    }

    #[inline]
    pub fn keys(&self) -> Keys<'_, R> {
        Keys(self.iter())
    }

    #[inline]
    pub fn values(&self) -> Values<'_, R> {
        Values(self.iter())
    }

    #[inline]
    pub fn values_mut(&mut self) -> ValuesMut<'_, R> {
        ValuesMut(self.iter_mut())
    }

    #[inline]
    pub fn into_values(self) -> IntoValues<R> {
        IntoValues(self.into_iter())
    }
}

pub(crate) enum RowDiff<'a, R> {
    Removed(u64),
    Upsert(&'a (R, String)),
}

fn merge_slice_diff<R: PartialEq, E>(
    old: &[Pair<R>],
    new: &[Pair<R>],
    on_diff: &mut impl FnMut(RowDiff<'_, R>) -> Result<(), E>,
) -> Result<(), E> {
    let (mut oi, mut ni) = (0usize, 0usize);
    while oi < old.len() && ni < new.len() {
        let (ok, ref ov) = old[oi];
        let (nk, ref nv) = new[ni];
        if ok < nk {
            on_diff(RowDiff::Removed(ok))?;
            oi += 1;
        } else if nk < ok {
            on_diff(RowDiff::Upsert(nv))?;
            ni += 1;
        } else {
            if ov != nv {
                on_diff(RowDiff::Upsert(nv))?;
            }
            oi += 1;
            ni += 1;
        }
    }
    for &(ok, _) in &old[oi..] {
        on_diff(RowDiff::Removed(ok))?;
    }
    for (_, nv) in &new[ni..] {
        on_diff(RowDiff::Upsert(nv))?;
    }
    Ok(())
}

fn rebalance_chunk<R>(chunks: &mut Vec<Chunk<R>>, ci: usize) {
    if ci >= chunks.len() {
        return;
    }
    if chunks[ci].entries.len() <= MERGE_TRIGGER {
        if ci + 1 < chunks.len()
            && chunks[ci].entries.len() + chunks[ci + 1].entries.len() <= MERGE_LIMIT
        {
            let right = chunks.remove(ci + 1);
            chunks[ci].entries.extend(right.entries);
            chunks[ci].max_key = right.max_key;
            return;
        }
        if ci > 0 && chunks[ci - 1].entries.len() + chunks[ci].entries.len() <= MERGE_LIMIT {
            let cur = chunks.remove(ci);
            chunks[ci - 1].entries.extend(cur.entries);
            chunks[ci - 1].max_key = cur.max_key;
            return;
        }
    }
    let ch = &mut chunks[ci];
    if ch.entries.capacity() > 16 && ch.entries.len().saturating_mul(4) <= ch.entries.capacity() {
        ch.entries.shrink_to(ch.entries.len().max(8));
    }
}

pub enum Entry<'a, R> {
    Occupied(OccupiedEntry<'a, R>),
    Vacant(VacantEntry<'a, R>),
}

pub struct OccupiedEntry<'a, R> {
    rows: &'a mut Rows<R>,
    key: u64,
}

pub struct VacantEntry<'a, R> {
    rows: &'a mut Rows<R>,
    key: u64,
}

impl<'a, R> Entry<'a, R> {
    pub fn or_insert(self, default: (R, String)) -> &'a mut (R, String) {
        self.or_insert_with(|| default)
    }

    pub fn or_insert_with<F: FnOnce() -> (R, String)>(self, default: F) -> &'a mut (R, String) {
        match self {
            Self::Occupied(e) => e.rows.get_mut(&e.key).unwrap(),
            Self::Vacant(e) => {
                e.rows.insert(e.key, default());
                e.rows.get_mut(&e.key).unwrap()
            }
        }
    }
}

impl<'a, R: Default> Entry<'a, R> {
    pub fn or_default(self) -> &'a mut (R, String) {
        self.or_insert_with(Default::default)
    }
}

impl<R: Clone> Clone for Rows<R> {
    fn clone(&self) -> Self {
        #[cfg(test)]
        self.work.count(|work| work.record_copies += self.len());
        let repr = match &self.repr {
            Repr::Empty => Repr::Empty,
            Repr::Flat(v) => {
                let mut out = Vec::with_capacity(v.len());
                out.extend(v.iter().cloned());
                Repr::Flat(out)
            }
            Repr::Chunked(c) => Repr::Chunked(c.clone()),
        };
        Self {
            repr,
            #[cfg(test)]
            work: self.work.clone(),
        }
    }
}

impl<R: PartialEq> PartialEq for Rows<R> {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        match (&self.repr, &other.repr) {
            (Repr::Empty, Repr::Empty) => true,
            (Repr::Flat(a), Repr::Flat(b)) => a == b,
            _ => self.iter().eq(other.iter()),
        }
    }
}

impl<R: Eq> Eq for Rows<R> {}

impl<R: fmt::Debug> fmt::Debug for Rows<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_map().entries(self.iter()).finish()
    }
}

impl<R> Index<&u64> for Rows<R> {
    type Output = (R, String);

    fn index(&self, key: &u64) -> &Self::Output {
        self.get(key).expect("no entry found for key")
    }
}

impl<R> Extend<Pair<R>> for Rows<R> {
    fn extend<T: IntoIterator<Item = Pair<R>>>(&mut self, iter: T) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

impl<R> FromIterator<Pair<R>> for Rows<R> {
    fn from_iter<T: IntoIterator<Item = Pair<R>>>(iter: T) -> Self {
        let mut rows = Self::new();
        rows.extend(iter);
        rows
    }
}

pub struct Iter<'a, R> {
    chunks: &'a [Chunk<R>],
    cur: core::slice::Iter<'a, Pair<R>>,
    len: usize,
}

impl<'a, R> Iterator for Iter<'a, R> {
    type Item = (&'a u64, &'a (R, String));

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((k, v)) = self.cur.next() {
                self.len -= 1;
                return Some((k, v));
            }
            let (first, rest) = self.chunks.split_first()?;
            self.chunks = rest;
            self.cur = first.entries.iter();
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<R> ExactSizeIterator for Iter<'_, R> {}

pub struct IterMut<'a, R> {
    chunks: &'a mut [Chunk<R>],
    cur: core::slice::IterMut<'a, Pair<R>>,
    len: usize,
}

impl<'a, R> Iterator for IterMut<'a, R> {
    type Item = (&'a u64, &'a mut (R, String));

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some((k, v)) = self.cur.next() {
                self.len -= 1;
                return Some((k, v));
            }
            let chunks = core::mem::take(&mut self.chunks);
            let (first, rest) = chunks.split_first_mut()?;
            self.chunks = rest;
            self.cur = first.entries.iter_mut();
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<R> ExactSizeIterator for IterMut<'_, R> {}

pub struct IntoIter<R> {
    chunks: alloc::vec::IntoIter<Chunk<R>>,
    cur: alloc::vec::IntoIter<Pair<R>>,
    len: usize,
}

impl<R> Iterator for IntoIter<R> {
    type Item = Pair<R>;

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if let Some(pair) = self.cur.next() {
                self.len -= 1;
                return Some(pair);
            }
            self.cur = self.chunks.next()?.entries.into_iter();
        }
    }

    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.len, Some(self.len))
    }
}

impl<R> ExactSizeIterator for IntoIter<R> {}

impl<R> IntoIterator for Rows<R> {
    type Item = Pair<R>;
    type IntoIter = IntoIter<R>;

    fn into_iter(self) -> Self::IntoIter {
        match self.repr {
            Repr::Empty => {
                IntoIter { chunks: Vec::new().into_iter(), cur: Vec::new().into_iter(), len: 0 }
            }
            Repr::Flat(v) => {
                let len = v.len();
                IntoIter { chunks: Vec::new().into_iter(), cur: v.into_iter(), len }
            }
            Repr::Chunked(c) => {
                IntoIter { chunks: c.chunks.into_iter(), cur: Vec::new().into_iter(), len: c.len }
            }
        }
    }
}

impl<'a, R> IntoIterator for &'a Rows<R> {
    type Item = (&'a u64, &'a (R, String));
    type IntoIter = Iter<'a, R>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, R> IntoIterator for &'a mut Rows<R> {
    type Item = (&'a u64, &'a mut (R, String));
    type IntoIter = IterMut<'a, R>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

pub struct Keys<'a, R>(Iter<'a, R>);
impl<'a, R> Iterator for Keys<'a, R> {
    type Item = &'a u64;
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(k, _)| k)
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}
impl<R> ExactSizeIterator for Keys<'_, R> {}

pub struct Values<'a, R>(Iter<'a, R>);
impl<'a, R> Iterator for Values<'a, R> {
    type Item = &'a (R, String);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(_, v)| v)
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}
impl<R> ExactSizeIterator for Values<'_, R> {}

pub struct ValuesMut<'a, R>(IterMut<'a, R>);
impl<'a, R> Iterator for ValuesMut<'a, R> {
    type Item = &'a mut (R, String);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(_, v)| v)
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}
impl<R> ExactSizeIterator for ValuesMut<'_, R> {}

pub struct IntoValues<R>(IntoIter<R>);
impl<R> Iterator for IntoValues<R> {
    type Item = (R, String);
    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        self.0.next().map(|(_, v)| v)
    }
    #[inline]
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.0.size_hint()
    }
}
impl<R> ExactSizeIterator for IntoValues<R> {}

impl<R: Serialize> Serialize for Rows<R> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.iter())
    }
}

impl<'de, R: Deserialize<'de>> Deserialize<'de> for Rows<R> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RowsVisitor<R>(core::marker::PhantomData<R>);
        impl<'de, R: Deserialize<'de>> Visitor<'de> for RowsVisitor<R> {
            type Value = Rows<R>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a map of side-table rows")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut rows = Rows::new();
                while let Some((k, v)) = map.next_entry()? {
                    rows.insert(k, v);
                }
                Ok(rows)
            }
        }
        deserializer.deserialize_map(RowsVisitor(core::marker::PhantomData))
    }
}
