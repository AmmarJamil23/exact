//! Project only the app approvals used by a selected Apple provider.
use super::*;

/// A scoped name after `local/` cannot collide with an app-owned slug.
/// Give each linked slice its own Swift target, even when one app reaches
/// both the camera and the microphone.
struct IosSlice {
    id: &'static str,
    package: &'static str,
    slice: &'static str,
    operations: &'static [&'static str],
    declaration: &'static [u8],
    sources: [&'static str; 2],
}

const IOS: &[IosSlice] = &[
    IosSlice {
        id: "local/@exact/device",
        package: "@exact/device",
        slice: "core",
        operations: &["getInfo"],
        declaration: include_bytes!("../../../registry/declarations/device.json"),
        sources: ["DeviceInfo.swift", "DeviceProvider.swift"],
    },
    IosSlice {
        id: "local/@exact/media",
        package: media::PACKAGE_ID,
        slice: media::AUDIO,
        operations: &[media::START, media::STOP],
        declaration: include_bytes!("../../../registry/declarations/media.json"),
        sources: ["ExactMedia.swift", "RecordingProvider.swift"],
    },
    IosSlice {
        id: "local/@exact/media/camera",
        package: media::PACKAGE_ID,
        slice: "camera",
        operations: &["takePhoto"],
        declaration: include_bytes!("../../../registry/declarations/media.json"),
        sources: ["ExactMediaCamera.swift", "CameraProvider.swift"],
    },
    IosSlice {
        id: "local/@exact/photos",
        package: "@exact/photos",
        slice: "picker",
        operations: &["pickMedia"],
        declaration: include_bytes!("../../../registry/declarations/photos.json"),
        sources: ["ExactPhotos.swift", "PhotosProvider.swift"],
    },
    IosSlice {
        id: "local/@exact/notifications",
        package: "@exact/notifications",
        slice: "local",
        operations: &["scheduleLocal"],
        declaration: include_bytes!("../../../registry/declarations/notifications.json"),
        sources: ["ExactNotifications.swift", "NotificationsProvider.swift"],
    },
];

pub fn provider_interface(id: &str) -> &str {
    IOS.iter().find(|p| p.id == id).map_or(id, |p| p.package)
}

pub fn bind_ios_calls(file: &mut contract_syntax::File) {
    for m in &mut file.modules {
        if m.kind != contract_syntax::ModuleKind::Send || m.live {
            continue;
        }
        let Some((slice, _)) = m
            .request
            .strip_prefix("schema:")
            .and_then(|s| s.split_once(':'))
        else {
            continue;
        };
        if let Some(provider) = IOS.iter().find(|p| {
            p.package == m.package
                && p.slice == slice
                && p.operations.contains(&m.declared.as_str())
        }) {
            m.package = provider.id.into();
            m.extension = m.package.clone();
        }
    }
}

#[derive(Default, serde::Serialize)]
pub struct AppleAccess {
    pub names: Vec<String>,
    pub purposes: BTreeMap<String, String>,
    pub schemes: BTreeSet<String>,
}

#[derive(Debug)]
pub struct AppleAccessError {
    pub message: String,
    pub missing_purpose: Option<&'static str>,
}

impl From<String> for AppleAccessError {
    fn from(message: String) -> Self {
        Self {
            message,
            missing_purpose: None,
        }
    }
}

pub fn apple_access(
    app: &Path,
    id: &str,
    target: Target,
    required: &[GrantSpec],
) -> Result<AppleAccess, AppleAccessError> {
    let mut result = AppleAccess::default();
    if required.is_empty() {
        return Ok(result);
    }
    let bytes = fs::read(child(app, "app.json")?).map_err(|e| e.to_string())?;
    let manifest: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let permissions = &manifest["apple"]["permissions"];
    for grant in required {
        if let (Target::Ios, GrantSpec::Capability { name }) = (target, grant) {
            if matches!(name.as_str(), "fs.read" | "fs.write") {
                if !permits_temporary_files(&manifest, name) {
                    return Err(format!("{id} requires {name} app:/tmp in app.json grants").into());
                }
                result.names.push(name.clone());
                continue;
            }
        }
        let name = approved_capability(&manifest, id, grant)?;
        result.names.push(name.clone());
        let key = match name.as_str() {
            "auth.redirect" => {
                let settings = &manifest["host"][target.as_str()];
                let field = format!("host.{}.urlSchemes", target.as_str());
                if target == Target::Macos && settings.get("urlSchemes").is_none() {
                    // Older Mac apps register callback schemes as protocol handlers.
                    result.schemes.extend(protocol_routes(app)?.into_keys());
                } else if let Some(items) = settings["urlSchemes"].as_array() {
                    for value in items {
                        let scheme = value.as_str().unwrap_or_default().to_ascii_lowercase();
                        if !valid_scheme(&scheme) || matches!(scheme.as_str(), "http" | "https") {
                            return Err(format!("{id} needs a custom callback scheme in app.json {field} for {name}").into());
                        }
                        result.schemes.insert(scheme);
                    }
                }
                if result.schemes.is_empty() {
                    return Err(format!(
                        "{id} needs an app callback scheme in app.json {field} for {name}"
                    )
                    .into());
                }
                continue;
            }
            "media.camera" => "NSCameraUsageDescription",
            "photos.library" => "NSPhotoLibraryUsageDescription",
            "media.microphone" => "NSMicrophoneUsageDescription",
            "geolocation" if target == Target::Ios => {
                for key in [
                    "NSLocationAlwaysAndWhenInUseUsageDescription",
                    "NSLocationAlwaysUsageDescription",
                ] {
                    if permissions.get(key).is_some() {
                        return Err(format!("{id} supports only When In Use location on iOS. Remove apple.permissions.{key}.").into());
                    }
                }
                if manifest["host"]["ios"]["backgroundModes"]
                    .as_array()
                    .is_some_and(|modes| modes.iter().any(|mode| mode == "location"))
                {
                    return Err(format!("{id} supports only When In Use location on iOS. Remove location from host.ios.backgroundModes.").into());
                }
                "NSLocationWhenInUseUsageDescription"
            }
            "geolocation-background"
            | "geolocation-always"
            | "geolocation.background"
            | "geolocation.always"
                if target == Target::Ios =>
            {
                return Err(format!("{id} cannot request {name} on iOS. Use geolocation for When In Use location only.").into());
            }
            _ => continue,
        };
        let purpose = permissions[key]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppleAccessError {
                message: format!(
                    "{id} requires a purpose for {name} in app.json apple.permissions.{key}"
                ),
                missing_purpose: Some(key),
            })?;
        result.purposes.insert(key.into(), purpose.into());
    }
    Ok(result)
}

pub struct AppleProvider {
    pub schema: ModuleSchema,
    pub access: AppleAccess,
    pub temporary_files: bool,
    pub directory: PathBuf,
    pub sources: Vec<PathBuf>,
}

/// Select sources and grants from the same slice. The tool supplies the
/// schemas because provider packages themselves depend on this crate.
pub fn apple_provider(
    app: &Path,
    target: Target,
    plan: &exact_plan::Plan,
    id: &str,
    root: &Path,
    packages: &[(&str, fn() -> ModuleSchema)],
) -> Result<AppleProvider, AppleAccessError> {
    let provider = IOS.iter().find(|p| target == Target::Ios && p.id == id);
    let (schema, folder, sources) = if let Some(p) = provider {
        let (_, schema) = packages
            .iter()
            .find(|(name, _)| *name == p.package)
            .ok_or_else(|| format!("No Swift provider for {id}"))?;
        let schema = linked_slice(plan, p, schema())?;
        let folder = root
            .join("modules/packages")
            .join(p.package.trim_start_matches("@exact/"))
            .join("swift");
        let sources = p.sources.map(|name| folder.join(name));
        (schema, folder, sources.into())
    } else {
        let schema = load(app, id, target)?;
        let folder = app.join("modules").join(slug(id)?);
        let sources = schema.slices[0]
            .adapter_sources(target)
            .ok_or_else(|| format!("{id} needs Swift sources for {}", target.as_str()))?
            .iter()
            .map(|path| folder.join(path))
            .collect();
        (schema, folder, sources)
    };
    let access = apple_access(app, &schema.package_id, target, &schema.slices[0].grants)?;
    let temporary_files = provider
        .is_some_and(|p| p.package == media::PACKAGE_ID && p.slice == media::AUDIO)
        || (target == Target::Ios
            && access
                .names
                .iter()
                .any(|g| matches!(g.as_str(), "fs.read" | "fs.write")));
    Ok(AppleProvider {
        schema,
        access,
        temporary_files,
        directory: folder.join(target.as_str()),
        sources,
    })
}

/// Validate each request before generating its argument and reply codecs.
fn linked_slice(
    plan: &exact_plan::Plan,
    p: &IosSlice,
    mut schema: ModuleSchema,
) -> Result<ModuleSchema, String> {
    use sha2::{Digest, Sha256};
    let request = format!("schema:{}:{:x}", p.slice, Sha256::digest(p.declaration));
    schema.slices.retain(|s| s.name == p.slice);
    schema
        .operations
        .retain(|op| op.slice == p.slice && p.operations.contains(&op.name.as_str()));
    schema.streams.clear();
    schema.views.clear();
    if schema.slices.len() != 1 || schema.package_id != p.package {
        return Err(format!("Missing {} slice for {}", p.slice, p.package));
    }
    for row in plan.modules.iter().filter(|m| plan.str(m.package) == p.id) {
        if !row.send
            || row.live
            || plan.str(row.request) != request
            || !schema
                .operations
                .iter()
                .any(|op| op.name == plan.str(row.declared))
        {
            return Err(format!(
                "Recompile the app with the installed {} schema",
                p.package
            ));
        }
    }
    Ok(schema)
}
