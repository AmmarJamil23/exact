//! Opt-in Linux delivery (LLP 1231.000 D30).
use super::*;
use api::delivery::package::{self, Stamp};
use exact_delivery::{encode_hex, DeliveryBootstrap};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
};

#[derive(Deserialize)]
#[serde(tag = "mode", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Setting {
    NextLaunch {},
    Live { slots: BTreeMap<String, String> },
}

pub(super) fn setting(root: &Path) -> Result<Option<Setting>, String> {
    contract::Manifest::read(root)?
        .json
        .pointer("/host/linux/updates")
        .map(|value| Setting::deserialize(value).map_err(|e| format!("host.linux.updates: {e}")))
        .transpose()
}

pub(super) struct Package {
    stamp: Stamp,
    bytes: Vec<u8>,
    live: bool,
}

impl Setting {
    pub(super) fn prepare(
        self,
        root: &Path,
        plan: &exact_plan::Plan,
        release: Option<api::delivery::Release<'_>>,
    ) -> Result<(api::App, Package), String> {
        if drawing::setting(root)?.is_some() {
            return Err("Signed Linux updates cannot replace a linked drawing app.".into());
        }
        if root.join("app.ts").exists()
            || root.join("app.ibc").exists()
            || exact_static_web::rust_snapshot::package(root)
                .map_err(|e| e.detail)?
                .is_some()
        {
            return Err(
                "Linux updates require a self-contained Contract app without a worker.".into(),
            );
        }
        let app = match &self {
            Self::NextLaunch {} => api::delivery::product(root, plan, false, release)?,
            Self::Live { slots } => api::delivery::live_product(
                root,
                plan,
                release.unwrap_or(api::delivery::Release {
                    version: env!("CARGO_PKG_VERSION"),
                    build_number: None,
                }),
                &slots
                    .iter()
                    .map(|(name, id)| (name.as_str(), id.as_str()))
                    .collect::<Vec<_>>(),
            )?,
        };
        let mut data = Vec::new();
        fs::File::open(root.join("delivery.json"))
            .and_then(|file| {
                file.take(exact_delivery::BOOTSTRAP_LIMIT as u64 + 1)
                    .read_to_end(&mut data)
            })
            .map_err(|e| format!("delivery.json: {e}"))?;
        let (mut boot, _) = DeliveryBootstrap::parse_and_validate(&data)
            .map_err(|e| format!("delivery.json: {e}"))?;
        let bytes = api::encode(&app, plan)?;
        let embedded = package::blob(&bytes);
        let provider = app.provider(plan);
        if boot.target == "linux" {
            boot.target = provider.protocol();
        }
        boot.embedded_bundle_id
            .get_or_insert_with(|| encode_hex(embedded.sha256));
        if boot.domain != app.id || package::installed_profile(&boot, embedded)? != provider {
            return Err("Match delivery.json to app.id and the installed Linux presenter.".into());
        }
        let resolved = serde_json::to_vec(&boot).map_err(|e| e.to_string())?;
        if resolved.len() > exact_delivery::BOOTSTRAP_LIMIT {
            return Err("Shorten delivery.json so the resolved bootstrap fits in 32 KiB.".into());
        }
        let stamp = Stamp {
            bootstrap: boot,
            embedded,
        };
        Ok((
            app,
            Package {
                stamp,
                bytes,
                live: provider == api::Provider::Live,
            },
        ))
    }
}

impl Package {
    pub(super) fn report(&self) -> serde_json::Value {
        let boot = &self.stamp.bootstrap;
        json!({"mode":if self.live {"live"}else{"nextLaunch"},"target":boot.target,
              "channel":boot.channel,"domain":boot.domain,"root_version":boot.root_version,
              "embedded_bundle_id":boot.embedded_bundle_id,"bytes":self.stamp.embedded.bytes,
              "bootstrap":"delivery.json","trust":"installed executable"})
    }

    pub(super) fn write(&self, dir: &Path) -> std::io::Result<()> {
        fs::write(dir.join("app.exact"), &self.bytes)?;
        fs::write(
            dir.join("delivery.json"),
            serde_json::to_vec(&self.stamp.bootstrap)?,
        )?;
        if self.live {
            fs::write(dir.join("evolution.json"), package::EVOLUTION)?;
        }
        fs::OpenOptions::new()
            .append(true)
            .open(dir.join("app"))?
            .write_all(&self.stamp.encode().map_err(std::io::Error::other)?)
    }
}
