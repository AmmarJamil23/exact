//! Device settings for standalone exactTime answers (LLP 1027.000.000).
#[cfg(target_vendor = "apple")]
use alloc::string::String;

#[cfg(any(exact_wall_clock, test))]
pub(crate) fn apply(
    facts: &mut exact_core_plan::host_facts::HostFacts,
    zone: &str,
    identifier: &str,
) {
    // Match the length and character limits of the origin's Place. Only locale
    // identifiers use underscores as separators. A zone like St_Johns keeps its name.
    if !zone.is_empty()
        && zone.len() <= 64
        && zone
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'+' | b'-'))
    {
        facts.time_zone = zone.into();
    }
    let tag = identifier.split('@').next().unwrap_or_default();
    let mut parts = tag.split(['_', '-']);
    let language = parts.next().unwrap_or_default();
    if tag.len() <= 64
        && (2..=8).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_alphabetic())
        && parts.all(|s| (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        let locale = tag.replace('_', "-");
        facts.format_locale = locale.clone();
        facts.resolved_locale = locale.clone();
        facts.locale = locale;
    }
}

#[cfg(target_vendor = "apple")]
pub fn device() -> (String, String) {
    use core::ffi::{c_char, c_void, CStr};

    type Ref = *const c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFTimeZoneCopyDefault() -> Ref;
        fn CFTimeZoneGetName(zone: Ref) -> Ref;
        fn CFLocaleCopyCurrent() -> Ref;
        fn CFLocaleGetIdentifier(locale: Ref) -> Ref;
        fn CFStringGetLength(text: Ref) -> isize;
        fn CFStringGetCString(text: Ref, dst: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(object: Ref);
    }

    unsafe fn read(owner: Ref, get: unsafe extern "C" fn(Ref) -> Ref) -> Option<String> {
        if owner.is_null() {
            return None;
        }
        const UTF8: u32 = 0x0800_0100;
        let mut bytes = [0u8; 256];
        // SAFETY: Get borrows from the owned reference. Release it once on every
        // path, including a null name or a failed conversion into the bounded buffer.
        let length = unsafe {
            let text = get(owner);
            let ok = !text.is_null()
                && CFStringGetCString(text, bytes.as_mut_ptr().cast(), bytes.len() as isize, UTF8)
                    != 0;
            let length = ok.then(|| CFStringGetLength(text));
            CFRelease(owner);
            length?
        };
        let name = CStr::from_bytes_until_nul(&bytes).ok()?.to_str().ok()?;
        // A C string ending at an embedded NUL is only a prefix of the identifier.
        (name.encode_utf16().count() == length as usize).then(|| name.into())
    }

    // SAFETY: each owned reference is paired with its own type's borrowing accessor.
    unsafe {
        (
            read(CFTimeZoneCopyDefault(), CFTimeZoneGetName).unwrap_or_default(),
            read(CFLocaleCopyCurrent(), CFLocaleGetIdentifier).unwrap_or_default(),
        )
    }
}

#[cfg(all(any(exact_wall_clock, test), exact_host_appkit, exact_localized))]
pub(crate) fn mac_locale(facts: &mut exact_core_plan::host_facts::HostFacts) {
    use core::ffi::{c_char, CStr};
    unsafe extern "C" {
        fn exact_mac_locale(language: *mut c_char, format: *mut c_char, size: usize) -> bool;
    }
    let mut language = [0u8; 65];
    let mut format = [0u8; 65];
    // SAFETY: the generated function borrows two equal buffers for this call.
    // A failed or overlong sample leaves the Core Foundation settings in place.
    let ok = unsafe {
        exact_mac_locale(
            language.as_mut_ptr().cast(),
            format.as_mut_ptr().cast(),
            language.len(),
        )
    };
    if ok {
        let tag = |bytes| CStr::from_bytes_until_nul(bytes).ok()?.to_str().ok();
        if let (Some(language), Some(format)) = (tag(&language), tag(&format)) {
            apply(facts, "", language);
            facts.format_locale = format.into();
        }
    }
}
