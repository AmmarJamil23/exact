//! The compositor supplies both the keymap and its modifier state.
use std::{ffi::c_void, os::fd::OwnedFd, os::unix::fs::FileExt, ptr};
type Handle = *mut c_void;
#[link(name = "libxkbcommon.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    fn xkb_context_new(flags: u32) -> Handle;
    fn xkb_context_unref(context: Handle);
    fn xkb_keymap_new_from_string(
        context: Handle,
        map: *const u8,
        format: u32,
        flags: u32,
    ) -> Handle;
    fn xkb_keymap_unref(keymap: Handle);
    fn xkb_state_new(keymap: Handle) -> Handle;
    fn xkb_state_unref(state: Handle);
    fn xkb_state_update_mask(state: Handle, d: u32, l: u32, k: u32, a: u32, b: u32, c: u32) -> u32;
    fn xkb_state_key_get_one_sym(state: Handle, key: u32) -> u32;
    fn xkb_state_key_get_utf32(state: Handle, key: u32) -> u32;
    fn xkb_state_mod_name_is_active(state: Handle, name: *const i8, which: u32) -> i32;
}

pub(super) struct Keyboard(Handle);
impl Drop for Keyboard {
    fn drop(&mut self) {
        // SAFETY: the keyboard owns the only reference returned by xkb_state_new.
        unsafe {
            xkb_state_unref(self.0);
        }
    }
}
pub(super) struct Key {
    pub symbol: u32,
    pub text: Option<char>,
    pub shift: bool,
    pub control: bool,
}

impl Keyboard {
    pub fn read(fd: OwnedFd, size: u32) -> Option<Self> {
        if size == 0 || size > 16 * 1024 * 1024 {
            return None;
        }
        let mut bytes = vec![0; size as usize];
        // The compositor may send descriptors sharing an open file description.
        // Reading must leave its offset unchanged for the next client.
        std::fs::File::from(fd).read_exact_at(&mut bytes, 0).ok()?;
        let data = std::ffi::CStr::from_bytes_with_nul(&bytes).ok()?;
        // SAFETY: XKB copies the string. Each dependent object retains its parent.
        unsafe {
            let context = xkb_context_new(0);
            if context.is_null() {
                return None;
            }
            let map = xkb_keymap_new_from_string(context, data.as_ptr().cast(), 1, 0);
            xkb_context_unref(context);
            if map.is_null() {
                return None;
            }
            let state = xkb_state_new(map);
            xkb_keymap_unref(map);
            if state == ptr::null_mut() {
                return None;
            }
            Some(Self(state))
        }
    }
    pub fn masks(&mut self, d: u32, l: u32, k: u32, g: u32) {
        // SAFETY: the state is owned and exclusively borrowed here.
        unsafe {
            xkb_state_update_mask(self.0, d, l, k, 0, 0, g);
        }
    }
    fn active(&self, name: &std::ffi::CStr) -> bool {
        // SAFETY: state remains live and the name is nul-terminated.
        unsafe { xkb_state_mod_name_is_active(self.0, name.as_ptr(), 8) > 0 }
    }
    #[cfg(feature = "wayland-routes")]
    pub fn alt_only(&self) -> bool {
        self.active(c"Mod1") && !self.active(c"Mod4")
    }

    #[cfg(feature = "wayland-fields")]
    pub fn clipboard_chord(&self) -> bool {
        let extra = [c"Shift", c"Mod1", c"Mod4", c"Mod5"];
        self.active(c"Control") && !extra.iter().any(|m| self.active(m))
    }

    pub fn shift(&self) -> bool {
        self.active(c"Shift")
    }
    pub fn translate(&self, code: u32) -> Key {
        let key = code.saturating_add(8);
        // SAFETY: the keyboard owns the state throughout both lookups.
        unsafe {
            Key {
                // XKB puts KP_Home through KP_End in the same order as Home through End.
                symbol: match xkb_state_key_get_one_sym(self.0, key) {
                    s @ 0xff95..=0xff9c => 0xff50 + (s - 0xff95),
                    0xff9f => 0xffff, // KP_Delete
                    s => s,
                },
                text: char::from_u32(xkb_state_key_get_utf32(self.0, key))
                    .filter(|c| !c.is_control()),
                shift: self.shift(),
                control: self.active(c"Control"),
            }
        }
    }
}
