//! Project only the app approvals used by a selected Apple provider.
use super::*;

const NOTIFICATIONS: &str = "@exact/notifications";
const SCHEDULE: &str = "scheduleLocal";
const SUBSCRIBE: &str = "subscribePush";
const UNSUBSCRIBE: &str = "unsubscribePush";

/// A scoped name after `local/` is reserved for a linked Swift provider.
/// It cannot collide with an app-owned slug. Keep the declaration identity
/// for target checks and exclude the provider from app source discovery.
pub fn provider_interface(id: &str) -> &str {
    match id.strip_prefix("local/") {
        Some(name @ (media::PACKAGE_ID | NOTIFICATIONS)) => name,
        _ => id,
    }
}

pub fn bind_apple_calls(file: &mut contract_syntax::File, ios: bool) {
    for m in &mut file.modules {
        let Some((slice, _)) = m
            .request
            .strip_prefix("schema:")
            .and_then(|s| s.split_once(':'))
        else {
            continue;
        };
        let linked = match (m.package.as_str(), slice, m.declared.as_str()) {
            (media::PACKAGE_ID, media::AUDIO, media::START | media::STOP) => ios,
            (NOTIFICATIONS, "local", SCHEDULE) => true,
            (NOTIFICATIONS, "push", SUBSCRIBE | UNSUBSCRIBE) => ios,
            _ => false,
        };
        if linked {
            m.package.insert_str(0, "local/");
        }
    }
}

#[derive(Default, serde::Serialize)]
pub struct AppleAccess {
    pub names: Vec<String>,
    pub purposes: BTreeMap<String, String>,
    pub schemes: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub background_modes: BTreeSet<String>,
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

pub const CALL_AUDIO: &str = "media.microphone.background";
pub(super) const RECORDING: &str = "geolocation.background-updates";
const PURPOSE: &str = "NSLocationWhenInUseUsageDescription";
pub(super) const USAGE_KEYS: &[(&str, &str)] = &[
    ("media.camera", "NSCameraUsageDescription"),
    ("contacts.read", "NSContactsUsageDescription"),
    ("reminders.write", "NSRemindersFullAccessUsageDescription"),
    ("speech.recognize", "NSSpeechRecognitionUsageDescription"),
    ("photos.library", "NSPhotoLibraryUsageDescription"),
    ("media.microphone", "NSMicrophoneUsageDescription"),
];

pub(super) fn check_recording(grants: &[GrantSpec], target: Target) -> Result<(), String> {
    let requires = |key| {
        grants
            .iter()
            .any(|grant| matches!(grant, GrantSpec::Capability { name } if name == key))
    };
    if target != Target::Ios {
        if requires(RECORDING) {
            return Err(format!(
                "{RECORDING} is iOS only. Select a foreground provider on {}.",
                target.as_str()
            ));
        }
        return Ok(());
    }
    for (extra, base) in [(RECORDING, "geolocation"), (CALL_AUDIO, "media.microphone")] {
        if requires(extra) && !requires(base) {
            return Err(format!(
                "Declare requires {base} alongside requires {extra} in module.contract."
            ));
        }
    }
    Ok(())
}

fn location_keys(manifest: &Value) -> Result<(), String> {
    fn refuse(field: &str) -> String {
        format!(
            "Remove {field}. iOS local modules use When In Use authorization. \
             For foreground use, remove allowsBackgroundLocationUpdates = true from Swift too, \
             or iOS terminates the app. To keep recording after lock, declare requires geolocation \
             and requires {RECORDING} in module.contract, approve both in app.json grants and \
             explain locked-screen recording in apple.permissions.{PURPOSE}. \
             Leave location out of host.ios.backgroundModes. The builder adds it automatically."
        )
    }
    for key in [
        "NSLocationAlwaysAndWhenInUseUsageDescription",
        "NSLocationAlwaysUsageDescription",
    ] {
        if manifest["apple"]["permissions"].get(key).is_some() {
            return Err(refuse(&format!("apple.permissions.{key}")));
        }
    }
    if manifest["host"]["ios"]["backgroundModes"]
        .as_array()
        .is_some_and(|modes| modes.iter().any(|mode| mode == "location"))
    {
        return Err(refuse("location from host.ios.backgroundModes"));
    }
    Ok(())
}

/// Only the scheduler knows which modes the declared tasks emit.
pub fn check_scheduled_modes(manifest: &Value, derived: &[String]) -> Result<(), String> {
    for mode in manifest["host"]["ios"]["backgroundModes"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if matches!(mode.as_str(), Some("fetch" | "processing"))
            && !derived.iter().any(|d| mode == d)
        {
            return Err(format!("Remove {mode} from host.ios.backgroundModes or declare the corresponding task in background_tasks."));
        }
    }
    Ok(())
}

/// App approvals cover the union of selected providers, including an empty selection.
pub fn check_ios_grants(manifest: &Value, selected: &BTreeSet<GrantSpec>) -> Result<(), String> {
    location_keys(manifest)?;
    if let Some(raw) = manifest["host"]["ios"].get("backgroundModes") {
        for mode in raw
            .as_array()
            .ok_or("Use an array for host.ios.backgroundModes.")?
        {
            let hint = match mode.as_str() {
                Some("fetch" | "processing") => continue,
                Some("audio" | "calls" | "voip") => format!("For an active call, require media.microphone and {CALL_AUDIO} on one iOS provider and approve both in app.json grants."),
                _ => "The builder derives modes from background_tasks and selected provider grants.".into(),
            };
            return Err(format!(
                "Remove {mode} from host.ios.backgroundModes. {hint}"
            ));
        }
    }
    for grant in manifest["grants"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if matches!(grant, RECORDING | CALL_AUDIO)
            && !selected.contains(&GrantSpec::Capability { name: grant.into() })
        {
            return Err(format!(
                "Remove {grant} from app.json grants or select a provider that requires it."
            ));
        }
    }
    Ok(())
}

pub fn ios_background_modes<'a>(
    grants: impl IntoIterator<Item = &'a GrantSpec>,
) -> BTreeSet<String> {
    let mut modes = BTreeSet::new();
    for grant in grants {
        let GrantSpec::Capability { name } = grant else {
            continue;
        };
        match name.as_str() {
            CALL_AUDIO => {
                let device = exact_plan_analysis::device::DEVICES
                    .iter()
                    .find(|d| d.name == "microphone-background")
                    .expect("microphone-background device row");
                modes.extend(device.ios_modes.iter().copied().map(String::from));
            }
            RECORDING => {
                modes.insert("location".into());
            }
            _ => {}
        }
    }
    modes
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
    let manifest = release::read_manifest(app)?;
    check_recording(required, target)?;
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
        if target != Target::Ios
            && matches!(grant, GrantSpec::Capability { name } if name == CALL_AUDIO)
        {
            continue;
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
            "geolocation" if target == Target::Ios => {
                location_keys(&manifest)?;
                PURPOSE
            }
            CALL_AUDIO if !manifest["audio_session"].is_null() => {
                return Err(format!(
                    "Remove audio_session from app.json. {id} owns AVAudioSession for {CALL_AUDIO}."
                )
                .into());
            }
            _ => match USAGE_KEYS.iter().find(|(grant, _)| grant == name) {
                Some(&(_, key)) => key,
                None => continue,
            },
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
        if target == Target::Ios && name == "media.microphone" && placeholder(purpose) {
            return Err(format!(
                "Replace the placeholder in app.json apple.permissions.{key} with the reason {id} uses the microphone."
            ).into());
        }
        result.purposes.insert(key.into(), purpose.into());
    }
    if target == Target::Ios {
        result.background_modes = ios_background_modes(required);
    }
    Ok(result)
}

fn placeholder(text: &str) -> bool {
    let text = text.trim_matches(|c: char| !c.is_alphanumeric() && !"$(){}<>".contains(c));
    matches!(
        text.to_ascii_lowercase().as_str(),
        "" | "todo" | "tbd" | "placeholder" | "fixme" | "replace me" | "changeme"
    ) || (text.starts_with("$(") && text.ends_with(')'))
        || (text.starts_with("${") && text.ends_with('}'))
        || (text.starts_with('<') && text.ends_with('>'))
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
    (media_schema, notification_schema): (
        impl FnOnce() -> ModuleSchema,
        impl FnOnce() -> ModuleSchema,
    ),
) -> Result<AppleProvider, AppleAccessError> {
    let recording = target == Target::Ios && provider_interface(id) == media::PACKAGE_ID;
    let (schema, folder, sources) = if recording {
        let schema = linked_slice(
            plan,
            id,
            media_schema(),
            &[(media::AUDIO, &[media::START, media::STOP])],
            include_bytes!("../../../registry/declarations/media.json"),
        )?;
        let folder = root.join("modules/packages/media/swift");
        let sources = ["ExactMedia.swift", "RecordingProvider.swift"].map(|name| folder.join(name));
        (schema, folder, sources.into())
    } else if matches!(target, Target::Ios | Target::Macos)
        && provider_interface(id) == NOTIFICATIONS
    {
        let mut allowed: Vec<(&str, &[&str])> = vec![("local", &[SCHEDULE])];
        if target == Target::Ios {
            allowed.push(("push", &[SUBSCRIBE, UNSUBSCRIBE]));
        }
        let schema = linked_slice(
            plan,
            id,
            notification_schema(),
            &allowed,
            include_bytes!("../../../registry/declarations/notifications.json"),
        )?;
        let folder = root.join("modules/packages/notifications/swift");
        let mut sources = if schema.operations.iter().any(|op| op.name == SCHEDULE) {
            vec![
                folder.join("ExactNotifications.swift"),
                folder.join("NotificationProvider.swift"),
            ]
        } else {
            vec![folder.join("PushOnly.swift")]
        };
        if schema.operations.iter().any(|op| op.name == SUBSCRIBE) {
            sources.push(folder.join("PushProvider.swift"));
        }
        (schema, folder, sources)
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
    let grants: Vec<_> = schema
        .slices
        .iter()
        .flat_map(|s| s.grants.iter().cloned())
        .collect();
    let access = apple_access(app, &schema.package_id, target, &grants)?;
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

/// Verify the declaration before generating a decoder. A stored plan can only
/// link operations from the selected slice of the installed package.
fn linked_slice(
    plan: &exact_plan::Plan,
    id: &str,
    mut schema: ModuleSchema,
    allowed: &[(&str, &[&str])],
    declaration: &[u8],
) -> Result<ModuleSchema, String> {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(declaration);
    let mut selected = BTreeSet::new();
    for row in plan.modules.iter().filter(|m| plan.str(m.package) == id) {
        let Some(&(slice, _)) = allowed
            .iter()
            .find(|(_, names)| names.contains(&plan.str(row.declared)))
        else {
            return Err(format!(
                "{id} has no provider for {}",
                plan.str(row.declared)
            ));
        };
        if !row.send || row.live || plan.str(row.request) != format!("schema:{slice}:{digest:x}") {
            return Err(format!("Recompile {id} with the installed {slice} schema"));
        }
        selected.insert(slice);
    }
    schema.slices.retain(|s| selected.contains(s.name.as_str()));
    schema.operations.retain(|op| {
        selected.contains(op.slice.as_str())
            && allowed
                .iter()
                .any(|(slice, names)| *slice == op.slice && names.contains(&op.name.as_str()))
    });
    if schema.slices.is_empty() {
        return Err(format!("No linked operations in {id}"));
    }
    schema.streams.clear();
    schema.views.clear();
    Ok(schema)
}
