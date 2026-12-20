use super::{verify, HashSet, Plan};
use std::fmt::Write;

// A missing, undefined or local symbol cannot serve as a JNI export. A weak definition can.
fn check_packages(plan: &Plan, readers: &[(&str, &[&str], bool)]) {
    let count: usize = readers
        .iter()
        .map(|(_, methods, _)| 1 + methods.len())
        .sum();
    for kinds in [
        [None, Some('T')],
        [Some('U'), Some('T')],
        [Some('t'), Some('W')],
    ] {
        for mask in 0..(1 << count) {
            let mut bits = (0..count).map(|i| mask & (1 << i) != 0);
            let mut valid = true;
            let mut installed = |required| {
                let present = bits.next().unwrap();
                valid &= present == required;
                present
            };
            let mut classes = HashSet::new();
            let mut symbols = String::new();
            for &(class, methods, required) in readers {
                if installed(required) {
                    classes.insert(format!("exact.android.{class}"));
                }
                let jni = class.replace('.', "_");
                for method in methods {
                    if let Some(kind) = kinds[usize::from(installed(required))] {
                        writeln!(symbols, "00000100 {kind} Java_exact_android_{jni}_{method}")
                            .unwrap();
                    }
                }
            }
            for table in [symbols.as_str(), symbols.trim_end()] {
                assert_eq!(
                    verify(plan, false, &classes, table).is_ok(),
                    valid,
                    "expected {readers:?}, packaged {classes:?} and\n{symbols}"
                );
            }
        }
    }
}

#[test]
fn each_screen_reader_needs_its_own_class_and_export() {
    for wake in ["", r#" wakelock="screen""#] {
        for lock in ["", r#" orientationlock="current""#] {
            let source = format!("component App:\n  view:\n    column{wake}{lock}\n");
            let plan = contract::compile(&source).unwrap();
            check_packages(
                &plan,
                &[
                    ("power.WakeNative", &["takeDelta"], !wake.is_empty()),
                    ("OrientationNative", &["sample"], !lock.is_empty()),
                ],
            );
        }
    }
}

#[test]
fn only_date_apps_ship_the_native_picker() {
    for (control, required) in [
        ("text \"Hello\"", false),
        ("input type=\"text\" aria-label=\"Name\"", false),
        ("input type=\"date\" aria-label=\"Date\"", true),
        ("input type=\"time\" aria-label=\"Time\"", false),
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {control}\n")).unwrap();
        let stub = ["exact.android.ExactPickerHostStubKt".to_owned()].into();
        assert!(verify(&plan, false, &stub, "").is_err());
        check_packages(&plan, &[("ExactPickerHost", &[], required)]);
    }
}

#[test]
fn every_windowed_list_needs_the_complete_placement_bridge_and_plain_apps_omit_it() {
    let exports = ["scale", "answer", "scroll"];
    let chat = include_str!("../../../hybrid/tests/fixtures/list-placement/app.contract");
    let start = chat.replace(r#"scroll-start="end" scrollFollowEnd=true"#, "");
    for (source, selected) in [
        ("component App:\n  view:\n    text \"Hello\"\n", false),
        (start.as_str(), true),
        (chat, true),
    ] {
        let plan = contract::compile(source).unwrap();
        check_packages(&plan, &[("PlacementNative", &exports, selected)]);
    }
}

#[test]
fn wall_clock_needs_both_sides_only_when_exact_time_is_read() {
    for reads in [false, true] {
        let source = if reads {
            "component App:\n  resource wall = exactTime()\n  view:\n    text wall.timeZone\n"
        } else {
            "component App:\n  view:\n    text \"Hello\"\n"
        };
        let plan = contract::compile(source).unwrap();
        check_packages(&plan, &[("WallClockNative", &["create", "refresh"], reads)]);
    }
}

#[test]
fn open_url_requires_both_sides_of_the_bridge_and_hello_links_neither() {
    let open = contract::compile(
        "component App:\n  action go:\n    openURL(\"app-settings:\")\n  view:\n    button press=go:\n      text \"Settings\"\n",
    ).unwrap();
    let hello = contract::compile_path(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract"),
    )
    .unwrap();
    for (plan, required) in [(&open, true), (&hello, false)] {
        check_packages(plan, &[("OpenUrlNative", &["take"], required)]);
    }
}

#[test]
fn root_settings_require_both_the_class_and_export_only_for_persisted_slots() {
    for persist in [false, true] {
        let marker = if persist { " persist" } else { "" };
        let plan = contract::compile(&format!(
            "component App\n  state count = 0{marker}\n  view\n    text `${{count}}`\n"
        ))
        .unwrap();
        check_packages(&plan, &[("SettingsNative", &["createApp"], persist)]);
    }
}
