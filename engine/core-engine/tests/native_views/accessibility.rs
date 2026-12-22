#[test]
fn uikit_button_advisory_updates_use_the_selected_property() {
    let (prop, field) = if cfg!(exact_advisory) {
        ("aria-description", r#"aria-description="Field hint""#)
    } else {
        ("title", "")
    };
    let plan = contract::compile(&format!(
        r#"component App:
  state count = 0
  action step:
    count = count + 1
  view:
    column:
      button "Share" {prop}=(count == 0 ? "First" : "Second") press=step
      input aria-label="Name" {field}
"#,
    ))
    .unwrap();
    let (mut engine, mut scene, _) = mount(plan, &[]);
    let rows = &scene.tables().sides.advisory_titles;
    assert_eq!(rows.len(), 1);
    let (&key, (_, text)) = rows.iter().next().unwrap();
    assert_eq!(text, "First");
    let node = key as u32;
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    apply_next(&mut engine, &mut scene);
    assert_eq!(
        scene.row::<exact_scene::AdvisoryTitle>(node).unwrap().1,
        "Second"
    );
}

#[test]
fn slider_value_text_follows_the_page_and_clears_without_moving_the_thumb() {
    use exact_scene::{FormControl, Text};
    let plan = contract::compile(
        r#"component Seek:
  state page = 2
  state describe = true
  action choose(n: number):
    page = n
  action clear:
    describe = false
  view:
    column:
      input type="range" min=1 max=5 step=1 value=page input=choose aria-label="Page" aria-valuetext=(describe ? `${page} of 5` : "") testId="page"
      button "Clear" press=clear testId="clear"
"#,
    ).unwrap();
    let (mut engine, mut scene, ids) = mount(plan, &["page", "clear"]);
    let page = scene.item(ids[0]).unwrap().node;
    assert_eq!(scene.row::<Text>(page.node).unwrap().1, "2 of 5");
    let choose = Event::Native {
        target: Target::new(scene.header.revision, page.node, page.generation),
        kind: NativeEvent::ControlInput,
        request: 0,
        value: "3".into(),
    };
    let clear = Event::Press { node: ids[1] };
    for (event, expected) in [(choose, Some("3 of 5")), (clear, None)] {
        assert_eq!(engine.post(event), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        apply_next(&mut engine, &mut scene);
        let text = scene.row::<Text>(page.node).map(|r| r.1.as_str());
        assert_eq!(text, expected);
        assert_eq!(scene.row::<FormControl>(page.node).unwrap().0.value, 3.);
    }
}
