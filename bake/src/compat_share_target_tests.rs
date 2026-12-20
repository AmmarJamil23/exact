//! LLP 1133.024 D1: `share_target` cohort identity across Apple (iOS, macOS,
//! tvOS, watchOS) and Android, and malformed `share_target.hosts` refusals.

use super::{compatibility_with_trust, Manifest};
use serde_json::json;

fn app(name: &str) -> crate::TempDir {
    let dir = std::env::temp_dir().join(format!(
        "exact-compat-share-target-{name}-{}",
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
    crate::TempDir(dir)
}

#[test]
fn share_target_claim_and_hosts_scope_cohorts_per_target() {
    let dir = app("scope");
    let none = Manifest::read(&dir).unwrap();
    let mut base = none.clone();
    base.json["share_target"] = json!({
        "action": "/share",
        "params": { "text": "text" }
    });
    let build = |platform: &str, target: &str, m: &Manifest| {
        compatibility_with_trust(&dir, platform, target, m, Some(""), "development").unwrap()
    };
    let with_hosts = |hosts: serde_json::Value| {
        let mut m = base.clone();
        m.json["share_target"]["hosts"] = hosts;
        m
    };

    let ios = |m: &Manifest| build("ios", "aarch64-apple-ios", m);
    let mac = |m: &Manifest| build("macos", "aarch64-apple-darwin", m);
    let tvos = |m: &Manifest| build("ios", "aarch64-apple-tvos", m);
    let watchos = |m: &Manifest| build("ios", "aarch64-apple-watchos", m);
    let android = |m: &Manifest| build("android", "aarch64-linux-android", m);
    let linux = |m: &Manifest| build("linux", "x86_64-unknown-linux-gnu", m);
    let windows = |m: &Manifest| {
        let mut m = m.clone();
        m.json["deploy"]["store"]["windows"] = json!("0");
        build("windows", "x86_64-pc-windows-msvc", &m)
    };
    let web = |m: &Manifest| build("web", "wasm32-unknown-unknown", m);

    // Omitted and explicit `"delivered"` produce the same Apple cohort; `"acknowledged"` moves it.
    let omitted_ios = ios(&base);
    assert_eq!(omitted_ios.inputs["shareTarget"], json!(true));
    assert!(omitted_ios.inputs.get("shareTargetClaim").is_none());
    let mut delivered = base.clone();
    delivered.json["share_target"]["claim"] = json!("delivered");
    let delivered_ios = ios(&delivered);
    assert!(delivered_ios.inputs.get("shareTargetClaim").is_none());
    assert_eq!(delivered_ios.id, omitted_ios.id);
    let mut ack = base.clone();
    ack.json["share_target"]["claim"] = json!("acknowledged");
    let ack_ios = ios(&ack);
    assert_eq!(ack_ios.inputs["shareTargetClaim"], "acknowledged");
    assert_ne!(ack_ios.id, omitted_ios.id);

    // The iOS extension embeds its handler. Other hosts still open the same route.
    let mut handled = base.clone();
    handled.json["share_target"]["handle"] = json!("submitShared");
    let handler_id = ios(&handled).id;
    assert_ne!(handler_id, omitted_ios.id);
    assert_eq!(mac(&handled).id, mac(&base).id);
    handled.json["share_target"]["handle"] = json!("correctScore");
    assert_ne!(ios(&handled).id, handler_id);

    // Included hosts match omitted hosts; excluded Apple hosts match having no share_target.
    let native = with_hosts(json!(["ios", "macos", "android"]));
    assert_eq!(ios(&native).id, omitted_ios.id);
    assert_eq!(mac(&native).id, mac(&base).id);
    let ios_only = with_hosts(json!(["ios"]));
    let mac_only = with_hosts(json!(["macos"]));
    let web_only = with_hosts(json!(["web"]));
    assert_eq!(ios(&ios_only).id, omitted_ios.id);
    assert!(mac(&ios_only).inputs.get("shareTarget").is_none());
    assert_eq!(mac(&ios_only).id, mac(&none).id);
    assert!(ios(&web_only).inputs.get("shareTarget").is_none());
    assert_eq!(ios(&web_only).id, ios(&none).id);
    let mut ack_web_only = ack.clone();
    ack_web_only.json["share_target"]["hosts"] = json!(["web"]);
    assert!(ios(&ack_web_only).inputs.get("shareTarget").is_none());
    assert!(ios(&ack_web_only).inputs.get("shareTargetClaim").is_none());
    assert_eq!(ios(&ack_web_only).id, ios(&none).id);

    // The extension alone pulls in sharing on iOS and macOS. An outgoing
    // share still needs the product on a target without an extension.
    let hello = contract::compile(include_str!("../../apps/hello/app.contract")).unwrap();
    let sender = contract::compile(
        "component A\n  action go\n    share(text=\"hi\")\n  view\n    button \"Share\" press=go\n",
    )
    .unwrap();
    let links_share = |plan: &exact_plan::Plan, compat: &crate::Compat| {
        crate::link::production_uses(&dir, plan, std::iter::empty(), &compat.inputs, false)
            .has(exact_runner::Capability::Share)
    };
    assert!(links_share(&hello, &omitted_ios));
    assert!(links_share(&hello, &mac(&base)));
    assert!(!links_share(&hello, &ios(&web_only)));
    let targets = [&base, &handled, &native, &ios_only, &mac_only, &web_only];
    for check in [&tvos as &dyn Fn(&Manifest) -> crate::Compat, &watchos] {
        let absent = check(&none);
        for other in targets.into_iter().chain([&ack, &ack_web_only]) {
            let got = check(other);
            assert!(!links_share(&hello, &got));
            assert!(links_share(&sender, &got));
            assert!(got.inputs.get("shareTarget").is_none());
            assert!(got.inputs.get("shareTargetClaim").is_none());
            assert_eq!(got.id, absent.id);
        }
    }

    // Android preserves origin/main's absent encoding for absent, omitted, and included targets,
    // and records `shareTarget: false` when `hosts` explicitly excludes Android so base-commit
    // receipts flag the removed intent filter.
    let omitted_android = android(&none);
    assert!(omitted_android.inputs.get("shareTarget").is_none());
    let mobile_web = with_hosts(json!(["android", "web"]));
    for included in [&base, &handled, &native, &mobile_web] {
        let got = android(included);
        assert!(got.inputs.get("shareTarget").is_none());
        assert_eq!(got.id, omitted_android.id);
    }
    let excluded_android = android(&web_only);
    assert_eq!(excluded_android.inputs["shareTarget"], json!(false));
    assert_ne!(excluded_android.id, omitted_android.id);
    for excluded in [&ios_only, &with_hosts(json!(["ios", "macos"]))] {
        let got = android(excluded);
        assert_eq!(got.inputs["shareTarget"], json!(false));
        assert_eq!(got.id, excluded_android.id);
    }

    // Linux, Windows, and Web preserve origin/main's absent encoding across all share_target shapes.
    let other_hosts: [&dyn Fn(&Manifest) -> crate::Compat; 3] = [&linux, &windows, &web];
    for check in other_hosts {
        let absent = check(&none);
        assert!(absent.inputs.get("shareTarget").is_none());
        for other in targets {
            let got = check(other);
            assert!(got.inputs.get("shareTarget").is_none());
            assert_eq!(got.id, absent.id);
        }
    }

    // Malformed `share_target.hosts` is refused both when reading app.json and in compat.
    for bad in [
        json!("ios"),
        serde_json::Value::Null,
        json!([]),
        json!(["windows"]),
        json!(["ios", "ios"]),
        json!([1]),
    ] {
        let m = with_hosts(bad.clone());
        let err = compatibility_with_trust(
            &dir,
            "ios",
            "aarch64-apple-ios",
            &m,
            Some(""),
            "development",
        )
        .unwrap_err();
        assert!(err.contains("share_target.hosts"), "{bad}: {err}");
        std::fs::write(
            dir.join("app.json"),
            json!({
                "name": "Share",
                "app": { "id": "dev.test.share", "name": "Share" },
                "share_target": m.json["share_target"],
            })
            .to_string(),
        )
        .unwrap();
        let read_err = Manifest::read(&dir).unwrap_err();
        assert!(read_err.contains("share_target.hosts"), "{bad}: {read_err}");
    }
}
