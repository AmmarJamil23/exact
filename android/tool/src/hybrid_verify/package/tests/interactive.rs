use super::*;
use exact_plan::EventKind;

const COUNTER: &str = r##"component Counter:
  state count = 0
  action increment:
    count = count + 1
  view:
    column padding=32 gap=16 background-color="#ffffff":
      button testId="add" press=increment width=220 height=72 background-color="#2040d0":
        text "Add one" color="#ffffff" font-size=24
      if count > 0:
        text "Tapped" testId="status" color="#008000" font-size=24
      text `Count: ${count}` testId="count" color="#101010" font-size=28
"##;

#[test]
fn seeded_source_counter() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"com.exact.counter","name":"Counter"}}"#,
    )
    .unwrap();
    let compile = |source: &str| {
        fs::write(app.join("app.contract"), source).unwrap();
        android::compile(app, None, true)
    };

    compile(
        r#"component Counter:
  state count = 0
  action increment:
    count = count + 1
  view:
    button "Increment" press=increment
"#,
    )
    .unwrap();
    let mut plan = compile(COUNTER).unwrap();
    let mut session = exact_core_link::boot(
        &plan,
        1,
        Default::default(),
        exact_core_plan::StyleColumn::Material,
    )
    .unwrap();
    let add = session.target("add").unwrap();
    for (i, text) in ["Count: 0", "Count: 1", "Count: 2"].into_iter().enumerate() {
        if i != 0 {
            session.dispatch(add, EventKind::Press, None).unwrap();
        }
        assert_eq!(
            session
                .reader()
                .get(session.target("count").unwrap())
                .unwrap()
                .text,
            text
        );
        assert_eq!(session.target("status").is_some(), i != 0);
        let frame = session.take_revision().unwrap();
        session.acknowledge(frame.epoch).unwrap();
    }
    plan.handlers[0].event = EventKind::Longpress;
    assert!(check_resource_plan(None, &plan).is_err());
    for seed in [
        "component App:\n  view:\n    column:\n      :hover:\n        opacity=0.5\n      text \"Example\"\n".to_owned(),
        COUNTER.replace("count = 0", "count = 0 persist"),
        COUNTER.replace("count + 1", "count + 1\n    blur()"),
        COUNTER.replace("width=220", "width=count"),
        COUNTER.replace("if count > 0:", "for i in [1, 2] key=i:"),
    ] {
        let error = compile(&seed).unwrap_err();
        assert!(error.contains("host-pack"), "{error}\n{seed}");
    }
}

#[test]
fn seeded_conditional_inline_background() {
    for branch in ["", "        text \"old\"\n      else:\n"] {
        let source = format!(
            "component App:\n  state count = 0\n  view:\n    text:\n      text \"Total \"\n      if count > 0:\n{branch}        text \"new\" background-color=\"#ffff00\"\n"
        );
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        fs::write(
            app.join("app.json"),
            r#"{"app":{"id":"com.exact.counter","name":"Counter"}}"#,
        )
        .unwrap();
        fs::write(app.join("app.contract"), source).unwrap();
        let error = android::compile(app, None, true).unwrap_err();
        assert!(error.contains("inline text run"), "{error}");
    }
}
