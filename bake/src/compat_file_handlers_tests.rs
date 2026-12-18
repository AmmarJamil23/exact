use super::{compatibility_with_trust, Manifest};

fn app(name: &str) -> crate::TempDir {
    let dir = std::env::temp_dir().join(format!(
        "exact-compat-file-handlers-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("data/src")).unwrap();
    std::fs::write(dir.join("data/src/lib.rs"), "pub struct App;\n").unwrap();
    std::fs::write(
        dir.join("data/Cargo.toml"),
        "[package]\nname = \"app-data\"\n\n[workspace]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.json"),
        r#"{"name":"App","icons":[{"src":"assets/a.png"}],"app":{"id":"com.example.app","name":"App"},"host":{"ios":{"minimumOS":"17.0","backgroundModes":["fetch"]}},"deploy":{"origin":"continuous","bundles":"continuous","store":{"windows":"0"}}}"#,
    )
    .unwrap();
    crate::TempDir(dir)
}

#[test]
fn file_handlers_are_linux_and_windows_binary_metadata() {
    let dir = app("desktop-file-handlers");
    let mut manifest = Manifest::read(&dir).unwrap();
    let builds = |manifest: &Manifest| {
        [
            ("linux", "x86_64-unknown-linux-gnu"),
            ("windows", "x86_64-pc-windows-gnu"),
            ("android", "aarch64-linux-android"),
            ("macos", "aarch64-apple-darwin"),
            ("web", "wasm32-unknown-unknown"),
        ]
        .map(|(platform, target)| {
            compatibility_with_trust(&dir, platform, target, manifest, Some(""), "development")
                .unwrap()
        })
    };
    let bare = builds(&manifest);
    let handlers = serde_json::json!([
        {
            "action": "/",
            "name": "Markdown",
            "accept": {"text/markdown": [".md", ".markdown"]}
        },
        {
            "action": "/",
            "name": "Folder",
            "accept": {"inode/directory": []}
        }
    ]);
    manifest.json["file_handlers"] = handlers.clone();
    let declared = builds(&manifest);
    for index in 0..2 {
        assert_eq!(declared[index].inputs["fileHandlers"], handlers);
        assert_ne!(
            bare[index].id, declared[index].id,
            "the binary embeds the handlers"
        );
    }
    for (index, platform) in ["Android", "macOS", "the web"].into_iter().enumerate() {
        assert_eq!(
            bare[index + 2].id,
            declared[index + 2].id,
            "{platform} carries its types elsewhere"
        );
        assert!(declared[index + 2].inputs.get("fileHandlers").is_none());
    }

    manifest.json["file_handlers"] = serde_json::json!([]);
    let empty = builds(&manifest);
    for index in 0..2 {
        assert!(empty[index].inputs.get("fileHandlers").is_none());
        assert_eq!(
            bare[index].id, empty[index].id,
            "an empty list adds no identity"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn binary_outgoing_schemes_are_independent_of_incoming_handlers() {
    let dir = app("outgoing-schemes");
    let plan = contract::compile("component App\n  view\n    text \"App\"\n")
        .unwrap()
        .encode();
    for (platform, target) in [
        ("android", "aarch64-linux-android"),
        ("ios", "aarch64-apple-ios"),
        ("ios", "aarch64-apple-tvos"),
        ("macos", "aarch64-apple-darwin"),
    ] {
        let mut manifest = Manifest::read(&dir).unwrap();
        manifest.json["host"][platform]["urlSchemes"] = serde_json::json!(["incoming"]);
        let bake = |m: &Manifest| {
            compatibility_with_trust(&dir, platform, target, m, Some(""), "development").unwrap()
        };
        let before = bake(&manifest);
        manifest.json["open_url"]["schemes"] = serde_json::json!(["outgoing"]);
        let mut after = bake(&manifest);
        assert_ne!(before.id, after.id, "{target}");
        let graph = crate::plan_graph(&plan, &after.inputs, target, &dir).unwrap();
        assert_eq!(
            graph["artifacts"][0]["requires"]["openUrlSchemes"],
            serde_json::json!(["outgoing"])
        );
        let caps = after.inputs["capabilities"].as_object_mut().unwrap();
        assert_eq!(
            caps.remove("openUrlSchemes"),
            Some(serde_json::json!(["outgoing"]))
        );
        assert_eq!(caps["urlSchemes"], serde_json::json!(["incoming"]));
        assert_eq!(after.inputs, before.inputs, "{target}");
    }
}

#[test]
fn android_icon_background_color_enters_android_cohort_only() {
    let dir = app("android-icon-bg");
    let mut manifest = Manifest::read(&dir).unwrap();
    let android = |m: &Manifest| {
        compatibility_with_trust(
            &dir,
            "android",
            "aarch64-linux-android",
            m,
            Some(""),
            "development",
        )
        .unwrap()
    };
    let ios = |m: &Manifest| {
        compatibility_with_trust(&dir, "ios", "aarch64-apple-ios", m, Some(""), "development")
            .unwrap()
    };
    let base_android = android(&manifest);
    let base_ios = ios(&manifest);
    assert!(base_android.inputs.get("iconBackgroundColor").is_none());

    manifest.json["host"]["android"]["iconBackgroundColor"] = serde_json::json!("#7559ff");
    let coloured = android(&manifest);
    assert_ne!(base_android.id, coloured.id);
    assert_eq!(
        coloured.inputs["iconBackgroundColor"],
        serde_json::json!("#7559FF")
    );
    // Hex case alone produces the same cohort id and APK resource.
    manifest.json["host"]["android"]["iconBackgroundColor"] = serde_json::json!("#7559FF");
    assert_eq!(android(&manifest).id, coloured.id);
    // A different colour moves the Android cohort.
    manifest.json["host"]["android"]["iconBackgroundColor"] = serde_json::json!("#112233");
    assert_ne!(android(&manifest).id, coloured.id);
    // Non-Android cohorts are unaffected.
    assert_eq!(ios(&manifest).id, base_ios.id);
    assert!(ios(&manifest).inputs.get("iconBackgroundColor").is_none());
    std::fs::remove_dir_all(dir).unwrap();
}
