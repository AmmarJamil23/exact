#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaintField {
    Background,
    ObjectFit,
    SymbolRendering,
    SymbolPalette,
    Tint,
    Shadows,
    Gradient,
    ZIndex,
    Opacity,
    PressHaptic,
    ForegroundBlur,
    Fill,
    Stroke,
    Translate,
    TranslatePercent,
    TranslateZ,
    Scale,
    Rotate,
    Transition,
    TransformOrigin,
    ColorScheme,
    AccentColor,
    CaretColor,
    GlassTint,
    ScrollEdgeEffect,
    PressOpacity,
    PressOpacityTo,
    PressScale,
    PressBackgroundColor,
    Animation,
    ExitAnimation,
    ScrollEdgeHidden,
    Border(u8),
    Corner(u8),
    VectorMetric(u8),
}

impl PaintField {
    #[allow(dead_code)]
    pub fn supports_open_scalar(self) -> bool {
        matches!(
            self,
            Self::Corner(_)
                | Self::VectorMetric(_)
                | Self::ZIndex
                | Self::Opacity
                | Self::Scale
                | Self::Translate
                | Self::TranslatePercent
                | Self::TranslateZ
                | Self::Background
                | Self::AccentColor
                | Self::GlassTint
                | Self::Tint
                | Self::PressOpacity
                | Self::PressOpacityTo
                | Self::PressScale
                | Self::PressBackgroundColor
                | Self::Border(_)
                | Self::Shadows
                | Self::ScrollEdgeEffect
                | Self::ScrollEdgeHidden
        )
    }
}

/// The physical side/corner order used by Paint. The schema supplies every field name.
pub fn field<const VECTOR_METRICS: bool>(name: &str) -> Option<PaintField> {
    const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
    const CORNERS: [&str; 4] = ["top_left", "top_right", "bottom_right", "bottom_left"];
    Some(match name {
        "background_color" => PaintField::Background,
        "background_image" => PaintField::Gradient,
        "box_shadow" => PaintField::Shadows,
        "tint_color" => PaintField::Tint,
        "z_index" => PaintField::ZIndex,
        "filter" => PaintField::ForegroundBlur,
        "press_haptic" => PaintField::PressHaptic,
        "opacity" => PaintField::Opacity,
        "symbol_rendering" => PaintField::SymbolRendering,
        "symbol_palette" => PaintField::SymbolPalette,
        "object_fit" => PaintField::ObjectFit,
        "fill" => PaintField::Fill,
        "r" if VECTOR_METRICS => PaintField::VectorMetric(0),
        "stroke_width" if VECTOR_METRICS => PaintField::VectorMetric(1),
        "stroke_opacity" if VECTOR_METRICS => PaintField::VectorMetric(2),
        "stroke" => PaintField::Stroke,
        "translate" => PaintField::Translate,
        "translate_percent" => PaintField::TranslatePercent,
        "translate_z" => PaintField::TranslateZ,
        "rotate" => PaintField::Rotate,
        "transform_origin" => PaintField::TransformOrigin,
        "transition" | "layout_transition" => PaintField::Transition,
        "scale" => PaintField::Scale,
        "color_scheme" => PaintField::ColorScheme,
        "accent_color" => PaintField::AccentColor,
        "caret_color" => PaintField::CaretColor,
        "glass_tint" => PaintField::GlassTint,
        "scroll_edge_effect" => PaintField::ScrollEdgeEffect,
        "press_opacity" => PaintField::PressOpacity,
        "press_opacity_to" => PaintField::PressOpacityTo,
        "press_scale" => PaintField::PressScale,
        "press_background_color" => PaintField::PressBackgroundColor,
        "animation" => PaintField::Animation,
        "exit_animation" => PaintField::ExitAnimation,
        "scroll_edge_effect_hidden" => PaintField::ScrollEdgeHidden,
        _ => {
            if let Some(side) = name.strip_prefix("border_color_") {
                PaintField::Border(SIDES.iter().position(|&s| s == side)? as u8)
            } else {
                let corner = name.strip_prefix("border_radius_")?;
                PaintField::Corner(CORNERS.iter().position(|&s| s == corner)? as u8)
            }
        }
    })
}
