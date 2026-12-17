//! The plan validates the message grammar and sorts each table before execution.
use crate::Trap;
use alloc::collections::BTreeMap;
use exact_plan::{strings, Opcode, Plan, Value};

pub(super) fn text(
    plan: &Plan,
    locale: &str,
    key: &str,
    pairs: &[Value],
    pc: usize,
) -> Result<Value, Trap> {
    let mismatch = || Trap::TypeMismatch {
        pc,
        op: Opcode::Call,
    };
    let message = plan.localized(locale, key).ok_or_else(mismatch)?;
    let mut values = BTreeMap::new();
    for pair in pairs.chunks(2) {
        let [name, value] = pair else {
            return Err(mismatch());
        };
        let name = name.as_str().ok_or_else(mismatch)?;
        let value = value.as_str().ok_or_else(mismatch)?;
        if values.insert(name, value).is_some() {
            return Err(mismatch());
        }
    }
    let filled = strings::fill(
        message,
        |name| values.get(name).copied(),
        strings::MAX_STRING,
    )
    .ok_or(Trap::StringTooLong { pc })?;
    Ok(Value::str(&filled))
}
