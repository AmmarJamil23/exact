use super::{compile, ActionsId};
use exact_core::layout_seam::Constraints;
use exact_core_plan::{Declaration, Links, PlanRef, Session, StyleColumn, StyleUnit};
use exact_plan::builder::PlanBuilder;

#[test]
fn a_trailing_region_preserves_the_direct_line_height_diagnostic() {
    let source = r#"component App:
  state height = "20px"
  action change:
    height = "1.5"
  view:
    column:
      text "First" line-height=height
      if height == "20px":
        text "Other"
"#;
    let plan = compile(source);
    let mut session =
        exact_core_link::boot(&plan, 1, Default::default(), StyleColumn::Web).unwrap();
    assert!(session.journal().is_empty());
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(
        session.journal(),
        &[r#"view 2: invalid line-height value "1.5"; unset"#]
    );

    let regional = source
        .replace(" line-height=height", "")
        .replace(r#"text "Other""#, r#"text "Other" line-height=height"#);
    let missing = exact_core_link::admit(&compile(&regional)).unwrap().missing;
    assert!(
        missing.contains_key("regions.style-binding.computed"),
        "{missing:?}"
    );
}

fn first_row_height(session: &Session) -> f32 {
    let root = session.reader().node_at(0).unwrap().id;
    let row = session.reader().child_order(root).get(0).unwrap();
    let style = session.core().computed_style(row).unwrap();
    let font = style.text.size(style.font_size);
    style.text.start.line_height(font).unwrap()
}

#[test]
fn regional_line_heights_check_restored_defaults_before_mount_and_open_writes_at_commit() {
    let source = r#"component App:
  state height = "20px" persist
  action change:
    height = "24px"
  view:
    column:
      if true:
        text "First" line-height=height
"#;
    let plan = compile(source);
    let mut session =
        exact_core_link::boot(&plan, 1, Default::default(), StyleColumn::Web).unwrap();
    assert_eq!(first_row_height(&session), 20.);
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(first_row_height(&session), 24.);
    let direct = compile(
        &source
            .replace("24px", "1.5")
            .replace("      if true:\n  ", ""),
    );
    let mut session =
        exact_core_link::boot(&direct, 1, Default::default(), StyleColumn::Web).unwrap();
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(
        session.journal(),
        &[r#"view 2: invalid line-height value "1.5"; unset"#]
    );
    let plan = compile(&source.replace("20px", "1.5"));
    let missing = exact_core_link::admit(&plan).unwrap().missing;
    assert!(
        missing.contains_key("regions.style-binding.computed"),
        "{missing:?}"
    );
    let error = exact_core_link::emit(&plan).unwrap_err();
    assert!(error.contains("regions.style-binding.computed"), "{error}");

    let bad_write = compile(&source.replace("24px", "1.5"));
    let mut session =
        exact_core_link::boot(&bad_write, 1, Default::default(), StyleColumn::Web).unwrap();
    let refused = session.action(ActionsId(0), &[]).unwrap_err();
    assert_eq!(first_row_height(&session), 20.);
    assert!(
        format!("{refused:?}").contains("MalformedStyle"),
        "{refused:?}"
    );
    assert_eq!(
        session
            .slot(exact_plan::SlotsId(0))
            .and_then(exact_plan::Value::as_str),
        Some("20px")
    );
}

#[test]
fn direct_line_height_choices_follow_only_committed_design_edits() {
    const LINKS: Links = exact_core_link::dynamic(StyleColumn::Web);
    // Refuse the second node's publication after the first has taken the new factor.
    const REFUSE_SECOND: Links = Links {
        styles: Some(&StyleUnit {
            parse: |plan, binding, value| {
                if value.as_str() == Some("24px") {
                    Some(Declaration::Set(exact_core::style_ir::StyleValue::Length(
                        -1,
                    )))
                } else {
                    (LINKS.styles.unwrap().parse)(plan, binding, value)
                }
            },
            ..*LINKS.styles.unwrap()
        }),
        ..LINKS
    };
    let base = compile(
        r#"component App:
  state tall = true
  action toggle:
    tall = !tall
  view:
    column:
      text "Choice" testId="choice" font-size=20 line-height=(tall ? "normal" : "20px")
      text "Other" line-height=(tall ? "24px" : "22px")
"#,
    );
    let design = |factor| {
        let mut builder = PlanBuilder::from_plan(base.clone());
        builder.theme_token("normal", "", factor, 2, &[]);
        builder.finish().unwrap()
    };
    let bounds = Constraints::new(320 * 64, 640 * 64);
    let mut session = exact_core_link::boot(&design("1.5"), 7, bounds, StyleColumn::Web).unwrap();
    let root = session.reader().node_at(0).unwrap().id;
    let node = session.target("choice").unwrap();
    let height = |session: &Session| {
        let style = session.core().computed_style(node).unwrap();
        let font = style.text.size(style.font_size);
        style.text.start.line_height(font).unwrap()
    };
    let toggle = |session: &mut Session| session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(height(&session), 30.);
    session
        .replace_design_plan(PlanRef::new(design("2")), LINKS, &[root])
        .unwrap();
    assert_eq!(height(&session), 40.);
    toggle(&mut session);
    assert_eq!(height(&session), 20.);
    toggle(&mut session);
    assert_eq!(height(&session), 40.);

    let error = session
        .replace_design_plan(PlanRef::new(design("3")), REFUSE_SECOND, &[root])
        .unwrap_err();
    assert!(error.starts_with("replace_design_plan refused:"), "{error}");
    assert_eq!(height(&session), 40.);
    toggle(&mut session);
    toggle(&mut session);
    assert_eq!(height(&session), 40.);

    // The replacement must update the unselected branch too.
    toggle(&mut session);
    session
        .replace_design_plan(PlanRef::new(design("1.25")), LINKS, &[root])
        .unwrap();
    assert_eq!(height(&session), 20.);
    toggle(&mut session);
    assert_eq!(height(&session), 25.);
}

#[test]
fn design_edits_resolve_each_handler_free_rows_own_line_height() {
    let plan = compile(
        r#"component App:
  view:
    column font-size=20:
      for h in ["normal", "20px"] key=h:
        text "Item" line-height=h
"#,
    );
    let design = |factor| {
        let mut builder = PlanBuilder::from_plan(plan.clone());
        builder.theme_token("normal", "", factor, 2, &[]);
        builder.finish().unwrap()
    };
    let bounds = Constraints::new(320 * 64, 640 * 64);
    let mut session = exact_core_link::boot(&design("1.5"), 7, bounds, StyleColumn::Web).unwrap();
    let root = session.reader().node_at(0).unwrap().id;
    let slots = [0, 1].map(|i| session.reader().child_order(root).get(i).unwrap());
    assert!(slots
        .iter()
        .all(|&id| session.core().declaration(id).is_some()));
    let heights = |session: &Session| {
        slots.map(|id| {
            let style = session.core().computed_style(id).unwrap();
            let font = style.text.size(style.font_size);
            style.text.start.line_height(font).unwrap()
        })
    };
    assert_eq!(heights(&session), [30., 20.]);
    session
        .replace_design_plan(
            PlanRef::new(design("2")),
            exact_core_link::dynamic(StyleColumn::Web),
            &[root],
        )
        .unwrap();
    assert_eq!(heights(&session), [40., 20.]);
}

#[test]
fn an_invalid_fixed_height_default_is_refused_before_a_row_mounts() {
    let source = r#"fn heightFor(s: string) -> string = `1.${s}`
component App:
  state height = heightFor("5") persist
  action change:
    height = "20px"
  view:
    column:
      if true:
        text "First" line-height=height
"#;
    let plan = compile(source);
    let missing = exact_core_link::admit(&plan).unwrap().missing;
    assert!(
        missing.contains_key("regions.style-binding.computed"),
        "{missing:?}"
    );
    let plan = compile(&source.replace("1.${s}", "1.${s}rem"));
    let mut session =
        exact_core_link::boot(&plan, 1, Default::default(), StyleColumn::Web).unwrap();
    assert_eq!(first_row_height(&session), 24.);
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(first_row_height(&session), 20.);
}

#[test]
fn direct_height_diagnostics_keep_their_identity_after_a_repeated_sibling() {
    let plan = compile(
        r#"fn leading(tail: string) -> string = `1.${tail}`
component App:
  state height = "20px"
  action change:
    height = "1.5"
  view:
    column:
      for keyName in ["a", "b"] key=keyName:
        text keyName
      text "Fixed" line-height=leading("5")
      text "Live" line-height=height
"#,
    );
    let mut session =
        exact_core_link::boot(&plan, 1, Default::default(), StyleColumn::Web).unwrap();
    let root = session.reader().node_at(0).unwrap().id;
    assert_eq!(session.journal().len(), 1);
    session.action(ActionsId(0), &[]).unwrap();
    let original = session.journal().to_vec();
    assert_eq!(
        original,
        [
            r#"view 2: invalid line-height value "1.5"; unset"#,
            r#"view 3: invalid line-height value "1.5"; unset"#,
        ]
    );
    session
        .replace_design_plan(
            PlanRef::new(plan.clone()),
            exact_core_link::dynamic(StyleColumn::Web),
            &[root],
        )
        .unwrap();
    assert_eq!(&session.journal()[2..], original);
}
