//! Bit-exact parity tests for SDUI JSONL compilation, streaming expression
//! parsing, and single-encode skeleton sealing.

use exact_engine_wire::DecodeBudget;
use exact_sdui_server::{parse_formula, JsonlCompiler, ParseCtx};
use exact_sdui_wire::{
    compute_skeleton_id, decode_x3wd, try_encode_frame, Frame, Profile, ScalarValue, StaticTable,
    MAX_TABLE_ROWS_TOTAL,
};
use std::collections::BTreeMap;

#[test]
fn sealed_skeleton_bytes_match_full_reencode_byte_for_byte() {
    let doc = r#"
{"op":"init","id":"calc","title":"Loan Calculator"}
{"op":"cell","id":"principal","kind":"number","value":250000}
{"op":"cell","id":"rate","kind":"number","value":0.055}
{"op":"cell","id":"years","kind":"number","value":15}
{"op":"table","id":"tiers","cols":["label","min"]}
{"op":"row","table":"tiers","vals":["Standard",0]}
{"op":"row","table":"tiers","vals":["Jumbo",750000]}
{"op":"calc","id":"monthly","expr":"principal * (rate / 12) / (1 - pow(1 + rate / 12, -years * 12))"}
{"op":"calc","id":"tier","expr":"principal >= tiers[1].min ? tiers[1].label : tiers[0].label"}
{"op":"series","id":"balance","var":"m","from":1,"to":"years","max":60,"x":"m","y":"principal * (1 - m / years)"}
{"op":"node","id":"root","parent":"","kind":"column","gap":"md","style":{"surface":"card","padding":"md"}}
{"op":"node","id":"hdr","parent":"root","kind":"kpi","label":"Monthly ({tier})","ref":"monthly","fmt":"USD"}
{"op":"node","id":"ch","parent":"root","kind":"chart","mark":"line","series":"balance"}
{"op":"done"}
"#;
    let (frames, degraded) = JsonlCompiler::compile_document(doc).unwrap();
    assert_eq!(degraded, 0);
    let skel_bytes = &frames[frames.len() - 2].bytes;
    let done_bytes = &frames[frames.len() - 1].bytes;

    let mut budget = DecodeBudget::sandboxed_widget().track();
    let decoded = decode_x3wd(skel_bytes, &mut budget).unwrap();
    let Frame::Skeleton {
        skeleton_id,
        version,
        cells,
        tables,
        calcs,
        series,
        nodes,
        style_ir,
    } = decoded
    else {
        panic!("expected Frame::Skeleton");
    };

    // Re-encode provisional (skeleton_id = 0) and sealed frames from scratch to prove bit-exact parity.
    let provisional_bytes = try_encode_frame(
        Profile::Sandboxed,
        &Frame::Skeleton {
            skeleton_id: 0,
            version,
            cells: cells.clone(),
            tables: tables.clone(),
            calcs: calcs.clone(),
            series: series.clone(),
            nodes: nodes.clone(),
            style_ir: style_ir.clone(),
        },
    )
    .unwrap();
    let expected_id = compute_skeleton_id(&provisional_bytes);
    assert_eq!(skeleton_id, expected_id);

    let reference_sealed = try_encode_frame(
        Profile::Sandboxed,
        &Frame::Skeleton {
            skeleton_id: expected_id,
            version,
            cells,
            tables,
            calcs,
            series,
            nodes,
            style_ir,
        },
    )
    .unwrap();
    assert_eq!(skel_bytes, &reference_sealed);

    let mut done_budget = DecodeBudget::sandboxed_widget().track();
    assert_eq!(
        decode_x3wd(done_bytes, &mut done_budget).unwrap(),
        Frame::Done {
            skeleton_id: expected_id
        }
    );
}

#[test]
fn streaming_expr_parser_and_row_limit_edge_cases() {
    let mut cells = BTreeMap::new();
    cells.insert("a".into(), 0);
    cells.insert("b".into(), 1);
    let calcs = BTreeMap::new();
    let tables = vec![StaticTable {
        name: "t".into(),
        cols: vec!["name".into()],
        rows: vec![vec![ScalarValue::Str("alpha".into())]],
    }];
    let ctx = ParseCtx {
        cells: &cells,
        calcs: &calcs,
        tables: &tables,
        loop_var: Some("i"),
    };

    assert!(parse_formula(
        r#"a + b * 2 == 10 and not false ? fmt(i, "USD") : "hi\n\t\\é""#,
        &ctx
    )
    .is_ok());
    assert!(parse_formula(r#"count(t, name == "alpha") + 1"#, &ctx).is_ok());
    assert!(parse_formula(r#"t[0].name"#, &ctx).is_ok());
    assert!(parse_formula(r#""unterminated"#, &ctx).is_err());
    assert!(parse_formula("1 + @", &ctx).is_err());
    assert!(parse_formula("1 2", &ctx).is_err());

    // Running row counter enforces MAX_TABLE_ROWS_TOTAL accurately.
    let mut c = JsonlCompiler::new();
    c.feed_line_checked(r#"{"op":"init","id":"w","title":"Rows"}"#)
        .unwrap();
    c.feed_line_checked(r#"{"op":"table","id":"t","cols":["x"]}"#)
        .unwrap();
    for i in 0..MAX_TABLE_ROWS_TOTAL {
        c.feed_line_checked(&format!(r#"{{"op":"row","table":"t","vals":[{i}]}}"#))
            .unwrap();
    }
    let err = c
        .feed_line_checked(r#"{"op":"row","table":"t","vals":[999]}"#)
        .unwrap_err();
    assert_eq!(err.code, "BUDGET_EXCEEDED");
}
