use super::{compile, ActionsId};
use exact_core::layout_seam::Constraints;
use exact_core_plan::{Declaration, Links, PlanRef, Session, StyleColumn, StyleUnit};
use exact_plan::builder::PlanBuilder;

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
