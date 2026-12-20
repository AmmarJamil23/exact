#[test]
#[ignore = "runs a status app in a logged-in macOS session"]
fn menu_window_matrix() {
    let app = tempfile::tempdir().unwrap();
    let dir = app.path();
    let policy = std::env::var("WINDOW_POLICY").unwrap();
    let named = std::env::var("WINDOW_SIZES").unwrap();
    fs::write(
        dir.join("app.contract"),
        include_str!("window-matrix.contract"),
    )
    .unwrap();
    let mut config: serde_json::Value =
        serde_json::from_str(include_str!("window-matrix.json")).unwrap();
    config["app"] = serde_json::json!({"name":"WindowChecks", "id":"org.example.windowchecks"});
    config["host"]["macos"]["activationPolicy"] = policy.clone().into();
    config["host"]["macos"]["workerEngine"] = false.into();
    fs::write(dir.join("app.json"), config.to_string()).unwrap();

    let check = include_str!("WindowMatrix.swift")
        .replace("expectRegular", &(policy == "regularWhenOpen").to_string())
        .replace("expectNamed", &named);
    let home = exercise_window(
        dir,
        &workspace_root().join("target/mac-window-check"),
        "WindowChecks",
        &check,
        true,
    );
    assert!(home.path().join("checked").exists(), "early termination");
}

fn matrix_start(source: &str) -> String {
    let start = "func applicationDidFinishLaunching(_ notification: Notification) {";
    assert!(source.contains(start));
    source.replace(
        start,
        r#"func applicationDidFinishLaunching(_ notification: Notification) {
    RunLoop.main.perform { MainActor.assumeIsolated { self.exerciseWindow() } }"#,
    )
}
