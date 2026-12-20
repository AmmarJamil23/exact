use super::{Libraries, Pin};
use crate::native_views::{
    sdk_tests::{resource_app, run},
    stage_android_native_views,
};

#[test]
fn seeded_shared_maven_pins_name_both_import_chains_on_conflict() {
    let mut graph = Libraries::default();
    let pin = |version: &str, digest: &str| Pin {
        module: "example:Leaf".into(),
        version: version.into(),
        digest: digest.into(),
        via: format!("example:Scan:1 -> example:Leaf:{version}"),
    };
    graph.merge("local/one", pin("1", "a")).unwrap();
    graph.merge("local/two", pin("1", "a")).unwrap();
    assert_eq!(graph.pins.len(), 1);
    for conflicting in [pin("2", "a"), pin("1", "b")] {
        let err = graph.merge("local/two", conflicting).unwrap_err();
        assert!(
            err.contains("local/one -> example:Scan:1 -> example:Leaf:1")
                && err.contains("local/two -> example:Scan:1 -> example:Leaf:"),
            "{err}"
        );
    }
}

#[test]
fn seeded_aar_lists_components_and_queries_alongside_other_refusals() {
    let (tmp, plan) = resource_app();
    let root = tmp.path().join("app");
    let out = tmp.path().join("stage");
    run(
        &root,
        "python3",
        &[
            "-I",
            "-c",
            r#"
from pathlib import Path
import json, zipfile

app = Path('app.json')
config = json.loads(app.read_text())
config['android'] = {'permissions': ['android.permission.INTERNET']}
app.write_text(json.dumps(config))

manifest = '''<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="example.map">
    <queries>
        <intent><action android:name="example.SYNC"/></intent>
        <package android:name="example.account"/>
    </queries>
    <application android:supportsRtl="true">
        <provider android:name="example.SessionProvider"/>
        <activity android:name="example.SignIn"/>
        <service/>
        <activity android:name="bad&#10;name"/>
    </application>
    <uses-feature android:name="android.hardware.wifi" android:required="false"/>
    <uses-permission android:name="android.permission.INTERNET"/>
    <uses-permission android:name="android.permission.ACCESS_FINE_LOCATION"/>
    <uses-permission android:name="android.permission.ACCESS_COARSE_LOCATION"/>
</manifest>'''
one = Path('modules/one/android')
damaged = one/'unreadable.aar'
with zipfile.ZipFile(damaged, 'w') as z:
    for name in ['AndroidManifest.xml', 'res/raw/text.txt', 'classes.jar']:
        z.writestr(name, 'before')
damaged.write_bytes(damaged.read_bytes().replace(b'before', b'broken'))
with zipfile.ZipFile(one/'map.aar', 'w') as z:
    z.writestr('AndroidManifest.xml', manifest)
    for path in ['proguard.txt', 'jni/arm64-v8a/librender.so', 'prefab/modules/render/include/map.hpp',
                 'assets/map.json', 'res/../escape.xml', 'libs/empty.jar']:
        z.writestr(path, 'data')
two = Path('modules/two/android')
(two/'broken.aar').write_bytes(b'invalid')
(two/'empty.jar').write_bytes(b'invalid')
with zipfile.ZipFile(two/'invalid.aar', 'w') as z:
    z.writestr('AndroidManifest.xml', '<')
for module in [one, two]:
    with zipfile.ZipFile(module/'widgets.aar', 'w') as z:
        z.writestr('AndroidManifest.xml', manifest)
"#,
        ],
    );
    let report = stage_android_native_views(&plan, &root, &out).unwrap_err();
    assert!(!out.exists());

    let expect_issue = |path: &str, problem: &str, remedy: &str| {
        assert!(
            report
                .lines()
                .any(|line| line.contains(path) && line.contains(problem) && line.contains(remedy)),
            "{path} lacks {problem} or {remedy} in {report}"
        );
    };
    for path in [
        "one -> unreadable.aar!/AndroidManifest.xml",
        "one -> unreadable.aar!/res/raw/text.txt",
        "one -> unreadable.aar!/classes.jar",
        "one -> map.aar!/libs/empty.jar",
        "two -> broken.aar",
        "two -> empty.jar",
        "two -> invalid.aar!/AndroidManifest.xml",
    ] {
        expect_issue(&format!("local/{path}:"), "Supply", "valid");
    }
    for error in ["Traceback", "Set a qualified package name"] {
        assert!(!report.contains(error), "{report}");
    }

    let path = "local/one -> map.aar!/AndroidManifest.xml";
    for declaration in [
        "contribution application.",
        "application/provider example.SessionProvider",
        "application/service.",
        "application/activity example.SignIn",
        "queries/intent/action example.SYNC",
        "queries/package example.account",
        "uses-feature android.hardware.wifi",
    ] {
        expect_issue(path, declaration, "Use a library");
    }
    assert!(report.contains(r"application/activity bad\nname"));
    for (file, remedy) in [
        ("proguard.txt", "without consumer shrinker rules"),
        (
            "jni/arm64-v8a/librender.so",
            "without native shared objects",
        ),
        (
            "prefab/modules/render/include/map.hpp",
            "without Prefab files",
        ),
        ("res/../escape.xml", "supported resource paths"),
        ("assets/map.json", "without embedded assets"),
    ] {
        expect_issue(
            &format!("local/one -> map.aar!/{file}:"),
            "unsupported",
            remedy,
        );
    }

    assert!(!report.contains("INTERNET"));
    assert_eq!(report.matches("missing approval").count(), 6, "{report}");
    for archive in ["one -> map", "one -> widgets", "two -> widgets"] {
        let path = format!("local/{archive}.aar!/AndroidManifest.xml");
        for name in ["ACCESS_FINE_LOCATION", "ACCESS_COARSE_LOCATION"] {
            expect_issue(&path, name, "app.json android.permissions");
        }
    }
}
