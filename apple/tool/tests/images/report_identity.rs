use super::*;
use serde_json::json;

#[test]
#[ignore = "disposes and reconstructs UIKit sessions in a private simulator"]
fn image_reports_stay_with_the_disposed_view() -> Result<()> {
    let start = Instant::now();
    hourly::catalogue(true)?;
    let name = format!("image-report-identity-{}", std::process::id());
    let source = root().join("target").join(&name);
    fs::create_dir_all(&source).map_err(|e| e.to_string())?;
    fs::copy(
        root().join("apps/apple-images/app.json"),
        source.join("app.json"),
    )
    .map_err(|e| e.to_string())?;
    let plan = source.join("app.contract");
    fs::write(&plan, include_str!("report-identity.contract")).map_err(|e| e.to_string())?;
    let mut products = Vec::new();
    for (profile, development) in [("development", true), ("release", false)] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            &name,
            &plan,
        )?;
        products.push((profile, product));
    }
    let simulator_start = Instant::now();
    let mut device = Simulator::named(&name)?;
    let result = (|| -> Result<Vec<Value>> {
        let mut readbacks = Vec::new();
        for (profile, product) in &products {
            device.install(product)?;
            let row = device.launch_once(
                product,
                "image-report-identity.json",
                &["--image-accessibility-suite", "--image-report-identity"],
            )?;
            eprintln!("{profile}: {row}");
            readbacks.push(row);
        }
        Ok(readbacks)
    })();
    let deleted = device.delete();
    eprintln!(
        "image report identity: {:.2} s simulator, {:.2} s total",
        simulator_start.elapsed().as_secs_f64(),
        start.elapsed().as_secs_f64()
    );
    let readbacks = result?;
    deleted?;
    for row in &readbacks {
        check_readback(row);
    }
    Ok(())
}

fn check_readback(row: &Value) {
    assert!(row["error"].is_null(), "could not stage reports: {row}");
    assert_eq!(row["session"], 2);
    assert_eq!(
        row["beforeOwnReport"],
        json!({
            "sizeStillCold": true,
            "ownSizeStillPending": true,
            "oldSessionDisposed": true,
            "oldScrollsSent": 0,
            "replacementScrollsSent": 0,
            "replacementEdge": "Edges: 0",
        }),
        "old reports changed the replacement: {row}"
    );
    assert_eq!(row["scrollsBeforeOwnScroll"], 0, "{row}");
    assert_eq!(row["ownScrollsSent"], 1, "{row}");
    assert_eq!(row["edge"], "Edges: 1", "{row}");
    assert_eq!(row["refusal"], "", "{row}");
    for (actual, expected) in [
        ("replacementHeight", "naturalHeight"),
        ("offset", "expectedOffset"),
    ] {
        assert!(
            (row[actual].as_f64().unwrap() - row[expected].as_f64().unwrap()).abs() <= 1.,
            "{actual}: {row}"
        );
    }
    assert_eq!(
        (
            &row["oldSizesAfterDispose"],
            &row["oldScrollsAfterDispose"],
            &row["oldObserverAfterDispose"]
        ),
        (&json!(0), &json!(0), &json!(false)),
        "dispose left reports from the old view pending: {row}"
    );
}
