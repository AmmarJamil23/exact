/// The native declarations of the Android surface Activity.
pub struct BoundaryEntry {
    pub name: &'static str,
    pub signature: &'static str,
    pub parameters: &'static str,
    pub units: &'static str,
}

macro_rules! boundary {
    ($entries:ident) => {
        $entries! {
            nativeBoundaryFingerprint, "()J", "", "64-bit fingerprint", fingerprint(fingerprint);
            nativeOpen, "(Ldev/exact/shell/ExactSurfaceActivity;Ljava/lang/String;Landroid/content/res/AssetManager;Ljava/lang/String;)J",
                "ExactSurfaceActivity activity, String game, AssetManager assets, String filesDir", "activity callback, intent value, asset manager, absolute path", mount(open);
            nativeSurfaceCreated, "(JJLandroid/view/Surface;)V", "long handle, long holder, Surface surface",
                "activity handle, holder window token, surface reference", surface(created);
            nativeSurfaceChanged, "(JJIIIF)V", "long handle, long holder, int format, int width, int height, float density",
                "activity handle, holder window token, pixel format, pixels, pixels, pixels per point", extent(changed);
            nativeSurfaceDestroyed, "(JJ)J", "long handle, long holder", "activity handle, holder window token, remaining handle or zero", holder(destroyed_at);
            nativeInsets, "(JLandroid/graphics/Insets;Landroid/graphics/Insets;Landroid/graphics/Insets;Landroid/graphics/Insets;F)V",
                "long handle, Insets status, Insets navigation, Insets caption, Insets cutout, float density",
                "activity handle, stable status-bar, navigation-bar, caption-bar and cutout pixels, pixels per point", insets(insets);
            nativeStart, "(J)V", "long handle", "activity handle", stamp(lifecycle, Lifecycle::Start);
            nativeStop, "(J)V", "long handle", "activity handle", stamp(lifecycle, Lifecycle::Stop);
            nativePause, "(J)V", "long handle", "activity handle", stamp(lifecycle, Lifecycle::Pause);
            nativeResume, "(J)V", "long handle", "activity handle", stamp(lifecycle, Lifecycle::Resume);
            nativeDestroy, "(J)J", "long handle", "activity handle, remaining holder handle or zero", close(lifecycle, Lifecycle::Destroy);
            nativeWindowFocus, "(JZ)V", "long handle, boolean focused", "activity handle, focus flag", stamp(lifecycle, Lifecycle::WindowFocus(focused), focused: jboolean);
            nativeTrimMemory, "(JI)V", "long handle, int level", "activity handle, platform trim level", stamp(lifecycle, Lifecycle::TrimMemory(level), level: jint);
            nativeTouch, "(JLandroid/view/MotionEvent;)Z", "long handle, MotionEvent event",
                "activity handle, motion samples in pixels and monotonic nanoseconds", event(post_motion, motion);
            nativeKey, "(JLandroid/view/KeyEvent;)Z", "long handle, KeyEvent event",
                "activity handle, physical key, repeat count and monotonic nanoseconds", event(input, key);
        }
    };
}

#[cfg(target_os = "android")]
pub(crate) use boundary;

macro_rules! table {
    ($($name:ident, $sig:literal, $params:literal, $units:literal, $adapter:ident($($data:tt)*);)*) => {
        &[$(BoundaryEntry {
            name: stringify!($name), signature: $sig, parameters: $params, units: $units,
        }),*]
    };
}

pub const BOUNDARY_ENTRIES: &[BoundaryEntry] = boundary!(table);

// The Android library and the JVM fixture register the same class. The
// fixture substitutes platform callbacks and can supply a bad class name.
#[doc(hidden)]
#[macro_export]
macro_rules! register_surface_activity {
    ($vm:expr, $methods:expr) => {
        $crate::register_surface_activity!(
            $vm,
            $methods,
            ::jni::jni_str!("dev/exact/shell/ExactSurfaceActivity")
        )
    };
    ($vm:expr, $methods:expr, $class:expr) => {{
        let installed = $vm.attach_current_thread_for_scope(|env| -> ::jni::errors::Result<()> {
            let class = env.find_class($class)?;
            // The caller supplies functions with the declared JNI signatures.
            env.register_native_methods(&class, $methods)
        });
        if installed.is_ok() {
            ::jni::sys::JNI_VERSION_1_6
        } else {
            ::jni::sys::JNI_ERR
        }
    }};
}

const fn hash_field(mut hash: u64, field: &str) -> u64 {
    let bytes = field.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x100000001b3);
        i += 1;
    }
    hash.wrapping_mul(0x100000001b3)
}

/// FNV-1a over the ordered fields with a zero byte after each field.
pub const BOUNDARY_FINGERPRINT: u64 = {
    let mut hash = 0xcbf29ce484222325;
    let mut i = 0;
    while i < BOUNDARY_ENTRIES.len() {
        let row = &BOUNDARY_ENTRIES[i];
        hash = hash_field(hash, row.name);
        hash = hash_field(hash, row.signature);
        hash = hash_field(hash, row.parameters);
        hash = hash_field(hash, row.units);
        i += 1;
    }
    hash
};

pub(crate) mod handlers;
pub use handlers::{ExtentRefusal, InsetRefusal, LaunchStatus, Surface};
