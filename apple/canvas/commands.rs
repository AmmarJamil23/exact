use exact_canvas::list::{self, Op, Record};

pub const REPLAY: &[Op] = {
    use Op::*;
    &[
        SetTransform,
        FillColor,
        StrokeColor,
        LineWidth,
        BeginPath,
        MoveTo,
        LineTo,
        QuadTo,
        CubicTo,
        ClosePath,
        Fill,
        Stroke,
        FillRect,
        StrokeRect,
        ClearRect,
    ]
};

#[inline]
fn is_replay(op: Op) -> bool {
    matches!(op as u32, 4 | 10 | 12 | 14 | 40..=45 | 50 | 51 | 53..=55)
}

fn validate_operands(op: Op, ops: [f64; 6], n: usize) -> Result<(), String> {
    use Op::*;
    let err = |why| Err(format!("UIKit Canvas refuses {}: {why}", op.name()));
    if !is_replay(op) {
        return err("record only supported Canvas 2D commands");
    }
    if !ops[..n].iter().all(|v| v.is_finite()) {
        return err("record finite operands");
    }
    match op {
        SetTransform => {
            let [a, b, c, d, x, y] = ops;
            let det = a * d - b * c;
            let inv = [d, -b, -c, a, c * y - d * x, b * x - a * y];
            if !det.is_finite() || !inv.iter().all(|v| (*v / det).is_finite()) {
                return err("record an invertible matrix");
            }
        }
        FillColor | StrokeColor
            if !ops[..3].iter().all(|v| (0.0..=255.0).contains(v))
                || !(0.0..=1.0).contains(&ops[3]) =>
        {
            return err("record an sRGB color with channels in 0–255 and alpha in 0–1");
        }
        LineWidth if ops[0] <= 0.0 => return err("record a positive line width"),
        Fill if !matches!(ops[0], 0.0 | 1.0) => {
            return err("record a nonzero or evenodd fill rule")
        }
        _ => {}
    }
    Ok(())
}

pub fn validate(record: &Record<'_>) -> Result<(), String> {
    let mut ops = [0.0; 6];
    let n = record.len().min(6);
    for (slot, val) in ops[..n].iter_mut().zip(record.operands()) {
        *slot = val;
    }
    validate_operands(record.op, ops, n)
}

pub fn records(bytes: &[u8]) -> Result<Vec<Record<'_>>, String> {
    if bytes.len() > list::SEAL_BYTES {
        return Err("UIKit Canvas list exceeds one recording; supply a sealed list".into());
    }
    list::records(bytes).map_err(|error| error.to_string())
}

fn for_each_validated(bytes: &[u8], mut f: impl FnMut(Op, [f64; 6])) -> Result<(), String> {
    let bad = |why: std::fmt::Arguments<'_>| Err(format!("malformed canvas list: {why}"));
    if bytes.len() > list::SEAL_BYTES {
        return Err("UIKit Canvas list exceeds one recording; supply a sealed list".into());
    }
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    if bytes.len() < list::HEADER {
        return bad(format_args!("shorter than its header"));
    } else if word(0) != list::MAGIC {
        return bad(format_args!("not a canvas list"));
    } else if word(4) != list::VERSION {
        let v = word(4);
        return bad(format_args!(
            "version {v}, this host reads {}",
            list::VERSION
        ));
    }
    let mut at = list::HEADER;
    while at < bytes.len() {
        if at + 8 > bytes.len() {
            return bad(format_args!("record at byte {at} is truncated"));
        }
        let (code, n) = (word(at), word(at + 4) as usize);
        let Some(op) = Op::from_code(code) else {
            return bad(format_args!("unknown opcode {code} at byte {at}"));
        };
        if op.arity().is_some_and(|k| k != n) {
            return bad(format_args!("{} with {n} operands at byte {at}", op.name()));
        }
        let end = at.saturating_add(8).saturating_add(n.saturating_mul(8));
        if end > bytes.len() {
            return bad(format_args!("{} at byte {at} is truncated", op.name()));
        }
        let mut ops = [0.0; 6];
        for (slot, chunk) in ops.iter_mut().zip(bytes[at + 8..end].chunks_exact(8)) {
            *slot = f64::from_le_bytes(chunk.try_into().unwrap());
        }
        validate_operands(op, ops, n.min(6))?;
        f(op, ops);
        at = end;
    }
    Ok(())
}

pub fn validate_list(bytes: &[u8]) -> Result<(), String> {
    for_each_validated(bytes, |_, _| {})
}

#[repr(C)]
pub struct Command {
    pub op: u32,
    pub operands: [f64; 6],
}

pub fn lower(bytes: &[Vec<u8>]) -> Result<Vec<Command>, String> {
    let mut commands = Vec::with_capacity(bytes.iter().map(|b| b.len() / 24).sum());
    for list in bytes {
        for_each_validated(list, |op, operands| {
            commands.push(Command {
                op: op as u32,
                operands,
            });
        })?;
    }
    Ok(commands)
}
