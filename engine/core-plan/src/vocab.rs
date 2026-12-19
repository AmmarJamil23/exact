//! Kernel schema vocabulary and numeric helpers.

pub use exact_schema::{
    material,
    metrics::{column_index, Column},
    NodeType, Overflow, PropId, ScrollEdgeEffect, StyleId, WhiteSpace, MATERIALS,
};

pub fn list_row_inset(column: Column) -> Option<f32> {
    exact_schema::metrics::length_in(exact_schema::metric::LIST_ROW_INSET, column, 0., 0.)
}

#[inline]
pub fn f64_fract_is_zero(n: f64) -> bool {
    #[cfg(not(exact_core_no_std))]
    {
        n.fract() == 0.0
    }
    #[cfg(exact_core_no_std)]
    {
        n.is_finite() && libm::trunc(n) == n
    }
}

#[inline]
pub(crate) fn f64_round(n: f64) -> f64 {
    #[cfg(not(exact_core_no_std))]
    {
        n.round()
    }
    #[cfg(exact_core_no_std)]
    {
        libm::round(n)
    }
}

#[inline]
pub(crate) fn f64_ceil(n: f64) -> f64 {
    #[cfg(not(exact_core_no_std))]
    {
        n.ceil()
    }
    #[cfg(exact_core_no_std)]
    {
        libm::ceil(n)
    }
}
