use super::*;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

#[test]
fn world_stem_strips_exact_game_prefix_and_validates_names() {
    assert_eq!(world_stem("exact-game-plant-life").unwrap(), "plant-life");
    assert_eq!(world_stem("exact-game-drift").unwrap(), "drift");
    assert_eq!(world_stem("exact-game-greybox").unwrap(), "greybox");
    assert_eq!(world_stem("exact-game-custom").unwrap(), "custom");
    assert_eq!(world_stem("chronobounce").unwrap(), "chronobounce");
    assert!(world_stem("").is_err());
    assert!(world_stem("9bad").is_err());
    assert!(world_stem("../escape").is_err());
}

#[test]
fn seeded_unsupported_or_malformed_worlds_declarations_fail_closed() {
    // UI-only cases return Ok(None).
    assert_eq!(parse_worlds_value(&serde_json::json!({})).unwrap(), None);
    assert_eq!(
        parse_worlds_value(&serde_json::json!({ "worlds": null })).unwrap(),
        None
    );
    assert_eq!(
        parse_worlds_value(&serde_json::json!({ "worlds": {} })).unwrap(),
        None
    );

    // Valid single "world" succeeds.
    assert_eq!(
        parse_worlds_value(&serde_json::json!({
            "worlds": { "world": "exact-game-plant-life" }
        }))
        .unwrap(),
        Some(WorldSpec {
            package: "exact-game-plant-life".into(),
            stem: "plant-life".into(),
        })
    );

    // Seeded W1 failures: non-"world" key, two keys, non-object, non-string, empty string.
    for bad in [
        serde_json::json!({ "worlds": { "garden": "exact-game-plant-life" } }),
        serde_json::json!({ "worlds": { "world": "exact-game-plant-life", "extra": "exact-game-drift" } }),
        serde_json::json!({ "worlds": ["exact-game-plant-life"] }),
        serde_json::json!({ "worlds": { "world": 42 } }),
        serde_json::json!({ "worlds": { "world": "" } }),
    ] {
        assert!(
            parse_worlds_value(&bad).is_err(),
            "expected fail-closed refusal for {bad}"
        );
    }
}

#[test]
fn generated_plant_life_world_table_links_only_plant_life_without_drift_greybox_or_apple_world() {
    let ws = root();
    let tmp = tempfile::tempdir().unwrap();
    let gen = generate_world_table(&ws, &ws.join("apps/plant-life"), tmp.path())
        .unwrap()
        .expect("plant-life declares a world");
    assert_eq!(gen.spec.package, "exact-game-plant-life");
    assert_eq!(gen.spec.stem, "plant-life");

    let cargo_toml = fs::read_to_string(&gen.manifest).unwrap();
    let lib_rs = fs::read_to_string(tmp.path().join("src/lib.rs")).unwrap();
    assert!(
        cargo_toml.contains("exact-game-plant-life ="),
        "{cargo_toml}"
    );
    assert!(
        cargo_toml.contains("features = [\"frame-pacing\"]"),
        "{cargo_toml}"
    );
    assert!(!cargo_toml.contains("exact-game-drift"), "{cargo_toml}");
    assert!(!cargo_toml.contains("exact-game-greybox"), "{cargo_toml}");
    assert!(!cargo_toml.contains("exact-apple-world"), "{cargo_toml}");
    assert!(
        lib_rs.contains("exact_game_plant_life::hosted_world"),
        "{lib_rs}"
    );
    assert!(lib_rs.contains("EXACT_VULKAN_BUNDLE_SHA256"), "{lib_rs}");
    assert!(lib_rs.contains("open_aaudio_stream"), "{lib_rs}");
    assert!(lib_rs.contains("fn open_audio("), "{lib_rs}");
    assert!(!lib_rs.contains("exact_game_drift"), "{lib_rs}");
    assert!(!lib_rs.contains("exact_game_greybox"), "{lib_rs}");

    // Hello app generates None (0 B world cost).
    let hello_tmp = tempfile::tempdir().unwrap();
    assert!(
        generate_world_table(&ws, &ws.join("apps/hello"), hello_tmp.path())
            .unwrap()
            .is_none()
    );
}
