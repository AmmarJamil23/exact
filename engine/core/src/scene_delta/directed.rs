use crate::{
    shared::{Handle, Pool},
    slot::SLOT_LIMIT,
    CoreFault,
};
#[cfg(debug_assertions)]
use alloc::rc::Rc;
#[cfg(debug_assertions)]
use core::cell::Cell;

const DIRECTED_WORDS: usize = 64;
const DIRECTED_PAGE_SLOTS: u32 = (DIRECTED_WORDS * 64) as u32;
const DIRECTED_PAGES: usize = (SLOT_LIMIT / DIRECTED_PAGE_SLOTS) as usize;
const _: () = assert!(SLOT_LIMIT % DIRECTED_PAGE_SLOTS == 0);

#[derive(Clone)]
struct DirectedPage {
    words: [u64; DIRECTED_WORDS],
    count: u16,
}

impl Default for DirectedPage {
    fn default() -> Self {
        Self {
            words: [0; DIRECTED_WORDS],
            count: 0,
        }
    }
}

#[derive(Clone, Default)]
struct DirectedDir([Option<Handle<DirectedPage>>; DIRECTED_PAGES]);

/// Persistent paged bitmap of directed (non-root) slots backed by fallible [`Pool`]s.
/// Cloning retains only the directory handle (zero heap allocations).
#[derive(Clone, Default)]
pub(super) struct DirectedSet {
    pages: Pool<DirectedPage>,
    dir: Pool<DirectedDir>,
    #[cfg(debug_assertions)]
    row_reads: Rc<Cell<u64>>,
    root: Option<Handle<DirectedDir>>,
}

impl DirectedSet {
    #[cfg(debug_assertions)]
    pub(super) fn row_reads(&self) -> u64 {
        self.row_reads.get()
    }

    #[cfg(debug_assertions)]
    pub(super) fn reclaims(&self) -> u64 {
        self.pages.reclaims() + self.dir.reclaims()
    }

    #[inline]
    pub(super) fn contains(&self, slot: u32) -> bool {
        let Some(root) = &self.root else {
            return false;
        };
        let p = (slot / DIRECTED_PAGE_SLOTS) as usize;
        let bit = (slot % DIRECTED_PAGE_SLOTS) as usize;
        let found = root.read(|d| {
            d.0.get(p).and_then(Option::as_ref).is_some_and(|page| {
                page.read(|pg| (pg.words[bit / 64] & (1u64 << (bit % 64))) != 0)
            })
        });
        #[cfg(debug_assertions)]
        if found {
            self.row_reads.set(self.row_reads.get().saturating_add(1));
        }
        found
    }

    pub(super) fn set(&mut self, slot: u32, present: bool) -> Result<(), CoreFault> {
        if slot >= SLOT_LIMIT {
            return Err(CoreFault::OutOfBounds);
        }
        let p = (slot / DIRECTED_PAGE_SLOTS) as usize;
        let bit = (slot % DIRECTED_PAGE_SLOTS) as usize;
        let w = bit / 64;
        let mask = 1u64 << (bit % 64);
        let existing = self.root.as_ref().and_then(|r| r.read(|d| d.0[p].clone()));
        let next_page = if present {
            match existing {
                Some(handle) if handle.sole() && self.root.as_ref().is_some_and(Handle::sole) => {
                    handle.write(|pg| {
                        if pg.words[w] & mask == 0 {
                            pg.words[w] |= mask;
                            pg.count += 1;
                        }
                    });
                    return Ok(());
                }
                Some(handle) => {
                    let mut copy = handle.read(Clone::clone);
                    if copy.words[w] & mask != 0 {
                        return Ok(());
                    }
                    copy.words[w] |= mask;
                    copy.count += 1;
                    Some(self.pages.put(copy)?)
                }
                None => {
                    let mut pg = DirectedPage::default();
                    pg.words[w] |= mask;
                    pg.count = 1;
                    Some(self.pages.put(pg)?)
                }
            }
        } else {
            let Some(handle) = existing else {
                return Ok(());
            };
            let (has, count) = handle.read(|pg| (pg.words[w] & mask != 0, pg.count));
            if !has {
                return Ok(());
            }
            if count == 1 {
                None
            } else if handle.sole() && self.root.as_ref().is_some_and(Handle::sole) {
                handle.write(|pg| {
                    pg.words[w] &= !mask;
                    pg.count -= 1;
                });
                return Ok(());
            } else {
                let mut copy = handle.read(Clone::clone);
                copy.words[w] &= !mask;
                copy.count -= 1;
                Some(self.pages.put(copy)?)
            }
        };
        match &self.root {
            Some(root) if root.sole() => {
                let mut dropped = None;
                root.write(|d| {
                    dropped = core::mem::replace(&mut d.0[p], next_page);
                });
                drop(dropped);
            }
            Some(root) => {
                let mut copy = root.read(Clone::clone);
                copy.0[p] = next_page;
                self.root = Some(self.dir.put(copy)?);
            }
            None => {
                let mut dir = DirectedDir::default();
                dir.0[p] = next_page;
                self.root = Some(self.dir.put(dir)?);
            }
        }
        Ok(())
    }

    pub(super) fn rank(&self, slot: u32) -> u32 {
        let Some(root) = &self.root else {
            return 0;
        };
        let p = (slot / DIRECTED_PAGE_SLOTS) as usize;
        let bit = (slot % DIRECTED_PAGE_SLOTS) as usize;
        root.read(|d| {
            let mut total = 0u32;
            for page in d.0.iter().take(p).flatten() {
                total += page.read(|pg| u32::from(pg.count));
            }
            if let Some(Some(page)) = d.0.get(p) {
                total += page.read(|pg| {
                    let w = bit / 64;
                    let mut n = 0u32;
                    for &word in &pg.words[..w] {
                        n += word.count_ones();
                    }
                    let b = bit % 64;
                    if b != 0 {
                        n += (pg.words[w] & ((1u64 << b) - 1)).count_ones();
                    }
                    n
                });
            }
            total
        })
    }
}
