//! The page document's own words and look, for the time no shell draws: its steps to the shell and a stop's frame in each
//! language the shell speaks, the design tokens as the page's CSS and the picture a pasted link to the page shows, filled into
//! `www/index.html` as it is packed; and the policy an artifact is served under, filled into its worker and packed as a file of its own.

use ducktape_locale::{BRINGS, Tongue};

const TOKENS: &str = "/* tokens */";
const WORDS: &str = "/* words */";
const CARD_PICTURE: &str = "/* card picture */";
const POLICY: &str = "/* policy */";

/// What the page says once it stopped, to a reader of `languages`.
pub fn stop_note(languages: &[String], said: &str) -> String {
    let t = Tongue::among(languages);
    format!(
        "{} {said}\n{}",
        say!(t, page_stopped),
        say!(t, reload_to_start_again)
    )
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
        #[cfg(not(target_family = "wasm"))]
        "sentences.json" => Some(sentences()),
        _ => None,
    }
}

/// Each sentence of the app a network may word, in English, by its crate and its name: what a language is written from.
#[cfg(not(target_family = "wasm"))]
fn sentences() -> String {
    use std::collections::BTreeMap;

    let crates = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    let open = ducktape_locale::OPEN_IN.map(|of| {
        let folder = match of.strip_prefix("ducktape-") {
            Some("app") => crates.join(".."),
            named => crates.join(named.unwrap_or(of)),
        };
        let said = std::fs::read_to_string(folder.join("pack/en.json"));
        let said = said.expect("a pack of the app's reads");
        let said: BTreeMap<String, BTreeMap<String, String>> =
            serde_json::from_str(&said).expect("a pack is JSON");
        (of, said["a_network_may_word"].clone())
    });
    let open: BTreeMap<_, _> = open.into();
    serde_json::to_string_pretty(&open).expect("sentences write as JSON")
}

fn worker(template: &str) -> String {
    template.replacen(POLICY, &ducktape_artifact_fence::origin_policy(), 1)
}

fn tokens() -> String {
    let fonts = design::type_scale::browser_css();
    let sizes = [
        ("gap", design::spacing::SM),
        ("inset", design::spacing::LG),
        ("circle", design::spacing::BLOCK),
        ("ring", design::spacing::XL),
        ("ring-width", design::focus_mark::CONTROL_RING),
        ("pill", design::radius::PILL),
    ]
    .map(|(name, pixels)| format!("--{name}: {pixels}px;"))
    .join(" ");
    format!(
        "{fonts}:root {{ {sizes} {} }}\n      @media (prefers-color-scheme: dark) {{ :root {{ {} }} }}",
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

/// The words the page's script picks a language of. `{percent}` and `{size}` stay as they are for it to fill in.
fn words() -> String {
    let (percent, size) = ("{percent}", "{size}");
    let said = |tag: &str| {
        let t = Tongue::brought(tag);
        let said = serde_json::json!({
            "starting": say!(t, starting_ducktape),
            "downloading": say!(t, downloading_ducktape),
            "of": say!(t, percent_of_size_here, percent, size),
            "stopped": say!(t, page_stopped),
            "reload": say!(t, reload_to_start_again),
        });
        (tag.to_owned(), said)
    };
    let each: serde_json::Map<_, _> = BRINGS.map(said).into_iter().collect();
    serde_json::Value::Object(each).to_string()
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
        let (pointer, touch) = page.split_once("@media(pointer:coarse)").unwrap();
        assert!(pointer.contains("--type-body:13px/"));
        assert!(touch.contains("--type-body:15px/21px;"));
        assert!(page.contains("font: var(--type-body) system-ui"));
        assert!(page.contains("font: 600 var(--type-heading) system-ui"));
        assert!(page.contains("font: var(--type-secondary) ui-monospace"));
        for palette in [&design::LIGHT, &design::DARK] {
            let background = format!("--background: {};", design::css(palette.background));
            assert!(
                page.contains(&background),
                "{background} is not on the page"
            );
        }
        assert!(page.contains(r#""downloading":"Ducktape를 내려받는 중""#));
        assert!(page.contains(r#""of":"{percent}% of {size} MB""#));
        assert!(page.contains(r#""reload":"Reload to start again.""#));
    }

    #[test]
    fn a_translator_reads_each_sentence_a_network_may_word_and_no_other() {
        let sentences = super::packed("sentences.json").unwrap();
        let sentences: serde_json::Value = serde_json::from_str(&sentences).unwrap();
        for of in ducktape_locale::OPEN_IN {
            assert_ne!(sentences[of].as_object().map(|said| said.len()), Some(0));
        }
        assert_eq!(sentences["ducktape-app"]["this_language"], "English");
        assert!(sentences["ducktape-app"].get("approve").is_none());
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
    fn a_stop_says_what_stopped_it_and_how_to_start_again() {
        assert_eq!(
            super::stop_note(&tags(&["ko"]), "boom"),
            "페이지가 중단됐습니다: boom\n새로 고침하면 다시 시작합니다."
        );
    }
}
