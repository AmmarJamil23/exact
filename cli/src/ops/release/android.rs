//! Stage only inputs the plain Windows Android host can consume.
use exact_core_link as link;
use std::fs;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub(super) fn compile(app: &Path, relink: bool) -> Result<exact_plan::Plan, String> {
    let source = app.join("app.contract");
    let Ok(contract::PortCompiled::Ordinary(plan, _)) =
        contract::compile_path_ported_for_target(&source, "android")
    else {
        return Err("Android host packs require a plain Contract app.".into());
    };
    if relink {
        admit(app, &plan)?;
    }
    Ok(plan)
}

fn admit(app: &Path, plan: &exact_plan::Plan) -> Result<(), String> {
    if link::plan_uses_custom_fonts(plan)
        || link::plan_uses_vectors(plan)
        || link::plan_uses_video(plan)
        || link::plan_uses_native_views(plan)
        || plan.account_call().is_some()
        || !plan.package_extensions().is_empty()
    {
        return Err(
            "Android resource linking requires a plain Contract app with text or images.".into(),
        );
    }
    let scratch = tempfile::tempdir().map_err(|e| e.to_string())?;
    let providers = scratch.path().join("providers");
    exact_android_tool::stage_android_native_views(plan, app, &providers)?;
    if providers.exists() {
        return Err("Android resource linking does not support generated host providers.".into());
    }
    Ok(())
}

pub(super) fn stage(app: &Path, dir: &Path, plan: &exact_plan::Plan) -> Result<PathBuf, String> {
    let payload = dir.join("resources");
    let assets = payload.join("assets");
    fs::create_dir_all(&assets).map_err(|e| e.to_string())?;
    fs::write(assets.join("app.plan"), plan.encode()).map_err(|e| e.to_string())?;
    let input = app.join("assets");
    if link::plan_uses_images(plan) && input.try_exists().map_err(|e| e.to_string())? {
        copy_images(&input, &assets.join("app_assets"))
            .map_err(|e| format!("Stage Android images: {e}"))?;
    }
    Ok(payload)
}

pub(super) fn copy_images(src: &Path, dest: &Path) -> std::io::Result<()> {
    // Junctions and other reparse points can also lead outside the app.
    const HIDDEN: u32 = 0x2;
    const REPARSE_POINT: u32 = 0x400;
    if src.symlink_metadata()?.file_attributes() & (HIDDEN | REPARSE_POINT) != 0 {
        return Ok(());
    }
    for item in fs::read_dir(src)? {
        let path = item?.path();
        let name = path
            .file_name()
            .unwrap()
            .to_str()
            .ok_or(std::io::ErrorKind::InvalidData)?;
        let meta = path.symlink_metadata()?;
        if name.starts_with('.') || meta.file_attributes() & (HIDDEN | REPARSE_POINT) != 0 {
            continue;
        }
        if meta.is_dir() {
            copy_images(&path, &dest.join(name))?;
        } else if meta.is_file() && exact_android_tool::bundled_image(name) {
            fs::create_dir_all(dest)?;
            fs::copy(&path, dest.join(name))?;
        }
    }
    Ok(())
}
