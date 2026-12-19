//! A session creates each pool before opening its first turn. New shared values
//! use fallible page allocation; cloning an existing handle only retains it.
use crate::{slot::Pages, CoreFault};
use alloc::rc::Rc;
use core::cell::{Cell, RefCell};

enum Entry<T> {
    Free(Option<u32>),
    Live { count: Cell<u32>, value: T },
}
impl<T> Default for Entry<T> {
    fn default() -> Self {
        Self::Free(None)
    }
}
pub(crate) struct Storage<T> {
    #[cfg(debug_assertions)]
    reclaims: u64,
    // A small scene holds only a few directory nodes in each pool. A
    // shared node can hold sixteen links, so its first page dominates.
    pages: Pages<Entry<T>, 16>,
    next: u32,
    free: Option<u32>,
    /// The entries that hold a value.
    live: u32,
    has_hole: bool,
}
impl<T> Storage<T> {
    #[inline(always)]
    fn held(&self, slot: u32) -> (&Cell<u32>, &T) {
        let Some(Entry::Live { count, value }) = self.pages.get(slot) else {
            unreachable!("owned pool entry")
        };
        (count, value)
    }
    #[inline(always)]
    pub(crate) fn value(&self, handle: &Handle<T>) -> &T {
        self.held(handle.slot).1
    }
}
/// The bytes of entries a reclaimed pool keeps warm for the next turn.
const RETAINED: usize = 16 * 1024;
pub(crate) struct Pool<T>(Rc<RefCell<Storage<T>>>);
impl<T> Clone for Pool<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T> Default for Pool<T> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Storage {
            #[cfg(debug_assertions)]
            reclaims: 0,
            pages: Pages::default(),
            next: 0,
            free: None,
            live: 0,
            has_hole: false,
        })))
    }
}
impl<T> Pool<T> {
    #[cfg(debug_assertions)]
    pub(crate) fn reclaims(&self) -> u64 {
        self.0.borrow().reclaims
    }
    #[cfg(test)]
    pub(crate) fn allocated_slots(&self) -> u32 {
        self.0.borrow().next
    }
    /// Refuse the next page this pool asks for.
    #[cfg(test)]
    pub(crate) fn refuse_page(&self) {
        self.0.borrow_mut().pages.refuse_page = true;
    }
    /// Give back empty pages grown by a bulk turn, keeping live handles in place and
    /// rebuilding the free list lowest-page-first so steady-state allocations stay dense.
    pub fn give_back(&self) -> bool {
        let s = &mut *self.0.borrow_mut();
        let slots = s.pages.pages.len() * 16;
        if slots <= s.live as usize * 2 + 32 || slots * core::mem::size_of::<Entry<T>>() <= RETAINED
        {
            return false;
        }
        if !s.pages.drop_empty(|e| matches!(e, Entry::Free(_))) {
            return false;
        }
        s.next = (s.pages.pages.len() * 16) as u32;
        (s.free, s.has_hole) = (None, false);
        for (p, page) in s.pages.pages.iter_mut().enumerate().rev() {
            let Some(rows) = page else {
                s.has_hole = true;
                continue;
            };
            for (i, entry) in rows.iter_mut().enumerate().rev() {
                if matches!(entry, Entry::Free(_)) {
                    *entry = Entry::Free(s.free);
                    s.free = Some((p * 16 + i) as u32);
                }
            }
        }
        true
    }
    #[inline(always)]
    pub(crate) fn with_storage<R>(&self, f: impl FnOnce(&Storage<T>) -> R) -> R {
        f(&self.0.borrow())
    }
    pub fn put(&self, value: T) -> Result<Handle<T>, CoreFault> {
        let mut storage = self.0.borrow_mut();
        if storage.free.is_none() && storage.has_hole {
            if let Some(p) = storage.pages.pages.iter().position(Option::is_none) {
                let base = (p * 16) as u32;
                storage.pages.ensure(base)?;
                for i in (0..16).rev() {
                    *storage.pages.get_mut(base + i).unwrap() = Entry::Free(storage.free);
                    storage.free = Some(base + i);
                }
            } else {
                storage.has_hole = false;
            }
        }
        let slot = storage.free.unwrap_or(storage.next);
        if storage.free.is_none() {
            storage.pages.ensure(slot)?;
            storage.next += 1;
        }
        let entry = storage.pages.get_mut(slot).expect("reserved pool entry");
        let Entry::Free(next) = *entry else {
            unreachable!("free pool entry")
        };
        *entry = Entry::Live {
            count: Cell::new(1),
            value,
        };
        storage.free = next;
        storage.live += 1;
        Ok(Handle {
            pool: self.clone(),
            slot,
        })
    }
    /// Scan up to `window` recent handles (plus `handles[0]` when `check_first`) under
    /// one pool borrow, returning a retained handle to the first matching entry.
    pub fn find_recent(
        &self,
        handles: &[Handle<T>],
        window: usize,
        check_first: bool,
        mut matches: impl FnMut(&T) -> bool,
    ) -> Option<Handle<T>> {
        let storage = self.0.borrow();
        let start = handles.len().saturating_sub(window);
        let first = handles[..start].first().filter(|_| check_first);
        first
            .into_iter()
            .chain(handles[start..].iter().rev())
            .find(|h| Rc::ptr_eq(&h.pool.0, &self.0) && matches(storage.value(h)))
            .cloned()
    }
}
pub(crate) struct Handle<T> {
    pool: Pool<T>,
    slot: u32,
}
impl<T> Handle<T> {
    /// The handle's count and value, read. Callers only read or retain from this pool
    /// while it is borrowed.
    #[inline(always)]
    fn held<R>(&self, f: impl FnOnce(&Cell<u32>, &T) -> R) -> R {
        let storage = self.pool.0.borrow();
        let (count, value) = storage.held(self.slot);
        f(count, value)
    }
    pub fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.held(|_, value| f(value))
    }
    /// The value, read where it is for as long as the borrow is held: as under `read`,
    /// its holder only reads or retains from this pool meanwhile.
    pub fn get(&self) -> core::cell::Ref<'_, T> {
        core::cell::Ref::map(self.pool.0.borrow(), |storage| storage.held(self.slot).1)
    }
    pub fn identical(&self, other: &Self) -> bool {
        self.slot == other.slot && Rc::ptr_eq(&self.pool.0, &other.pool.0)
    }
    /// Whether this is the value's only handle.
    pub fn sole(&self) -> bool {
        self.held(|count, _| count.get() == 1)
    }
    /// Take the value out of the pool if this is its only handle; otherwise drop this handle.
    pub(crate) fn take_sole(self) -> Option<T> {
        if self.sole() {
            return self.release();
        }
        None
    }
    // A successful take leaves a free entry for the consumed handle's Drop.
    fn release(&self) -> Option<T> {
        let mut storage = self.pool.0.borrow_mut();
        let next = storage.free;
        let entry = storage.pages.get_mut(self.slot).expect("owned pool entry");
        let Entry::Live { count, .. } = entry else {
            return None;
        };
        let owners = count.get();
        if owners == u32::MAX {
            return None;
        }
        if owners != 1 {
            count.set(owners - 1);
            return None;
        }
        let Entry::Live { value, .. } = core::mem::replace(entry, Entry::Free(next)) else {
            unreachable!("live pool entry")
        };
        storage.free = Some(self.slot);
        storage.live -= 1;
        #[cfg(debug_assertions)]
        {
            storage.reclaims += 1;
        }
        Some(value)
    }
    /// Hold an exclusive borrow of the pool. Shared arenas use this to edit
    /// their private paths while snapshots still hold other paths.
    pub(crate) fn borrow_mut(&self) -> core::cell::RefMut<'_, T> {
        core::cell::RefMut::map(self.pool.0.borrow_mut(), |storage| {
            let Some(Entry::Live { value, .. }) = storage.pages.get_mut(self.slot) else {
                unreachable!("owned pool entry")
            };
            value
        })
    }
    /// Change a private value in place. The closure cannot borrow this pool.
    pub fn write<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.borrow_mut())
    }
}
impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        self.held(|count, _| count.set(count.get().saturating_add(1)));
        Self {
            pool: self.pool.clone(),
            slot: self.slot,
        }
    }
}
impl<T> Drop for Handle<T> {
    fn drop(&mut self) {
        // A branch may release children from this same pool, so the value is dropped once
        // the pool is no longer held for writing.
        drop(self.release());
    }
}

#[cfg(test)]
#[path = "shared_tests.rs"]
mod tests;
