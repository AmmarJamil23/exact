use super::{compile, ActionsId};
use exact_core::{layout_seam::Constraints, SlotId};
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
    line_height(session, row)
}

fn line_height(session: &Session, id: SlotId) -> f32 {
    let style = session.core().computed_style(id).unwrap();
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
    let height = |session: &Session| line_height(session, node);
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
    assert!(
        error.starts_with("Invalid `line-height` binding ")
            && error.ends_with(". Check the computed value and its units."),
        "{error}"
    );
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
    check_row_styles("20 : 18", [40., 20., 36.]);
    check_row_styles(r#""20px" : "18px""#, [40., 20., 36.]);
    check_row_styles("large : small", [46., 20., 34.]);
}

fn check_row_styles(sizes: &str, edited: [f32; 3]) {
    let plan = compile(
        &r#"component App:
  state rows = ["a", "20px", "normal"]
  state large = "label.large"
  state small = "label.small"
  state leading = "normal"
  action change:
    rows = ["normal", "24px", "a"]
    leading = "22px"
  view:
    column:
      for h in rows key=h:
        text "Item" line-height=(h == "a" ? leading : h) font-size=(h == "a" ? SIZES) border-top-style="solid" border-top-width=(h == "a" ? 2 : 1)
"#
        .replace("SIZES", sizes),
    );
    let design = |factor| {
        let mut builder = PlanBuilder::from_plan(plan.clone());
        builder.theme_token("normal", "", factor, 2, &[]);
        let (large, small) = if factor == "2" {
            ("23px", "17px")
        } else {
            ("20px", "18px")
        };
        builder.theme_token("label.large", "", large, 1, &[]);
        builder.theme_token("label.small", "", small, 1, &[]);
        builder.finish().unwrap()
    };
    let bounds = Constraints::new(320 * 64, 640 * 64);
    let mut session = exact_core_link::boot(&design("1.5"), 7, bounds, StyleColumn::Web).unwrap();
    let root = session.reader().node_at(0).unwrap().id;
    let rows =
        |session: &Session| [0, 1, 2].map(|i| session.reader().child_order(root).get(i).unwrap());
    let ordered = rows(&session);
    assert!(ordered
        .iter()
        .all(|&id| session.core().declaration(id).is_some()));
    let widths =
        |s: &Session| rows(s).map(|id| s.core().computed_style(id).unwrap().painted_border()[0]);
    let heights = |session: &Session| rows(session).map(|id| line_height(session, id));
    let edit = |session: &mut Session, factor| {
        session
            .replace_design_plan(
                PlanRef::new(design(factor)),
                exact_core_link::dynamic(StyleColumn::Web),
                &[root],
            )
            .unwrap();
    };
    assert_eq!(heights(&session), [30., 20., 27.]);
    edit(&mut session, "2");
    assert_eq!(heights(&session), edited);
    assert_eq!(widths(&session), [2., 1., 1.]);
    session.action(ActionsId(0), &[]).unwrap();
    let reordered = rows(&session);
    assert_eq!([reordered[0], reordered[2]], [ordered[2], ordered[0]]);
    assert_ne!(reordered[1], ordered[1]);
    assert_eq!(heights(&session), [edited[2], 24., 22.]);
    edit(&mut session, "1.5");
    assert_eq!(rows(&session), reordered);
    assert_eq!(heights(&session), [27., 24., 22.]);
    assert_eq!(widths(&session), [1., 1., 2.]);
}

#[test]
fn an_invalid_fixed_height_default_is_refused_before_a_row_mounts() {
    for (body, argument) in [("s", "1.5"), ("`1.${s}`", "5")] {
        let plan = |unit: &str| {
            compile(&format!(
                r#"fn heightFor(s: string) -> string = {body}
component App:
  state height = heightFor("{argument}{unit}") persist
  action change:
    height = "20px"
  view:
    column:
      if true:
        text "First" line-height=height
"#
            ))
        };
        let missing = exact_core_link::admit(&plan("")).unwrap().missing;
        assert!(
            missing.contains_key("regions.style-binding.computed"),
            "{body}: {missing:?}"
        );
        let mut session =
            exact_core_link::boot(&plan("rem"), 1, Default::default(), StyleColumn::Web).unwrap();
        assert_eq!(first_row_height(&session), 24.);
        session.action(ActionsId(0), &[]).unwrap();
        assert_eq!(first_row_height(&session), 20.);
    }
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
