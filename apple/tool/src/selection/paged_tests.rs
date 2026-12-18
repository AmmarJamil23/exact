use super::{appkit_viewport, status_announcements};

#[test]
fn paged_role_and_style_selection_reads_only_the_binding_bodies() {
    use exact_plan::{table_id, Opcode, Plan};
    let mut plan = contract::compile(
        r#"component App
  view
    column padding-top="env(safe-area-inset-top)"
      text "Loading item" role="status"
"#,
    )
    .unwrap();
    plan.code_mut().resize(65_537, Opcode::Return as u8);
    let paged = Plan::decode_admitted::<{ table_id::ALL_MASK }>(&plan.encode()).unwrap();
    assert!(paged.is_code_paged());
    assert!(status_announcements(&paged));
    assert!(appkit_viewport(&paged));
    assert!(!paged.is_code_materialized());
}
