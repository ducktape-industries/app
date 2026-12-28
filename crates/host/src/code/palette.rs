//! Code's colours by capture name (D3, chat's palette): by a capture's first part, keywords take the highlight, strings
//! success, numbers and constants warning, comments muted italic, types and properties ink set heavier; the rest is text.
use gpui_kit::{FontStyle, FontWeight, HighlightStyle};

pub fn style(capture: &str, palette: &design::Palette) -> Option<HighlightStyle> {
    let tinted = |colour| HighlightStyle {
        color: Some(crate::theme::hsla(colour)),
        ..Default::default()
    };
    let style = match capture.split('.').next().unwrap_or_default() {
        "keyword" => tinted(palette.highlight),
        "string" => tinted(palette.success),
        "number" | "constant" | "boolean" => tinted(palette.warning),
        "comment" => HighlightStyle {
            font_style: Some(FontStyle::Italic),
            ..tinted(palette.muted)
        },
        "type" | "property" => HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..Default::default()
        },
        _ => return None,
    };
    Some(style)
}
