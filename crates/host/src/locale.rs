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

pub fn says(cx: &gpui_kit::App, english: &'static str, korean: &'static str) -> &'static str {
    let wanted = languages(cx);
    match view_wire::locale::pick(&wanted, "en", &["ko"]) {
        "ko" => korean,
        _ => english,
    }
}

pub fn choose(chosen: Option<&str>, cx: &mut gpui_kit::App) {
    cx.set_global(Languages(of_reader(chosen)));
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_chosen_language_is_the_readers_only_one() {
        assert_eq!(super::of_reader(Some("ko")), vec!["ko".to_owned()]);
    }
}
