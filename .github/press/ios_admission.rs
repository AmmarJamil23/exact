use std::path::Path;

#[test]
fn the_release_build_admits_the_demo() {
    let path = Path::new(env!("TAP_APP"));
    let plan = contract::compile_path(&path.join("app.contract")).unwrap();
    exact_apple_tool::admit_ios_plan(&plan, path, false).unwrap();
    let old = tempfile::tempdir().unwrap();
    let manifest = std::fs::read_to_string(path.join("app.json")).unwrap();
    std::fs::write(
        old.path().join("app.json"),
        manifest.replace("26.0", "17.0"),
    )
    .unwrap();
    let errors = exact_apple_tool::admit_ios_plan(&plan, old.path(), false).unwrap_err();
    assert!(
        errors.iter().any(|e| e.message.contains("minimumOS")),
        "{errors:?}"
    );
    exact_core_link::emit_uikit(&plan, false, false, true, false).unwrap();
}
