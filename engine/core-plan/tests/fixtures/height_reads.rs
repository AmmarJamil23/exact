use super::HeightReads;

#[test]
fn a_short_budget_never_caches_a_partial_writer_index() {
    let plan = contract::compile(
        r#"component App:
  state height = "20px" persist
  action small:
    height = "space.sm"
  action large:
    height = "space.md"
  view:
    text "A" line-height=height
"#,
    )
    .unwrap();
    let mut reads = HeightReads {
        remaining: 2, // One action and its write.
        ..HeightReads::default()
    };
    assert!(reads.writers(&plan, 0).is_none());

    // Rebuild from both actions, then charge each body even on a cache hit.
    reads.remaining = 6;
    let bodies = reads.writers(&plan, 0).unwrap();
    assert_eq!(
        bodies.as_slice(),
        &[plan.actions[0].body, plan.actions[1].body]
    );
    assert_eq!(reads.remaining, 0);
    assert!(reads.writers(&plan, 0).is_none());
}
