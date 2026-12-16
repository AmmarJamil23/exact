//! Immutable direct-install facts for the engine's exactDelivery resource (LLP 1231.000 D30).
use super::*;
use exact_core_plan::host_facts::DeliveryFacts;

#[derive(Clone, Copy)]
pub struct Release<'a> {
    pub version: &'a str,
    pub build_number: Option<&'a str>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Identity {
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    build_number: Option<String>,
}

pub fn numeric(value: &str) -> bool {
    value.len() <= 64
        && value
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn fields(p: &Plan) -> (bool, bool) {
    let (mut version, mut build) = (false, false);
    for row in p
        .resources
        .iter()
        .filter(|row| p.str(row.source) == "exactDelivery")
    {
        for id in p.type_(row.ty).fields.iter() {
            match p.str(p.field(id).name) {
                "version" => version = true,
                "buildNumber" => build = true,
                _ => {}
            }
        }
    }
    (version, build)
}

pub(super) fn read(
    root: &Path,
    p: &Plan,
    release: Option<Release<'_>>,
) -> Result<Option<Identity>, String> {
    let (version, build) = fields(p);
    if !version && !build {
        return Ok(None);
    }
    let release = release.unwrap_or(Release {
        version: env!("CARGO_PKG_VERSION"),
        build_number: None,
    });
    let build_number = if !build {
        None
    } else if let Some(value) = release.build_number {
        Some(value.to_owned())
    } else {
        let json = manifest(root)?;
        let value = json
            .pointer("/host/linux/buildNumber")
            .or_else(|| json.pointer("/app/buildNumber"));
        Some(
            value
                .and_then(|v| v.as_str())
                .ok_or("set host.linux.buildNumber or app.buildNumber to a numeric string")?
                .to_owned(),
        )
    };
    Ok(Some(Identity {
        version: version.then(|| release.version.to_owned()),
        build_number,
    }))
}

pub(super) fn validate(p: &Plan, identity: Option<&Identity>) -> Result<(), String> {
    let (version, build) = fields(p);
    let Some(id) = identity else {
        return if version || build {
            Err("missing Linux exactDelivery metadata".into())
        } else {
            Ok(())
        };
    };
    if (!version && !build) || id.version.is_some() != version || id.build_number.is_some() != build
    {
        return Err("Linux exactDelivery fields do not match this plan".into());
    }
    if id.version.as_deref().is_some_and(|s| !numeric(s)) {
        return Err("invalid Linux package version".into());
    }
    if id.build_number.as_deref().is_some_and(|s| !numeric(s)) {
        return Err(
            "use a numeric buildNumber of at most 64 characters, with optional dots".into(),
        );
    }
    Ok(())
}

impl Identity {
    pub fn build_number(&self) -> Option<&str> {
        self.build_number.as_deref()
    }

    pub fn facts(&self) -> DeliveryFacts {
        DeliveryFacts {
            version: self.version.clone().unwrap_or_default(),
            build_number: self.build_number.clone().unwrap_or_default(),
            ..Default::default()
        }
    }
}
