//! Synchronous host surface sample for `exactSurface("terminal")` (LLP 1211 D6).
//!
//! Linked only via `exact_core_link::terminal()` so mobile and web builds pay zero bytes
//! for terminal surface projection (P9).

use super::{Plan, TypeKind, TypesId, Value};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

/// Host-supplied terminal surface snapshot observed synchronously by
/// `resource terminal = exactSurface("terminal") as shape Terminal`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sample {
    pub mode: String,
    pub images: String,
    pub colors: u8,
    pub log: u64,
    pub printed: String,
    pub seq: u64,
}

impl Default for Sample {
    fn default() -> Self {
        Self {
            mode: "fullscreen".into(),
            images: "blocks".into(),
            colors: 24,
            log: 0,
            printed: String::new(),
            seq: 0,
        }
    }
}

pub type Project = fn(&Plan, TypesId, &Sample) -> Option<Value>;

pub(super) struct Samples {
    pub rows: Vec<usize>,
    pub sample: Sample,
    pub project: Project,
}

pub fn project(plan: &Plan, ty: TypesId, sample: &Sample) -> Option<Value> {
    let record = plan.type_(ty);
    if record.kind != TypeKind::Record {
        return None;
    }
    super::viewport::collect_record::<6>(record.fields, |index| {
        let field = plan.field(index);
        let value = match plan.str(field.name) {
            "mode" => Value::str(&sample.mode),
            "images" => Value::str(&sample.images),
            "colors" => Value::Number(f64::from(sample.colors)),
            "log" => Value::Number(sample.log as f64),
            "printed" => Value::str(&sample.printed),
            "seq" => Value::Number(sample.seq as f64),
            _ => return None,
        };
        value.conforms(plan, field.ty).then_some(value)
    })
}
