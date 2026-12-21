//! Delivery entry-point support, compiled only under `--features delivery` (P9). It lives
//! apart from the entry points every product links, so selecting it moves none of their code.
use super::{App, Application, Arc};
pub use crate::delivery::AndroidDeliveryHost;
use crate::handles::{Kind, SharedShell, Shell};
use jni::sys::jlong;

/// # Safety
/// Supply zero or an issued handle. A `Delivery` handle serves every thread, so background
/// threads stage and activate while any crashing thread writes the marker.
pub unsafe fn delivery<'a>(
    raw: jlong,
) -> std::result::Result<&'a SharedShell<AndroidDeliveryHost>, String> {
    unsafe { SharedShell::at(raw, Kind::Delivery) }
}

/// Issues a `Delivery` handle. Destroying it keeps its few words, so a late call on any
/// thread reports the handle closed.
pub fn delivery_shell(host: AndroidDeliveryHost) -> jlong {
    Box::into_raw(SharedShell::new(Kind::Delivery, host)) as jlong
}

/// Writes the crash marker without blocking: `false` when the handle is closed, a close
/// holds it at this instant, or no marker is armed.
pub fn delivery_mark_crash(shell: &SharedShell<AndroidDeliveryHost>, now_ms: u64) -> bool {
    shell
        .try_with(|host| host.mark_crash_marker(now_ms))
        .unwrap_or(false)
}

pub fn app_shell_from_arc(app: Arc<App>) -> jlong {
    let state = Application {
        app,
        sessions: Vec::new(),
    };
    Box::into_raw(Shell::new(Kind::App, state)) as jlong
}

pub fn parse_nonneg_u64(val: jlong, label: &str) -> std::result::Result<u64, String> {
    u64::try_from(val).map_err(|_| format!("{label} must be non-negative (got {val})"))
}

pub fn parse_positive_u64(val: jlong, label: &str) -> std::result::Result<u64, String> {
    u64::try_from(val)
        .ok()
        .filter(|&secs| secs > 0)
        .ok_or_else(|| format!("{label} must be a positive Unix timestamp (got {val})"))
}

pub fn prior_from_jlong(
    prior_os_boot_id: jlong,
) -> std::result::Result<exact_delivery::PriorTermination, String> {
    let id = parse_nonneg_u64(prior_os_boot_id, "priorOsBootId")?;
    Ok(exact_delivery::host::prior_from_boot_id(id))
}

pub fn active_release_json(next: exact_delivery::ActiveRelease) -> Vec<u8> {
    exact_delivery::host::HostSession::active_release_json(next).into_bytes()
}

#[macro_export]
#[doc(hidden)]
macro_rules! __android_delivery_jni_entries {
    () => {
        $crate::android_jni!(@open(app) Java_dev_exact_core_ExactDelivery_nativeOpen(
            guard, env, config: JByteArray<'frame>, prior_os_boot_id: jlong
        ) -> jlong {
            let prior = reported(env, $crate::jni::prior_from_jlong(prior_os_boot_id))?;
            let bytes = env.convert_byte_array(&config)?;
            let host = reported(env, guard.app.open_delivery_with_prior(&bytes, prior))?;
            Ok(delivery_shell(host))
        });
        $crate::android_jni!(@open(app) Java_dev_exact_core_ExactDelivery_nativeOpenBootstrap(
            guard,
            env,
            bootstrap: JByteArray<'frame>,
            embedded_dir: JString<'frame>,
            embedded_assets: JByteArray<'frame>,
            prior_os_boot_id: jlong
        ) -> jlong {
            let prior = reported(env, $crate::jni::prior_from_jlong(prior_os_boot_id))?;
            let bs = env.convert_byte_array(&bootstrap)?;
            let emb: std::path::PathBuf = embedded_dir.try_to_string(env)?.into();
            let assets = env.convert_byte_array(&embedded_assets)?;
            let host = reported(env, guard.app.open_delivery_bootstrap(&bs, emb, &assets, prior))?;
            Ok(delivery_shell(host))
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeStatus(
            host, env
        ) -> jbyteArray {
            Ok(env.byte_array_from_slice(host.status_json().as_bytes())?.into_raw())
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeOpenAsset(
            host, env, name: JString<'frame>
        ) -> jbyteArray {
            let bytes = reported(env, host.open_asset(&name.try_to_string(env)?))?;
            Ok(env.byte_array_from_slice(&bytes)?.into_raw())
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeOpenApp(
            host, env, plan_asset: JString<'frame>, files: JString<'frame>, cache: JString<'frame>
        ) -> jlong {
            let asset = plan_asset.try_to_string(env)?;
            let files_dir: std::path::PathBuf = files.try_to_string(env)?.into();
            let cache_dir: std::path::PathBuf = cache.try_to_string(env)?.into();
            let opened = reported(env, host.open_app(&asset, files_dir, cache_dir))?;
            Ok($crate::jni::app_shell_from_arc(opened))
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeMarkFirstPixel(
            host, env, now_ms: jlong
        ) -> () {
            let ms = reported(env, $crate::jni::parse_nonneg_u64(now_ms, "nowMs"))?;
            reported(env, host.mark_first_pixel(ms))
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeMarkHealthy(
            host, env, now_ms: jlong
        ) -> () {
            let ms = reported(env, $crate::jni::parse_nonneg_u64(now_ms, "nowMs"))?;
            reported(env, host.mark_healthy(ms))
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeMarkAbnormalExit(
            host, env, now_ms: jlong
        ) -> () {
            let ms = reported(env, $crate::jni::parse_nonneg_u64(now_ms, "nowMs"))?;
            reported(env, host.mark_abnormal_exit(ms))
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeMarkCleanExit(
            host, env
        ) -> () {
            reported(env, host.mark_clean_exit())
        });
        $crate::android_jni!(@entry Java_dev_exact_core_ExactDelivery_nativeMarkCrashMarker(
            env, raw: jlong, now_ms: jlong
        ) -> jboolean {
            let shell = reported(env, unsafe { delivery(raw) })?;
            let ms = reported(env, $crate::jni::parse_nonneg_u64(now_ms, "nowMs"))?;
            Ok(jboolean::from($crate::jni::delivery_mark_crash(shell, ms)))
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeReportUnhealthy(
            host, env, reason: JString<'frame>, now_ms: jlong
        ) -> jbyteArray {
            let ms = reported(env, $crate::jni::parse_nonneg_u64(now_ms, "nowMs"))?;
            let next = reported(env, host.report_unhealthy(&reason.try_to_string(env)?, ms))?;
            let json = $crate::jni::active_release_json(next);
            Ok(env.byte_array_from_slice(&json)?.into_raw())
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeSuspend(
            host, env
        ) -> () {
            reported(env, host.suspend())
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeResume(
            host, env
        ) -> () {
            reported(env, host.resume())
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeAbandon(
            host, env
        ) -> () {
            reported(env, host.abandon())
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeStageMetadata(
            host, env, metadata: JByteArray<'frame>, now_secs: jlong
        ) -> jbyteArray {
            let bytes = env.convert_byte_array(&metadata)?;
            let now = reported(env, $crate::jni::parse_positive_u64(now_secs, "nowSecs"))?;
            let json = reported(env, host.stage_metadata_json(&bytes, now))?;
            Ok(env.byte_array_from_slice(json.as_bytes())?.into_raw())
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeStageBlobFile(
            host,
            env,
            sequence: jlong,
            manifest_hex: JString<'frame>,
            digest_hex: JString<'frame>,
            path: JString<'frame>
        ) -> () {
            let seq = reported(env, $crate::jni::parse_nonneg_u64(sequence, "sequence"))?;
            let m = manifest_hex.try_to_string(env)?;
            let d = digest_hex.try_to_string(env)?;
            let file: std::path::PathBuf = path.try_to_string(env)?.into();
            reported(env, host.stage_blob_file(seq, &m, &d, file))
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeActivate(
            host, env, sequence: jlong, manifest_hex: JString<'frame>
        ) -> () {
            let seq = reported(env, $crate::jni::parse_nonneg_u64(sequence, "sequence"))?;
            let m = manifest_hex.try_to_string(env)?;
            reported(env, host.activate(seq, &m))
        });
        $crate::android_jni!(@open(delivery) Java_dev_exact_core_ExactDelivery_nativeApplyUpdate(
            host, env, bundle: JByteArray<'frame>, now_secs: jlong
        ) -> () {
            let bytes = env.convert_byte_array(&bundle)?;
            let now = reported(env, $crate::jni::parse_positive_u64(now_secs, "nowSecs"))?;
            reported(env, host.apply_update_json(&bytes, now).map(|_| ()))
        });
        $crate::android_jni!(@entry Java_dev_exact_core_ExactDelivery_nativeDestroy(
            env, raw: jlong
        ) -> () {
            let shell = reported(env, unsafe { delivery(raw) })?;
            reported(env, shell.close())
        });
    };
}
