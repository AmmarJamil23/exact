//! One frame of a [`Scope`](crate::Scope): the names it binds, in order.
use crate::{Ref, Ty};

const EMPTY_SLOT: u32 = u32::MAX;

/// Open-addressed index into `Frame::names`, storing only `u32` positions so
/// building or cloning the index never duplicates any name `String`.
#[derive(Debug, Clone)]
struct NameIndex {
    slots: Box<[u32]>,
    count: usize,
}

#[inline]
fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl NameIndex {
    fn build(names: &[(String, Ref, Ty)]) -> Self {
        let cap = names
            .len()
            .saturating_mul(2)
            .next_power_of_two()
            .max(Frame::INDEXED * 2);
        let mut index = Self {
            slots: vec![EMPTY_SLOT; cap].into_boxed_slice(),
            count: 0,
        };
        let mask = cap - 1;
        for (pos, (name, _, _)) in names.iter().enumerate() {
            let mut slot = (fnv1a(name.as_bytes()) as usize) & mask;
            loop {
                let entry = index.slots[slot];
                if entry == EMPTY_SLOT {
                    index.slots[slot] = pos as u32;
                    index.count += 1;
                    break;
                }
                if names[entry as usize].0 == *name {
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }
        index
    }

    #[inline]
    fn find(&self, names: &[(String, Ref, Ty)], name: &str) -> Option<usize> {
        let mask = self.slots.len() - 1;
        let mut slot = (fnv1a(name.as_bytes()) as usize) & mask;
        loop {
            let entry = self.slots[slot];
            if entry == EMPTY_SLOT {
                return None;
            }
            if names[entry as usize].0 == name {
                return Some(entry as usize);
            }
            slot = (slot + 1) & mask;
        }
    }

    fn insert_if_absent(&mut self, names: &[(String, Ref, Ty)], pos: usize) {
        let name = names[pos].0.as_str();
        if self.find(names, name).is_some() {
            return;
        }
        if (self.count + 1) * 2 > self.slots.len() {
            let new_cap = self.slots.len() * 2;
            let new_mask = new_cap - 1;
            let mut new_slots = vec![EMPTY_SLOT; new_cap].into_boxed_slice();
            for &entry in self.slots.iter() {
                if entry == EMPTY_SLOT {
                    continue;
                }
                let mut slot = (fnv1a(names[entry as usize].0.as_bytes()) as usize) & new_mask;
                while new_slots[slot] != EMPTY_SLOT {
                    slot = (slot + 1) & new_mask;
                }
                new_slots[slot] = entry;
            }
            self.slots = new_slots;
        }
        let mask = self.slots.len() - 1;
        let mut slot = (fnv1a(name.as_bytes()) as usize) & mask;
        while self.slots[slot] != EMPTY_SLOT {
            slot = (slot + 1) & mask;
        }
        self.slots[slot] = pos as u32;
        self.count += 1;
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Frame {
    pub(crate) names: Vec<(String, Ref, Ty)>,
    /// Whether this frame is a region scope (counts toward `Item`/`Bound` depth).
    pub(crate) region: bool,
    /// Each name's first position, built by the first lookup in a frame of
    /// at least [`Frame::INDEXED`] names (a component's declarations), so a
    /// lookup costs the same in a component of ten thousand as of ten.
    index: std::sync::OnceLock<NameIndex>,
}

impl Frame {
    const INDEXED: usize = 16;

    pub(crate) fn new(names: Vec<(String, Ref, Ty)>, region: bool) -> Self {
        Frame {
            names,
            region,
            index: std::sync::OnceLock::new(),
        }
    }

    /// The position of `name`'s first entry, as a scan from the front finds it.
    #[inline]
    pub(crate) fn find(&self, name: &str) -> Option<usize> {
        if self.names.len() < Self::INDEXED {
            return self.names.iter().position(|(n, _, _)| n == name);
        }
        let index = self.index.get_or_init(|| NameIndex::build(&self.names));
        index.find(&self.names, name)
    }

    /// Add a name at the end. Every later entry goes through here, so a
    /// built index takes it too (where the name is new: the first still wins).
    pub(crate) fn push_name(&mut self, entry: (String, Ref, Ty)) {
        let pos = self.names.len();
        self.names.push(entry);
        if let Some(index) = self.index.get_mut() {
            index.insert_if_absent(&self.names, pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indexed_frame_preserves_first_wins_and_grows_on_push() {
        let mut names = Vec::new();
        for i in 0..20u32 {
            names.push((format!("n{i}"), Ref::Slot(i), Ty::Number));
        }
        names.push(("n3".into(), Ref::Slot(99), Ty::String));
        let mut frame = Frame::new(names, true);
        assert_eq!(frame.find("n0"), Some(0));
        assert_eq!(frame.find("n3"), Some(3));
        assert_eq!(frame.find("missing"), None);

        for i in 20..80u32 {
            frame.push_name((format!("n{i}"), Ref::Slot(i), Ty::Number));
        }
        frame.push_name(("n5".into(), Ref::Slot(200), Ty::Bool));
        assert_eq!(frame.find("n5"), Some(5));
        assert_eq!(frame.find("n79"), Some(80));
        assert_eq!(frame.find("n80"), None);
    }
}
