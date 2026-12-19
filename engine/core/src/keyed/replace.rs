use super::*;

fn text_key(fields: &[Scalar], key: usize) -> Option<&str> {
    match fields.get(key) {
        Some(Scalar::Utf8(s)) => Some(s.as_str()),
        _ => None,
    }
}

struct OldEntry<'a> {
    key: &'a str,
    index: usize,
    id: SlotId,
    row: &'a KeyedRow,
    // Holds the wanted occurrence count before retirement, then the reuse offset.
    cursor: u32,
    kept: bool,
}

enum IndexBitset {
    Small([u64; 4]),
    Large(Vec<u64>),
}

impl IndexBitset {
    fn new(len: usize) -> Result<Self, CoreFault> {
        let words = len.div_ceil(64);
        if words <= 4 {
            return Ok(Self::Small([0; 4]));
        }
        let mut buf = Vec::new();
        buf.try_reserve_exact(words)?;
        buf.resize(words, 0);
        Ok(Self::Large(buf))
    }

    #[inline]
    fn words(&self) -> &[u64] {
        match self {
            Self::Small(w) => w,
            Self::Large(v) => v,
        }
    }

    #[inline]
    fn words_mut(&mut self) -> &mut [u64] {
        match self {
            Self::Small(w) => w,
            Self::Large(v) => v,
        }
    }

    #[inline]
    fn set(&mut self, index: usize) {
        self.words_mut()[index >> 6] |= 1u64 << (index & 63);
    }

    #[inline]
    fn clear(&mut self, index: usize) {
        self.words_mut()[index >> 6] &= !(1u64 << (index & 63));
    }

    #[inline]
    fn first_from(&self, word_cursor: &mut usize) -> Option<usize> {
        let words = self.words();
        while *word_cursor < words.len() {
            let word = words[*word_cursor];
            if word != 0 {
                return Some((*word_cursor << 6) + word.trailing_zeros() as usize);
            }
            *word_cursor += 1;
        }
        None
    }
}

impl Turn<'_> {
    /// Reconcile a complete snapshot of string-keyed rows at one mounted parent.
    pub fn replace_keyed(
        &mut self,
        parent: SlotId,
        mut rows: Vec<Vec<Scalar>>,
    ) -> Result<(), CoreFault> {
        let compare = |held: &KeyedRow, wanted: &Vec<Scalar>, key| {
            let held_key = match held.key(key) {
                Some(Scalar::Utf8(s)) => s.as_str(),
                _ => return None,
            };
            (held_key == text_key(wanted, key)?).then(|| held.equals_fields(wanted.as_slice()))
        };
        if self.update_matching(parent, &mut rows, compare, core::mem::take)? {
            return Ok(());
        }
        self.replace_order(parent, rows)
    }

    /// Compare each pair once. A different key (None) needs order reconciliation.
    /// Delay taking fields until every key agrees so the fallback sees all rows.
    pub(super) fn update_matching<T>(
        &mut self,
        parent: SlotId,
        rows: &mut [T],
        compare: impl Fn(&KeyedRow, &T, usize) -> Option<bool>,
        take: impl Fn(&mut T) -> Vec<Scalar>,
    ) -> Result<bool, CoreFault> {
        let current = self.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        if current.order().len() as usize != rows.len() {
            return Ok(false);
        }
        let mut changed = Vec::new();
        for (index, (id, wanted)) in current.iter().zip(rows.iter()).enumerate() {
            let held = current.row(id).ok_or(CoreFault::StaleBase)?;
            // Two keys per pair, then the fields of each matching pair.
            self.table_work().count(|c| c.keys_compared += 2);
            let Some(equal) = compare(held, wanted, current.schema.key_field) else {
                return Ok(false);
            };
            self.table_work().count(|c| c.keys_compared += 1);
            if !equal {
                changed.try_reserve(1)?;
                changed.push((index, id));
            }
        }
        if !changed.is_empty() {
            let mut edits = Vec::new();
            edits.try_reserve_exact(changed.len())?;
            for (index, id) in changed {
                let fields = take(&mut rows[index]);
                edits.push(KeyedEdit::Update { id, fields });
            }
            let base = current.base();
            self.apply_keyed(KeyedReceipt { base, edits })?;
        }
        Ok(true)
    }

    pub(super) fn replace_order(
        &mut self,
        parent: SlotId,
        rows: Vec<Vec<Scalar>>,
    ) -> Result<(), CoreFault> {
        self.replace_sites(parent, rows, None)
    }

    /// Insert every row into an empty collection, keeping the edit buffer
    /// for the next parent in this walk.
    pub(super) fn populate(
        &mut self,
        base: ReceiptBase,
        rows: impl ExactSizeIterator<Item = Vec<Scalar>>,
        edits: &mut Vec<KeyedEdit>,
        inserted: Option<&mut Vec<SlotId>>,
    ) -> Result<(), CoreFault> {
        if rows.len() == 0 {
            return Ok(());
        }
        self.table_work()
            .count(|c| c.keys_compared += 2 * rows.len() as u64);
        edits.try_reserve_exact(rows.len())?;
        for (i, fields) in rows.enumerate() {
            let at = u32::try_from(i).map_err(|_| CoreFault::IntegerOverflow)?;
            edits.push(KeyedEdit::Insert { at, fields });
        }
        self.apply_batch(base, edits, inserted, None)
    }

    /// Each root site has its own key prefix, so matches and moves never
    /// cross sites. A partial render supplies the old slots in order and
    /// the absolute new positions for just the sites being replaced.
    pub(super) fn replace_sites(
        &mut self,
        parent: SlotId,
        rows: Vec<Vec<Scalar>>,
        selected: Option<(&[SlotId], &[u32])>,
    ) -> Result<(), CoreFault> {
        let current = self.collection(parent).ok_or(CoreFault::InvalidPlan)?;
        let key_field = current.schema.key_field;
        if selected.is_none()
            && current.order().is_empty()
            && rows.iter().all(|row| text_key(row, key_field).is_some())
        {
            return self.populate(current.base(), rows.into_iter(), &mut Vec::new(), None);
        }
        let old_count = match selected {
            Some((ids, _)) => ids.len(),
            None => current.order().len() as usize,
        };
        let mut entries: Vec<OldEntry<'_>> = Vec::new();
        entries.try_reserve_exact(old_count)?;
        let mut sorted = true;
        let mut record = |(index, id)| {
            let row = current.row(id).ok_or(CoreFault::StaleBase)?;
            let key = match row.key(key_field) {
                Some(Scalar::Utf8(s)) => s.as_str(),
                _ => return Err(CoreFault::TypeMismatch),
            };
            if let Some(prev) = entries.last() {
                if prev.key > key {
                    sorted = false;
                }
            }
            entries.push(OldEntry {
                key,
                index,
                id,
                row,
                cursor: 0,
                kept: false,
            });
            Ok::<_, CoreFault>(())
        };
        match selected {
            Some((ids, _)) => ids.iter().copied().enumerate().try_for_each(&mut record)?,
            None => current.iter().enumerate().try_for_each(record)?,
        }
        // Each current row's key is read once and each wanted row's twice.
        self.table_work()
            .count(|c| c.keys_compared += (entries.len() + 2 * rows.len()) as u64);

        if rows.is_empty() {
            if entries.is_empty() {
                return Ok(());
            }
            let mut edits = Vec::new();
            edits.try_reserve_exact(entries.len())?;
            for entry in &entries {
                edits.push(KeyedEdit::Delete(entry.id));
            }
            let base = current.base();
            drop(entries);
            return self.apply_keyed(KeyedReceipt { base, edits });
        }

        if entries.is_empty() {
            let mut edits = Vec::new();
            edits.try_reserve_exact(rows.len())?;
            for (i, row) in rows.into_iter().enumerate() {
                text_key(&row, key_field).ok_or(CoreFault::TypeMismatch)?;
                let at = match selected {
                    Some((_, positions)) => positions[i],
                    None => u32::try_from(i).map_err(|_| CoreFault::IntegerOverflow)?,
                };
                edits.push(KeyedEdit::Insert { at, fields: row });
            }
            let base = current.base();
            return self.apply_keyed(KeyedReceipt { base, edits });
        }

        if !sorted {
            entries.sort_unstable_by(|a, b| a.key.cmp(b.key).then_with(|| a.index.cmp(&b.index)));
        }
        // Count wanted occurrences per existing key and remember each row's key-group start
        // so the edit pass avoids a second binary search per row.
        let mut matched_group = Vec::new();
        matched_group.try_reserve_exact(rows.len())?;
        for row in &rows {
            let key = text_key(row, key_field).ok_or(CoreFault::TypeMismatch)?;
            let start = entries.partition_point(|e| e.key < key);
            if let Some(first) = entries.get_mut(start).filter(|e| e.key == key) {
                first.cursor = first.cursor.saturating_add(1);
                matched_group.push(start as u32);
            } else {
                matched_group.push(u32::MAX);
            }
        }
        let mut retired = Vec::new();
        let mut remaining = IndexBitset::new(old_count)?;
        let mut i = 0;
        while i < entries.len() {
            let key = entries[i].key;
            let keep = entries[i].cursor as usize;
            entries[i].cursor = 0;
            let mut j = i;
            while j < entries.len() && entries[j].key == key {
                if j - i < keep {
                    entries[j].kept = true;
                    remaining.set(entries[j].index);
                } else {
                    retired.push((entries[j].index, entries[j].id));
                }
                j += 1;
            }
            i = j;
        }
        // Retirement follows the previous display order, also after rows have moved.
        retired.sort_unstable_by_key(|(position, _)| *position);
        let mut edits = Vec::new();
        edits.try_reserve(retired.len())?;
        for (_, id) in retired {
            edits.push(KeyedEdit::Delete(id));
        }
        let mut remaining_word = 0usize;
        for (i, row) in rows.into_iter().enumerate() {
            let at = match selected {
                Some((_, positions)) => positions[i],
                None => u32::try_from(i).map_err(|_| CoreFault::IntegerOverflow)?,
            };
            let start = matched_group[i];
            let reused = if start != u32::MAX {
                let start = start as usize;
                let key = entries[start].key;
                let target = start + entries[start].cursor as usize;
                if entries.get(target).is_some_and(|e| e.key == key && e.kept) {
                    entries[start].cursor += 1;
                    let e = &entries[target];
                    Some((e.index, e.id, e.row))
                } else {
                    None
                }
            } else {
                None
            };
            if let Some((before, id, fields)) = reused {
                if remaining.first_from(&mut remaining_word) != Some(before) {
                    edits.push(KeyedEdit::Move {
                        id,
                        dest_after_removal: at,
                    });
                }
                remaining.clear(before);
                if !fields.equals_fields(&row) {
                    edits.push(KeyedEdit::Update { id, fields: row });
                }
            } else {
                edits.push(KeyedEdit::Insert { at, fields: row });
            }
        }
        if edits.is_empty() {
            return Ok(());
        }
        let base = current.base();
        drop(entries);
        self.apply_keyed(KeyedReceipt { base, edits })
    }
}
