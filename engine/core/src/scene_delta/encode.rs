use super::{EditRecord, Link, Page, SceneDelta, StoredEdit, Tree};
use crate::{slot::SlotId, CoreFault};
use alloc::vec::Vec;

pub(super) struct TreeCursor<'a, T> {
    tree: &'a Tree<T>,
    stack: [Option<(Link<T>, u8)>; 4],
    depth: usize,
}

impl<'a, T: Clone> TreeCursor<'a, T> {
    pub(super) fn new(tree: &'a Tree<T>) -> Self {
        let mut cursor = Self {
            tree,
            stack: [const { None }; 4],
            depth: 0,
        };
        if let Some(root) = tree.root.clone() {
            cursor.descend(root);
        }
        cursor
    }

    fn descend(&mut self, mut link: Link<T>) {
        loop {
            let next = link.page.read(|p| match p {
                Page::Branch(b) => {
                    for (i, child) in b.iter().enumerate() {
                        if let Some(c) = child {
                            return Some((i as u8, c.clone()));
                        }
                    }
                    None
                }
                Page::Leaf { .. } => None,
            });
            match next {
                Some((i, child)) => {
                    self.stack[self.depth] = Some((link, i + 1));
                    self.depth += 1;
                    link = child;
                }
                None => {
                    self.stack[self.depth] = Some((link, 0));
                    self.depth += 1;
                    break;
                }
            }
        }
    }
}

impl<T: Clone> TreeCursor<'_, T> {
    pub(super) fn next_mapped<R>(&mut self, mut map: impl FnMut(&T) -> R) -> Option<R> {
        while self.depth > 0 {
            let top = self.depth - 1;
            let (link, idx) = self.stack[top].as_mut()?;
            let step = link.page.read(|p| match p {
                Page::Leaf { occupied, rows } => {
                    let start = *idx;
                    if start >= 16 {
                        return Err(None);
                    }
                    let mask = *occupied >> start;
                    if mask == 0 {
                        return Err(None);
                    }
                    let pos = start + mask.trailing_zeros() as u8;
                    *idx = pos + 1;
                    Ok(rows[pos as usize]
                        .as_ref()
                        .map(|r| map(&self.tree.read_row(r))))
                }
                Page::Branch(b) => {
                    let mut i = usize::from(*idx);
                    while i < 16 {
                        if let Some(child) = &b[i] {
                            *idx = (i + 1) as u8;
                            return Err(Some(child.clone()));
                        }
                        i += 1;
                    }
                    Err(None)
                }
            });
            match step {
                Ok(Some(item)) => return Some(item),
                Ok(None) => {
                    self.stack[top] = None;
                    self.depth -= 1;
                }
                Err(Some(child)) => self.descend(child),
                Err(None) => {
                    self.stack[top] = None;
                    self.depth -= 1;
                }
            }
        }
        None
    }
}

impl<T: Clone> Iterator for TreeCursor<'_, T> {
    type Item = T;

    fn next(&mut self) -> Option<T> {
        self.next_mapped(Clone::clone)
    }
}

impl SceneDelta {
    pub fn encode(&self) -> Result<Vec<u8>, CoreFault> {
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(self.pending.bytes)?;
        let mut fault = Ok(());
        self.pending.edits.for_each_while(|record| {
            if let Err(err) = self.encode_record(record, &mut bytes) {
                fault = Err(err);
                return false;
            }
            true
        });
        fault?;
        if let Some(children) = &self.pending.children {
            children.for_each_while(|splices| {
                splices.encode_into(&mut bytes);
                true
            });
        }
        #[cfg(test)]
        if self.unwritten_border {
            return Ok(bytes);
        }
        debug_assert_eq!(bytes.len(), self.pending.bytes);
        Ok(bytes)
    }

    fn encode_record(&self, record: &EditRecord, bytes: &mut Vec<u8>) -> Result<(), CoreFault> {
        let is_updated = matches!(record.edit, StoredEdit::Updated(_));
        let has_splice = !record.directed && (!is_updated || record.promoted);
        let id = match &record.edit {
            StoredEdit::Created(h) | StoredEdit::Updated(h) => {
                h.read(|n| -> Result<SlotId, CoreFault> {
                    let fields = if n.properties.present() { 0x80 } else { 0 };
                    let (ext_bits, beside) =
                        if n.layout.is_some() && (record.extended & !EditRecord::ORIGINAL) != 0 {
                            self.extended(n.id)
                        } else {
                            (0, None)
                        };
                    let mut tag = fields;
                    if let Some(layout) = n.layout {
                        if layout.precise.is_some() {
                            tag |= 0x20;
                        }
                        if layout.has_presentation() {
                            tag |= 0x40;
                        }
                        if ext_bits != 0 {
                            tag |= 0x10;
                        }
                    }
                    tag |= match (&record.edit, has_splice, n.layout.is_some()) {
                        (StoredEdit::Created(_), false, true) => 7,
                        (StoredEdit::Created(_), false, false) => 6,
                        (StoredEdit::Updated(_), true, _) => 10,
                        (StoredEdit::Created(_), true, true) => 4,
                        (StoredEdit::Updated(_), false, true) => 5,
                        (StoredEdit::Created(_), true, false) => 1,
                        (StoredEdit::Updated(_), false, false) => 2,
                        (StoredEdit::Removed(_), _, _) => unreachable!(),
                    };
                    bytes.push(tag);
                    bytes.extend_from_slice(&n.id.slot.to_le_bytes());
                    bytes.extend_from_slice(&n.id.generation.to_le_bytes());
                    bytes.extend_from_slice(
                        &u32::try_from(n.text.len())
                            .map_err(|_| CoreFault::OutOfBounds)?
                            .to_le_bytes(),
                    );
                    n.text.0.read(|v| bytes.extend_from_slice(v.as_bytes()));
                    if let Some(layout) = n.layout {
                        let parent = layout.parent.unwrap_or(SlotId {
                            slot: u32::MAX,
                            generation: 0,
                        });
                        bytes.extend_from_slice(&parent.slot.to_le_bytes());
                        bytes.extend_from_slice(&parent.generation.to_le_bytes());
                        for v in [
                            layout.rect.x,
                            layout.rect.y,
                            layout.rect.width,
                            layout.rect.height,
                            layout.baseline,
                            if layout.text.precise_size == 0 {
                                layout.font_size
                            } else {
                                layout.text.precise_size as i32
                            },
                        ] {
                            bytes.extend_from_slice(&v.to_le_bytes());
                        }
                        bytes.extend_from_slice(&layout.color.to_le_bytes());
                        bytes.extend_from_slice(&[layout.direction as u8, layout.display as u8]);
                        if layout.has_presentation() {
                            bytes.extend_from_slice(&[
                                layout.text.flags(),
                                layout.text.alignment,
                                layout.appearance | u8::from(layout.relative) << 2,
                            ]);
                            bytes.extend_from_slice(&layout.text.weight.to_le_bytes());
                            let start = layout.text.start;
                            if start != Default::default() {
                                bytes.push(u8::from(start.weight_said) | start.leading_flags());
                                bytes.extend_from_slice(&start.weight.to_le_bytes());
                                bytes.extend_from_slice(&start.leading.to_le_bytes());
                            }
                            layout
                                .text
                                .face
                                .encode(layout.text.ink_flags(), layout.dark, bytes);
                        }
                        if let Some(frame) = layout.precise {
                            for v in frame.bits() {
                                bytes.extend_from_slice(&v.to_le_bytes());
                            }
                        }
                        #[cfg(exact_typography)]
                        bytes.extend_from_slice(&layout.content_baseline.to_le_bytes());
                        if ext_bits != 0 {
                            let beside = beside.unwrap_or_default();
                            bytes.push(ext_bits);
                            if ext_bits & 1 != 0 {
                                let border = beside.border;
                                for w in border.widths {
                                    bytes.extend_from_slice(&w.to_le_bytes());
                                }
                                for (light, dark) in border.colours {
                                    bytes.extend_from_slice(&light.to_le_bytes());
                                    bytes.extend_from_slice(&dark.to_le_bytes());
                                }
                                bytes.push(border.roles);
                            }
                            if let Some(s) = beside.scroll().filter(|_| ext_bits & 2 != 0) {
                                for v in [
                                    s.left,
                                    s.top,
                                    s.width,
                                    s.height,
                                    s.overflow_width,
                                    s.overflow_height,
                                    s.overflow_bottom,
                                ] {
                                    bytes.extend_from_slice(&v.to_le_bytes());
                                }
                            }
                            if ext_bits & 4 != 0 {
                                let t = beside.typography;
                                bytes.extend_from_slice(&t.spacing.to_le_bytes());
                                bytes.extend_from_slice(&t.clamp.to_le_bytes());
                                bytes.extend_from_slice(&[t.whitespace, t.overflow, t.decoration]);
                            }
                            if let Some(interactive) = beside.interactive {
                                bytes.push(interactive.into());
                            }
                            if ext_bits & 64 != 0 {
                                bytes.extend_from_slice(&beside.paint_body.to_le_bytes());
                            }
                        }
                    }
                    n.properties.encode(bytes);
                    Ok(n.id)
                })?
            }
            StoredEdit::Removed(id) => {
                bytes.push(if has_splice { 3 } else { 8 });
                bytes.extend_from_slice(&id.slot.to_le_bytes());
                bytes.extend_from_slice(&id.generation.to_le_bytes());
                *id
            }
        };
        if has_splice {
            let index = self.head.nodes.rank(id.slot)
                - self.head.directed.as_ref().map_or(0, |t| t.rank(id.slot));
            bytes.extend_from_slice(&index.to_le_bytes());
        }
        Ok(())
    }
}
