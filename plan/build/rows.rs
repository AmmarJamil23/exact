pub(super) fn write(w: &mut String) {
    w.push_str(
        r#"
mod rows {
    use super::BindingsRow;
    use alloc::{borrow::Cow, boxed::Box, vec, vec::Vec};

    #[cfg(not(exact_core_no_std))]
    type OnceRows<R> = std::sync::OnceLock<Box<[R]>>;
    #[cfg(exact_core_no_std)]
    type OnceRows<R> = core::cell::OnceCell<Box<[R]>>;

    pub trait Row: Copy {
        const WIDTH: usize;
        fn read(bytes: &[u8]) -> Self;
    }

    #[derive(Clone)]
    enum Storage<R> {
        Owned(Vec<R>),
        Encoded(Cow<'static, [u8]>),
        Indexed(Box<Dictionary<R>>),
    }

    // Keep the extra pointers out of small plans and tables of nodes.
    #[derive(Clone)]
    struct Dictionary<R> {
        values: Box<[R]>,
        ids: Box<[u16]>,
    }

    /// Fixed-width rows, materialized or read from validated plan bytes.
    #[derive(Clone)]
    pub struct Rows<R> {
        storage: Storage<R>,
    }

    impl<R> Default for Rows<R> {
        fn default() -> Self {
            Self { storage: Storage::Owned(Vec::new()) }
        }
    }

    // Build the dictionary directly. Allocating the full table first can
    // leave its dirty pages in the allocator even after it is freed.
    pub(super) struct Bindings {
        limit: usize,
        values: Vec<BindingsRow>,
        ids: Vec<u16>,
        slots: Vec<u16>,
    }

    impl Bindings {
        pub(super) fn new(count: usize) -> Self {
            if count < 4096 {
                return Self {
                    limit: 0,
                    values: Vec::with_capacity(count),
                    ids: Vec::new(),
                    slots: Vec::new(),
                };
            }
            // At most half a row plus two bytes per id. Reserve u16::MAX
            // for an empty slot in the temporary lookup table.
            let limit = (count / 2).min(u16::MAX as usize);
            Self {
                limit,
                values: Vec::with_capacity(limit),
                ids: Vec::with_capacity(count),
                slots: vec![u16::MAX; 4 * limit.next_power_of_two()],
            }
        }

        pub(super) fn push(&mut self, row: BindingsRow) {
            if !self.slots.is_empty() {
                if let Some(id) = self.intern(row) {
                    self.ids.push(id);
                    return;
                }
                // Fall back once, preserving every id already handed out.
                let mut flat = Vec::with_capacity(self.ids.capacity());
                flat.extend(self.ids.iter().map(|&id| self.values[id as usize]));
                self.values = flat;
                self.ids = Vec::new();
                self.slots = Vec::new();
            }
            self.values.push(row);
        }

        fn intern(&mut self, row: BindingsRow) -> Option<u16> {
            let key = row.expr.offset
                ^ row.expr.len.rotate_left(16)
                ^ u32::from(row.id).rotate_left(8);
            let hash = key.wrapping_mul(0x9e37_79b9) >> (32 - self.slots.len().ilog2());
            let mask = self.slots.len() - 1;
            // Bound work on colliding input. Only full row equality permits reuse.
            for probe in 0..32 {
                let slot = &mut self.slots[(hash as usize + probe) & mask];
                if *slot == u16::MAX {
                    if self.values.len() == self.limit {
                        return None;
                    }
                    *slot = self.values.len() as u16;
                    self.values.push(row);
                    return Some(*slot);
                }
                if self.values[*slot as usize] == row {
                    return Some(*slot);
                }
            }
            None
        }

        pub(super) fn finish(self) -> Rows<BindingsRow> {
            let storage = if self.slots.is_empty() {
                Storage::Owned(self.values)
            } else {
                Storage::Indexed(Box::new(Dictionary {
                    values: self.values.into_boxed_slice(),
                    ids: self.ids.into_boxed_slice(),
                }))
            };
            Rows { storage }
        }
    }

    impl Rows<BindingsRow> {
        /// Size and index for a parallel table of facts that depend only on
        /// a binding's contents. Slots are dense in first occurrence order.
        pub fn fact_slots(&self) -> (usize, impl Fn(super::BindingsId) -> usize + '_) {
            let (len, ids) = match &self.storage {
                Storage::Indexed(table) => (table.values.len(), Some(&table.ids)),
                _ => (self.len(), None),
            };
            (len, move |id| {
                let i = id.0 as usize;
                ids.map_or(i, |ids| ids[i] as usize)
            })
        }


        /// Iterate unique binding rows when dictionary-indexed, else all rows.
        #[inline]
        pub fn unique_iter(&self) -> RowsIter<'_, BindingsRow> {
            match &self.storage {
                Storage::Indexed(table) => RowsIter::Owned(table.values.iter()),
                _ => self.iter(),
            }
        }

        // Each dictionary entry is checked at its first wire position.
        // Equal rows have identical references under the same admission mask.
        pub(super) fn validation_rows(&self) -> impl Iterator<Item = (usize, BindingsRow)> + '_ {
            let mut next = 0;
            self.iter().enumerate().filter(move |&(i, _)| {
                let Storage::Indexed(table) = &self.storage else { return true };
                if (table.ids[i] as usize) < next {
                    return false;
                }
                next += 1;
                true
            })
        }
    }

    impl<R: Row> Rows<R> {
        // Only the validating decoder may lend bytes to a table.
        pub(super) fn lent(bytes: &'static [u8]) -> Self {
            Self { storage: Storage::Encoded(Cow::Borrowed(bytes)) }
        }

        pub(super) fn copied(bytes: &[u8]) -> Self {
            Self { storage: Storage::Encoded(Cow::Owned(bytes.to_vec())) }
        }

        /// Number of rows.
        #[inline]
        pub fn len(&self) -> usize {
            match &self.storage {
                Storage::Owned(rows) => rows.len(),
                Storage::Encoded(bytes) => bytes.len() / R::WIDTH,
                Storage::Indexed(table) => table.ids.len(),
            }
        }

        /// Whether the table has no rows.
        #[inline]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }

        /// Read one row by index.
        #[inline]
        pub fn get(&self, i: usize) -> Option<R> {
            match &self.storage {
                Storage::Owned(rows) => rows.get(i).copied(),
                Storage::Indexed(table) => Some(table.values[*table.ids.get(i)? as usize]),
                Storage::Encoded(bytes) => {
                    let start = i.checked_mul(R::WIDTH)?;
                    bytes.get(start..start.checked_add(R::WIDTH)?).map(R::read)
                }
            }
        }

        /// Read rows in table order.
        #[inline]
        pub fn iter(&self) -> RowsIter<'_, R> {
            match &self.storage {
                Storage::Owned(rows) => RowsIter::Owned(rows.iter()),
                Storage::Encoded(bytes) => RowsIter::Lent(bytes.chunks_exact(R::WIDTH)),
                Storage::Indexed(table) => RowsIter::Indexed(&table.values, table.ids.iter()),
            }
        }

        /// Materialize one row per id on first mutation.
        pub fn to_mut(&mut self) -> &mut Vec<R> {
            if !matches!(self.storage, Storage::Owned(_)) {
                let mut rows = Vec::with_capacity(self.len());
                rows.extend(self.iter());
                self.storage = Storage::Owned(rows);
            }
            match &mut self.storage {
                Storage::Owned(rows) => rows,
                _ => unreachable!(),
            }
        }

        #[doc(hidden)]
        pub fn is_lent(&self) -> bool {
            matches!(self.storage, Storage::Encoded(Cow::Borrowed(_)))
        }
    }

    /// [`Rows::iter`]: rows by value, encoded rows are read from their bytes in turn.
    pub enum RowsIter<'a, R> {
        Owned(core::slice::Iter<'a, R>),
        Lent(core::slice::ChunksExact<'a, u8>),
        Indexed(&'a [R], core::slice::Iter<'a, u16>),
    }

    impl<R: Row> Iterator for RowsIter<'_, R> {
        type Item = R;
        #[inline]
        fn next(&mut self) -> Option<R> {
            match self {
                RowsIter::Owned(rows) => rows.next().copied(),
                RowsIter::Lent(rows) => rows.next().map(R::read),
                RowsIter::Indexed(rows, ids) => ids.next().map(|&id| rows[id as usize]),
            }
        }
        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            match self {
                RowsIter::Owned(rows) => rows.size_hint(),
                RowsIter::Lent(rows) => rows.size_hint(),
                RowsIter::Indexed(_, ids) => ids.size_hint(),
            }
        }
    }

    impl<R: Row> DoubleEndedIterator for RowsIter<'_, R> {
        #[inline]
        fn next_back(&mut self) -> Option<R> {
            match self {
                RowsIter::Owned(rows) => rows.next_back().copied(),
                RowsIter::Lent(rows) => rows.next_back().map(R::read),
                RowsIter::Indexed(rows, ids) => ids.next_back().map(|&id| rows[id as usize]),
            }
        }
    }

    impl<R: Row> ExactSizeIterator for RowsIter<'_, R> {}

    impl<R: Row + core::fmt::Debug> core::fmt::Debug for Rows<R> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.debug_list().entries(self.iter()).finish()
        }
    }

    impl<R: Row + PartialEq> PartialEq for Rows<R> {
        fn eq(&self, other: &Self) -> bool {
            self.len() == other.len() && self.iter().eq(other.iter())
        }
    }

    enum TableStorage<R> {
        Owned(Vec<R>),
        Lent {
            bytes: &'static [u8],
            cache: OnceRows<R>,
        },
    }

    /// Fixed-width plan table: owned rows or zero-copy lent wire bytes with
    /// lazy slice materialization only when a caller dereferences `&[R]`.
    pub struct Table<R> {
        storage: TableStorage<R>,
    }

    impl<R> Default for Table<R> {
        fn default() -> Self {
            Self { storage: TableStorage::Owned(Vec::new()) }
        }
    }

    impl<R: Clone> Clone for Table<R> {
        fn clone(&self) -> Self {
            let storage = match &self.storage {
                TableStorage::Owned(rows) => TableStorage::Owned(rows.clone()),
                TableStorage::Lent { bytes, .. } => TableStorage::Lent {
                    bytes: *bytes,
                    cache: OnceRows::new(),
                },
            };
            Self { storage }
        }
    }

    impl<R> From<Vec<R>> for Table<R> {
        fn from(rows: Vec<R>) -> Self {
            Self { storage: TableStorage::Owned(rows) }
        }
    }

    impl<R> FromIterator<R> for Table<R> {
        fn from_iter<T: IntoIterator<Item = R>>(iter: T) -> Self {
            Self::from(Vec::from_iter(iter))
        }
    }

    impl<R: Row> Table<R> {
        // Only the validating decoder may lend wire bytes to a table.
        pub(super) fn lent(bytes: &'static [u8]) -> Self {
            Self {
                storage: TableStorage::Lent {
                    bytes,
                    cache: OnceRows::new(),
                },
            }
        }

        /// Number of rows without materializing lent bytes.
        #[inline]
        pub fn len(&self) -> usize {
            match &self.storage {
                TableStorage::Owned(rows) => rows.len(),
                TableStorage::Lent { bytes, .. } => bytes.len() / R::WIDTH,
            }
        }

        /// Owned backing capacity, or `0` when lent directly from plan bytes.
        #[inline]
        pub fn capacity(&self) -> usize {
            match &self.storage {
                TableStorage::Owned(rows) => rows.capacity(),
                TableStorage::Lent { .. } => 0,
            }
        }

        /// Whether the table has no rows, without materializing lent bytes.
        #[inline]
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }

        /// Read one row by index without materializing lent bytes.
        #[inline]
        pub fn row(&self, i: usize) -> Option<R> {
            match &self.storage {
                TableStorage::Owned(rows) => rows.get(i).copied(),
                TableStorage::Lent { bytes, .. } => {
                    let start = i.checked_mul(R::WIDTH)?;
                    bytes.get(start..start.checked_add(R::WIDTH)?).map(R::read)
                }
            }
        }

        /// Read one row by index without materializing lent bytes, panicking out of bounds.
        #[inline]
        pub fn at(&self, i: usize) -> R {
            self.row(i).expect("table row index out of bounds")
        }

        /// Iterate rows by value in wire order without materializing lent bytes.
        #[inline]
        pub fn rows(&self) -> TableIter<'_, R> {
            match &self.storage {
                TableStorage::Owned(rows) => TableIter::Owned(rows.iter()),
                TableStorage::Lent { bytes, .. } => TableIter::Lent(bytes.chunks_exact(R::WIDTH)),
            }
        }

        /// Binary-search rows by key without materializing lent bytes.
        pub fn binary_search_row_by_key<B: Ord, F: FnMut(R) -> B>(
            &self,
            b: &B,
            mut f: F,
        ) -> Result<usize, usize> {
            let (mut lo, mut hi) = (0usize, self.len());
            while lo < hi {
                let mid = lo + (hi - lo) / 2;
                let row = self.row(mid).expect("in-bounds binary search row");
                match f(row).cmp(b) {
                    core::cmp::Ordering::Less => lo = mid + 1,
                    core::cmp::Ordering::Greater => hi = mid,
                    core::cmp::Ordering::Equal => return Ok(mid),
                }
            }
            Err(lo)
        }

        /// Whether this table borrows validated bytes from a static or mapped plan.
        #[doc(hidden)]
        pub fn is_lent(&self) -> bool {
            matches!(self.storage, TableStorage::Lent { .. })
        }

        /// Whether a lent table had to materialize a heap slice via `Deref`.
        #[doc(hidden)]
        pub fn is_materialized(&self) -> bool {
            match &self.storage {
                TableStorage::Owned(_) => true,
                TableStorage::Lent { cache, .. } => cache.get().is_some(),
            }
        }

        /// Materialize one row per id on first mutation.
        pub fn to_mut(&mut self) -> &mut Vec<R> {
            if !matches!(self.storage, TableStorage::Owned(_)) {
                let mut rows = Vec::with_capacity(self.len());
                rows.extend(self.rows());
                self.storage = TableStorage::Owned(rows);
            }
            match &mut self.storage {
                TableStorage::Owned(rows) => rows,
                TableStorage::Lent { .. } => unreachable!(),
            }
        }

        /// Consume this table into an owned vector.
        pub fn into_vec(self) -> Vec<R> {
            match self.storage {
                TableStorage::Owned(rows) => rows,
                TableStorage::Lent { bytes, .. } => bytes.chunks_exact(R::WIDTH).map(R::read).collect(),
            }
        }

        /// Borrow all rows as a contiguous slice, materializing once if lent.
        #[inline]
        pub fn as_slice(&self) -> &[R] {
            self
        }

        /// Append a row, materializing lent storage if needed.
        pub fn push(&mut self, row: R) {
            self.to_mut().push(row);
        }

        /// Remove and return the last row, materializing lent storage if needed.
        pub fn pop(&mut self) -> Option<R> {
            self.to_mut().pop()
        }

        /// Clear all rows.
        pub fn clear(&mut self) {
            self.to_mut().clear();
        }

        /// Truncate the table to `len` rows.
        pub fn truncate(&mut self, len: usize) {
            self.to_mut().truncate(len);
        }

        /// Reserve capacity for at least `additional` more rows.
        pub fn reserve(&mut self, additional: usize) {
            self.to_mut().reserve(additional);
        }

        /// Reserve exact capacity for `additional` more rows.
        pub fn reserve_exact(&mut self, additional: usize) {
            self.to_mut().reserve_exact(additional);
        }

        /// Append all rows from a slice.
        pub fn extend_from_slice(&mut self, other: &[R]) {
            self.to_mut().extend_from_slice(other);
        }

        /// Retain only rows matching `f`.
        pub fn retain<F: FnMut(&R) -> bool>(&mut self, f: F) {
            self.to_mut().retain(f);
        }

        /// Insert a row at `index`.
        pub fn insert(&mut self, index: usize, row: R) {
            self.to_mut().insert(index, row);
        }

        /// Remove and return the row at `index`.
        pub fn remove(&mut self, index: usize) -> R {
            self.to_mut().remove(index)
        }

        /// Drain rows in `range`.
        pub fn drain<B: core::ops::RangeBounds<usize>>(&mut self, range: B) -> alloc::vec::Drain<'_, R> {
            self.to_mut().drain(range)
        }

        /// Resize the table in-place with `value`.
        pub fn resize(&mut self, new_len: usize, value: R) {
            self.to_mut().resize(new_len, value);
        }

        /// Shrink owned capacity.
        pub fn shrink_to_fit(&mut self) {
            if let TableStorage::Owned(rows) = &mut self.storage {
                rows.shrink_to_fit();
            }
        }
    }

    impl<R: Row> Extend<R> for Table<R> {
        fn extend<T: IntoIterator<Item = R>>(&mut self, iter: T) {
            self.to_mut().extend(iter);
        }
    }

    impl<R: Row> core::ops::Deref for Table<R> {
        type Target = [R];
        #[inline]
        fn deref(&self) -> &[R] {
            match &self.storage {
                TableStorage::Owned(rows) => rows,
                TableStorage::Lent { bytes, cache } => {
                    if bytes.is_empty() {
                        &[]
                    } else {
                        cache.get_or_init(|| bytes.chunks_exact(R::WIDTH).map(R::read).collect())
                    }
                }
            }
        }
    }

    impl<R: Row> core::ops::DerefMut for Table<R> {
        #[inline]
        fn deref_mut(&mut self) -> &mut [R] {
            self.to_mut().as_mut_slice()
        }
    }

    impl<R: Row> AsRef<[R]> for Table<R> {
        fn as_ref(&self) -> &[R] {
            self
        }
    }

    impl<R: Row> AsMut<[R]> for Table<R> {
        fn as_mut(&mut self) -> &mut [R] {
            self
        }
    }

    impl<R: Row> core::borrow::Borrow<[R]> for Table<R> {
        fn borrow(&self) -> &[R] {
            self
        }
    }

    impl<R: Row> IntoIterator for Table<R> {
        type Item = R;
        type IntoIter = alloc::vec::IntoIter<R>;
        fn into_iter(self) -> Self::IntoIter {
            self.into_vec().into_iter()
        }
    }

    impl<'a, R: Row> IntoIterator for &'a Table<R> {
        type Item = &'a R;
        type IntoIter = core::slice::Iter<'a, R>;
        fn into_iter(self) -> Self::IntoIter {
            self.as_slice().iter()
        }
    }

    impl<'a, R: Row> IntoIterator for &'a mut Table<R> {
        type Item = &'a mut R;
        type IntoIter = core::slice::IterMut<'a, R>;
        fn into_iter(self) -> Self::IntoIter {
            self.to_mut().iter_mut()
        }
    }

    /// [`Table::rows`]: rows by value, decoded directly from lent wire bytes.
    pub enum TableIter<'a, R> {
        Owned(core::slice::Iter<'a, R>),
        Lent(core::slice::ChunksExact<'a, u8>),
    }

    impl<R: Row> Iterator for TableIter<'_, R> {
        type Item = R;
        #[inline]
        fn next(&mut self) -> Option<R> {
            match self {
                TableIter::Owned(rows) => rows.next().copied(),
                TableIter::Lent(rows) => rows.next().map(R::read),
            }
        }
        #[inline]
        fn nth(&mut self, n: usize) -> Option<R> {
            match self {
                TableIter::Owned(rows) => rows.nth(n).copied(),
                TableIter::Lent(rows) => rows.nth(n).map(R::read),
            }
        }
        #[inline]
        fn size_hint(&self) -> (usize, Option<usize>) {
            match self {
                TableIter::Owned(rows) => rows.size_hint(),
                TableIter::Lent(rows) => rows.size_hint(),
            }
        }
    }

    impl<R: Row> DoubleEndedIterator for TableIter<'_, R> {
        #[inline]
        fn next_back(&mut self) -> Option<R> {
            match self {
                TableIter::Owned(rows) => rows.next_back().copied(),
                TableIter::Lent(rows) => rows.next_back().map(R::read),
            }
        }
        #[inline]
        fn nth_back(&mut self, n: usize) -> Option<R> {
            match self {
                TableIter::Owned(rows) => rows.nth_back(n).copied(),
                TableIter::Lent(rows) => rows.nth_back(n).map(R::read),
            }
        }
    }

    impl<R: Row> ExactSizeIterator for TableIter<'_, R> {}

    impl<R: Row + core::fmt::Debug> core::fmt::Debug for Table<R> {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            f.debug_list().entries(self.rows()).finish()
        }
    }

    impl<R: Row + PartialEq> PartialEq for Table<R> {
        fn eq(&self, other: &Self) -> bool {
            self.len() == other.len() && self.rows().eq(other.rows())
        }
    }

    impl<R: Row + PartialEq> PartialEq<Vec<R>> for Table<R> {
        fn eq(&self, other: &Vec<R>) -> bool {
            self.len() == other.len() && self.rows().eq(other.iter().copied())
        }
    }

    impl<R: Row + PartialEq> PartialEq<[R]> for Table<R> {
        fn eq(&self, other: &[R]) -> bool {
            self.len() == other.len() && self.rows().eq(other.iter().copied())
        }
    }

    impl<R: Row + PartialEq> PartialEq<&[R]> for Table<R> {
        fn eq(&self, other: &&[R]) -> bool {
            self.len() == other.len() && self.rows().eq(other.iter().copied())
        }
    }

    impl<R: Row + PartialEq> PartialEq<Table<R>> for Vec<R> {
        fn eq(&self, other: &Table<R>) -> bool {
            other == self
        }
    }

    impl<R: Row + PartialEq> PartialEq<Table<R>> for [R] {
        fn eq(&self, other: &Table<R>) -> bool {
            other == self
        }
    }

    impl<R: Row + PartialEq> PartialEq<Table<R>> for &[R] {
        fn eq(&self, other: &Table<R>) -> bool {
            other == self
        }
    }

    impl<R: Row + Eq> Eq for Table<R> {}
}
pub use rows::{Rows, RowsIter, Table, TableIter};
"#,
    );
}
