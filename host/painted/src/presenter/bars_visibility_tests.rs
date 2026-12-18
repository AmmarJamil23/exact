use super::*;

fn bar_layout_detail(p: &mut Presenter<Nothing>, name: &str) -> serde_json::Value {
    let node = id(p, name);
    let reply: serde_json::Value = serde_json::from_str(&crate::agent::handle(
        p,
        &format!(r#"{{"op":"layout","id":{node}}}"#),
    ))
    .unwrap();
    reply["node"].clone()
}

#[test]
fn a_kept_search_field_and_the_bars_own_stay_in_the_page_under_the_top_bar() {
    let source = r#"component App
  view
    main navigationKey="home" navigationBack="" width="100%" height="100%"
      column navigationKey="home"
        header
          text "Library" role="heading" testId="heading"
          input type="search" appearance="none" width=150 height=32 testId="kept-search"
          input type="search" width=150 height=32 testId="bar-search"
"#;
    let (mut p, _) = barred(source);
    let heading = id(&p, "heading");
    let fields = [id(&p, "kept-search"), id(&p, "bar-search")];
    let arena = p.host().kernel().arena();
    assert_eq!(
        arena.cover(arena.slot_of(heading).unwrap()),
        Some(HostCover::Whole)
    );
    for field in fields {
        assert_eq!(arena.cover(arena.slot_of(field).unwrap()), None);
    }
    for field in fields {
        assert!(p.rect_of(field).is_some());
    }
}

#[test]
fn an_unseen_header_button_has_no_top_bar_target_until_shown() {
    let source = r#"routes nav
  home "/"
component App
  state hidden = true
  state edits = 0
  action toggle
    hidden = !hidden
  action edit
    edits = edits + 1
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}`
          header
            button "Edit" press=edit testId="edit" visibility=(hidden ? "hidden" : "visible")
          button "Toggle edit" press=toggle testId="toggle"
          text `Edits ${edits}` testId="count"
"#;
    let (mut p, _) = barred(source);
    let edit = id(&p, "edit");
    let top = p
        .read_bars()
        .0
        .expect("an untitled header is still the top bar");
    assert!(top.leading.is_empty() && top.trailing.is_empty());
    assert!(
        p.bars().0.unwrap().targets.is_empty(),
        "the unseen button is no target"
    );
    assert!(tap(&mut p, "edit").is_err());
    assert_eq!(bar_layout_detail(&mut p, "edit")["visible"]["hidden"], true);

    tap(&mut p, "toggle").unwrap();
    let top = p.read_bars().0.unwrap();
    assert!(top.leading.is_empty());
    assert_eq!(
        top.trailing
            .iter()
            .map(|button| button.node)
            .collect::<Vec<_>>(),
        [edit]
    );
    let top = p.bars().0.unwrap();
    assert_eq!(top.targets.len(), 1);
    assert!(matches!(top.targets[0].what, What::Item(id) if id == edit));
    assert_eq!(
        bar_layout_detail(&mut p, "edit")["visible"]["hidden"],
        false
    );
    tap(&mut p, "edit").unwrap();
    assert_eq!(text(&p, "count"), "Edits 1");
}

#[test]
fn layout_reports_the_target_in_the_active_bar_in_page_coordinates() {
    fn check(p: &mut Presenter<Nothing>, name: &str) {
        let (x, y, w, h) = p.bar_box(id(p, name)).unwrap();
        let (ox, oy) = p.page_origin();
        let reply = bar_layout_detail(p, name);
        let rect = &reply["space"]["viewport"];
        assert_eq!(reply["visible"]["hidden"], false, "{name}: {reply}");
        assert_eq!(reply["visible"]["inert"], false);
        for (key, value) in [("x", x - ox), ("y", y - oy), ("w", w), ("h", h)] {
            assert!(
                (rect[key].as_f64().unwrap() - f64::from(value)).abs() < 0.01,
                "{name}: {rect}"
            );
        }
        assert!(w >= 20.0 && h >= 20.0);
        let snapshot: serde_json::Value = serde_json::from_str(&crate::agent::handle(
            p,
            &format!(r#"{{"op":"layout","targets":["{name}"]}}"#),
        ))
        .unwrap();
        assert_eq!(snapshot["details"][0]["space"]["viewport"], *rect);
    }

    let (mut p, _) = barred(APP);
    check(&mut p, "more");
    check(&mut p, "tab-home");
    tap(&mut p, "open").unwrap();
    check(&mut p, "back");
    check(&mut p, "edit");
    assert_eq!(bar_layout_detail(&mut p, "more")["visible"]["hidden"], true);
    tap(&mut p, "back").unwrap();
    check(&mut p, "more");
}
