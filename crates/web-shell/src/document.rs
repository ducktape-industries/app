//! The page document's own words and look, for the time no shell draws: the loading's name and a stop's frame in each
//! language the shell speaks, the design tokens as the page's CSS and the picture a pasted link to the page shows, filled into
//! `www/index.html` as it is packed; and the policy an artifact is served under, filled into its worker and packed as a file of its own.

pub struct Words {
    pub loading: &'static str,
    pub stopped: &'static str,
    pub reload: &'static str,
    pub kept: &'static str,
    pub unread: &'static str,
    pub again: &'static str,
    pub held: &'static str,
    pub outdated: &'static str,
    pub full: &'static str,
}

pub const ENGLISH: Words = Words {
    loading: "Loading Ducktape",
    stopped: "The page stopped:",
    reload: "Reload to start again.",
    kept: "What you keep here is still here, your key included.",
    unread: "This browser could not read it just now, so Ducktape did not open.",
    again: "Reload",
    held: "Ducktape is updating. Close its other tabs to go on.",
    outdated: "A newer Ducktape is open in another tab. Reload this one to go on.",
    full: "This browser has no storage left for Ducktape.",
};

pub const KOREAN: Words = Words {
    loading: "Ducktape를 불러오는 중",
    stopped: "페이지가 멈추었습니다:",
    reload: "새로 고침하면 다시 시작합니다.",
    kept: "저장된 내용과 키는 그대로 있습니다.",
    unread: "이 브라우저가 지금 그 내용을 읽지 못해 Ducktape를 열지 않았습니다.",
    again: "새로 고침",
    held: "Ducktape를 업데이트하고 있습니다. 열려 있는 다른 Ducktape 탭을 닫으면 이어집니다.",
    outdated: "다른 탭에 더 새로운 Ducktape가 열려 있습니다. 이 탭을 새로 고치면 이어집니다.",
    full: "이 브라우저에 Ducktape가 쓸 저장 공간이 남아 있지 않습니다.",
};

const TOKENS: &str = "/* tokens */";
const WORDS: &str = "/* words */";
const CARD_PICTURE: &str = "/* card picture */";
const POLICY: &str = "/* policy */";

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

fn index(template: &str) -> String {
    template
        .replacen(TOKENS, &tokens(), 1)
        .replacen(WORDS, &words(), 1)
        .replacen(CARD_PICTURE, publisher::CARD_PICTURE, 1)
}

/// A file of the packed page that is written rather than copied, by its path in the page.
pub fn packed(path: &str) -> Option<String> {
    match path {
        "index.html" => Some(index(include_str!("../www/index.html"))),
        "artifact/sw.js" => Some(worker(include_str!("../www/artifact/sw.js"))),
        "artifact/policy" => Some(ducktape_artifact_fence::origin_policy()),
        _ => None,
    }
}

fn worker(template: &str) -> String {
    template.replacen(POLICY, &ducktape_artifact_fence::origin_policy(), 1)
}

fn tokens() -> String {
    let sizes = [
        ("mono", design::type_scale::MONO),
        ("body", design::type_scale::BODY),
        ("title", design::type_scale::touch::BIG_TITLE),
        ("text", design::type_scale::touch::BODY),
        ("note", design::type_scale::touch::SECONDARY),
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
        ("foreground", palette.foreground),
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
    fn tags(list: &[&str]) -> Vec<String> {
        list.iter().map(|tag| tag.to_string()).collect()
    }

    #[test]
    fn the_packed_page_carries_the_design_tokens_and_the_words() {
        let page = super::packed("index.html").unwrap();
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
    fn a_pasted_link_to_the_page_shows_the_publishers_picture() {
        let page = super::packed("index.html").unwrap();
        let picture = format!(
            "<meta property=\"og:image\" content=\"{}\" />",
            publisher::CARD_PICTURE
        );
        assert!(page.contains(&picture), "{picture} is not on the page");
        assert!(publisher::CARD_PICTURE.starts_with("https://"));
    }

    #[test]
    fn an_artifacts_worker_and_the_node_send_one_policy() {
        let policy = super::packed("artifact/policy").unwrap();
        let worker = super::packed("artifact/sw.js").unwrap();
        assert!(worker.contains(&format!("const POLICY = \"{policy}\";")));
        assert!(!worker.contains(super::POLICY));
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
