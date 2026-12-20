//! A native text field keeps its own draft, history and text service binding.
use display::Rect;
use exact_windows_editor::Field;
use std::sync::Arc;

#[cfg(windows)]
mod control;
#[cfg(windows)]
pub use control::{wheel_lines, Control, FieldHost};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyboard {
    Text,
    Digits,
    Decimal,
    Email,
    Tel,
    Url,
    Search,
}

impl Keyboard {
    pub fn parse(mode: &str) -> Result<Self, String> {
        match mode.to_ascii_lowercase().as_str() {
            "text" => Ok(Self::Text),
            "numeric" | "number" => Ok(Self::Digits),
            "decimal" => Ok(Self::Decimal),
            "email" => Ok(Self::Email),
            "tel" => Ok(Self::Tel),
            "url" => Ok(Self::Url),
            "search" => Ok(Self::Search),
            _ => Err("use text, numeric, decimal, email, tel, url or search for inputmode".into()),
        }
    }
}

#[derive(Clone)]
pub struct Face {
    pub field: Field,
    pub area: Rect,
    pub label: String,
    pub placeholder: Option<(String, u32)>,
    pub read_only: bool,
    pub spellcheck: bool,
    pub secure: bool,
    pub multiline: bool,
    pub markdown: bool,
    pub submit: bool,
    pub max_length: Option<u32>,
    pub keyboard: Option<Keyboard>,
    pub initial: Arc<str>,
}
