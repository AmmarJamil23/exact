//! Linux function keys in X11 keysym order, shared by evdev, VNC and WPE.
//! The kernel assigns the physical codes in three separate ranges.
pub(crate) const XK_F1: u32 = 0xffbe;
pub(crate) const EVDEV: [u16; 24] = [
    59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88, 183, 184, 185, 186, 187, 188, 189, 190, 191,
    192, 193, 194,
];
pub(crate) const NAMES: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "F13", "F14", "F15",
    "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];
