use super::*;

const APP: &str = r#"use { AddressEntry, findContacts } from "local/contacts"
use listFiles from "local/storage"
use addReminder from "local/reminders"
use { requestCamera, camera-preview } from "local/camera"
use { startListening, stopListening } from "local/speech"

component App:
  mutation names as shape string[]
  mutation people as shape AddressEntry[]
  mutation reminder as shape string
  mutation allowed as shape bool
  mutation listening as shape bool
  mutation words as shape string
  state message = ""
  action search:
    send names = listFiles(cache=false)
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
    for name in ["contacts", "reminders", "camera", "speech", "storage"] {
        let root = app.join("modules").join(name);
        for (file, content) in local::install::files(name).unwrap() {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
    }
    let manifest = serde_json::json!({
        "app":{"name":"Device","id":"dev.exact.device"},
        "packages":["local/contacts", "local/reminders", "local/camera", "local/speech","local/storage"],
        "grants":["contacts.read","reminders.write","media.camera","speech.recognize","media.microphone","storage.files"],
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
        assert_eq!(selected.providers.len(), 5);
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

#[cfg(target_os = "macos")]
#[test]
fn storage_appends_without_losing_a_record_and_rejects_paths_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let source = local::install::files("storage")
        .unwrap()
        .into_iter()
        .find(|(name, _)| name == "apple/Files.swift")
        .unwrap()
        .1;
    let cases = r#"let root = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let files = AppFiles(root: root)
let data = Data(repeating: 201, count: 120000)
try files.locked { try $0.write("photo.jpg", data, append: false) }
let saved = try files.locked {try $0.read("photo.jpg")}
precondition(saved == data)
DispatchQueue.concurrentPerform(iterations: 32) { i in
  try! files.locked { try $0.write("queue", Data([UInt8(i)]), append: true) }
}
let log = try files.locked { try $0.read("queue") }
precondition(log.sorted() == Array<UInt8>(0..<32))
try FileManager.default.createSymbolicLink(at: root.appendingPathComponent("escape"), withDestinationURL: root.appendingPathComponent("queue"))
for name in ["escape", "../bad", ".hidden", "bad\\x", "/tmp/test", "", "a\n"] {
    let accepted = try? files.locked { try $0.write(name, data, append: false); return true }
    precondition(accepted == nil)
}
let names = try files.locked {try $0.list()}
precondition(names == ["photo.jpg", "queue"])
let removed = try files.locked { try $0.remove("photo.jpg") }
precondition(removed)
let again = try files.locked { try $0.remove("photo.jpg") }
precondition(!again)

"#;
    let main = dir.path().join("main.swift");
    fs::write(&main, source + cases).unwrap();
    let result = std::process::Command::new("xcrun")
        .arg("swift")
        .arg(main)
        .arg(dir.path().join("files"))
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn notes_links_static_device_info_only_on_ios() {
    use exact_pkg_device::PACKAGE_ID;
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let entry = root.join("app.contract");
    fs::write(
        root.join("app.json"),
        serde_json::json!({"app":{"id":"dev.exact.notes","name":"Notes"},"packages":[PACKAGE_ID]})
            .to_string(),
    )
    .unwrap();
    let compile = |host, source: &str| {
        fs::write(&entry, source).unwrap();
        let contract::PortCompiled::Ordinary(plan, _) =
            contract::compile_path_ported_for_target(&entry, host).unwrap()
        else {
            panic!("expected an ordinary app")
        };
        plan
    };
    let read = &format!(
        r#"use getInfo, DeviceInfo from "{PACKAGE_ID}"

component App:
  state summary = "Not read"
  mutation info as shape DeviceInfo then show
  action read:
    send info = getInfo()
  action show:
    match info:
      some(value):
        summary = value.os + " on " + value.arch
      none:
        summary = "No reply"
  view:
    column:
      button "Read device" press=read
      text (failed(info) ? "Read failed" : summary)
"#
    );
    let notes = compile("ios", read);
    crate::admit_ios_plan(&notes, root, false).unwrap();
    let pkg = ios(&notes, root).unwrap();
    assert!(pkg.calls && !pkg.background_calls && !pkg.temporary_files);
    assert_eq!(pkg.operations.len(), 1);
    assert_eq!(pkg.operations[0].key, format!("local/{PACKAGE_ID}.getInfo"));
    let provider = &pkg.providers[0];
    assert!(provider.bindings.contains("extension DeviceInfo: Codable"));
    assert!(!provider.bindings.contains("NetworkState"));
    assert!(provider.sources.iter().all(|source| source.is_file()));

    let network = &format!(
        r#"use getNetwork, NetworkState from "{PACKAGE_ID}"
component App:
  mutation network as shape NetworkState
  action read:
    send network = getNetwork()
  view:
    button "Read network" press=read
"#
    );
    assert!(crate::admit_ios_plan(&compile("ios", network), root, false).is_err());
    let mac = compile("macos", read);
    assert!(!macos(&mac, root).unwrap().selected());
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"dev.exact.hello","name":"Hello"}}"#,
    )
    .unwrap();
    let hello = compile("ios", "component App:\n  view:\n    text \"Hello\"\n");
    assert!(!ios(&hello, root).unwrap().selected());
}
