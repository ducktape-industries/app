//! The reader's languages, most wanted first: the one chosen in Settings, else the OS's. Views hear
//! them as `Event::Locale`, and the shell picks its own words from them by `view_wire::locale::pick`.

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Languages(pub Vec<String>);

impl gpui_kit::Global for Languages {}

pub fn of_reader(chosen: Option<&str>) -> Vec<String> {
    match chosen {
        Some(tag) => vec![tag.to_owned()],
        None => sys_locale::get_locales().collect(),
    }
}

pub fn languages(cx: &gpui_kit::App) -> Vec<String> {
    cx.try_global::<Languages>()
        .map(|languages| languages.0.clone())
        .unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tongue {
    English,
    Korean,
}

impl Tongue {
    pub fn of(cx: &gpui_kit::App) -> Self {
        Self::of_languages(&languages(cx))
    }

    pub fn read(reads: &crate::session::Reads) -> Self {
        let languages = reads.global::<Languages>();
        Self::of_languages(languages.map_or(&[], |languages| languages.0.as_slice()))
    }

    fn of_languages(wanted: &[String]) -> Self {
        match view_wire::locale::pick(wanted, "en", &["ko"]) {
            "ko" => Tongue::Korean,
            _ => Tongue::English,
        }
    }

    pub fn says<T>(self, english: T, korean: T) -> T {
        match self {
            Tongue::English => english,
            Tongue::Korean => korean,
        }
    }
}

pub fn says<T>(cx: &gpui_kit::App, english: T, korean: T) -> T {
    Tongue::of(cx).says(english, korean)
}

pub fn choose(chosen: Option<&str>, cx: &mut gpui_kit::App) {
    cx.set_global(Languages(of_reader(chosen)));
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext as _;

    #[test]
    fn a_chosen_language_is_the_readers_only_one() {
        assert_eq!(super::of_reader(Some("ko")), vec!["ko".to_owned()]);
    }

    #[gpui_kit::test]
    fn the_shell_speaks_korean_once_korean_is_chosen_and_english_otherwise(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let spoken =
            |cx: &mut gpui_kit::TestAppContext| cx.update(|cx| super::says(cx, "Settings", "설정"));
        assert_eq!(spoken(cx), "Settings");
        cx.update(|cx| super::choose(Some("ko-KR"), cx));
        assert_eq!(spoken(cx), "설정");
        cx.update(|cx| super::choose(Some("fr"), cx));
        assert_eq!(spoken(cx), "Settings");
    }

    #[gpui_kit::test]
    fn a_derived_slice_speaks_again_once_a_language_is_chosen(cx: &mut gpui_kit::TestAppContext) {
        let slice = cx.new(|cx| crate::session::Derived::new(super::Tongue::read, cx));
        let tongue = |cx: &mut gpui_kit::TestAppContext| cx.read(|cx| *slice.read(cx).get());
        assert_eq!(tongue(cx), super::Tongue::English);
        cx.update(|cx| super::choose(Some("ko"), cx));
        assert_eq!(tongue(cx), super::Tongue::Korean);
    }
}
