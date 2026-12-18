use exact_macos::{
    admit::admit_plan,
    build::{emit_links, preview_recipe_args},
    MacosAppConfig,
};

#[test]
fn seeded_geometry_links_follow_handlers_only() {
    let app = tempfile::tempdir().unwrap();
    let config = MacosAppConfig::defaults_for("geometry");
    for (attrs, observed) in [
        ("", false),
        ("resize=measure", true),
        ("intersect=see", true),
        ("resize=measure intersect=see", true),
    ] {
        let plan = contract::compile(&format!(
            r#"component App:
  state value = 0
  action measure(w: number, h: number):
    value = w + h
  action see(e: IntersectionObserverEntry):
    value = e.intersectionRatio
  view:
    column width=200 height=60 {attrs}
"#
        ))
        .unwrap();
        admit_plan(&plan, app.path(), false).unwrap();
        let (mut selected, args) = preview_recipe_args(&plan, &config, true).unwrap();
        assert_eq!(
            args.iter().any(|a| a.contains("exact_geometry_observers")),
            observed
        );
        let (_, links) = emit_links(&selected);
        assert_eq!(links.contains("final class MacGeometryObservers"), observed);
        assert_eq!(links.contains("let geometryObservers ="), observed);
        assert_eq!(links.contains("func geometryCanDefer("), observed);
        if observed {
            selected.worker_engine = true;
            let (_, worker) = emit_links(&selected);
            assert!(worker.contains(
                "geometryCanDefer(_ scene: Snapshot) -> Bool { scene.authority != nil }"
            ));
            selected.worker_engine = false;
            selected.origin = true;
            let (_, origin) = emit_links(&selected);
            assert!(origin.contains("geometryCanDefer(_ scene: Snapshot) -> Bool { false }"));
        }
        assert_eq!(
            links.contains("typealias SessionViewBase = NSView"),
            !observed
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn appkit_samples_only_live_mounts_and_owning_clips() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.swift");
    std::fs::write(
        &source,
        concat!(
            include_str!("../swift/GeometryObservers.swift"),
            "\n",
            include_str!("GeometryObservers.swift")
        ),
    )
    .unwrap();
    let result = std::process::Command::new("xcrun")
        .arg("swift")
        .arg(source)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}
