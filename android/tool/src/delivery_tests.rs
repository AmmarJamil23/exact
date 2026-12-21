use crate::delivery::{inputs, JAVA};
use crate::delivery_fixture::{app_with, key, now, signed_root, DAY};
use crate::Product;

#[test]
fn apps_without_delivery_json_keep_their_inputs() {
    let workspace = crate::workspace().unwrap();
    let app = tempfile::tempdir().unwrap();
    assert_eq!(
        inputs(&workspace, Product::Hello, app.path()).unwrap(),
        None
    );
    assert_eq!(
        inputs(&workspace, Product::Hello, &workspace.join("apps/hello")).unwrap(),
        None,
        "Hello carries no delivery.json, so its APK inputs are unchanged"
    );
}

#[test]
fn delivery_json_selects_the_java_source_and_the_asset() {
    let workspace = crate::workspace().unwrap();
    let app = app_with(&signed_root(&key(), now() - DAY));
    let opted = inputs(&workspace, Product::Hello, app.path())
        .unwrap()
        .unwrap();
    assert_eq!(opted.java, workspace.join(JAVA));
    assert!(opted.java.is_file());
    let stored: exact_delivery::DeliveryBootstrap =
        serde_json::from_slice(&opted.bootstrap).unwrap();
    assert_eq!(stored.origin, "https://updates.example/app");
    assert_eq!(
        inputs(&workspace, Product::Reference, app.path()).unwrap(),
        None
    );
}

#[test]
fn opted_in_hello_is_measured_against_its_own_row() {
    let ledger = crate::ledger::Ledger::read(include_str!("../../ledger.toml")).unwrap();
    let hello = ledger.row(Product::Hello);
    let plain = hello.ceiling;
    let opted = ledger.hello_delivery.ceiling;
    assert_eq!(plain.plan, 4096, "plain Hello keeps its plan ceiling");
    // A bootstrap of a few KiB fits beside the plan, and the verifier and its entries fit
    // beside the library.
    assert!(opted.plan >= plain.plan + 8192, "{opted:?}");
    assert!(opted.library > plain.library && opted.dex > plain.dex && opted.apk > plain.apk);
    let bootstrap = vec![b' '; 5 * 1024];
    let measured = crate::Sizes {
        plan: hello.measured.plan + bootstrap.len() as u64,
        ..hello.measured
    };
    assert!(
        measured.check(plain).is_err(),
        "plain row refuses a 5 KiB bootstrap"
    );
    measured.check(opted).unwrap();
    assert!(ledger.hello_delivery.measured.check(plain).is_err());
}

#[test]
fn seeded_forged_or_expired_delivery_json_is_refused() {
    let workspace = crate::workspace().unwrap();
    let root = signed_root(&key(), now() - DAY);
    let signature = root.trim_end().rfind(' ').unwrap() + 1;
    let flipped = if &root[signature..=signature] == "0" {
        "1"
    } else {
        "0"
    };
    let forged = format!("{}{flipped}{}", &root[..signature], &root[signature + 1..]);
    let expired = signed_root(&key(), now() - 200 * DAY);
    for (root, reason) in [(forged, "InsufficientSignatures"), (expired, "RootExpired")] {
        let app = app_with(&root);
        let error = inputs(&workspace, Product::Hello, app.path()).unwrap_err();
        assert!(
            error.contains("invalid") && error.contains(reason),
            "expected {reason}, got {error}"
        );
        println!("seed refused: {error}");
    }
}
