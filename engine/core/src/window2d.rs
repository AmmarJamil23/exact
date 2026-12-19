//! Two-axis virtualized window (`LLP 1172.002` E1/E3/E6, `LLP 1209.010` D2).
//!
//! Realizes strictly `O(viewport)` cells over `(sticky_rows ∪ visible_rows) ×
//! (sticky_cols ∪ visible_cols)` with zero engine wake on quiet scroll frames
//! (E1) and proportional-to-change arrival/departure deltas (E3).

use crate::CoreFault;
use alloc::{vec, vec::Vec};
use core::ops::Range;

/// Logical `(row, col)` cell coordinate in a 2D virtualized grid or table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellCoord {
    pub row: u32,
    pub col: u32,
}

/// Stable realization identity assigned to a mounted 2D viewport cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellId(pub u64);

/// Delta produced by one 2D viewport step (`LLP 1172.002` E1, E3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window2DDelta {
    /// False on a quiet scroll frame: no engine wake and no batch sent (E1).
    pub woke_engine: bool,
    /// Newly realized cells strictly proportional to entered perimeter (E3).
    pub entered: Vec<(CellCoord, CellId)>,
    /// Unmounted cells strictly proportional to exited perimeter (E3).
    pub left: Vec<(CellCoord, CellId)>,
}

impl Window2DDelta {
    fn quiet() -> Self {
        Self {
            woke_engine: false,
            entered: Vec::new(),
            left: Vec::new(),
        }
    }
}

/// Two-axis viewport window supporting sticky header rows and sticky leading
/// columns with `O(viewport)` realization (`LLP 1172.002` E6).
#[derive(Clone, Debug)]
pub struct Window2D {
    total_rows: u32,
    total_cols: u32,
    sticky_rows: u32,
    sticky_cols: u32,
    visible_rows: Range<u32>,
    visible_cols: Range<u32>,
    version: u64,
    next_id: u64,
    realized_count: usize,
    dyn_row_cap: usize,
    dyn_col_cap: usize,
    cells: Vec<CellId>,
}

#[inline]
fn dyn_range(vis: &Range<u32>, sticky: u32) -> Range<u32> {
    if vis.end > sticky {
        vis.start.max(sticky)..vis.end
    } else {
        0..0
    }
}

#[inline]
fn range_diff(a: &Range<u32>, b: &Range<u32>) -> [Range<u32>; 2] {
    if a.is_empty() {
        return [0..0, 0..0];
    }
    if b.is_empty() || b.end <= a.start || b.start >= a.end {
        return [a.clone(), 0..0];
    }
    let left = if a.start < b.start {
        a.start..b.start
    } else {
        0..0
    };
    let right = if b.end < a.end { b.end..a.end } else { 0..0 };
    [left, right]
}

#[inline]
fn range_intersect(a: &Range<u32>, b: &Range<u32>) -> Range<u32> {
    let start = a.start.max(b.start);
    let end = a.end.min(b.end);
    if start < end {
        start..end
    } else {
        0..0
    }
}

impl Window2D {
    /// Create a 2D virtualized window over `total_rows × total_cols` with
    /// pinned `sticky_rows` and `sticky_cols`.
    pub fn new(
        total_rows: u32,
        total_cols: u32,
        sticky_rows: u32,
        sticky_cols: u32,
    ) -> Result<Self, CoreFault> {
        if sticky_rows > total_rows || sticky_cols > total_cols {
            return Err(CoreFault::OutOfBounds);
        }
        Ok(Self {
            total_rows,
            total_cols,
            sticky_rows,
            sticky_cols,
            visible_rows: 0..0,
            visible_cols: 0..0,
            version: 0,
            next_id: 1,
            realized_count: 0,
            dyn_row_cap: 0,
            dyn_col_cap: 0,
            cells: Vec::new(),
        })
    }

    pub fn visible_rows(&self) -> Range<u32> {
        self.visible_rows.clone()
    }

    pub fn visible_cols(&self) -> Range<u32> {
        self.visible_cols.clone()
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn realized_count(&self) -> usize {
        self.realized_count
    }

    #[inline]
    fn stride(&self) -> usize {
        self.sticky_cols as usize + self.dyn_col_cap
    }

    #[inline]
    fn slot_index(coord: u32, sticky: u32, dyn_cap: usize) -> usize {
        if coord < sticky {
            coord as usize
        } else {
            sticky as usize + (coord as usize & (dyn_cap - 1))
        }
    }

    pub fn cell_id(&self, coord: CellCoord) -> Option<CellId> {
        if self.realized_count == 0
            || !Self::in_active_window(
                self.sticky_rows,
                self.sticky_cols,
                &self.visible_rows,
                &self.visible_cols,
                coord,
            )
        {
            return None;
        }
        let r = Self::slot_index(coord.row, self.sticky_rows, self.dyn_row_cap);
        let c = Self::slot_index(coord.col, self.sticky_cols, self.dyn_col_cap);
        Some(self.cells[r * self.stride() + c])
    }

    fn in_active_window(
        sticky_rows: u32,
        sticky_cols: u32,
        rows: &Range<u32>,
        cols: &Range<u32>,
        coord: CellCoord,
    ) -> bool {
        let row_active = coord.row < sticky_rows || rows.contains(&coord.row);
        let col_active = coord.col < sticky_cols || cols.contains(&coord.col);
        row_active && col_active
    }

    /// Advance the viewport to `next_rows × next_cols`.
    ///
    /// - Returns a quiet delta (`woke_engine: false`) if the active window is
    ///   unchanged (`LLP 1172.002` E1).
    /// - Retains the `CellId` of every cell in the intersection and touches
    ///   strictly arrived/departed cells (`LLP 1172.002` E3, E6).
    pub fn scroll_step(
        &mut self,
        next_rows: Range<u32>,
        next_cols: Range<u32>,
    ) -> Result<Window2DDelta, CoreFault> {
        if next_rows.start > next_rows.end
            || next_rows.end > self.total_rows
            || next_cols.start > next_cols.end
            || next_cols.end > self.total_cols
        {
            return Err(CoreFault::OutOfBounds);
        }
        if next_rows == self.visible_rows && next_cols == self.visible_cols {
            return Ok(Window2DDelta::quiet());
        }

        let old_has = self.realized_count > 0;
        let old_sticky_r = if old_has { 0..self.sticky_rows } else { 0..0 };
        let old_sticky_c = if old_has { 0..self.sticky_cols } else { 0..0 };
        let old_dyn_r = if old_has {
            dyn_range(&self.visible_rows, self.sticky_rows)
        } else {
            0..0
        };
        let old_dyn_c = if old_has {
            dyn_range(&self.visible_cols, self.sticky_cols)
        } else {
            0..0
        };

        let new_dyn_r = dyn_range(&next_rows, self.sticky_rows);
        let new_dyn_c = dyn_range(&next_cols, self.sticky_cols);
        let new_total_r = self.sticky_rows as usize + new_dyn_r.len();
        let new_total_c = self.sticky_cols as usize + new_dyn_c.len();
        let new_has = new_total_r > 0 && new_total_c > 0;
        let new_sticky_r = if new_has { 0..self.sticky_rows } else { 0..0 };
        let new_sticky_c = if new_has { 0..self.sticky_cols } else { 0..0 };

        let keep_sticky_r = range_intersect(&old_sticky_r, &new_sticky_r);
        let keep_sticky_c = range_intersect(&old_sticky_c, &new_sticky_c);
        let keep_dyn_r = range_intersect(&old_dyn_r, &new_dyn_r);
        let keep_dyn_c = range_intersect(&old_dyn_c, &new_dyn_c);
        let kept_count =
            (keep_sticky_r.len() + keep_dyn_r.len()) * (keep_sticky_c.len() + keep_dyn_c.len());
        let new_count = if new_has {
            new_total_r * new_total_c
        } else {
            0
        };
        let left_count = self.realized_count - kept_count;
        let entered_count = new_count - kept_count;

        let next_id_after = self
            .next_id
            .checked_add(entered_count as u64)
            .ok_or(CoreFault::ResourceExhausted)?;
        let next_version = self
            .version
            .checked_add(1)
            .ok_or(CoreFault::ResourceExhausted)?;

        let mut left = Vec::with_capacity(left_count);
        if left_count > 0 {
            let sr = self.sticky_rows;
            let sc = self.sticky_cols;
            let rcap = self.dyn_row_cap;
            let ccap = self.dyn_col_cap;
            let stride = self.stride();
            let old_c_all = [old_sticky_c.clone(), old_dyn_c.clone()];
            let old_c_diff_s = if old_sticky_c.len() > new_sticky_c.len() {
                old_sticky_c.clone()
            } else {
                0..0
            };
            let [old_c_diff_0, old_c_diff_1] = range_diff(&old_dyn_c, &new_dyn_c);
            let col_leaving =
                !old_c_diff_s.is_empty() || !old_c_diff_0.is_empty() || !old_c_diff_1.is_empty();
            let old_c_diff = [old_c_diff_s, old_c_diff_0, old_c_diff_1];
            let old_r_diff_s = if old_sticky_r.len() > new_sticky_r.len() {
                old_sticky_r.clone()
            } else {
                0..0
            };
            let [old_r_diff_0, old_r_diff_1] = range_diff(&old_dyn_r, &new_dyn_r);

            if !col_leaving {
                for r_range in [old_r_diff_s, old_r_diff_0, old_r_diff_1] {
                    for row in r_range {
                        let base = Self::slot_index(row, sr, rcap) * stride;
                        for c_range in &old_c_all {
                            for col in c_range.clone() {
                                let id = self.cells[base + Self::slot_index(col, sc, ccap)];
                                left.push((CellCoord { row, col }, id));
                            }
                        }
                    }
                }
            } else {
                for r_range in [old_sticky_r.clone(), old_dyn_r.clone()] {
                    for row in r_range {
                        let base = Self::slot_index(row, sr, rcap) * stride;
                        let row_kept = new_sticky_r.contains(&row) || new_dyn_r.contains(&row);
                        if row_kept {
                            for c_range in &old_c_diff {
                                for col in c_range.clone() {
                                    let id = self.cells[base + Self::slot_index(col, sc, ccap)];
                                    left.push((CellCoord { row, col }, id));
                                }
                            }
                        } else {
                            for c_range in &old_c_all {
                                for col in c_range.clone() {
                                    let id = self.cells[base + Self::slot_index(col, sc, ccap)];
                                    left.push((CellCoord { row, col }, id));
                                }
                            }
                        }
                    }
                }
            }
        }

        // Resize or reclaim the 2D toroidal grid when dimensions grow or shrink post-burst.
        if !new_has {
            self.cells = Vec::new();
            self.dyn_row_cap = 0;
            self.dyn_col_cap = 0;
        } else {
            let need_rcap = if new_dyn_r.is_empty() {
                0
            } else {
                new_dyn_r.len().next_power_of_two()
            };
            let need_ccap = if new_dyn_c.is_empty() {
                0
            } else {
                new_dyn_c.len().next_power_of_two()
            };
            let target_len =
                (self.sticky_rows as usize + need_rcap) * (self.sticky_cols as usize + need_ccap);
            let must_grow = self.cells.is_empty()
                || new_dyn_r.len() > self.dyn_row_cap
                || new_dyn_c.len() > self.dyn_col_cap;
            let should_shrink = self.cells.capacity() > 256
                && target_len.saturating_mul(4) <= self.cells.capacity();
            if must_grow || should_shrink {
                let next_rcap = if should_shrink {
                    need_rcap
                } else {
                    self.dyn_row_cap.max(need_rcap)
                };
                let next_ccap = if should_shrink {
                    need_ccap
                } else {
                    self.dyn_col_cap.max(need_ccap)
                };
                let next_stride = self.sticky_cols as usize + next_ccap;
                let next_height = self.sticky_rows as usize + next_rcap;
                let mut next_cells = vec![CellId(0); next_height * next_stride];
                if kept_count > 0 {
                    let sr = self.sticky_rows;
                    let sc = self.sticky_cols;
                    let old_rcap = self.dyn_row_cap;
                    let old_ccap = self.dyn_col_cap;
                    let old_stride = self.stride();
                    for r_range in [keep_sticky_r, keep_dyn_r] {
                        for row in r_range {
                            let old_base = Self::slot_index(row, sr, old_rcap) * old_stride;
                            let new_base = Self::slot_index(row, sr, next_rcap) * next_stride;
                            for c_range in [keep_sticky_c.clone(), keep_dyn_c.clone()] {
                                for col in c_range {
                                    let old_c = Self::slot_index(col, sc, old_ccap);
                                    let new_c = Self::slot_index(col, sc, next_ccap);
                                    next_cells[new_base + new_c] = self.cells[old_base + old_c];
                                }
                            }
                        }
                    }
                }
                self.cells = next_cells;
                self.dyn_row_cap = next_rcap;
                self.dyn_col_cap = next_ccap;
            }
        }

        let mut entered = Vec::with_capacity(entered_count);
        if entered_count > 0 {
            let sr = self.sticky_rows;
            let sc = self.sticky_cols;
            let rcap = self.dyn_row_cap;
            let ccap = self.dyn_col_cap;
            let stride = self.stride();
            let new_c_all = [new_sticky_c.clone(), new_dyn_c.clone()];
            let new_c_diff_s = if new_sticky_c.len() > old_sticky_c.len() {
                new_sticky_c.clone()
            } else {
                0..0
            };
            let [new_c_diff_0, new_c_diff_1] = range_diff(&new_dyn_c, &old_dyn_c);
            let col_entering =
                !new_c_diff_s.is_empty() || !new_c_diff_0.is_empty() || !new_c_diff_1.is_empty();
            let new_c_diff = [new_c_diff_s, new_c_diff_0, new_c_diff_1];
            let new_r_diff_s = if new_sticky_r.len() > old_sticky_r.len() {
                new_sticky_r.clone()
            } else {
                0..0
            };
            let [new_r_diff_0, new_r_diff_1] = range_diff(&new_dyn_r, &old_dyn_r);
            let mut id_counter = self.next_id;

            if !col_entering {
                for r_range in [new_r_diff_s, new_r_diff_0, new_r_diff_1] {
                    for row in r_range {
                        let base = Self::slot_index(row, sr, rcap) * stride;
                        for c_range in &new_c_all {
                            for col in c_range.clone() {
                                let id = CellId(id_counter);
                                id_counter += 1;
                                self.cells[base + Self::slot_index(col, sc, ccap)] = id;
                                entered.push((CellCoord { row, col }, id));
                            }
                        }
                    }
                }
            } else {
                for r_range in [new_sticky_r, new_dyn_r] {
                    for row in r_range {
                        let base = Self::slot_index(row, sr, rcap) * stride;
                        let row_existed = old_sticky_r.contains(&row) || old_dyn_r.contains(&row);
                        if row_existed {
                            for c_range in &new_c_diff {
                                for col in c_range.clone() {
                                    let id = CellId(id_counter);
                                    id_counter += 1;
                                    self.cells[base + Self::slot_index(col, sc, ccap)] = id;
                                    entered.push((CellCoord { row, col }, id));
                                }
                            }
                        } else {
                            for c_range in &new_c_all {
                                for col in c_range.clone() {
                                    let id = CellId(id_counter);
                                    id_counter += 1;
                                    self.cells[base + Self::slot_index(col, sc, ccap)] = id;
                                    entered.push((CellCoord { row, col }, id));
                                }
                            }
                        }
                    }
                }
            }
        }

        self.visible_rows = next_rows;
        self.visible_cols = next_cols;
        self.realized_count = new_count;
        self.next_id = next_id_after;
        self.version = next_version;

        Ok(Window2DDelta {
            woke_engine: !entered.is_empty() || !left.is_empty(),
            entered,
            left,
        })
    }
}
