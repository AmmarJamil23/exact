//! Width-invariant measurement lookup for `CoreLeaf` (`white-space: nowrap|pre` and
//! already-known intrinsic metrics).
use super::CoreLeaf;
use exact_core::{
    layout_seam::{LayoutKind, Measurement, OwnedTextRun},
    style_ir::TypographyRows,
};
use exact_layout::{LayoutUnit, LeafFailure, LeafMetrics, MeasureLeaf};

impl CoreLeaf {
    pub(super) fn width_invariant_floor(
        &self,
        typo: Option<&TypographyRows>,
    ) -> Option<LayoutUnit> {
        let plain = matches!(self.kind, LayoutKind::Text | LayoutKind::AbsentText)
            && !self.font.field()
            && !self.font.is_markdown()
            && self.reservation().is_none()
            && !self.measurer.borrow().uses_custom_measurer();
        if !plain {
            return None;
        }
        if self.font.is_no_wrap(typo) {
            return Some(LayoutUnit::ZERO);
        }
        (!(typo.is_some_and(|t| t.clamp == 1) && !self.text.is_ascii()))
            .then(|| {
                self.intrinsic
                    .get()
                    .map(|(n, _)| LayoutUnit::from_raw(n.width))
            })
            .flatten()
    }

    pub(super) fn cached_at_width(
        &self,
        w: LayoutUnit,
        typo: Option<&TypographyRows>,
        runs_empty: bool,
    ) -> Option<Measurement> {
        let floor = runs_empty
            .then(|| self.width_invariant_floor(typo))
            .flatten();
        if let Some((cw, m)) = self.at_width.get() {
            if cw == w.raw() || floor.is_some_and(|f| w >= f && cw >= f.raw()) {
                return Some(m);
            }
        }
        floor.and_then(|_| {
            self.intrinsic
                .get()
                .filter(|(n, _)| w.raw() >= n.width)
                .map(|(n, _)| n)
        })
    }
}

pub(super) struct TypographicLeaf {
    pub(super) base: CoreLeaf,
    pub(super) typography: TypographyRows,
}

impl MeasureLeaf for TypographicLeaf {
    fn natural_block_is_final(&self) -> bool {
        self.base.natural_block_is_final()
    }
    fn width_invariant_from(&self) -> Option<LayoutUnit> {
        self.base.width_invariant_floor(Some(&self.typography))
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        self.base.measure_with(known, Some(&self.typography), None)
    }
}

pub(super) struct MultiRunLeaf {
    pub(super) base: CoreLeaf,
    pub(super) typography: Option<TypographyRows>,
    pub(super) runs: alloc::rc::Rc<[OwnedTextRun]>,
}

impl MeasureLeaf for MultiRunLeaf {
    fn natural_block_is_final(&self) -> bool {
        self.base.natural_block_is_final()
    }
    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        self.base
            .measure_with(known, self.typography.as_ref(), Some(&self.runs))
    }
}
