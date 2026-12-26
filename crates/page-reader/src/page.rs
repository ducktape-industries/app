//! What an HTML page says of itself in its Open Graph tags, read as text by the charset its server
//! or the page itself names.
use encoding_rs::{Encoding, UTF_8};
use html5gum::{DefaultEmitter, StartTag, Token, Tokenizer};

use crate::web::Fetched;

pub(crate) const ACCEPT: &str = "text/html,application/xhtml+xml";

const CHARACTERS_KEPT: usize = 200;
const CHARSET_NAMED_WITHIN: usize = 1024;

pub(crate) struct Tags {
    pub(crate) title: String,
    pub(crate) description: Option<String>,
    pub(crate) picture: Option<String>,
}

pub(crate) fn tags(page: &Fetched) -> Option<Tags> {
    let media_type = page.content_type.split(';').next()?.trim();
    let is_a_page = ACCEPT
        .split(',')
        .any(|page| page.eq_ignore_ascii_case(media_type));
    if !is_a_page {
        return None;
    }
    let (html, _, _) = charset(page).decode(&page.body);
    let metas = metas(&html);
    let said = |property: &str| {
        let mut named = metas.iter().filter(|(name, _)| name == property);
        named.find_map(|(_, content)| words(content))
    };
    Some(Tags {
        title: said("og:title")?,
        description: said("og:description"),
        picture: metas
            .iter()
            .find(|(name, content)| name == "og:image" && !content.trim().is_empty())
            .map(|(_, content)| content.trim().to_owned()),
    })
}

fn charset(page: &Fetched) -> &'static Encoding {
    let named = |text: &str| {
        let lowered = text.to_ascii_lowercase();
        let (_, after) = lowered.split_once("charset=")?;
        let label = after.trim_start_matches(['"', '\'']);
        let label = label.split(['"', '\'', ';', ' ', '>', '/']).next()?;
        Encoding::for_label(label.as_bytes())
    };
    let prescanned = &page.body[..page.body.len().min(CHARSET_NAMED_WITHIN)];
    named(&page.content_type)
        .or_else(|| named(&String::from_utf8_lossy(prescanned)))
        .unwrap_or(UTF_8)
}

fn metas(html: &str) -> Vec<(String, String)> {
    let mut emitter = DefaultEmitter::default();
    emitter.naively_switch_states(true);
    let tokens = Tokenizer::new_with_emitter(html, emitter);
    tokens
        .filter_map(|token| match token {
            Ok(Token::StartTag(tag)) if tag.name == b"meta" => meta(&tag),
            _ => None,
        })
        .collect()
}

fn meta(tag: &StartTag<()>) -> Option<(String, String)> {
    let attribute = |name: &[u8]| {
        let value = tag.attributes.get(name)?;
        Some(String::from_utf8_lossy(value).into_owned())
    };
    let name = attribute(b"property").or_else(|| attribute(b"name"))?;
    Some((name.trim().to_ascii_lowercase(), attribute(b"content")?))
}

fn words(text: &str) -> Option<String> {
    let shown = |c: &char| !c.is_control();
    let spaced: Vec<String> = (text.split_whitespace())
        .map(|word| word.chars().filter(shown).collect())
        .collect();
    let line = spaced.join(" ");
    let cut = line.char_indices().nth(CHARACTERS_KEPT).map(|(at, _)| at);
    let line = match cut {
        Some(at) => format!("{}…", line[..at].trim_end()),
        None => line,
    };
    (!line.is_empty()).then_some(line)
}
