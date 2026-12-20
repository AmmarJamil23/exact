//! Check admission counts against the encoded table directory, decoded rows and VM instructions.
use exact_core_plan::Counts;
use exact_plan::{bytes::Reader, BindingKind, Plan, Stdlib};
use exact_schema::{NodeType, PropId, StyleId};
use serde_json::Value;

fn width(codec: &str) -> usize {
    match codec.split(':').next().unwrap() {
        "bool" | "u8" | "enum" => 1,
        "u16" => 2,
        "u32" | "i32" | "idx" | "opt" | "str" => 4,
        "f64" | "range" | "bytes" | "code" => 8,
        other => panic!("unknown row codec {other}"),
    }
}

pub fn check(p: &Plan, bytes: &[u8], usage: &Counts, schema: &Value) {
    let mut r = Reader::new(bytes);
    assert_eq!(r.bytes(4).unwrap(), exact_plan::MAGIC);
    assert_eq!(r.u32().unwrap(), exact_plan::FORMAT_VERSION);
    r.bytes(16).unwrap(); // format_digest + kernel_schema_digest
    r.str().unwrap(); // app_id
    let header_mask = r.u8().unwrap();
    let header_fields = schema["header"].as_array().unwrap();
    for (bit, field) in header_fields[1..].iter().enumerate() {
        if (header_mask & (1u8 << bit)) == 0 {
            continue;
        }
        if field["codec"] == "string" {
            r.str().unwrap();
        } else {
            r.u32().unwrap();
        }
    }
    if (header_mask & exact_plan::HEADER_EXT_FEATURES) != 0 {
        r.bytes(16).unwrap(); // req_tables: u128
        let opt_count = r.u8().unwrap() as usize;
        for _ in 0..opt_count {
            r.u8().unwrap();
            r.u64().unwrap();
        }
    }
    if (header_mask & exact_plan::HEADER_COMPILER_IDENTITY) != 0 {
        r.u64().unwrap();
    }
    let pool_mask = r.u8().unwrap();
    if (pool_mask & 1) != 0 {
        for _ in 0..r.u32().unwrap() {
            r.str().unwrap();
        }
    }
    if (pool_mask & 2) != 0 {
        let n = r.u32().unwrap() as usize;
        r.bytes(n).unwrap();
    }
    if (pool_mask & 4) != 0 {
        let n = r.u32().unwrap() as usize;
        r.bytes(n).unwrap();
    }
    let tables = schema["tables"].as_array().unwrap();
    let table_count = r.u8().unwrap() as usize;
    let mut decoded = Counts::new();
    let mut dir = Vec::with_capacity(table_count);
    for _ in 0..table_count {
        let entry = r.u32().unwrap();
        let id = (entry >> 24) as usize;
        let n = (entry & exact_plan::MAX_TABLE_ROWS) as usize;
        let name = tables[id]["name"].as_str().unwrap();
        assert!(decoded.insert(format!("table.{name}"), n).is_none());
        dir.push((id, n));
    }
    for (id, n) in dir {
        let row: usize = tables[id]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| width(f["codec"].as_str().unwrap()))
            .sum();
        r.bytes(n * row).unwrap();
    }
    assert!(r.is_empty());

    let mut count = |key| *decoded.entry(key).or_default() += 1;
    for row in p.nodes.iter() {
        let kind = NodeType::from_wire(row.node_type).unwrap();
        count(format!("node.{}", kind.name()));
    }
    for b in p.bindings.iter() {
        count(match b.kind {
            BindingKind::Prop => format!("prop.{}", PropId::from_wire(b.id).unwrap().name()),
            BindingKind::Style => {
                format!("style.{}", StyleId::from_bit(b.id.into()).unwrap().name())
            }
        });
    }
    p.each_code(&mut |c| {
        for instruction in exact_plan::bytecode::instructions(p.code(c)) {
            let i = instruction.unwrap();
            count(format!("opcode.{:?}", i.op));
            if i.op == exact_plan::Opcode::Call {
                let f = Stdlib::from_wire(i.args[0] as u8).unwrap();
                count(format!("stdlib.{}", f.name()));
            }
        }
    });

    let mut reported = usage.clone();
    reported.retain(|key, _| {
        matches!(
            key.split('.').next(),
            Some("table" | "node" | "prop" | "style" | "opcode" | "stdlib")
        )
    });

    // Playback and ownership flags classify rows already counted above.
    let rows = |key: &str| decoded.get(key).copied().unwrap_or(0);
    let mut flags = |key| reported.remove(key).unwrap_or(0);
    assert!(flags("node.Audio") + flags("node.UnsupportedVideo") <= rows("node.Video"));
    assert!(flags("prop.text.non-text-node") <= rows("prop.text"));
    assert!(flags("prop.imageSource.non-image-node") <= rows("prop.imageSource"));
    assert_eq!(reported, decoded);
}
