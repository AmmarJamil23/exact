//! Device settings for exactTime and localized strings (LLP 1027.000.000, LLP 1060).
#[cfg(target_vendor = "apple")]
pub use cf::{device, languages};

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
mod cf {
    use alloc::{string::String, vec::Vec};
    use core::ffi::{c_char, c_void, CStr};
    type Ref = *const c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFTimeZoneCopyDefault() -> Ref;
        fn CFTimeZoneGetName(zone: Ref) -> Ref;
        fn CFLocaleCopyCurrent() -> Ref;
        fn CFLocaleGetIdentifier(locale: Ref) -> Ref;
        fn CFLocaleCopyPreferredLanguages() -> Ref;
        fn CFArrayGetCount(array: Ref) -> isize;
        fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
        fn CFStringGetLength(text: Ref) -> isize;
        fn CFStringGetCString(text: Ref, dst: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFRelease(object: Ref);
    }

    unsafe fn read(text: Ref) -> Option<String> {
        const UTF8: u32 = 0x0800_0100;
        let mut bytes = [0u8; 256];
        if text.is_null()
            || CFStringGetCString(text, bytes.as_mut_ptr().cast(), bytes.len() as isize, UTF8) == 0
        {
            return None;
        }
        let name = CStr::from_bytes_until_nul(&bytes).ok()?.to_str().ok()?;
        // Reject a string that ended at an embedded NUL.
        (name.encode_utf16().count() == CFStringGetLength(text) as usize).then(|| name.into())
    }

    unsafe fn owned(owner: Ref, get: unsafe extern "C" fn(Ref) -> Ref) -> String {
        if owner.is_null() {
            return String::new();
        }
        let value = read(get(owner));
        CFRelease(owner);
        value.unwrap_or_default()
    }

    pub fn device() -> (String, String) {
        // SAFETY: each owned reference is paired with its own type's borrowing accessor.
        unsafe {
            (
                owned(CFTimeZoneCopyDefault(), CFTimeZoneGetName),
                owned(CFLocaleCopyCurrent(), CFLocaleGetIdentifier),
            )
        }
    }

    pub fn languages() -> String {
        // SAFETY: The copied array owns each string through the loop.
        unsafe {
            let list = CFLocaleCopyPreferredLanguages();
            if list.is_null() {
                return String::new();
            }
            let tags = (0..CFArrayGetCount(list))
                .filter_map(|i| read(CFArrayGetValueAtIndex(list, i)))
                .filter(|tag| !tag.contains(','))
                .collect::<Vec<_>>();
            CFRelease(list);
            tags.join(",")
        }
    }
}
