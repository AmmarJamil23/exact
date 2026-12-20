#[test]
fn seeded_keyed_resource_hooks_require_exactly_one_anchor() {
    let plan = contract::compile(include_str!(
        "../../apps/web-fixture/src3-items/app.contract"
    ))
    .unwrap();
    let plan = crate::plan::Plan::new(&plan);
    let runtime = crate::mutation::plan_transaction(&plan);
    let wire = |runtime| super::wire(&plan, runtime, &Default::default(), false, false);
    let wired = wire(runtime.clone()).unwrap();
    assert!(wired.contains("familyRows(resources[row?.family])"));
    assert!(!wired.contains("mutation.due=sample()"));
    assert!(!wired.contains("scan("));
    for anchor in [
        "function gates(){",
        super::GATES_END,
        "!wanted.includes(entry)",
        "turn(apply({failure:['error',turn.error.message,'']}))",
    ] {
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(wire(runtime.replace(anchor, &replacement)).is_err());
        }
    }
}
#[test]
fn seeded_source_runtime_hooks_refuse_missing_text() {
    let plan =
        contract::compile(include_str!("../../apps/web-fixture/sources/app.contract")).unwrap();
    let plan = crate::plan::Plan::new(&plan);
    let runtime = crate::mutation::full_transaction();
    let wire = |runtime| super::wire(&plan, runtime, &Default::default(), false, false);
    assert!(wire(runtime.clone()).is_ok());
    for hook in [
        "release();scan(true);verdict='Accepted';",
        "forced.clear();scan(false);verdict=",
        "}schedule();return verdict;",
        "turn(apply({failure:['error',turn.error.message,'']}))",
        "function scalar(",
        "function snapshot(",
    ] {
        assert!(runtime.contains(hook));
        assert!(wire(runtime.replace(hook, "missing")).is_err(), "{hook}");
    }
}

#[test]
fn an_empty_record_keeps_its_object_check_in_both_readers() {
    let mut builder = exact_plan::builder::PlanBuilder::new(0, 0);
    let ty = builder.record("Empty", &[]);
    let compiled = builder.finish().unwrap();
    let mut plan = crate::plan::Plan::new(&compiled);
    let decode = |plan: &crate::plan::Plan| super::decode(plan, ty, "input", None).unwrap();
    assert_eq!(decode(&plan), "record(input,[])");
    plan.facts.development = true;
    assert!(decode(&plan).contains("expected an object"));
}

#[test]
fn page_source_decoder_checks_enum_members_and_charges_default_text() {
    use super::*;
    let source = r#"type Reply = {
  status: enum<"open", "closed">,
  verified: bool = false,
  title: string = "é",
}

source getReply() -> Reply:
  url "https://sources.example/reply"

component App:
  resource reply = getReply() as shape Reply
  mutation saved as shape Reply
  action save:
    send saved = saveNote()
  action reload:
    send saved = getReply()
  view:
    column:
      button reply.status press=save
      button "Reload" press=reload
"#;
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    assert!(extended(&plan));
    let ty = plan.resources[0].ty;
    let status = plan.fields[plan.type_(ty).fields.iter().next().unwrap().0 as usize].ty;
    assert!(exact_plan::Value::str("open").conforms(&compiled, status));
    assert!(!exact_plan::Value::str("outside").conforms(&compiled, status));
    for status in ["\"outside\"", "42"] {
        let answer = exact_data_seam::Outcome::Response(exact_data_seam::Response {
            status: 200,
            headers: vec![],
            body: format!("{{\"status\":{status},\"verified\":true}}").into_bytes(),
        });
        let error =
            exact_data_seam::fetches::decode_source_reply(&compiled, ty, "getReply", answer)
                .unwrap_err();
        assert!(
            matches!(error, exact_data_seam::DataError::Failed(code, _, _) if code.name() == "shape"),
            "{error:?}"
        );
    }
    let page = Reply::Page { app: false };
    let decoder = decode_reply(&plan, ty, "answer", Some("reply"), page).unwrap();
    let mut app = Plan::new(&compiled);
    app.facts
        .app_module
        .exports
        .extend(["getReply".into(), "saveNote".into()]);
    let row = crate::app_data::esm::resource_row(&app, &app.resources[0]).unwrap();
    let mutation = crate::tx_opt::mutation_decoder(&app, &app.mutations[0]).unwrap();
    let script = format!(
        r#"{}
        {}
        const assert=require('node:assert/strict');
        let bytes=0;
        const charge=()=>{{}},text=s=>{{bytes+=Buffer.byteLength(s);return s}};
        const decode=answer=>{decoder};
        assert.deepEqual(decode({{status:'open'}}),['open',false,'é']);
        assert.equal(bytes,6);
        assert.deepEqual(decode({{status:'open',verified:true,title:'é'}}),['open',true,'é']);
        assert.equal(bytes,12);
        assert.deepEqual(decode({{status:'open',title:undefined}}),['open',false,'é']);
        const read=({row}).decode;
        let calls=0;
        const reply=Object.create({{get title(){{calls++;return 'note'}}}});
        reply.status='open';
        assert.deepEqual(decode(reply),['open',false,'é']);
        assert.deepEqual(read(reply),['open',false,'note']);
        assert.equal(calls,1);
        const mutations=[{{decode:{mutation}}}];
        const entry={{mutation:0,request:{{appSource:'saveNote'}}}};
        assert.deepEqual(mutations[0].decode(reply),['open',false,'é']);
        assert.equal(calls,1);
        const save=value=>appMutationReply(entry,{{value}});
        assert.deepEqual(save(reply),{{value:['open',false,'note']}});
        assert.equal(calls,2);
        const proxy=new Proxy({{}},{{get:(v,k)=>k==='status'?'open':k==='verified'||v[k]}});
        assert.throws(()=>decode(proxy),/status/);
        assert.deepEqual(read(proxy),['open',true,'é']);
        assert.deepEqual(save(proxy),{{value:['open',true,'é']}});
        assert.equal(save({{status:'open',title:null}}).failure[0],'shape');
        for(const status of ['outside',42])assert.throws(()=>decode({{status,verified:true}}),/status/);
        assert.throws(()=>decode({{status:'open',title:null}}),/title/);
        "#,
        helpers(&plan),
        include_str!("app-mutation.js")
    );
    let output = crate::tests::bun::run(&script);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
