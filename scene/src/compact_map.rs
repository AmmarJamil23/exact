//! Hybrid dense-array + sparse-overflow maps for scene node indexes and pixel origins.
//!
//! Sequential scene node ids (`1..=N`) resolve in one bounds-checked slice read without
//! hashing or hash-table slack, while sparse or generation-reissued ids spill into `IdMap`.
use super::{shrink_id_map, IdMap};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

const EMPTY_U32: u32 = u32::MAX;
const EMPTY_ORIGIN: [f64; 2] = [f64::NAN, f64::NAN];

/// Compact `u32 -> u32` map storing dense node ids in a flat vector and sparse ids in `IdMap`.
#[derive(Clone, Debug, Default)]
pub(crate) struct CompactMap {
    dense: Vec<u32>,
    dense_len: usize,
    overflow: IdMap<u32, u32>,
}

impl CompactMap {
    #[inline]
    pub(crate) fn from_dense(dense: Vec<u32>, dense_len: usize) -> Self {
        Self { dense, dense_len, overflow: IdMap::default() }
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.dense_len + self.overflow.len()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn capacity(&self) -> usize {
        #[cfg(not(exact_core_no_std))]
        {
            self.dense.capacity() + self.overflow.capacity()
        }
        #[cfg(exact_core_no_std)]
        {
            self.dense.capacity() + self.overflow.len()
        }
    }

    #[inline]
    pub(crate) fn get(&self, key: &u32) -> Option<&u32> {
        let k = *key as usize;
        if let Some(slot) = self.dense.get(k) {
            if *slot != EMPTY_U32 {
                return Some(slot);
            }
        }
        if self.overflow.is_empty() {
            None
        } else {
            self.overflow.get(key)
        }
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, key: &u32) -> Option<&mut u32> {
        let k = *key as usize;
        if k < self.dense.len() && self.dense[k] != EMPTY_U32 {
            return Some(&mut self.dense[k]);
        }
        if self.overflow.is_empty() {
            None
        } else {
            self.overflow.get_mut(key)
        }
    }

    #[inline]
    pub(crate) fn contains_key(&self, key: &u32) -> bool {
        self.get(key).is_some()
    }

    #[cfg(test)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.dense
            .iter()
            .enumerate()
            .filter_map(|(i, &v)| (v != EMPTY_U32).then_some((i as u32, v)))
            .chain(self.overflow.iter().map(|(&k, &v)| (k, v)))
    }

    #[inline]
    fn dense_limit(&self) -> usize {
        self.len().saturating_mul(2).saturating_add(64)
    }

    pub(crate) fn insert(&mut self, key: u32, value: u32) -> Option<u32> {
        let k = key as usize;
        if value == EMPTY_U32 {
            if let Some(slot) = self.dense.get_mut(k) {
                if *slot != EMPTY_U32 {
                    let old = core::mem::replace(slot, EMPTY_U32);
                    self.dense_len -= 1;
                    self.overflow.insert(key, value);
                    return Some(old);
                }
            }
            return self.overflow.insert(key, value);
        }
        if k < self.dense.len() {
            let slot = &mut self.dense[k];
            if *slot != EMPTY_U32 {
                return Some(core::mem::replace(slot, value));
            }
            *slot = value;
            self.dense_len += 1;
            return if self.overflow.is_empty() { None } else { self.overflow.remove(&key) };
        }
        if k <= self.dense_limit() {
            self.dense.resize(k + 1, EMPTY_U32);
            self.dense[k] = value;
            self.dense_len += 1;
            return if self.overflow.is_empty() { None } else { self.overflow.remove(&key) };
        }
        self.overflow.insert(key, value)
    }

    pub(crate) fn remove(&mut self, key: &u32) -> Option<u32> {
        let k = *key as usize;
        if let Some(slot) = self.dense.get_mut(k) {
            if *slot != EMPTY_U32 {
                self.dense_len -= 1;
                return Some(core::mem::replace(slot, EMPTY_U32));
            }
        }
        if self.overflow.is_empty() {
            None
        } else {
            self.overflow.remove(key)
        }
    }

    pub(crate) fn clear(&mut self) {
        self.dense.clear();
        self.dense_len = 0;
        self.overflow.clear();
    }

    pub(crate) fn reserve(&mut self, additional: usize) {
        if self.dense.is_empty() && !self.overflow.is_empty() {
            #[cfg(not(exact_core_no_std))]
            self.overflow.reserve(additional);
            #[cfg(exact_core_no_std)]
            let _ = additional;
        } else if self.overflow.is_empty() {
            let target = self.dense.len().saturating_add(additional);
            if target > self.dense.capacity() {
                self.dense.reserve(target - self.dense.len());
            }
        }
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&u32, &mut u32) -> bool) {
        if self.dense_len > 0 {
            for (idx, slot) in self.dense.iter_mut().enumerate() {
                if *slot != EMPTY_U32 {
                    let key = idx as u32;
                    if !keep(&key, slot) {
                        *slot = EMPTY_U32;
                        self.dense_len -= 1;
                    }
                }
            }
        }
        if !self.overflow.is_empty() {
            self.overflow.retain(keep);
        }
    }

    pub(crate) fn maybe_shrink(&mut self) {
        if self.dense_len == 0 {
            self.dense.clear();
            if self.dense.capacity() > 0 {
                self.dense.shrink_to(0);
            }
        } else {
            while self.dense.last() == Some(&EMPTY_U32) {
                self.dense.pop();
            }
            if self.dense.len() > 64 && self.dense_len.saturating_mul(4) < self.dense.len() {
                #[cfg(not(exact_core_no_std))]
                self.overflow.reserve(self.dense_len);
                for (idx, &val) in self.dense.iter().enumerate() {
                    if val != EMPTY_U32 {
                        self.overflow.insert(idx as u32, val);
                    }
                }
                self.dense = Vec::new();
                self.dense_len = 0;
            } else if self.dense.capacity() > 32
                && self.dense.len().saturating_mul(2).saturating_add(16) < self.dense.capacity()
            {
                self.dense
                    .shrink_to(self.dense.len().saturating_add(self.dense.len() >> 2).max(16));
            }
        }
        shrink_id_map(&mut self.overflow);
    }

    /// Build a compact map for a whole snapshot in one pass with zero hashing when ids are dense.
    pub(crate) fn build_indexed(len: usize, max_id: u32, fill: impl FnOnce(&mut Self)) -> Self {
        let mut map = if len > 0 && (max_id as usize) <= len.saturating_mul(4).saturating_add(64) {
            Self {
                dense: vec![EMPTY_U32; max_id as usize + 1],
                dense_len: 0,
                overflow: IdMap::default(),
            }
        } else {
            #[cfg_attr(exact_core_no_std, allow(unused_mut))]
            let mut overflow = IdMap::default();
            #[cfg(not(exact_core_no_std))]
            overflow.reserve(len);
            Self { dense: Vec::new(), dense_len: 0, overflow }
        };
        fill(&mut map);
        map
    }
}

impl PartialEq for CompactMap {
    fn eq(&self, other: &Self) -> bool {
        if self.len() != other.len() {
            return false;
        }
        for (idx, &val) in self.dense.iter().enumerate() {
            if val != EMPTY_U32 && other.get(&(idx as u32)) != Some(&val) {
                return false;
            }
        }
        self.overflow.iter().all(|(k, v)| other.get(k) == Some(v))
    }
}

impl Eq for CompactMap {}

impl core::ops::Index<&u32> for CompactMap {
    type Output = u32;

    #[inline]
    fn index(&self, key: &u32) -> &u32 {
        self.get(key).expect("no entry found for key")
    }
}

impl Extend<(u32, u32)> for CompactMap {
    fn extend<T: IntoIterator<Item = (u32, u32)>>(&mut self, iter: T) {
        for (k, v) in iter {
            self.insert(k, v);
        }
    }
}

/// Compact `u32 -> [f64; 2]` map for `PixelGrid` origins using `NaN` as the dense empty sentinel.
#[derive(Clone, Debug, Default)]
pub(crate) struct OriginMap {
    dense: Vec<[f64; 2]>,
    dense_len: usize,
    overflow: IdMap<u32, [f64; 2]>,
}

impl OriginMap {
    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.dense_len + self.overflow.len()
    }

    #[cfg(test)]
    #[inline]
    pub(crate) fn capacity(&self) -> usize {
        #[cfg(not(exact_core_no_std))]
        {
            self.dense.capacity() + self.overflow.capacity()
        }
        #[cfg(exact_core_no_std)]
        {
            self.dense.capacity() + self.overflow.len()
        }
    }

    #[inline]
    pub(crate) fn get(&self, key: &u32) -> Option<&[f64; 2]> {
        let k = *key as usize;
        if let Some(slot) = self.dense.get(k) {
            if slot[0].is_finite() {
                return Some(slot);
            }
        }
        if self.overflow.is_empty() {
            None
        } else {
            self.overflow.get(key)
        }
    }

    #[inline]
    pub(crate) fn contains_key(&self, key: &u32) -> bool {
        self.get(key).is_some()
    }

    #[inline]
    fn dense_limit(&self) -> usize {
        self.len().saturating_mul(2).saturating_add(64)
    }

    pub(crate) fn reset_for_whole(&mut self, count: usize, max_id: Option<u32>) {
        self.dense_len = 0;
        self.overflow.clear();
        if let Some(max) =
            max_id.filter(|&m| (m as usize) <= count.saturating_mul(4).saturating_add(64))
        {
            let needed = max as usize + 1;
            self.dense.clear();
            if self.dense.capacity() > 32
                && needed.saturating_mul(2).saturating_add(16) < self.dense.capacity()
            {
                self.dense.shrink_to(needed.saturating_add(needed >> 2).max(16));
            }
            self.dense.resize(needed, EMPTY_ORIGIN);
            shrink_id_map(&mut self.overflow);
            return;
        }
        self.dense = Vec::new();
        #[cfg(not(exact_core_no_std))]
        if self.overflow.capacity() > 32
            && count.saturating_mul(2).saturating_add(16) < self.overflow.capacity()
        {
            self.overflow.shrink_to(count.saturating_add(count >> 2).max(16));
        } else {
            self.overflow.reserve(count);
        }
    }

    pub(crate) fn insert(&mut self, key: u32, value: [f64; 2]) -> Option<[f64; 2]> {
        let k = key as usize;
        if !value[0].is_finite() {
            if let Some(slot) = self.dense.get_mut(k) {
                if slot[0].is_finite() {
                    let old = core::mem::replace(slot, EMPTY_ORIGIN);
                    self.dense_len -= 1;
                    self.overflow.insert(key, value);
                    return Some(old);
                }
            }
            return self.overflow.insert(key, value);
        }
        if k < self.dense.len() {
            let slot = &mut self.dense[k];
            if slot[0].is_finite() {
                return Some(core::mem::replace(slot, value));
            }
            *slot = value;
            self.dense_len += 1;
            return if self.overflow.is_empty() { None } else { self.overflow.remove(&key) };
        }
        if k <= self.dense_limit() {
            self.dense.resize(k + 1, EMPTY_ORIGIN);
            self.dense[k] = value;
            self.dense_len += 1;
            return if self.overflow.is_empty() { None } else { self.overflow.remove(&key) };
        }
        self.overflow.insert(key, value)
    }

    pub(crate) fn remove(&mut self, key: &u32) -> Option<[f64; 2]> {
        let k = *key as usize;
        if let Some(slot) = self.dense.get_mut(k) {
            if slot[0].is_finite() {
                self.dense_len -= 1;
                return Some(core::mem::replace(slot, EMPTY_ORIGIN));
            }
        }
        if self.overflow.is_empty() {
            None
        } else {
            self.overflow.remove(key)
        }
    }

    pub(crate) fn maybe_shrink(&mut self) {
        if self.dense_len == 0 {
            self.dense.clear();
            if self.dense.capacity() > 0 {
                self.dense.shrink_to(0);
            }
        } else {
            while self.dense.last().is_some_and(|v| !v[0].is_finite()) {
                self.dense.pop();
            }
            if self.dense.len() > 64 && self.dense_len.saturating_mul(4) < self.dense.len() {
                #[cfg(not(exact_core_no_std))]
                self.overflow.reserve(self.dense_len);
                for (idx, &val) in self.dense.iter().enumerate() {
                    if val[0].is_finite() {
                        self.overflow.insert(idx as u32, val);
                    }
                }
                self.dense = Vec::new();
                self.dense_len = 0;
            } else if self.dense.capacity() > 32
                && self.dense.len().saturating_mul(2).saturating_add(16) < self.dense.capacity()
            {
                self.dense
                    .shrink_to(self.dense.len().saturating_add(self.dense.len() >> 2).max(16));
            }
        }
        shrink_id_map(&mut self.overflow);
    }
}
