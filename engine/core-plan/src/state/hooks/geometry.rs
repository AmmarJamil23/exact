use super::*;
use exact_plan::Stdlib;

type Rect = [f64; 4];

#[derive(Default)]
pub(in crate::state) struct Geometry {
    pub(super) frames: BTreeMap<String, Rect>,
    /// Only boxes whose visible bounds differ from layout need an entry.
    pub(super) transformed: BTreeMap<String, Rect>,
    editor_revision: u64,
    selection: Option<Box<(String, [u32; 2], Rect)>>,
}

impl Geometry {
    fn observe(&mut self, revision: u64, range: Option<(String, [u32; 2], Rect)>) -> bool {
        if revision <= self.editor_revision {
            return false;
        }
        self.editor_revision = revision;
        self.selection = range.map(Box::new);
        true
    }

    pub(in crate::state) fn read(
        &self,
        op: Stdlib,
        args: &[Value],
        pc: usize,
    ) -> Result<Value, Trap> {
        let rect = match (op, args) {
            (Stdlib::Frame | Stdlib::Measure, [id]) => {
                let id = id.as_str().ok_or(Trap::TypeMismatch {
                    pc,
                    op: Opcode::Call,
                })?;
                let visible = matches!(op, Stdlib::Frame).then(|| self.transformed.get(id));
                visible.flatten().or_else(|| self.frames.get(id)).copied()
            }
            (Stdlib::RangeFrame, [id, Value::Number(a), Value::Number(b)]) => self
                .selection
                .as_deref()
                .and_then(|(owner, [start, end], rect)| {
                    (id.as_str()? == owner
                        && *a >= 0.
                        && *b >= 0.
                        && a.trunc() == f64::from(*start)
                        && b.trunc() == f64::from(*end))
                    .then_some(*rect)
                }),
            _ => {
                return Err(Trap::TypeMismatch {
                    pc,
                    op: Opcode::Call,
                })
            }
        };
        Ok(geometry_record(rect))
    }
}

pub fn geometry_record(rect: Option<Rect>) -> Value {
    let [x, y, w, h] = rect.unwrap_or_default();
    Value::record(vec![
        Value::Number(x),
        Value::Number(y),
        Value::Number(w),
        Value::Number(h),
        Value::Bool(false),
        Value::Bool(rect.is_none()),
    ])
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub fn observe_selection(
        &mut self,
        revision: u64,
        range: Option<(String, [u32; 2], Rect)>,
    ) -> bool {
        self.state
            .as_mut()
            .is_some_and(|state| state.geometry_frames.observe(revision, range))
    }

    pub fn forget_selection_frame(&mut self) {
        if let Some(state) = self.state.as_mut() {
            state.geometry_frames.selection = None;
        }
    }
}

#[cfg(test)]
mod tests;
