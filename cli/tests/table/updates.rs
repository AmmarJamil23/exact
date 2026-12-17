use super::{mobile::common::Fixture, run, Files};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

const PLAN: &str = "exact build linux --release --plan";
const PLAIN: &[u8] = b"component App:\n  view:\n    text \"Hello\"\n";
const LIVE: &[u8] = br#"type Facts = { seq: number, version: string }
component App:
  resource release = exactDelivery() as shape Facts
  state south = false
  state express = false
  action update:
    deliveryActivate()
  view:
    button "Update" press=update
"#;

fn bootstrap(f: &mut Fixture) -> Value {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    f.root.issued_at = now - 15;
    f.root.expires_at = now + 3600;
    json!({
        "domain":f.root.domain,"channel":f.root.channel,"origin":"https://updates.example/app",
        "root_version":1,"root_text":String::from_utf8(f.bootstrap().root_bytes).unwrap(),
        "target":"linux","runtime_abi":1,"plan_format":exact_plan::FORMAT_VERSION,"schema_version":1
    })
}

fn manifest(setting: Value) -> String {
    json!({"app":{"id":"test.app","name":"Example"},"host":{"linux":{"updates":setting}}})
        .to_string()
}

#[test]
fn seeded_linux_update_plan_binds_the_installed_product() {
    let boot = bootstrap(&mut Fixture::new());
    let bytes = boot.to_string();
    let app = manifest(json!({"mode":"nextLaunch"}));
    let files: Files = &[
        ("app.contract", PLAIN),
        ("app.json", app.as_bytes()),
        ("delivery.json", bytes.as_bytes()),
    ];
    let (result, dir) = run(PLAN, files);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    assert_eq!(result.result["signed"], false);
    let host = &result.result["host"];
    assert_eq!(host["runner"], "exact-linux-updates");
    let updates = &host["updates"];
    assert_eq!(updates["mode"], "nextLaunch");
    assert_eq!(
        updates["target"],
        exact_linux_api::Provider::Plain.protocol()
    );
    assert_ne!(host["protocol"], updates["target"]);
    assert_eq!(updates["embedded_bundle_id"].as_str().unwrap().len(), 64);
    assert!(!dir.0.join("target").exists());
    assert_ne!(run("exact build linux --plan", files).0.exit_code, 0);
    for cmd in ["exact check linux", PLAN] {
        assert_eq!(run(cmd, files).0.exit_code, 0);
        assert_ne!(run(cmd, &files[..2]).0.exit_code, 0);
        for (key, invalid) in [
            ("target", json!("ios-arm64")),
            ("channel", json!("another")),
            ("root_text", json!("unsigned")),
            ("embedded_bundle_id", json!("0".repeat(64))),
            ("grants", json!(["camera"])),
            ("runtime_abi", json!(2)),
        ] {
            let mut bad = boot.clone();
            bad[key] = invalid;
            let invalid = bad.to_string();
            assert_ne!(
                run(
                    cmd,
                    &[files[0], files[1], ("delivery.json", invalid.as_bytes())]
                )
                .0
                .exit_code,
                0,
                "{cmd} accepted {key}"
            );
        }
    }
    let plain = (
        "app.json",
        br#"{"app":{"id":"test.app","name":"Example"}}"#.as_slice(),
    );
    let (out, _) = run(PLAN, &[files[0], plain, ("delivery.json", b"unrelated")]);
    assert_eq!(out.result["host"]["runner"], "exact-linux-desktop");
    assert!(out.result["host"].get("updates").is_none());
}

#[test]
fn seeded_linux_live_updates_require_each_slot_meaning_once() {
    let boot = bootstrap(&mut Fixture::new()).to_string();
    for cmd in ["exact check linux", PLAN] {
        for (setting, ok) in [
            (
                json!({"mode":"live","slots":{"south":"direction.v1","express":"service.v1"}}),
                true,
            ),
            (
                json!({"mode":"live","slots":{"south":"direction.v1"}}),
                false,
            ),
            (
                json!({"mode":"live","slots":{"south":"service.v1","express":"service.v1"}}),
                false,
            ),
            (json!({"mode":"nextLaunch","slots":{}}), false),
            (json!({"mode":"live"}), false),
            (Value::Null, false),
        ] {
            let app = manifest(setting);
            let (out, _) = run(
                cmd,
                &[
                    ("app.contract", LIVE),
                    ("app.json", app.as_bytes()),
                    ("delivery.json", boot.as_bytes()),
                ],
            );
            assert_eq!(out.exit_code == 0, ok, "{cmd} {app} {:?}", out.findings);
            if ok && cmd == PLAN {
                assert_eq!(out.result["host"]["updates"]["mode"], "live");
            }
        }
    }
}

#[test]
fn seeded_linux_publication_checks_the_packages_and_the_installed_identity() {
    use super::{
        mobile::{Pair, CHECK, STAGE},
        Scratch,
    };
    use exact_linux_api as api;
    let mut f = Fixture::new();
    let mut boot = bootstrap(&mut f);
    let dir = Scratch::new(&[
        ("app.contract", LIVE),
        ("app.json", br#"{"app":{"id":"test.app","name":"Example"}}"#),
    ]);
    let plan = contract::compile_path(&dir.0.join("app.contract")).unwrap();
    let encode = |version, meaning| {
        let app = api::delivery::live_product(
            &dir.0,
            &plan,
            api::delivery::Release {
                version,
                build_number: None,
            },
            &[("south", meaning), ("express", "two")],
        )
        .unwrap();
        api::encode(&app, &plan).unwrap()
    };
    let package = encode("1", "one");
    f.envelope.target = api::Provider::Live.protocol();
    f.envelope.runtime_abi = 1;
    f.envelope.plan_format = exact_plan::FORMAT_VERSION;
    f.envelope.grants.clear();
    f.envelope.linked_capabilities.clear();
    boot["target"] = json!(f.envelope.target);
    boot["embedded_bundle_id"] = json!(exact_delivery::encode_hex(
        api::delivery::package::blob(&package).sha256
    ));
    let evolution = api::delivery::package::EVOLUTION;
    let assets = &[
        ("app.exact", package.as_slice()),
        ("evolution.json", evolution),
    ];
    for (candidate, state, pass) in [
        (package.as_slice(), evolution, true),
        (b"invalid".as_slice(), evolution, false),
        (encode("2", "one").as_slice(), evolution, false),
        (encode("1", "changed").as_slice(), evolution, false),
        (package.as_slice(), b"{}".as_slice(), false),
    ] {
        let pair = Pair::signed(
            &f,
            f.root.issued_at + 15,
            boot.to_string().into_bytes(),
            [
                (1, assets),
                (2, &[("app.exact", candidate), ("evolution.json", state)]),
            ],
        );
        let (out, _) = run(CHECK, &pair.inputs());
        assert_eq!(out.exit_code == 0, pass, "{:?}", out.findings);
        if pass {
            let command = format!(
                "{STAGE} --expect {}",
                out.result["comparison"].as_str().unwrap()
            );
            let (out, temp) = run(&command, &pair.inputs());
            assert_eq!(out.exit_code, 0, "{:?}", out.findings);
            assert!(temp.0.join("stage/candidate.json").is_file());
        }
    }
}

#[test]
fn seeded_linux_damage_to_the_launcher_cannot_change_the_origin() {
    use exact_linux_api::delivery::package::{blob, Stamp};
    use std::io::Cursor;
    let boot = bootstrap(&mut Fixture::new());
    let stamp = Stamp {
        bootstrap: serde_json::from_value(boot).unwrap(),
        embedded: blob(PLAIN),
    };
    let mut image = stamp.encode().unwrap();
    assert_eq!(
        Stamp::read(Cursor::new(&image)).unwrap().bootstrap,
        stamp.bootstrap
    );
    let at = image.windows(7).position(|w| w == b"updates").unwrap();
    for i in [at, image.len() - 44, image.len() - 12, image.len() - 1] {
        image[i] ^= 1;
        assert!(Stamp::read(Cursor::new(&image)).is_err());
        image[i] ^= 1;
    }
    assert!(Stamp::read(Cursor::new(&image[1..])).is_err());
    assert!(Stamp::read(Cursor::new(&image[..image.len() - 1])).is_err());
}
