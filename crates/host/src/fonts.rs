//! The app's faces and their fallback chains, for the shell's own
//! screens and a view's text alike.

pub const FAMILY_UI: &str = "Instrument Sans";
pub const FAMILY_MONO: &str = "IBM Plex Mono";

static HANGUL: &[u8] = include_bytes!("../../../assets/fonts/Pretendard-Regular.otf");
static HANGUL_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Pretendard-Bold.otf");

/// What the intro prints its figures with, which the window's own text does not go through: the faces as their files hold them.
#[cfg(feature = "intro")]
pub(crate) static INTRO: ducktape_intro::Faces = ducktape_intro::Faces {
    sans: include_bytes!("../../../assets/fonts/Geist-Regular.ttf"),
    mono: include_bytes!("../../../assets/fonts/GeistMono-Regular.ttf"),
    korean: HANGUL,
    korean_bold: HANGUL_BOLD,
};

pub static BUNDLED_FACES: &[&[u8]] = &[
    include_bytes!("../../../assets/fonts/InstrumentSans-Regular.ttf"),
    include_bytes!("../../../assets/fonts/InstrumentSans-Italic.ttf"),
    include_bytes!("../../../assets/fonts/InstrumentSans-Medium.ttf"),
    include_bytes!("../../../assets/fonts/InstrumentSans-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/InstrumentSans-Bold.ttf"),
    include_bytes!("../../../assets/fonts/InstrumentSans-BoldItalic.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexMono-Italic.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexMono-Medium.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexMono-SemiBold.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexMono-Bold.ttf"),
    include_bytes!("../../../assets/fonts/IBMPlexMono-BoldItalic.ttf"),
    HANGUL,
    include_bytes!("../../../assets/fonts/Pretendard-Medium.otf"),
    include_bytes!("../../../assets/fonts/Pretendard-SemiBold.otf"),
    HANGUL_BOLD,
    include_bytes!("../../../assets/fonts/D2Coding-Regular.ttf"),
    include_bytes!("../../../assets/fonts/D2Coding-Bold.ttf"),
];

const FALLBACK_FAMILIES: &[&str] = &[
    "Apple Color Emoji",
    "Noto Color Emoji",
    "Apple SD Gothic Neo",
    "Hiragino Sans",
    "PingFang SC",
    "Noto Sans",
    "DejaVu Sans",
    "Apple Symbols",
];

pub fn fallback_chain() -> gpui_kit::FontFallbacks {
    static CHAIN: std::sync::LazyLock<gpui_kit::FontFallbacks> =
        std::sync::LazyLock::new(|| chain_led_by(design::fonts::FAMILY_UI_HANGUL));
    CHAIN.clone()
}

pub fn mono_fallback_chain() -> gpui_kit::FontFallbacks {
    static CHAIN: std::sync::LazyLock<gpui_kit::FontFallbacks> =
        std::sync::LazyLock::new(|| chain_led_by(design::fonts::FAMILY_MONO_HANGUL));
    CHAIN.clone()
}

fn chain_led_by(hangul: &str) -> gpui_kit::FontFallbacks {
    gpui_kit::FontFallbacks::from_fonts(
        std::iter::once(hangul.to_string())
            .chain(FALLBACK_FAMILIES.iter().map(|name| name.to_string()))
            .collect(),
    )
}

pub fn app_family(family: &gpui_kit::SharedString) -> gpui_kit::SharedString {
    match family.as_ref() {
        design::fonts::FAMILY_UI | design::fonts::EARLIER_UI => FAMILY_UI.into(),
        design::fonts::FAMILY_MONO | design::fonts::EARLIER_MONO => FAMILY_MONO.into(),
        _ => family.clone(),
    }
}

/// Pairs the family a view asked for, already the app's face (the renderer
/// reads every style through [`app_family`]), with the fallback chain that
/// carries its Hangul: code faces fall back to the monospace Hangul face,
/// everything else to the proportional one. Wire styles arrive by
/// assignment, so this runs at the assignment sites rather than through the
/// Styled builder.
pub fn refine_fallbacks(style: &mut gpui_kit::StyleRefinement) {
    let family = style.text.font_family.as_deref().unwrap_or_default();
    style.text.font_fallbacks = Some(fallbacks_for(family));
}

pub fn fallbacks_for(family: &str) -> gpui_kit::FontFallbacks {
    match family == FAMILY_MONO {
        true => mono_fallback_chain(),
        false => fallback_chain(),
    }
}

#[cfg(test)]
#[path = "tests/font_fallback.rs"]
pub mod font_fallback;
