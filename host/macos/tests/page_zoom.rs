use exact_macos::{
    admit::admit_plan,
    build::{emit_links, select_for_plan},
    MacosAppConfig,
};
use std::path::Path;

#[test]
fn page_zoom_selects_only_the_window_that_can_present_it() {
    let app = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello");
    let config = MacosAppConfig::load(&app).unwrap();
    let plan = contract::compile(
        "component App\n  action zoom(n: number)\n    setPageZoom(n)\n  view\n    button press=zoom(1.25)\n      text \"Zoom\"\n",
    ).unwrap();
    admit_plan(&plan, &app, false).unwrap();
    assert!(exact_core_link::admit_ios(&plan, false).is_err());
    assert!(admit_plan(&plan, &app, true)
        .unwrap_err()
        .iter()
        .any(|r| r.key.as_deref() == Some("command.setPageZoom")));
    let selected = select_for_plan(&plan, &config, true);
    assert!(selected.host_commands && selected.window_commands && selected.viewport);
    assert!(!selected.no_std);
    let (_, swift) = emit_links(&selected);
    assert!(swift.contains(include_str!("../swift/PageZoom.swift")));
    for plain in [
        contract::compile_path(&app.join("app.contract")).unwrap(),
        contract::compile("component App\n  action dim\n    setWindowOpacity(0.75)\n  view\n    button press=dim\n      text \"Dim\"\n").unwrap(),
    ] {
        let (_, swift) = emit_links(&select_for_plan(&plain, &config, true));
        assert!(!swift.contains(include_str!("../swift/PageZoom.swift")));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn page_zoom_preserves_the_scroll_anchor_native_geometry_and_window_insets() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    std::fs::write(
        &source,
        concat!(
            include_str!("../swift/PageZoom.swift"),
            include_str!("../swift/PagePopovers.swift"),
            include_str!("../swift/WindowCommands.swift"),
            include_str!("../swift/WindowInsets.swift"),
            include_str!("PageZoom.swift"),
        ),
    )
    .unwrap();
    let output = std::process::Command::new("xcrun")
        .arg("swift")
        .arg(source)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
