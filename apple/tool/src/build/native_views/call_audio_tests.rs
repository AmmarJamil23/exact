use super::*;
use std::fs;

pub(super) fn call_provider(app: &Path, slug: &str) {
    let dir = app.join("modules").join(slug);
    fs::create_dir_all(dir.join("ios")).unwrap();
    fs::write(dir.join("ios/Provider.swift"), "").unwrap();
    fs::write(dir.join("module.contract"), "module:\n  requires media.microphone\n  requires media.microphone.background\n  present join() -> unit\n").unwrap();
}

#[test]
fn seeded_call_audio_follows_one_selected_provider() {
    use exact_apple_stamp::plist::render_info_plist;
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    let entry = app.join("app.contract");
    let hello = root().join("apps/hello");
    let mut manifest = contract::Manifest::read(&hello).unwrap();
    fs::copy(hello.join("app.contract"), &entry).unwrap();
    let compile = |doc: &serde_json::Value| {
        fs::write(app.join("app.json"), doc.to_string()).unwrap();
        contract::compile_path(&entry).unwrap()
    };
    let plist = |packages: &Packages, m: &contract::Manifest| {
        let mut opts = crate::build::publication::plist_options(
            &m.id,
            &m.name,
            false,
            false,
            false,
            vec![],
            m,
        )
        .unwrap();
        packages.apply_plist(&mut opts);
        render_info_plist(&opts)
    };
    let plain = compile(&manifest.json);
    let packages = ios(&plain, app).unwrap();
    let xml = plist(&packages, &manifest);
    assert!(!packages.selected() && packages.receipt.is_none());
    assert!(!xml.contains("UIBackgroundModes") && !xml.contains("NSMicrophoneUsageDescription"));
    call_provider(app, "voice");
    call_provider(app, "other");
    manifest.json["packages"] = json!(["local/voice", "local/other"]);
    let unused = compile(&manifest.json);
    let unlinked = ios(&unused, app).unwrap();
    assert_eq!(plain.encode(), unused.encode());
    assert_eq!(plist(&unlinked, &manifest), xml);
    assert!(!unlinked.selected() && unlinked.receipt.is_none());
    let grant = "media.microphone.background";
    manifest.json["grants"] = json!(["media.microphone", grant]);
    manifest.json["apple"]["permissions"]["NSMicrophoneUsageDescription"] =
        json!("  Talk while locked.  ");
    manifest.json["link"] = json!(["local/voice"]);
    let linked = compile(&manifest.json);
    crate::admit_ios_plan(&linked, app, false).unwrap();
    let voice = ios(&linked, app).unwrap();
    let xml = plist(&voice, &manifest);
    assert!(xml.contains("<key>UIBackgroundModes</key><array><string>audio</string></array>"));
    assert!(
        xml.contains("<key>NSMicrophoneUsageDescription</key><string>Talk while locked.</string>")
    );
    assert!(
        !xml.contains("BGTaskSchedulerPermittedIdentifiers")
            && !xml.contains("ExactCapturesInBackground")
    );
    assert!(voice.providers[0]
        .bindings
        .contains("guard context.userActivation && context.foreground"));

    manifest.json["background_tasks"] = json!([{"id":"sync","kind":"refresh","handler":"sync"}]);
    let mut stamped = exact_apple_stamp::plist::PlistOptions::minimal(&manifest.id, &manifest.name)
        .with_background_tasks(&manifest)
        .unwrap();
    voice.apply_plist(&mut stamped);
    assert_eq!(stamped.background_modes, ["audio", "fetch"]);
    assert_eq!(stamped.background_task_identifiers.len(), 1);
    manifest
        .json
        .as_object_mut()
        .unwrap()
        .remove("background_tasks");
    manifest.json["link"] = json!([]);
    let errors = crate::admit_ios_plan(&compile(&manifest.json), app, false).unwrap_err();
    assert!(
        errors.iter().any(|e| e.message.contains(grant)),
        "{errors:?}"
    );
    manifest.json["link"] = json!(["local/voice", "local/other"]);
    let errors = crate::admit_ios_plan(&compile(&manifest.json), app, false).unwrap_err();
    assert!(
        errors.iter().any(|e| ["local/voice", "local/other", grant]
            .iter()
            .all(|name| e.message.contains(name))),
        "{errors:?}"
    );

    manifest.json["link"] = json!(["local/voice"]);
    let conflict = |doc: &serde_json::Value, source: &str| {
        let errors = crate::admit_ios_plan(&compile(doc), app, false).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains(source) && e.message.contains("AVAudioSession")),
            "{source}: {errors:?}"
        );
    };
    let mut speech = manifest.json.clone();
    speech["packages"] = json!(["local/voice", "local/speech"]);
    speech["grants"] = json!(["media.microphone", grant, "speech.recognize"]);
    speech["apple"]["permissions"]["NSSpeechRecognitionUsageDescription"] =
        json!("Transcribe notes.");
    for (path, content) in local::install::files("speech").unwrap() {
        let path = app.join("modules/speech").join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    let declaration = app.join("modules/voice/module.contract");
    let voice = fs::read_to_string(&declaration).unwrap();
    fs::write(
        &declaration,
        format!("{voice}  requires speech.recognize\n"),
    )
    .unwrap();
    speech["link"] = json!(["local/voice"]);
    crate::admit_ios_plan(&compile(&speech), app, false).unwrap();
    speech["link"] = speech["packages"].clone();
    conflict(&speech, "local/speech");
    fs::write(&declaration, voice).unwrap();
    conflict(&speech, "local/speech");
    let mut playback = manifest.json.clone();
    playback["audio_session"] = json!("playback");
    conflict(&playback, "audio_session");
    fs::write(
        &entry,
        "component App:\n  view:\n    video \"assets/demo.mp4\"\n",
    )
    .unwrap();
    conflict(&manifest.json, "video");
}

#[test]
fn seeded_call_audio_refuses_undeclared_background_modes() {
    use serde_json::json;
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    let plan = contract::compile("component App:\n  view:\n    text \"Talk\"\n").unwrap();
    let mut doc = json!({"app":{"id":"org.example.talk","name":"Talk"}});
    let check = |doc: &serde_json::Value| {
        fs::write(app.join("app.json"), doc.to_string()).unwrap();
        crate::admit_ios_plan(&plan, app, false)
    };
    for mode in ["audio", "voip", "unknown", "fetch", "processing"] {
        doc["host"]["ios"]["backgroundModes"] = json!([mode]);
        let errors = check(&doc).unwrap_err();
        if mode == "audio" {
            let error = local::release(app, &plan, Target::Ios).unwrap_err();
            assert!(error.contains("media.microphone.background"), "{error}");
        }
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("host.ios.backgroundModes")
                    && e.message.contains(mode)
                    && (mode != "audio" || e.message.contains("media.microphone.background"))),
            "{errors:?}"
        );
    }
    doc["host"]["ios"]["backgroundModes"] = json!(["fetch", "processing"]);
    doc["background_tasks"] = json!([
        {"id":"sync","kind":"refresh","handler":"sync"},
        {"id":"upload","kind":"processing","handler":"upload"}
    ]);
    check(&doc).unwrap();
}

#[test]
fn seeded_resident_refuses_manual_call_audio_before_publication() {
    use crate::build::resident::Resident;
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    fs::write(
        app.join("app.contract"),
        "component App:\n  view:\n    text \"Hello\"\n",
    )
    .unwrap();
    fs::write(app.join("app.json"), r#"{"app":{"id":"org.example.talk","name":"Talk"},"host":{"ios":{"backgroundModes":["audio"]}}}"#).unwrap();
    let (plan, map) = contract::compile_path_mapped(&app.join("app.contract")).unwrap();
    let error = crate::build::resident::admit(&plan, &map, app, app, None)
        .err()
        .unwrap();
    assert!(
        error.to_string().contains("media.microphone.background"),
        "{error}"
    );
    let error = Resident::preflight("talk", app).unwrap_err();
    assert!(
        error.to_string().contains("media.microphone.background"),
        "{error}"
    );
}
