//! The app's faces and their fallback chains, for the shell's own
//! screens and a view's text alike.

use std::sync::{LazyLock, PoisonError, RwLock, RwLockReadGuard};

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

/// The faces each of these languages draws its Han characters with, by the system that has them: one character is drawn
/// differently from language to language, so the reader's own comes before every other.
const JAPANESE: &[&str] = &["Hiragino Sans", "Yu Gothic UI", "Noto Sans CJK JP"];
const SIMPLIFIED: &[&str] = &["PingFang SC", "Microsoft YaHei UI", "Noto Sans CJK SC"];
const TRADITIONAL: &[&str] = &["PingFang TC", "Microsoft JhengHei UI", "Noto Sans CJK TC"];

struct Chains {
    ui: gpui_kit::FontFallbacks,
    mono: gpui_kit::FontFallbacks,
}

impl Chains {
    fn led_by(faces: &[&str]) -> Self {
        let chain = |hangul: &str| {
            let families = faces.iter().chain([&hangul]).chain(FALLBACK_FAMILIES);
            gpui_kit::FontFallbacks::from_fonts(families.map(|name| name.to_string()).collect())
        };
        Self {
            ui: chain(design::fonts::FAMILY_UI_HANGUL),
            mono: chain(design::fonts::FAMILY_MONO_HANGUL),
        }
    }
}

static CHAINS: LazyLock<RwLock<Chains>> = LazyLock::new(|| RwLock::new(Chains::led_by(&[])));

fn chains() -> RwLockReadGuard<'static, Chains> {
    CHAINS.read().unwrap_or_else(PoisonError::into_inner)
}

/// The faces of the first of a reader's languages that writes in Hangul or Han; Hangul's lead every chain already.
fn of_reader(languages: &[String]) -> &'static [&'static str] {
    let faces = |tag: &String| -> Option<&'static [&'static str]> {
        let mut parts = tag.split(['-', '_']);
        let language = parts.next()?.to_ascii_lowercase();
        let is_traditional = parts.any(|part| {
            let named = ["Hant", "TW", "HK", "MO"];
            named.iter().any(|name| name.eq_ignore_ascii_case(part))
        });
        match &*language {
            "ko" => Some(&[]),
            "ja" => Some(JAPANESE),
            "zh" if is_traditional => Some(TRADITIONAL),
            "zh" => Some(SIMPLIFIED),
            "yue" => Some(TRADITIONAL),
            _ => None,
        }
    };
    languages.iter().find_map(faces).unwrap_or_default()
}

/// Text is drawn for a reader of `languages` from now on.
pub(crate) fn draw_for(languages: &[String]) {
    let chains = Chains::led_by(of_reader(languages));
    *CHAINS.write().unwrap_or_else(PoisonError::into_inner) = chains;
}

pub fn fallback_chain() -> gpui_kit::FontFallbacks {
    chains().ui.clone()
}

pub fn mono_fallback_chain() -> gpui_kit::FontFallbacks {
    chains().mono.clone()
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

#[cfg(test)]
mod tests {
    use super::{Chains, JAPANESE, SIMPLIFIED, TRADITIONAL, of_reader};

    #[test]
    fn a_readers_own_characters_are_drawn_with_the_faces_of_their_language_first() {
        let faces = |languages: &[&str]| {
            let languages: Vec<String> = languages.iter().map(|tag| (*tag).to_owned()).collect();
            of_reader(&languages)
        };
        assert_eq!(faces(&["ja-JP", "zh-CN"]), JAPANESE);
        assert_eq!(faces(&["en", "zh-Hans-CN"]), SIMPLIFIED);
        assert_eq!(faces(&["zh_TW"]), TRADITIONAL);
        assert_eq!(faces(&["ko-KR", "ja"]), [""; 0]);
        assert_eq!(faces(&["de"]), [""; 0]);
        let families = Chains::led_by(JAPANESE).ui;
        let families = families.fallback_list();
        assert_eq!(families[..JAPANESE.len()], *JAPANESE);
        assert_eq!(families[JAPANESE.len()], design::fonts::FAMILY_UI_HANGUL);
    }
}
