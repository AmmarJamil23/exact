//! What the shell says happened in a surface's window, beside a touch
//! (0 down, 1 up, 2 move, 3 cancel): the numbers [`Presenter::surface_tool`]
//! takes.
//!
//! [`Presenter::surface_tool`]: crate::presenter::Presenter::surface_tool
/// The system dismissed the window: a tap outside a menu, Back, Escape.
pub const DISMISSED: i32 = 8;
/// The shell could not make the window.
pub const REFUSED: i32 = 9;
/// A press on the backdrop outside an alert's window, which the shell
/// sends whatever flags it was told: a close request while the
/// dialog's `closedby` is `any`, which its `cancel` may refuse, so the
/// shell leaves its window open.
pub const OUTSIDE: i32 = 10;
/// Enter, on a hardware keyboard.
pub const ENTER: i32 = 16;
/// Tab, and Shift+Tab.
pub const TAB: i32 = 17;
/// See `TAB`.
pub const TAB_BACK: i32 = 18;
/// The arrows: up, down, left, right.
pub const UP: i32 = 19;
/// See `UP`.
pub const DOWN: i32 = 20;
/// See `UP`.
pub const LEFT: i32 = 21;
/// See `UP`.
pub const RIGHT: i32 = 22;
/// Space.
pub const SPACE: i32 = 23;
/// Escape, on a hardware keyboard.
pub const ESCAPE: i32 = 24;
