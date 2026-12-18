//! A child subscribes once, under the exact set of inputs it inherits. Every
//! member of a selected list consumes the change, even if several inputs changed.
use super::*;
use crate::slot::{try_box, CompactSlot};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) enum Subscribers {
    #[default]
    Empty,
    One(u16, SlotId),
    Many(Box<[Vec<(u16, SlotId)>; 1]>),
}

const _: () = assert!(core::mem::size_of::<Subscribers>() <= 16);

impl Subscribers {
    pub(super) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(match self {
            Self::Empty => Self::Empty,
            Self::One(mask, head) => Self::One(*mask, *head),
            Self::Many(boxed) => {
                let mut heads = Vec::new();
                heads.try_reserve_exact(boxed[0].len())?;
                heads.extend_from_slice(&boxed[0]);
                Self::Many(try_box(heads)?)
            }
        })
    }
    fn head(&self, mask: u16) -> Option<SlotId> {
        match self {
            Self::Empty => None,
            Self::One(m, head) => (*m == mask).then_some(*head),
            Self::Many(boxed) => boxed[0]
                .binary_search_by_key(&mask, |r| r.0)
                .ok()
                .map(|i| boxed[0][i].1),
        }
    }
    fn set(&mut self, mask: u16, head: Option<SlotId>) -> Result<(), CoreFault> {
        match (self, head) {
            (this @ Self::Empty, Some(id)) => *this = Self::One(mask, id),
            (Self::Empty, None) => {}
            (Self::One(m, existing), Some(id)) if *m == mask => *existing = id,
            (this @ Self::One(..), Some(id)) => {
                let Self::One(m, existing) = *this else {
                    unreachable!()
                };
                let mut heads = Vec::new();
                heads.try_reserve_exact(2)?;
                if mask < m {
                    heads.push((mask, id));
                    heads.push((m, existing));
                } else {
                    heads.push((m, existing));
                    heads.push((mask, id));
                }
                *this = Self::Many(try_box(heads)?);
            }
            (this @ Self::One(..), None) => {
                if let Self::One(m, _) = *this {
                    if m == mask {
                        *this = Self::Empty;
                    }
                }
            }
            (this @ Self::Many(_), head) => {
                let Self::Many(boxed) = this else {
                    unreachable!()
                };
                let heads = &mut boxed[0];
                match (heads.binary_search_by_key(&mask, |r| r.0), head) {
                    (Ok(i), Some(id)) => heads[i].1 = id,
                    (Ok(i), None) => {
                        heads.remove(i);
                        if heads.is_empty() {
                            *this = Self::Empty;
                        } else if heads.len() == 1 {
                            let (m, id) = heads[0];
                            *this = Self::One(m, id);
                        }
                    }
                    (Err(i), Some(id)) => {
                        heads.try_reserve(1)?;
                        heads.insert(i, (mask, id));
                    }
                    (Err(_), None) => {}
                }
            }
        }
        Ok(())
    }
}
impl LayoutSeam {
    pub(super) fn subscribe(
        &mut self,
        id: SlotId,
        old: u16,
        new: u16,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        if old == new {
            return Ok(());
        }
        let Some(parent) = self.row(id)?.parent else {
            return Ok(());
        };
        if old != 0 {
            let row = self.row(id)?;
            let (prev, next) = (row.inherit_prev.get(), row.inherit_next.get());
            if let Some(prev) = prev {
                self.edit(prev, j)?.inherit_next = CompactSlot::from_option(next);
            } else {
                self.edit(parent, j)?.subscribers.set(old, next)?;
            }
            if let Some(next) = next {
                self.edit(next, j)?.inherit_prev = CompactSlot::from_option(prev);
            }
        }
        let head = if new == 0 {
            None
        } else {
            let head = self.row(parent)?.subscribers.head(new);
            if let Some(next) = head {
                self.edit(next, j)?.inherit_prev = CompactSlot::some(id);
            }
            self.edit(parent, j)?.subscribers.set(new, Some(id))?;
            head
        };
        let row = self.edit(id, j)?;
        row.inherit_prev = CompactSlot::NONE;
        row.inherit_next = CompactSlot::from_option(head);
        Ok(())
    }

    pub(super) fn enqueue_readers(
        &self,
        heads: &Subscribers,
        changes: u16,
        todo: &mut Vec<SlotId>,
    ) -> Result<(), CoreFault> {
        if changes == 0 {
            return Ok(());
        }
        let slice: &[(u16, SlotId)] = match heads {
            Subscribers::Empty => &[],
            Subscribers::One(m, head) => {
                if m & changes != 0 {
                    let mut child = Some(*head);
                    while let Some(id) = child {
                        todo.try_reserve(1)?;
                        todo.push(id);
                        child = self.row(id)?.inherit_next.get();
                    }
                }
                return Ok(());
            }
            Subscribers::Many(boxed) => &boxed[0],
        };
        for &(mask, head) in slice {
            if mask & changes == 0 {
                continue;
            }
            let mut child = Some(head);
            while let Some(id) = child {
                todo.try_reserve(1)?;
                todo.push(id);
                child = self.row(id)?.inherit_next.get();
            }
        }
        Ok(())
    }
}
