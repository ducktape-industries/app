//! The page document's own words and look, for the time no shell draws: the loading's name and a stop's frame in each
//! language the shell speaks, and the design tokens as the page's CSS, filled into `www/index.html` as it is packed.

pub struct Words {
    pub loading: &'static str,
    pub stopped: &'static str,
    pub reload: &'static str,
}

pub const ENGLISH: Words = Words {
    loading: "Loading ducktape",
    stopped: "The page stopped:",
    reload: "Reload to start again.",
};

pub const KOREAN: Words = Words {
    loading: "ducktape를 불러오는 중",
    stopped: "페이지가 멈추었습니다:",
    reload: "새로 고침하면 다시 시작합니다.",
};

const TOKENS: &str = "/* tokens */";
const WORDS: &str = "/* words */";

pub fn words_for(languages: &[String]) -> &'static Words {
    match view_wire::locale::pick(languages, "en", &["ko"]) {
        "ko" => &KOREAN,
        _ => &ENGLISH,
    }
}

pub fn stop_note(languages: &[String], said: &str) -> String {
    let words = words_for(languages);
    format!("{} {said}\n{}", words.stopped, words.reload)
}

pub fn index(template: &str) -> String {
    template
        .replacen(TOKENS, &tokens(), 1)
        .replacen(WORDS, &words(), 1)
}

fn tokens() -> String {
    let sizes = [
        ("mono", design::type_scale::MONO),
        ("inset", design::spacing::LG),
        ("ring", design::spacing::XL),
        ("ring-width", design::focus_mark::CONTROL_RING),
        ("pill", design::radius::PILL),
    ]
    .map(|(name, pixels)| format!("--{name}: {pixels}px;"))
    .join(" ");
    format!(
        ":root {{ {sizes} {} }}\n      @media (prefers-color-scheme: dark) {{ :root {{ {} }} }}",
        colours(&design::LIGHT),
        colours(&design::DARK)
    )
}

fn colours(palette: &design::Palette) -> String {
    [
        ("background", palette.background),
        ("muted", palette.muted),
        ("border", palette.border),
        ("danger", palette.danger),
        ("danger-soft", palette.danger_soft),
    ]
    .map(|(name, colour)| format!("--{name}: {};", design::css(colour)))
    .join(" ")
}

fn words() -> String {
    let said = |words: &Words| {
        serde_json::json!({
            "loading": words.loading,
            "stopped": words.stopped,
            "reload": words.reload,
        })
    };
    serde_json::json!({ "en": said(&ENGLISH), "ko": said(&KOREAN) }).to_string()
}

#[cfg(test)]
mod tests {
    const TEMPLATE: &str = include_str!("../www/index.html");

    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|tag| tag.to_string()).collect()
    }

    #[test]
    fn the_packed_page_carries_the_design_tokens_and_the_words() {
        let page = super::index(TEMPLATE);
        assert!(
            !page.contains(super::TOKENS),
            "the tokens are not filled in"
        );
        assert!(!page.contains(super::WORDS), "the words are not filled in");
        for palette in [&design::LIGHT, &design::DARK] {
            let background = format!("--background: {};", design::css(palette.background));
            assert!(
                page.contains(&background),
                "{background} is not on the page"
            );
        }
        assert!(page.contains(super::KOREAN.loading));
        assert!(page.contains(super::ENGLISH.reload));
    }

    #[test]
    fn the_page_speaks_korean_to_a_korean_browser_and_english_otherwise() {
        assert_eq!(
            super::words_for(&tags(&["ko-KR", "en"])).loading,
            super::KOREAN.loading
        );
        assert_eq!(
            super::words_for(&tags(&["en-US", "ko"])).loading,
            super::ENGLISH.loading
        );
        assert_eq!(
            super::words_for(&tags(&["fr"])).loading,
            super::ENGLISH.loading
        );
        assert_eq!(super::words_for(&[]).loading, super::ENGLISH.loading);
    }

    #[test]
    fn a_stop_says_what_stopped_it_and_how_to_start_again() {
        assert_eq!(
            super::stop_note(&tags(&["ko"]), "boom"),
            "페이지가 멈추었습니다: boom\n새로 고침하면 다시 시작합니다."
        );
    }
}
