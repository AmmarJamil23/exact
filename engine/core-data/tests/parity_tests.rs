use exact_core::CoreSession;
use exact_core_data::kept::{self, KeptImage, KEPT_ENTRY_BYTES};
use exact_core_data::{
    paginated, stand_in_fits, Demand, FetchLink, HttpRequest, Question, Target, TicketState,
};
use exact_core_eval::{ResourcePart, Scope, Step, Trap};
use exact_plan::asm::Asm;
use exact_plan::builder::PlanBuilder;
use exact_plan::{FetchesRow, Plan, SlotsId, TypeKind, TypesId, Value};
use std::collections::BTreeMap;
use std::num::NonZeroU32;

struct TestScope {
    slots: Vec<Value>,
}

impl Scope for TestScope {
    fn slot(&mut self, id: SlotsId, _pc: usize) -> Result<Value, Trap> {
        Ok(self.slots[id.0 as usize].clone())
    }
    fn executable(&self, _id: u32) -> Option<std::rc::Rc<[Step]>> {
        None
    }
    fn cut(&self, _region: Option<u32>) -> Option<u16> {
        None
    }
}

fn reference_type_print(
    plan: &Plan,
    ty: TypesId,
    places: &mut [u32],
    out: &mut Vec<Value>,
) -> Option<()> {
    let place = places.get_mut(ty.0 as usize)?;
    if *place != 0 {
        out.push(Value::Number(-f64::from(*place)));
        return Some(());
    }
    *place = out.len() as u32 + 1;
    let row = plan.type_(ty);
    out.push(Value::Number(row.kind as u8 as f64));
    out.push(Value::str(plan.str(row.name)));
    let maximum = plan.list_maximum(ty).map_or(0, |m| m.get());
    out.push(Value::Number(f64::from(maximum)));
    out.push(Value::Bool(row.elem.is_some()));
    if let Some(elem) = row.elem {
        reference_type_print(plan, elem, places, out)?;
    }
    out.push(Value::Number(row.fields.len as f64));
    for f in row.fields.iter() {
        let f = plan.field(f);
        out.push(Value::str(plan.str(f.name)));
        reference_type_print(plan, f.ty, places, out)?;
    }
    Some(())
}

fn reference_request_key_scoped(
    plan: &Plan,
    i: usize,
    args: &[Value],
    account_key: Option<&str>,
) -> Option<[u8; 32]> {
    if kept::fetch_uses_secret(plan, i) && account_key.is_none_or(str::is_empty) {
        return None;
    }
    let row = plan.resources.get(i)?;
    let fetch = plan.fetch_named(plan.str(row.source))?;
    let text = |s| Value::str(plan.str(s));
    let mut places = vec![0u32; plan.types.len()];
    let mut types = Vec::new();
    for p in plan.sources[fetch.source.0 as usize].params.iter() {
        reference_type_print(
            plan,
            plan.source_params[p.0 as usize].ty,
            &mut places,
            &mut types,
        )?;
    }
    reference_type_print(plan, row.ty, &mut places, &mut types)?;
    let pairs = |range| {
        Value::list(
            plan.fetch_parts(range)
                .flat_map(|(n, v)| [Value::str(n), Value::str(v)])
                .collect(),
        )
    };
    let mut items = vec![
        text(row.source),
        text(fetch.method),
        text(fetch.url),
        text(fetch.origin),
        pairs(fetch.params),
        pairs(fetch.headers),
        text(fetch.body),
        text(fetch.document),
        text(fetch.pointer),
        Value::list(types),
        Value::list(args.to_vec()),
    ];
    if let Some(account) = account_key.filter(|k| !k.is_empty()) {
        items.push(Value::str(account));
    }
    let declaration = Value::list(items);
    let mut w = exact_plan::bytes::Writer::default();
    declaration.encode(&mut w);
    Some(exact_core::sha256(&w.into_vec()))
}

#[test]
fn kept_request_key_and_image_roundtrip_match_reference() {
    let mut b = PlanBuilder::new(0, 0);
    let num_ty = b.primitive(TypeKind::Number);
    let str_ty = b.primitive(TypeKind::String);
    let bool_ty = b.primitive(TypeKind::Bool);
    let opt_str_ty = b.option(str_ty);
    let leaf_ty = b.record("Leaf", &[("id", str_ty), ("score", num_ty)]);
    // Shared `leaf_ty` referenced twice inside `node_ty` exercises type backreferences.
    let list_ty = b.list_with_maximum(leaf_ty, NonZeroU32::new(32));
    let node_ty = b.record(
        "Node",
        &[
            ("primary", leaf_ty),
            ("fallback", leaf_ty),
            ("items", list_ty),
            ("flag", bool_ty),
            ("note", opt_str_ty),
        ],
    );
    let init_s = b.constant(&Value::str("k"));
    let init_n = b.constant(&Value::Number(1.0));
    let s_slot = b.slot("s", str_ty, init_s);
    let n_slot = b.slot("n", num_ty, init_n);
    let mut ls = Asm::new();
    ls.load_slot(s_slot);
    let s_expr = b.code(ls);
    let mut ln = Asm::new();
    ln.load_slot(n_slot);
    let n_expr = b.code(ln);

    let pub_src = b.source("pub_src", &[str_ty, num_ty, leaf_ty], node_ty);
    b.fetch(
        pub_src,
        "POST",
        "https://api.example.com/v1/query",
        "https://api.example.com",
        &["k", "n", "leaf"],
        &[("accept", "application/json"), ("x-ver", "2")],
        "graphql",
        "query Q { node { id } }",
        "/data/node",
    );
    let pub_res = b.resource(
        "pub_res",
        "pub_src",
        &[s_expr, n_expr, s_expr],
        node_ty,
        None,
    );
    b.set_resource_keep(pub_res);

    let sec_src = b.source("sec_src", &[str_ty], leaf_ty);
    b.fetch(
        sec_src,
        "GET",
        "https://api.example.com/v1/private",
        "https://api.example.com",
        &["k"],
        &[("authorization", "Bearer {secret:token}")],
        "none",
        "",
        "",
    );
    let sec_res = b.resource("sec_res", "sec_src", &[s_expr], leaf_ty, None);
    b.set_resource_keep(sec_res);

    let plan = b.finish().expect("valid plan");
    let leaf = Value::record(vec![Value::str("l1"), Value::Number(42.5)]);
    let args_pub = [Value::str("alpha"), Value::Number(7.0), leaf.clone()];
    let args_sec = [Value::str("beta")];

    for acct in [None, Some(""), Some("acct-123"), Some("acct-456")] {
        assert_eq!(
            kept::request_key_scoped(&plan, pub_res.0 as usize, &args_pub, acct),
            reference_request_key_scoped(&plan, pub_res.0 as usize, &args_pub, acct),
            "pub_res request_key mismatch for acct={acct:?}"
        );
        assert_eq!(
            kept::request_key_scoped(&plan, sec_res.0 as usize, &args_sec, acct),
            reference_request_key_scoped(&plan, sec_res.0 as usize, &args_sec, acct),
            "sec_res request_key mismatch for acct={acct:?}"
        );
    }

    // Secret-bearing resource fails closed without non-empty account_key.
    assert!(kept::request_key(&plan, sec_res.0 as usize, &args_sec).is_none());
    assert!(kept::request_key_scoped(&plan, sec_res.0 as usize, &args_sec, Some("")).is_none());

    // Roundtrip encode/decode + dedup + exact KEPT_ENTRY_BYTES boundary check.
    let node_val = Value::record(vec![
        leaf.clone(),
        leaf.clone(),
        Value::list(vec![leaf.clone()]),
        Value::Bool(true),
        Value::some(Value::str("hello")),
    ]);
    let pub_key = kept::request_key(&plan, pub_res.0 as usize, &args_pub).unwrap();
    let mut img = KeptImage::default();
    assert!(img.record_with_validators(
        &plan,
        pub_res.0 as usize,
        pub_key,
        node_val.clone(),
        Some("\"etag-1\"".into()),
        Some("Wed, 21 Oct 2026 07:28:00 GMT".into()),
    ));
    // Identical re-record returns false.
    assert!(!img.record_with_validators(
        &plan,
        pub_res.0 as usize,
        pub_key,
        node_val.clone(),
        Some(" \"etag-1\" ".into()),
        Some("Wed, 21 Oct 2026 07:28:00 GMT".into()),
    ));
    let encoded = img.encode();
    let decoded = KeptImage::decode(&plan, &encoded).expect("valid decode");
    assert_eq!(decoded, img);
    assert_eq!(
        decoded.match_resource(&plan, pub_res.0 as usize, &args_pub),
        Some(node_val)
    );
    assert!(decoded
        .entry_by_key(&plan, pub_res.0 as usize, pub_key)
        .is_some());

    // Exact boundary check: Value::str(s) encodes as 5 + s.len() bytes; leaf record adds 5 + 9 bytes.
    let overhead = Value::record(vec![Value::str(""), Value::Number(0.0)])
        .to_bytes()
        .len();
    let exact_fit = Value::record(vec![
        Value::str(&"x".repeat(KEPT_ENTRY_BYTES - overhead)),
        Value::Number(1.0),
    ]);
    assert_eq!(exact_fit.to_bytes().len(), KEPT_ENTRY_BYTES);
    let one_over = Value::record(vec![
        Value::str(&"x".repeat(KEPT_ENTRY_BYTES - overhead + 1)),
        Value::Number(1.0),
    ]);
    assert_eq!(one_over.to_bytes().len(), KEPT_ENTRY_BYTES + 1);

    let sec_key =
        kept::request_key_scoped(&plan, sec_res.0 as usize, &args_sec, Some("u1")).unwrap();
    let mut scoped = KeptImage::for_account("u1".into());
    assert!(!scoped.record(&plan, sec_res.0 as usize, sec_key, one_over));
    assert!(scoped.record(&plan, sec_res.0 as usize, sec_key, exact_fit.clone()));
    let scoped_bytes = scoped.encode();
    assert!(KeptImage::decode(&plan, &scoped_bytes).is_none());
    assert!(KeptImage::decode_for_account(&plan, &scoped_bytes, Some("u2")).is_none());
    let decoded_scoped =
        KeptImage::decode_for_account(&plan, &scoped_bytes, Some("u1")).expect("scoped decode");
    assert_eq!(
        decoded_scoped.match_resource(&plan, sec_res.0 as usize, &args_sec),
        Some(exact_fit)
    );
}

fn mock_http_link() -> FetchLink {
    FetchLink {
        request: |plan: &Plan, row: &FetchesRow, args: &[Value], _seal: Option<&str>| {
            let mut url = plan.str(row.url).to_string();
            for (i, a) in args.iter().enumerate() {
                url.push(if i == 0 { '?' } else { '&' });
                url.push_str(&format!("a{i}={a:?}"));
            }
            Ok(HttpRequest {
                method: plan.str(row.method).to_string(),
                url,
                headers: vec![],
                body: vec![],
            })
        },
        page: None,
        reply: |_plan, _row, _ty, _body, _held| Some(Value::Number(1.0)),
        failure: None,
    }
}

#[test]
fn member_family_same_order_targeted_switch_divergence_and_land_parity() {
    let mut b = PlanBuilder::new(0, 0);
    let num_ty = b.primitive(TypeKind::Number);
    let str_ty = b.primitive(TypeKind::String);
    let bool_ty = b.primitive(TypeKind::Bool);
    let entry_ty = b.record(
        "Entry",
        &[
            ("k", str_ty),
            ("rev", num_ty),
            ("knum", num_ty),
            ("kbool", bool_ty),
        ],
    );
    let list_ty = b.list(entry_ty);
    let out_list_ty = b.list(num_ty);
    let init_list = b.constant(&Value::list(vec![]));
    let init_tag = b.constant(&Value::str("v0"));
    let list_slot = b.slot("entries", list_ty, init_list);
    let tag_slot = b.slot("tag", str_ty, init_tag);

    let mut load_list = Asm::new();
    load_list.load_slot(list_slot);
    let list_expr = b.code(load_list);
    let mut key_str = Asm::new();
    key_str.load_param(0).field(0);
    let key_str_expr = b.code(key_str);
    let mut key_num = Asm::new();
    key_num.load_param(0).field(2);
    let key_num_expr = b.code(key_num);
    let mut arg_rev = Asm::new();
    arg_rev.load_param(0).field(1);
    let arg_rev_expr = b.code(arg_rev);
    let mut arg_tag = Asm::new();
    arg_tag.load_slot(tag_slot);
    let arg_tag_expr = b.code(arg_tag);

    // Family 0: string keys (short <= 14B, exact 14B, long > 14B), 2 args
    let src0 = b.source("m_str", &[num_ty, str_ty], num_ty);
    b.fetch(
        src0,
        "GET",
        "https://api.example.com/m",
        "https://api.example.com",
        &["rev", "tag"],
        &[],
        "none",
        "",
        "",
    );
    let fam0 = b.resource(
        "fam_str",
        "m_str",
        &[arg_rev_expr, arg_tag_expr],
        out_list_ty,
        None,
    );
    b.set_resource_each(fam0, list_expr, key_str_expr);

    // Family 1: numeric keys exercising -0.0 == +0.0 collapsing
    b.source("m_num", &[num_ty], num_ty);
    let fam1 = b.resource("fam_num", "m_num", &[arg_rev_expr], out_list_ty, None);
    b.set_resource_each(fam1, list_expr, key_num_expr);

    let plan = b.finish().expect("valid plan");
    let mut book = paginated(true, true, true)(
        &plan,
        exact_core_eval::lower,
        Some(mock_http_link()),
        vec![],
        &[],
        None,
        None,
        None,
    )
    .expect("lower");
    let mut core = CoreSession::new(256);

    let entry = |k: &str, rev: f64, kn: f64| {
        Value::record(vec![
            Value::str(k),
            Value::Number(rev),
            Value::Number(kn),
            Value::Bool(true),
        ])
    };
    let k_short = "k0";
    let k_14 = "exact_14_chars"; // 14 bytes
    let k_15 = "exact_15_chars!"; // 15 bytes -> Long
    assert_eq!(k_14.len(), 14);
    assert_eq!(k_15.len(), 15);

    // Turn 1: initial population including duplicate key (k_14 repeated) and -0.0 / +0.0 numeric keys.
    let mut scope = TestScope {
        slots: vec![
            Value::list(vec![
                entry(k_short, 1.0, 0.0),
                entry(k_14, 1.0, -0.0),
                entry(k_15, 1.0, 2.5),
                entry(k_14, 99.0, 0.0), // duplicate of k_14 (ignored for ask, shares value)
            ]),
            Value::str("v0"),
        ],
    };
    let q0 = book
        .ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None,
        )
        .unwrap()
        .expect("initial fam0");
    let q1 = book
        .ask(
            1,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None,
        )
        .unwrap()
        .expect("initial fam1");
    assert!(q0.pending() && q1.pending());
    let mut qs = BTreeMap::new();
    qs.insert(0, q0);
    qs.insert(1, q1);
    let prep = core
        .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
        .unwrap();
    book.install(prep, 1.0);
    let http0 = book.take_http();
    let calls1 = book.take_calls();
    // 3 unique string keys (k_short, k_14, k_15); 2 unique numeric keys (+0.0/-0.0 collapsed + 2.5).
    assert_eq!(http0.len(), 3);
    assert_eq!(calls1.len(), 2);

    // Turn 2: settle member 0 and member 1 of fam0 (leave member 2 in-flight).
    let mut qs = BTreeMap::new();
    for (idx, issued) in http0.iter().take(2).enumerate() {
        let Target::Member { family, id } = book.target(issued.capability).unwrap() else {
            panic!("expected member");
        };
        let prior = qs.remove(&family);
        let q = book.member_answer(
            family,
            id,
            Ok(Value::Number((idx as f64 + 1.0) * 10.0)),
            prior,
        );
        qs.insert(family, q);
        book.spent(issued.capability, None, Ok(()));
    }
    // Check simultaneous Land + unchanged re-ask returns None (keeps Land).
    let reask = book
        .ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            qs.get(&0),
            None,
        )
        .unwrap();
    assert!(reask.is_none());
    let prep = core
        .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
        .unwrap();
    book.install(prep, 2.0);
    assert_eq!(
        book.aggregate(0, None),
        Some(&Value::list(vec![
            Value::Number(10.0),
            Value::Number(20.0),
            Value::Number(0.0),
            Value::Number(20.0), // duplicate position shares id=1's value
        ]))
    );

    // Turn 3: no-op re-ask returns None on both families.
    assert!(book
        .ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None
        )
        .unwrap()
        .is_none());
    assert!(book
        .ask(
            1,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None
        )
        .unwrap()
        .is_none());

    // Turn 4: targeted 1-of-N argument switch (same_order stays true!).
    // Change ONLY k_14's rev from 1.0 -> 2.0; k_short stays settled, k_15 stays in-flight!
    scope.slots[0] = Value::list(vec![
        entry(k_short, 1.0, 0.0),
        entry(k_14, 2.0, -0.0),
        entry(k_15, 1.0, 2.5),
        entry(k_14, 99.0, 0.0),
    ]);
    let q0 = book
        .ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None,
        )
        .unwrap()
        .expect("targeted edit");
    assert!(q0.pending());
    assert!(!q0.list_changed());
    let mut qs = BTreeMap::new();
    qs.insert(0, q0);
    let prep = core
        .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
        .unwrap();
    book.install(prep, 3.0);
    let issued_t4 = book.take_http();
    let cancelled_t4 = book.take_cancelled();
    assert_eq!(issued_t4.len(), 1);
    assert_eq!(cancelled_t4.len(), 0);
    // Member 2 (k_15) is still live!
    assert!(matches!(book.state(http0[2].capability), TicketState::Live));

    // Turn 5: mid-loop divergence! Index 0 changes argument (rev 1.0 -> 3.0) while still matching
    // same_order, then index 1 changes key (drops k_14 and k_15, adds k_new)!
    // Verifies BOTH index 0's argument edit AND deterministic cancellation of dropped active tickets.
    scope.slots[0] = Value::list(vec![entry(k_short, 3.0, 0.0), entry("k_new", 1.0, 5.0)]);
    let q0 = book
        .ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None,
        )
        .unwrap()
        .expect("mid-loop divergence edit");
    assert!(q0.list_changed());
    let mut qs = BTreeMap::new();
    qs.insert(0, q0);
    let prep = core
        .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
        .unwrap();
    book.install(prep, 4.0);
    let issued_t5 = book.take_http();
    let cancelled_t5 = book.take_cancelled();
    // Both k_short (rev changed) and k_new (added) issued!
    assert_eq!(issued_t5.len(), 2);
    // Both dropped active tickets (id=1 from T4 and id=2 from T1) cancelled!
    let mut expected_cancelled = vec![
        http0[2].capability.ticket(),
        issued_t4[0].capability.ticket(),
    ];
    expected_cancelled.sort_unstable();
    assert_eq!(cancelled_t5, expected_cancelled);
    assert!(matches!(
        book.state(http0[2].capability),
        TicketState::Cancelled
    ));
    assert!(matches!(
        book.state(issued_t4[0].capability),
        TicketState::Cancelled
    ));
    // First hole is id=1 (k_14 was dropped in T5, Wait: id=1 was NOT free at T5 start, so k_new took id=3;
    // then k_14 (id=1) and k_15 (id=2) were dropped at T5 end; next turn reuses id=1 first!).
    scope.slots[0] = Value::list(vec![
        entry(k_short, 3.0, 0.0),
        entry("k_new", 1.0, 5.0),
        entry("k_reuse_hole", 1.0, 6.0),
    ]);
    let q0 = book
        .ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None,
        )
        .unwrap()
        .expect("hole reuse edit");
    let mut qs = BTreeMap::new();
    qs.insert(0, q0);
    let prep = core
        .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
        .unwrap();
    book.install(prep, 5.0);
    let issued_t6 = book.take_http();
    assert_eq!(issued_t6.len(), 1);
    assert_eq!(
        book.target(issued_t6[0].capability),
        Some(Target::Member { family: 0, id: 1 })
    );
}

#[test]
fn page_projection_reads_flattened_views_without_materializing_aggregate() {
    let mut b = PlanBuilder::new(0, 0);
    let num_ty = b.primitive(TypeKind::Number);
    let opt_num_ty = b.option(num_ty);
    let items_ty = b.list(num_ty);
    let page_ty = b.record("Page", &[("items", items_ty), ("next", opt_num_ty)]);
    let pages_ty = b.list_with_maximum(page_ty, NonZeroU32::new(16));
    let init_k = b.constant(&Value::Number(1.0));
    let k_slot = b.slot("qkey", num_ty, init_k);

    let mut q_asm = Asm::new();
    q_asm.load_slot(k_slot).list(1);
    let q_expr = b.code(q_asm);
    let mut arg0 = Asm::new();
    arg0.load_slot(k_slot);
    let arg0_expr = b.code(arg0);
    let mut arg1 = Asm::new();
    arg1.load_param(0);
    let arg1_expr = b.code(arg1);
    let mut next_asm = Asm::new();
    next_asm.load_param(0).field(1);
    let next_expr = b.code(next_asm);

    let mut res_ids = Vec::new();
    let mut derive_ids = Vec::new();
    for p in 0..2 {
        let src_name = format!("feed_src_{p}");
        b.source(&src_name, &[num_ty, opt_num_ty], page_ty);
        let res = b.resource(
            &format!("feed_{p}"),
            &src_name,
            &[arg0_expr, arg1_expr],
            pages_ty,
            None,
        );
        b.resource_pages(res, num_ty, q_expr, next_expr, 16);
        let mut body = Asm::new();
        let end = body.label();
        body.load_resource(res)
            .each_item(exact_plan::Opcode::Map, end)
            .load_local(0)
            .field(0);
        body.place(end).call(exact_plan::Stdlib::Flat);
        let body_code = b.code(body);
        let d = b.derive(&format!("flat_{p}"), items_ty, body_code);
        res_ids.push(res.0 as usize);
        derive_ids.push(d.0 as usize);
    }

    let plan = b.finish().expect("valid page plan");
    let mut book = paginated(true, true, true)(
        &plan,
        exact_core_eval::lower,
        None,
        vec![],
        &[],
        None,
        None,
        None,
    )
    .expect("lower");
    let mut core = CoreSession::new(64);
    let mut scope = TestScope {
        slots: vec![Value::Number(1.0)],
    };

    // Land 3 pages on resource 1 (testing multi-resource pre-grouped Cache too).
    let r = res_ids[1];
    let d = derive_ids[1];
    let cell = book.cell(r, ResourcePart::Value);
    let mut expected = Vec::new();
    for page_idx in 0..3 {
        let demand = if page_idx == 0 {
            Demand::Observe
        } else {
            Demand::More
        };
        let q = book
            .ask(
                r,
                &plan,
                exact_core_eval::run,
                &mut scope,
                demand,
                None,
                None,
            )
            .unwrap()
            .expect("page ask");
        let mut qs = BTreeMap::new();
        qs.insert(r, q);
        let prep = core
            .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
            .unwrap();
        book.install(prep, page_idx as f64);
        let calls = book.take_calls();
        assert_eq!(calls.len(), 1);
        let cap = calls[0].capability;

        let items = vec![
            Value::Number((page_idx * 10 + 1) as f64),
            Value::Number((page_idx * 10 + 2) as f64),
        ];
        expected.extend(items.iter().cloned());
        let next = if page_idx < 2 {
            Value::some(Value::Number((page_idx + 1) as f64))
        } else {
            Value::NONE
        };
        let page_val = Value::record(vec![Value::list(items), next]);
        let ans_q = book
            .page_answer(r, &plan, exact_core_eval::run, &mut scope, Ok(page_val))
            .unwrap();
        let mut qs = BTreeMap::new();
        qs.insert(r, ans_q);
        // Draft projection read BEFORE install must match expected AND not materialize aggregate!
        assert_eq!(
            book.projected(cell, d, Some(&qs)),
            Some(Value::list(expected.clone()))
        );
        book.spent(cap, None, Ok(()));
        let prep = core
            .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
            .unwrap();
        book.install(prep, (page_idx + 10) as f64);
        // Committed projection read AFTER install matches expected AND never materializes aggregate!
        assert_eq!(
            book.projected(cell, d, None),
            Some(Value::list(expected.clone()))
        );
        #[cfg(debug_assertions)]
        assert_eq!(book.page_materialized(r), Some(false));
    }

    // Query key change resets chunks (Delta::Clear) and projection immediately reflects empty list.
    scope.slots[0] = Value::Number(2.0);
    let reset_q = book
        .ask(
            r,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None,
        )
        .unwrap()
        .expect("reset ask");
    let mut qs = BTreeMap::new();
    qs.insert(r, reset_q);
    assert_eq!(
        book.projected(cell, d, Some(&qs)),
        Some(Value::list(vec![]))
    );
    let prep = core
        .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
        .unwrap();
    book.install(prep, 20.0);
    assert_eq!(book.projected(cell, d, None), Some(Value::list(vec![])));
    #[cfg(debug_assertions)]
    assert_eq!(book.page_materialized(r), Some(false));
}

#[test]
fn retired_bitset_spans_multiple_words_and_scalar_args_zero_to_six() {
    let mut b = PlanBuilder::new(0, 0);
    let num_ty = b.primitive(TypeKind::Number);
    let init_0 = b.constant(&Value::Number(0.0));
    let slot = b.slot("x", num_ty, init_0);
    let mut load_x = Asm::new();
    load_x.load_slot(slot);
    let x_expr = b.code(load_x);

    // 7 scalar resources with 0..=6 args (covers every stack arm 0..=4 and heap path 5, 6).
    for arity in 0..=6 {
        let params = vec![num_ty; arity];
        let args = vec![x_expr; arity];
        let src_name = format!("s_{arity}");
        b.source(&src_name, &params, num_ty);
        b.resource(&format!("r_{arity}"), &src_name, &args, num_ty, None);
    }
    let plan = b.finish().expect("valid plan");
    let mut book = paginated(true, true, true)(
        &plan,
        exact_core_eval::lower,
        None,
        vec![],
        &[],
        None,
        None,
        None,
    )
    .expect("lower");
    let mut core = CoreSession::new(32);
    let mut scope = TestScope {
        slots: vec![Value::Number(0.0)],
    };

    // Issue and cancel > 100 tickets across words 0, 1, 2, 3 (> 192).
    let mut cancelled_caps = Vec::new();
    let mut consumed_caps = Vec::new();
    let mut last_live = None;
    for round in 0..200 {
        scope.slots[0] = Value::Number(round as f64);
        let q = book
            .ask(
                6,
                &plan,
                exact_core_eval::run,
                &mut scope,
                Demand::Observe,
                None,
                None,
            )
            .unwrap()
            .expect("ask");
        let mut qs = BTreeMap::new();
        qs.insert(6, q);
        let prep = core
            .turn(|t| book.prepare(&plan, t, qs, None, &|_| None))
            .unwrap();
        book.install(prep, round as f64);
        let issued = book.take_calls();
        assert_eq!(issued.len(), 1);
        let cap = issued[0].capability;
        if let Some(prev) = last_live.take() {
            cancelled_caps.push(prev);
        }
        if round % 5 == 0 {
            book.spent(cap, None, Ok(()));
            consumed_caps.push(cap);
        } else {
            last_live = Some(cap);
        }
        let _ = book.take_cancelled();
    }
    assert!(cancelled_caps.len() > 100);
    for cap in &cancelled_caps {
        assert!(matches!(book.state(*cap), TicketState::Cancelled));
    }
    for cap in &consumed_caps {
        assert!(matches!(book.state(*cap), TicketState::Consumed));
    }
    if let Some(cap) = last_live {
        assert!(matches!(book.state(cap), TicketState::Live));
    }
    #[cfg(debug_assertions)]
    {
        let expected_retired: Vec<usize> =
            cancelled_caps.iter().map(|c| c.ticket() as usize).collect();
        let summary = book.retained_work();
        assert!(
            summary.contains(&format!("retired {expected_retired:?}")),
            "retired order mismatch in retained_work: {summary}"
        );
    }

    // Refused turn must NOT mark an active ticket as Cancelled in the Retired bitset.
    let mut tiny_core = CoreSession::new(1);
    let mut small_book = paginated(true, true, true)(
        &plan,
        exact_core_eval::lower,
        None,
        vec![],
        &[],
        None,
        None,
        None,
    )
    .expect("lower");
    scope.slots[0] = Value::Number(1.0);
    let q0 = small_book
        .ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None,
        )
        .unwrap()
        .expect("ask 0");
    let mut qs = BTreeMap::new();
    qs.insert(0, q0);
    let prep = tiny_core
        .turn(|t| small_book.prepare(&plan, t, qs, None, &|_| None))
        .unwrap();
    small_book.install(prep, 1.0);
    let cap0 = small_book.take_calls()[0].capability;
    assert!(matches!(small_book.state(cap0), TicketState::Live));
    // Turn retires cap0 during prepare, then aborts before install; cap0 must remain Live.
    scope.slots[0] = Value::Number(2.0);
    let q_r0 = small_book
        .ask(
            0,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Refresh,
            None,
            None,
        )
        .unwrap()
        .expect("refresh 0");
    let mut qs = BTreeMap::new();
    qs.insert(0, q_r0);
    let aborted = tiny_core.turn(|t| -> Result<(), exact_core::CoreFault> {
        let _prepared = small_book.prepare(&plan, t, qs, None, &|_| None)?;
        Err(exact_core::CoreFault::InvalidPlan)
    });
    assert!(aborted.is_err());
    assert!(matches!(small_book.state(cap0), TicketState::Live));

    // Exercise arities 0..=5 as well (including non-finite argument rejection).
    scope.slots[0] = Value::Number(42.0);
    for arity in 0..=5 {
        let q = book
            .ask(
                arity,
                &plan,
                exact_core_eval::run,
                &mut scope,
                Demand::Observe,
                None,
                None,
            )
            .unwrap()
            .expect("arity ask");
        assert!(matches!(q, Question::Ask { .. }));
    }
    scope.slots[0] = Value::Number(f64::NAN);
    assert!(matches!(
        book.ask(
            5,
            &plan,
            exact_core_eval::run,
            &mut scope,
            Demand::Observe,
            None,
            None
        ),
        Err(Trap::NonFiniteSourceArgument { argument: 0, .. })
    ));
}

#[test]
fn stand_in_fits_handles_shared_dags_and_bounds() {
    let mut b = PlanBuilder::new(0, 0);
    let num_ty = b.primitive(TypeKind::Number);
    // Build a diamond DAG of depth 10 where each level has 2 fields pointing to the previous level:
    // total expanded stand-in size = 2^11 - 1 = 2047 <= 4096 (fits!).
    let mut prev = num_ty;
    for level in 0..10 {
        prev = b.record(&format!("D{level}"), &[("a", prev), ("b", prev)]);
    }
    let fits_dag = prev;
    // Two more levels: 2^13 - 1 = 8191 > 4096 (exceeds STAND_IN_VALUES!).
    let over_1 = b.record("Over1", &[("a", fits_dag), ("b", fits_dag)]);
    let over_2 = b.record("Over2", &[("a", over_1), ("b", over_1)]);
    let plan = b.finish().expect("valid plan");

    assert!(stand_in_fits(&plan, fits_dag));
    assert!(!stand_in_fits(&plan, over_2));
    assert!(!stand_in_fits(&plan, TypesId(9999)));
}
