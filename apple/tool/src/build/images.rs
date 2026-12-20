use super::*;
use contract_types::url::RASTER_DATA_IMAGE_PREFIXES;

/// A release plan has to supply the raster header. The payload may arrive at runtime.
pub fn uses_image_data(plan: &exact_plan::Plan) -> bool {
    let raster = |s: &str| {
        let s = s.trim_start_matches(' ');
        RASTER_DATA_IMAGE_PREFIXES.iter().any(|prefix| {
            s.get(..prefix.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(prefix))
        })
    };
    let mut open = false;
    for b in plan.bindings.iter().filter(|b| {
        b.kind == exact_plan::BindingKind::Prop && b.id == exact_schema::PropId::ImageSource as u16
    }) {
        let mut found = false;
        open |= !exact_core_plan::closed_string_words(plan, &b, |s| found |= raster(s));
        if found {
            return true;
        }
    }
    // A helper or template may supply the header separately from a live payload.
    open && plan.strings.iter().any(|s| raster(s))
}

/// Generate both Apple loaders from the same headers as Contract admission.
pub fn image_data_swift(enabled: bool) -> String {
    if !enabled {
        return "import ImageIO\n@inline(__always) func imageDataURL(_: String, limit: Int) throws -> CGImageSource? { nil }\n".into();
    }
    format!(
        "extension ImagePixels {{\n  static let dataHeaders = {RASTER_DATA_IMAGE_PREFIXES:?}\n  static let headerLimit = {}\n}}\n{}",
        RASTER_DATA_IMAGE_PREFIXES.iter().map(|h| h.len()).max().unwrap(),
        include_str!("../../../image-pipeline/ImageData.swift")
    )
}

pub(super) const IMAGE_EDGES: &str = include_str!("../../../image-pipeline/ImageEdges.swift");

pub(super) fn uses_symbol_paint(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Style
            && matches!(
                exact_schema::StyleId::from_bit(b.id.into()),
                Some(
                    exact_schema::StyleId::SymbolRendering
                        | exact_schema::StyleId::TextColor
                        | exact_schema::StyleId::TintColor
                )
            )
    })
}

pub(super) fn uses_edges(plan: &exact_plan::Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == exact_schema::PropId::SafeAreaExtend as u16
    })
}

pub(super) fn attach_sources(sources: &mut Vec<PathBuf>, image_load: bool) {
    sources.extend(
        ["ImageLoader", "ImageView", "ImageHost"]
            .map(|n| root().join(format!("apple/swift/{n}.swift"))),
    );
    sources.extend(
        ["ImageDecodeScheduler", "ImageDiskCache", "ImagePixels"]
            .map(|n| root().join(format!("apple/image-pipeline/{n}.swift"))),
    );
    if image_load {
        sources.push(root().join("apple/swift/ImageLoad.swift"));
    }
}

/// Select the callbacks separately. An app that handles only failures
/// should not queue a native event for every decoded image.
#[derive(Clone, Copy, Debug, Default)]
pub struct ImageEvents {
    pub load: bool,
    pub error: bool,
}

impl ImageEvents {
    pub fn select(plan: &exact_plan::Plan, images: bool, all: bool) -> Self {
        let mut hooks = Self::default();
        if !images {
            return hooks;
        }
        if all {
            return Self {
                load: true,
                error: true,
            };
        }
        for node in plan
            .nodes
            .iter()
            .filter(|node| node.node_type == exact_schema::NodeType::Image as u8)
        {
            for handler in node.handlers.iter() {
                match plan.handler(handler).event {
                    exact_plan::EventKind::Load => hooks.load = true,
                    exact_plan::EventKind::Error => hooks.error = true,
                    _ => {}
                }
            }
        }
        hooks
    }

    pub fn any(self) -> bool {
        self.load || self.error
    }

    pub(super) fn emit(self, out: &mut String) {
        if !self.any() {
            return;
        }
        out.push_str(IMAGE_LOAD_HOOKS);
        if self.load {
            out.push_str(IMAGE_LOADED);
        }
        if self.error {
            out.push_str(IMAGE_FAILED);
        }
    }
}

/// Whether a plan needs the image result coordinator.
pub fn plan_uses_image_load(plan: &exact_plan::Plan) -> bool {
    ImageEvents::select(plan, true, false).any()
}

const IMAGE_LOAD_HOOKS: &str = "\
@MainActor @inline(__always) func syncImageLoadSourceHook(_ view: SessionView, _ id: UInt32, _ generation: UInt32, _ kind: UInt32, _ source: String) { ImageLoadHost.syncSource(view, id: id, generation: generation, kind: kind, source: source) }
@MainActor @inline(__always) func resetImageLoadHook(_ view: SessionView, _ id: UInt32) { ImageLoadHost.reset(view, id: id) }
@MainActor @inline(__always) func resumeImageLoadHost(_ view: SessionView) { ImageLoadHost.resume(view) }
@MainActor @inline(__always) func closeImageLoadHost(_ view: SessionView) { ImageLoadHost.detach(from: view) }
";
const IMAGE_LOADED: &str = "\
@MainActor @inline(__always) func notifyImageLoadedHook(_ view: SessionView, _ id: UInt32, _ generation: UInt32, _ kind: UInt32, _ source: String, _ imageView: UIView?) { ImageLoadHost.notify(view, id: id, generation: generation, kind: kind, source: source, view: imageView, event: .load) }
";
const IMAGE_FAILED: &str = "\
@MainActor @inline(__always) func notifyImageFailedHook(_ view: SessionView, _ id: UInt32, _ generation: UInt32, _ kind: UInt32, _ source: String, _ imageView: UIView?) { ImageLoadHost.notify(view, id: id, generation: generation, kind: kind, source: source, view: imageView, event: .imageerror) }
";

pub(super) fn refresh_assets(
    bundle: &Path,
    app_dir: &Path,
    map: &contract::SourceMap,
    copy: bool,
) -> Result<()> {
    let assets = bundle.join("assets");
    for dir in [&assets, &bundle.join("ExactImages")] {
        if dir.is_dir() {
            fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
        }
    }
    if copy && app_dir.join("assets").is_dir() {
        copy_assets(&app_dir.join("assets"), &assets)?;
        exact_apple_stamp::stamp::bake_svg_images(bundle, map)
            .map_err(|e| Failure::check(e.to_string()))?;
    }
    Ok(())
}

/// The image consumer has the same C surface, selected by its generated host registry.
pub(super) fn image_api(admission: bool) -> Result<(String, String)> {
    image_api_from(include_str!("../../../include/Session.h"), admission)
}
fn image_api_from(source: &str, admission: bool) -> Result<(String, String)> {
    for implementation in [
        include_str!("../../../src/snapshot.rs"),
        include_str!("../../../src/revision.rs"),
        include_str!("../../../src/observation.rs"),
    ] {
        for line in implementation.lines() {
            if let Some(declaration) = line.strip_prefix("pub unsafe extern \"C\" fn ") {
                let name = declaration.split('(').next().unwrap();
                let count = source.matches(&format!("{name}(")).count();
                if count != 1 {
                    return Err(format!("image export {name} has {count} declarations; restore exactly one in Session.h").into());
                }
            }
        }
    }
    let (mut header, mut swift) = (String::new(), String::new());
    // The flat admission block in Session.h also guards the callback types.
    let mut omit = false;
    for line in source.lines() {
        match line {
            "#ifdef SCENE_ADMISSION" => omit = !admission,
            "#endif" => omit = false,
            _ => {}
        }
        if omit || !line.ends_with(';') {
            continue;
        }
        let Some(start) = line.find("exact_") else {
            continue;
        };
        let end = line[start..]
            .find('(')
            .ok_or("C image export has no parameters; restore its declaration")?
            + start;
        let name = &line[start..end];
        if !name.starts_with("exact_snapshot_") && !name.starts_with("exact_revision_") {
            continue;
        }
        if source.matches(&format!("{name}(")).count() != 1 {
            return Err(format!(
                "image export {name} must have one declaration; restore Session.h"
            )
            .into());
        }
        let image = name.replacen("exact_", "exact_images_", 1);
        let declaration = line.replace(name, &image);
        header += &if name.ends_with("_header") {
            declaration.replace(&format!("*{image}"), &format!("* _Nonnull {image}"))
        } else {
            declaration
        };
        header.push('\n');
        swift += &format!("let {name} = {image}\n");
    }
    Ok((header, swift))
}

pub(super) fn copy_assets(from: &Path, to: &Path) -> Result<()> {
    resident::copy_dir(from, to, false)
}

#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;
