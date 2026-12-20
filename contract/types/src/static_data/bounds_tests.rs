use super::*;
use exact_plan::bytecode::MAX_VALUE_DEPTH;

fn boundary(
    shapes: &Shapes,
    value: Value,
    (nodes, text, depth): (u64, usize, u32),
    read: impl Fn(&mut DataEval<'_>) -> Result<Value, TypeError>,
) {
    let refinements = BTreeMap::new();
    let try_with = |n, t, d| {
        let mut eval = DataEval::new(shapes, &refinements, "example", Span::default());
        eval.remaining = (n - 1, t);
        eval.depth = MAX_VALUE_DEPTH - d;
        read(&mut eval).inspect(|_| assert_eq!(eval.remaining, (0, 0)))
    };
    assert_eq!(try_with(nodes, text, depth).unwrap(), value);
    for (n, t, d, id) in [
        (nodes - 1, text, depth, "data-too-large"),
        (nodes, text - 1, depth, "data-too-large"),
        (nodes, text, depth - 1, "data-too-deep"),
    ] {
        assert_eq!(try_with(n, t, d).unwrap_err().id, id);
    }
}

#[test]
fn refs_options_and_inactive_variants_fit_exact_vm_bounds() {
    let file = contract_syntax::parse(
        r#"type Note = { title: string?, pinned: bool? }
enum Inner = First(kind: enum<"éé", "next">) | Second
enum Answer = Ready(note: Note) | Later(inner: Inner)
data note: Note = Note(title=some("é"))
data notes: Note[] = [note, Note()]
"#,
    )
    .unwrap();
    let shapes = crate::check_declarations(&file, None).unwrap();
    let none = Value::Option(None);
    let note = Value::record(vec![Value::some(Value::str("é")), none.clone()]);
    let notes = Value::list(vec![note.clone(), Value::record(vec![none.clone(), none])]);
    let inline = file.data_decls()[1].inline_expr.as_ref().unwrap();
    let ty = &shapes.static_data["notes"].0;
    boundary(&shapes, notes.clone(), (7, 2, 3), |e| {
        e.eval(inline, ty, "")
    });
    let json = |s| {
        JsonParser::new(s, "example", Span::default())
            .parse_root()
            .unwrap()
    };
    let fields = json(r#"[{"title":"é"}, {}]"#);
    boundary(&shapes, notes, (7, 2, 3), |e| e.validate(&fields, ty, ""));

    let answer = Value::record(vec![
        Value::str("Ready"),
        note,
        Value::record(vec![Value::str("First"), Value::str("éé")]),
    ]);
    let fields = json(r#"{"$":"Ready","note":{"title":"é"}}"#);
    let ty = Ty::TaggedEnum("Answer".into());
    boundary(&shapes, answer, (8, 16, 3), |e| {
        e.validate(&fields, &ty, "")
    });
}

#[test]
fn unary_constants_do_not_deepen_the_value() {
    let file = contract_syntax::parse(
        "data count: number = 3\ndata ok: bool = true\ndata n: number = -count\ndata b: bool = !ok\n",
    )
    .unwrap();
    let shapes = crate::check_declarations(&file, None).unwrap();
    let refinements = BTreeMap::new();
    let mut eval = DataEval::new(&shapes, &refinements, "example", Span::default());
    eval.depth = exact_plan::bytecode::MAX_VALUE_DEPTH;
    eval.remaining = (0, 0);
    for (i, ty, expected) in [
        (2, Ty::Number, Value::Number(-3.0)),
        (3, Ty::Bool, Value::Bool(false)),
    ] {
        let expr = file.data_decls()[i].inline_expr.as_ref().unwrap();
        assert_eq!(eval.eval(expr, &ty, "").unwrap(), expected);
    }
}
