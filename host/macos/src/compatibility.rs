//! Evidence for the last successful Mac development build (LLP 1258.002 D2).
use super::{macos_target_triple, prebuilt, select, MacosAppConfig, PresentedApp};
use serde_json::{json, Value};
use std::{fs, path::Path};

pub(super) fn requirements(
    app: &PresentedApp,
    config: &MacosAppConfig,
    dir: &Path,
    worlds: bool,
) -> (bool, Value) {
    let plan = &app.plan;
    let mut required = select::select_with_modules(
        plan,
        config,
        false,
        app.packages.local_views(),
        app.packages.calls,
    )
    .capabilities();
    for (selected, binding) in [
        (app.packages.selected(), "packages"),
        (!app.resources.is_empty(), "resources"),
        (app.origin_envelope.is_some(), "origin"),
        (worlds, "worlds"),
        (config.workspace.is_some(), "workspace_bindings"),
        (!config.url_schemes.is_empty(), "url_schemes"),
        (dir.join("delivery.json").is_file(), "delivery"),
        (
            dir.join("app.ts").is_file() || exact_core_plan::has_app_sources(plan),
            "app_sources",
        ),
        (crate::reader::selected(plan), "reader"),
    ] {
        if selected {
            required.insert(binding);
        }
    }
    let provided = select::dynamic_dev_selection(&config.minimum_os).capabilities();
    let missing: Vec<_> = required.difference(&provided).collect();
    (
        missing.is_empty(),
        json!({
            "required": required, "provided": provided, "missing": missing,
            "target": macos_target_triple(), "minimum_os": config.minimum_os,
            "plan_format": format!("{:016x}", exact_plan::FORMAT_DIGEST),
        }),
    )
}

pub(super) fn manifest(inputs: &str, archive: &Path, report: &Value) -> Result<Value, String> {
    let builder = std::env::current_exe().map_err(|e| e.to_string())?;
    let version = |args: &[&str]| {
        super::sdk_tool("xcrun", &super::strings(args))
            .map_err(|e| format!("identify macOS toolchain: {e:?}"))
    };
    let sdk = version(&["--sdk", "macosx", "--show-sdk-build-version"])?;
    let swift = version(&["--sdk", "macosx", "swiftc", "--version"])?;
    let clang = version(&["--sdk", "macosx", "clang", "--version"])?;
    Ok(json!({
        "sdk": sdk, "swift": swift, "clang": clang,
        "builder": prebuilt::digest(&builder)?, "archive": prebuilt::digest(archive)?,
        "inputs": inputs, "provided": report["provided"], "plan_format": report["plan_format"],
        "target": report["target"], "minimum_os": report["minimum_os"],
    }))
}

pub(super) fn mismatch(dir: &Path, executable: &Path, manifest: &Value) -> Option<&'static str> {
    let Some(record) = fs::read(dir.join(".host-key"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    else {
        return Some("missing or unreadable template record");
    };
    for key in [
        "target",
        "minimum_os",
        "plan_format",
        "provided",
        "sdk",
        "swift",
        "clang",
        "builder",
        "inputs",
        "archive",
    ] {
        if record["manifest"][key] != manifest[key] {
            return Some(key);
        }
    }
    let Ok(digest) = prebuilt::digest(executable) else {
        return Some("missing template executable");
    };
    (record != json!({"manifest": manifest, "executable": digest})).then_some("template integrity")
}

pub(super) fn seal(dir: &Path, executable: &Path, manifest: &Value) -> Result<(), String> {
    let record = json!({"manifest": manifest, "executable": prebuilt::digest(executable)?});
    fs::write(dir.join(".host-key"), record.to_string()).map_err(|e| e.to_string())
}

pub(super) fn record(
    cache: &Path,
    mut report: Value,
    action: &str,
    plan: &str,
) -> Result<(), String> {
    report["action"] = json!(action);
    report["plan"] = json!(plan);
    let file = tempfile::NamedTempFile::new_in(cache).map_err(|e| e.to_string())?;
    fs::write(file.path(), report.to_string()).map_err(|e| e.to_string())?;
    file.persist(cache.join("host-decision.json"))
        .map_err(|e| e.to_string())?;
    Ok(())
}
