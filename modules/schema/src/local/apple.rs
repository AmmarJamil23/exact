//! Project only the app approvals used by a selected Apple provider.
use super::*;

/// A scoped name after `local/` is reserved for a linked Swift provider.
/// It cannot collide with an app-owned slug. Keep the declaration identity
/// for target checks and exclude the provider from app source discovery.
pub fn provider_interface(id: &str) -> &str {
    match id.strip_prefix("local/") {
        Some(media::PACKAGE_ID) => media::PACKAGE_ID,
        _ => id,
    }
}

pub fn bind_ios_calls(file: &mut contract_syntax::File) {
    for m in &mut file.modules {
        if m.package == media::PACKAGE_ID
            && m.request
                .strip_prefix("schema:")
                .and_then(|s| s.split_once(':'))
                .is_some_and(|(slice, _)| slice == media::AUDIO)
            && matches!(m.declared.as_str(), media::START | media::STOP)
        {
            m.package.insert_str(0, "local/");
        }
    }
}

#[derive(Default, serde::Serialize)]
pub struct AppleAccess {
    pub names: Vec<String>,
    #[serde(skip)] // The grant is already in names, which pins it in the provider receipt.
    pub background_location: bool,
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
                    return Err(format!("Remove location from host.ios.backgroundModes. For When In Use recording, add geolocation.background to {id} and app.json grants.").into());
                }
                "NSLocationWhenInUseUsageDescription"
            }
            "geolocation.background" if target == Target::Ios => {
                result.background_location = true;
                continue;
            }
            "geolocation-background" | "geolocation-always" | "geolocation.always"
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
    if result.background_location && !result.names.iter().any(|name| name == "geolocation") {
        return Err(format!("Add `requires geolocation` alongside `requires geolocation.background` in {id} for When In Use recording.").into());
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
/// media schema because provider packages themselves depend on this crate.
pub fn apple_provider(
    app: &Path,
    target: Target,
    plan: &exact_plan::Plan,
    id: &str,
    root: &Path,
    media_schema: fn() -> ModuleSchema,
) -> Result<AppleProvider, AppleAccessError> {
    let recording = target == Target::Ios && provider_interface(id) == media::PACKAGE_ID;
    let (schema, folder, sources) = if recording {
        let schema = recorder(plan, id, media_schema())?;
        let folder = root.join("modules/packages/media/swift");
        let sources = ["ExactMedia.swift", "RecordingProvider.swift"].map(|name| folder.join(name));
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
    let temporary_files = recording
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

/// Only the linked audio operations share the Swift call carrier. Verify the
/// declaration before generating the decoder for the recorded reply.
fn recorder(
    plan: &exact_plan::Plan,
    id: &str,
    mut schema: ModuleSchema,
) -> Result<ModuleSchema, String> {
    use media::{AUDIO, START, STOP};
    use sha2::{Digest, Sha256};
    let declaration = include_bytes!("../../../registry/declarations/media.json");
    let request = format!("schema:{AUDIO}:{:x}", Sha256::digest(declaration));
    for row in plan.modules.iter().filter(|m| plan.str(m.package) == id) {
        if !row.send
            || row.live
            || plan.str(row.request) != request
            || !matches!(plan.str(row.declared), START | STOP)
        {
            return Err(
                "Recompile the recording operations with the installed media schema".into(),
            );
        }
    }
    schema.slices.retain(|s| s.name == AUDIO);
    schema
        .operations
        .retain(|op| matches!(op.name.as_str(), START | STOP));
    schema.streams.clear();
    schema.views.clear();
    Ok(schema)
}
