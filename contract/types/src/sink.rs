//! Diagnostic sink for closed-type inference.

use std::collections::BTreeMap;

use contract_syntax::Span;

use crate::holes::HoleInfo;
use crate::surface_arguments::SurfaceArguments;
use crate::Ty;

/// A typed rejection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypeError {
    /// Stable id.
    pub id: &'static str,
    /// What went wrong.
    pub message: String,
    /// Where.
    pub span: Span,
    // True only when this refusal depends on an unresolved value.
    pub(crate) dependent: bool,
}

impl TypeError {
    /// A diagnostic that can be reported on its own.
    pub fn new(id: &'static str, message: String, span: Span) -> Self {
        Self {
            id,
            message,
            span,
            dependent: false,
        }
    }

    pub(crate) fn dependent_if(mut self, dependent: bool) -> Self {
        self.dependent = dependent;
        self
    }
}

impl std::fmt::Display for TypeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}] {}", self.span, self.id, self.message)
    }
}

/// At most this many refusals from one check: enough to repair a file in
/// one pass, few enough to read.
pub const MAX_REFUSALS: usize = 20;

pub(crate) fn err<T>(
    id: &'static str,
    message: impl Into<String>,
    span: Span,
) -> Result<T, TypeError> {
    Err(TypeError::new(id, message.into(), span))
}

pub(crate) fn err_for_type<T>(
    ty: &Ty,
    id: &'static str,
    message: impl Into<String>,
    span: Span,
) -> Result<T, TypeError> {
    err_dependent(matches!(ty, Ty::Unknown), id, message, span)
}

pub(crate) fn err_dependent<T>(
    dependent: bool,
    id: &'static str,
    message: impl Into<String>,
    span: Span,
) -> Result<T, TypeError> {
    Err(TypeError::new(id, message.into(), span).dependent_if(dependent))
}

/// Collect independent errors in discovery order. Keep a dependent
/// diagnostic only when there is no earlier error to explain it.
#[derive(Debug, Default)]
pub(crate) struct Sink {
    pub(crate) element: Option<crate::ElementCheck>,
    pub(crate) errors: Vec<TypeError>,
    pub(crate) holes: BTreeMap<Span, HoleInfo>,
    pub(crate) surfaces: Option<SurfaceArguments>,
}

impl Sink {
    pub(crate) fn push(&mut self, e: TypeError) {
        // The use checks' refusal of a missing prop or an unknown component
        // repeats expansion's at the same use.
        fn same(id: &'static str) -> &'static str {
            match id {
                "type-missing-prop" => "syntax-missing-prop",
                "type-unknown-component" => "syntax-unknown-component",
                id => id,
            }
        }
        let is_hole = e.id == "type-hole";
        if (!is_hole && self.errors.len() >= MAX_REFUSALS)
            || (!is_hole && !self.errors.is_empty() && e.dependent)
            || self
                .errors
                .iter()
                .any(|x| same(x.id) == same(e.id) && x.span == e.span)
        {
            return;
        }
        self.errors.push(e);
    }

    /// The type, or `?` once the refusal is recorded.
    pub(crate) fn keep(&mut self, result: Result<Ty, TypeError>) -> Ty {
        result.unwrap_or_else(|e| {
            self.push(e);
            Ty::Unknown
        })
    }

    pub(crate) fn keep_unit(&mut self, result: Result<(), TypeError>) {
        if let Err(e) = result {
            self.push(e);
        }
    }
}
