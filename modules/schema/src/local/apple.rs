//! Project only the app approvals used by a selected Apple provider.
use super::*;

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
            "media.speech-recognition" if target == Target::Ios => {
                "NSSpeechRecognitionUsageDescription"
            }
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
