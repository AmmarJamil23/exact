use super::*;

const APP: &str = r#"use { AddressEntry, findContacts } from "local/contacts"
use addReminder from "local/reminders"
use { requestCamera, camera-preview } from "local/camera"
use { startListening, stopListening } from "local/speech"

component App:
  mutation people as shape AddressEntry[]
  mutation reminder as shape string
  mutation allowed as shape bool
  mutation listening as shape bool
  mutation words as shape string
  state message = ""
  action search:
    send people = findContacts(query="Shop")
  action add:
    send reminder = addReminder(title="Read", timeZone="America/Los_Angeles", year=2028, month=2, day=29, hour=16, minute=30)
  action enable:
    send allowed = requestCamera()
  action listen:
    send listening = startListening(locale="en-US")
  action finish:
    send words = stopListening()
  action unavailable(reason: string):
    message = reason
  view:
    column:
      button "Search" press=search
      button "Remind" press=add
      button "Allow camera" press=enable
      button "Listen" press=listen
      button "Finish" press=finish
      camera-preview(width="100%", height=160, unavailable=unavailable)
      text message
"#;

fn installed(check: impl Fn(&str, &Packages)) {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path();
    for name in ["contacts", "reminders", "camera", "speech"] {
        let root = app.join("modules").join(name);
        for (file, content) in local::install::files(name).unwrap() {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }
    let manifest = serde_json::json!({
        "app":{"name":"Device","id":"dev.exact.device"},
        "packages":["local/contacts", "local/reminders", "local/camera", "local/speech"],
        "grants":["contacts.read","reminders.write","media.camera","speech.recognize","media.microphone"],
        "apple":{"permissions":{
            "NSContactsUsageDescription":"Find a delivery contact.",
            "NSRemindersFullAccessUsageDescription":"Add shopping reminders.",
            "NSCameraUsageDescription":"Show a camera preview.",
            "NSMicrophoneUsageDescription":"Record a spoken note.",
            "NSSpeechRecognitionUsageDescription":"Transcribe notes."
        }}
    });
    let entry = app.join("app.contract");
    fs::write(app.join("app.json"), manifest.to_string()).unwrap();
    fs::write(&entry, APP).unwrap();
    for host in ["ios", "macos"] {
        let contract::PortCompiled::Ordinary(plan, _) =
            contract::compile_path_ported_for_target(&entry, host).unwrap()
        else {
            panic!()
        };
        let selected = if host == "ios" {
            ios(&plan, app)
        } else {
            macos(&plan, app)
        }
        .unwrap();
        assert_eq!(selected.providers.len(), 4);
        assert_eq!(selected.purposes.len(), 5);
        assert!(selected.calls && selected.views);
        check(host, &selected);
    }
}

#[test]
fn selects_each_device_provider_and_purpose() {
    installed(|_, _| {});
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "hourly: compiles the installed Swift device providers"]
fn builds_device_providers_for_both_apple_hosts() {
    installed(|host, pkg| {
        let (sdk_name, triple) = if host == "ios" {
            ("iphonesimulator", "arm64-apple-ios16.0-simulator")
        } else {
            ("macosx", "arm64-apple-macos14.0")
        };
        let sdk = crate::run("xcrun", &strings(&["--sdk", sdk_name, "--show-sdk-path"])).unwrap();
        let out = tempfile::tempdir().unwrap();
        let ctx = Build {
            out: out.path(),
            cache: out.path(),
            resources: out.path(),
            sdk: sdk.trim(),
            sdk_name,
            triple,
            has_exact_modules: false,
        };
        pkg.attach_swift(&ctx, &mut Vec::new(), false).unwrap();
    });
}
