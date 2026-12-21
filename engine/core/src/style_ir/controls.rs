use super::{ComputedStyle, StylePropId, StyleValue};

impl StylePropId {
    pub const CONTROL_SIZE: Self = Self(88);
    pub const BUTTON_STYLE: Self = Self(89);
    pub const CONTROL_CORNER_STYLE: Self = Self(91);
}

impl ComputedStyle {
    /// Platform style ordinal and control size. Zero leaves the configuration default alone.
    pub fn button_configuration(&self) -> [u32; 2] {
        [StylePropId::BUTTON_STYLE, StylePropId::CONTROL_SIZE].map(|property| {
            match self.extension(property) {
                Some(StyleValue::Keyword(value)) => u32::from(value),
                _ => 0,
            }
        })
    }
    /// Authored `-exact-corner-style` ordinal (`0` omitted, `1..=5` matching `ControlCornerStyle`).
    pub fn control_corner_style(&self) -> u32 {
        match self.extension(StylePropId::CONTROL_CORNER_STYLE) {
            Some(StyleValue::Keyword(value)) => u32::from(value),
            _ => 0,
        }
    }
    pub fn interactive(&self) -> Option<bool> {
        match self.extension(StylePropId::POINTER_EVENTS) {
            Some(StyleValue::Keyword(on)) => Some(on != 0),
            _ => None,
        }
    }

    pub fn content_sized_field(&self) -> bool {
        cfg!(exact_native)
            && self.extension(StylePropId::FIELD_SIZING) == Some(StyleValue::Keyword(1))
    }
}
