use exact_static_web::{build, Build};

#[test]
fn emitter_collects_four_refusals_across_arms_and_statements() {
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("site");
    let result = build(&Build {
        app: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/web-fixture/refusals"),
        out: out.clone(),
        development: true,
        fragment: None,
    });
    let errors = result.findings;
    assert_eq!(errors.len(), 4, "{errors:?}");
    assert!(errors.iter().all(|d| d.range.is_some()), "{errors:?}");
    let find = |s: &str| errors.iter().find(|d| d.message.contains(s));
    for message in ["id reference", "Command", "Sin"] {
        assert!(find(message).is_some(), "{errors:?}");
    }
    let icon = find("symbol").unwrap();
    assert_eq!(icon.range.as_ref().unwrap().line, 11);
    let owner = icon.actual.as_deref().unwrap();
    assert!(owner.starts_with("prop `imageSource` (binding:"), "{owner}");
    assert!(!out.exists());
}
