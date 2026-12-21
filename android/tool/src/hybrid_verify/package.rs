use super::*;
use crate::activity::{manifest_link, write_manifest};
use crate::build::{align, development_key, io, sign_aligned};
use exact_core_plan::presentation::literals::text_interface;
use exact_plan::Plan;

#[cfg(windows)]
pub fn package_hybrid(stage: &Path, app: &Path) -> Result<HybridSizes> {
    package_hybrid_to(stage, app, &stage.join("signed.apk"), None, None)
}

/// Relink only when the caller provides fresh assets and the matching Contract plan.
#[cfg(windows)]
pub fn package_hybrid_to(
    stage: &Path,
    app: &Path,
    output: &Path,
    plan: Option<&Plan>,
    assets: Option<&Path>,
) -> Result<HybridSizes> {
    let sdk = Sdk::for_verification(None)?;
    package(&sdk, stage, app, output, plan, assets)
}

fn package(
    sdk: &Sdk,
    stage: &Path,
    app: &Path,
    output: &Path,
    plan: Option<&Plan>,
    assets: Option<&Path>,
) -> Result<HybridSizes> {
    let scratch = io(
        tempfile::tempdir_in(output.parent().ok_or("Missing APK output directory")?),
        "create APK staging directory",
    )?;
    let dir = scratch.path();
    if assets.is_some() {
        let plan = plan.ok_or("Missing Android plan")?;
        link(sdk, stage, app, dir, plan)?;
    } else {
        io(
            fs::copy(stage.join("unsigned.apk"), dir.join("unsigned.apk")),
            "copy linked resources",
        )?;
    }
    assemble(sdk, stage, dir, assets)?;
    let key = dir.join("development.p12");
    development_key(sdk, &key, "365")?;
    let opts = HybridVerifyOptions {
        apk: sign_aligned(sdk, dir, &key)?,
        app_dir: Some(app.into()),
        unstripped_android: Some(dir.join("host.so")),
        ..HybridVerifyOptions::for_host_pack(plan)
    };
    let sizes = verify_hybrid_apk(&opts)?;
    io(fs::rename(opts.apk, output), "publish verified APK")?;
    Ok(sizes)
}

fn assemble(sdk: &Sdk, stage: &Path, dir: &Path, assets: Option<&Path>) -> Result<()> {
    io(stage_payload(stage, dir), "stage hybrid APK inputs")?;
    // aapt -u keeps extra entries and can skip replacements based on timestamps.
    let aapt = || sdk.command(&sdk.zip);
    let entries = run(
        aapt().current_dir(dir).args(["list", "unsigned.apk"]),
        "inspect linked resources",
    )?;
    for name in entries.lines() {
        if name.ends_with(".dex") || name.starts_with("lib/") {
            return Err(format!(
                "unsigned.apk contains {name}. Link only resources and assets."
            ));
        }
    }
    let library = dir.join("payload").join(HYBRID_LIB);
    crate::build::strip_library(sdk, &dir.join("host.so"), &library)?;
    // Windows AAPT2 -A writes backslashes in nested asset names. Package mode uses slashes.
    run(
        aapt()
            .current_dir(dir)
            .args(["package", "-u", "-0", "dex", "-0", "so", "-0", "plan"])
            // Staging already filtered the assets. AAPT defaults also drop _* and CVS directories.
            .args(["--ignore-assets", "!.git"])
            .args(["-F", "unsigned.apk", "payload"])
            .args(assets),
        "store DEX and libraries",
    )?;
    check_hybrid_entries(&dir.join("unsigned.apk"))?;
    align(sdk, dir)
}

fn stage_payload(stage: &Path, dir: &Path) -> std::io::Result<()> {
    use std::io::Error;
    let payload = dir.join("payload");
    fs::create_dir(&payload)?;
    fs::copy(stage.join(crate::STAGED_HOST), dir.join("host.so"))?;
    let mut dex = Vec::new();
    let source = stage.join("dex");
    for file in fs::read_dir(&source)? {
        let name = file?.file_name();
        if let Some(name) = name.to_str().filter(|n| n.ends_with(".dex")) {
            let index =
                dex_entry_index(name).ok_or_else(|| Error::other("invalid DEX filename"))?;
            dex.push((index, name.to_owned()));
        }
    }
    order_dex(&mut dex).map_err(Error::other)?;
    for (_, name) in dex {
        fs::copy(source.join(&name), payload.join(name))?;
    }
    Ok(())
}

fn link(sdk: &Sdk, stage: &Path, app: &Path, dir: &Path, plan: &Plan) -> Result<()> {
    check_resource_plan(stage, plan)?;
    let opts = HybridVerifyOptions {
        app_dir: Some(app.into()),
        ..Default::default()
    };
    let package = resolve_expectations(&opts)?.package;
    let label = contract::Manifest::read(app)?
        .name
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;");
    let xml = include_str!("../../../hybrid/app/src/main/AndroidManifest.xml")
        .replace("EXACT_PACKAGE", &package)
        .replace("EXACT_APP_NAME", &label);
    write_manifest(dir, &xml)?;
    run(&mut manifest_link(sdk, dir), "link Android resources").map(drop)
}

pub fn check_resource_plan(stage: &Path, plan: &Plan) -> Result<()> {
    let bytes = io(
        fs::read(stage.join("unsigned.apk")),
        "read Android host pack",
    )?;
    check_plan(&bytes, plan)
}

fn check_plan(bytes: &[u8], plan: &Plan) -> Result<()> {
    let dir = verify::zip_directory(Cursor::new(bytes)).ok_or(INVALID_ZIP)?;
    let mut stored = None;
    for item in dir.entries(bytes, None, INVALID_ZIP) {
        let item = item?;
        match item.name {
            HYBRID_PLAN if stored.is_none() && item.method == 0 => stored = Some(item.data),
            "AndroidManifest.xml" | "resources.arsc" | HYBRID_ADMISSION => {}
            name if is_bundled_asset(name, &BUNDLED_IMAGE_EXTS) => {}
            name => return Err(format!("Cannot relink Android host entry {name}")),
        }
    }
    let bytes = stored.ok_or("Missing stored app.plan in Android host pack.")?;
    let old = Plan::decode(bytes).map_err(|e| e.to_string())?;
    if old.code != plan.code || text_interface(&old)? != text_interface(plan)? {
        return Err("Restage the Android host after a plan change.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
