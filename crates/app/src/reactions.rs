pub use malakt_core::reactions::*;

pub const FONT: &str = if cfg!(target_os = "macos") {
    "Apple Color Emoji"
} else if cfg!(target_os = "windows") {
    "Segoe UI Emoji"
} else {
    "Noto Color Emoji"
};

pub fn emoji_font<E: gpui_kit::Styled>(mut element: E) -> E {
    let style = element.text_style();
    style.font_family = Some(FONT.into());
    style.font_fallbacks = Some(gpui_kit::FontFallbacks::default());
    element
}
