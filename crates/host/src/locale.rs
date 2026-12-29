//! The reader's languages, most wanted first: the one chosen in Settings, else the OS's, and in a page
//! the browser's. Views hear them as `Event::Locale`, and the shell says its own words in the one of
//! them it speaks (`ducktape_locale::Tongue::among`).

pub use ducktape_locale::{BRINGS, InEach, Phrase, Spoken, Text, Tongue, Words};
#[cfg(feature = "ui")]
pub use ducktape_locale::{Languages, languages};
#[cfg(feature = "ui")]
use ducktape_locale::{Put, Says, Written};
#[cfg(feature = "ui")]
use view_wire::methods::NetworkSaid;

pub fn of_reader(chosen: Option<&str>) -> Vec<String> {
    match chosen {
        Some(tag) => vec![tag.to_owned()],
        None => sys_locale::get_locales().collect(),
    }
}

/// The language a derived slice speaks, derived again once the reader chooses another.
#[cfg(feature = "ui")]
pub fn read(reads: &crate::session::Reads) -> Tongue {
    let languages = reads.global::<Languages>();
    Tongue::among(languages.map_or(&[][..], |languages| languages.0.as_slice()))
}

fn told() -> &'static tokio::sync::watch::Sender<Vec<String>> {
    static TOLD: std::sync::OnceLock<tokio::sync::watch::Sender<Vec<String>>> =
        std::sync::OnceLock::new();
    TOLD.get_or_init(tokio::sync::watch::Sender::default)
}

/// The languages from here on, for what runs with no window to read them in.
pub fn follow() -> tokio::sync::watch::Receiver<Vec<String>> {
    told().subscribe()
}

#[cfg(feature = "ui")]
pub fn choose(chosen: Option<&str>, cx: &mut gpui_kit::App) {
    let languages = of_reader(chosen);
    told().send_replace(languages.clone());
    crate::fonts::draw_for(&languages);
    speak(Languages(languages), cx);
}

/// The app speaks with what these networks say in one language ([`ducktape_locale::put`]), or with its own words alone.
#[cfg(feature = "ui")]
pub(crate) fn networks_say(in_front: &str, said: &[(&str, &NetworkSaid)], cx: &mut gpui_kit::App) {
    match said.first() {
        Some((_, first)) => {
            for error in ducktape_locale::put(&first.language, in_front, said.iter().map(put)) {
                tracing::warn!(target: "ducktape::app", %error, "a network's numbers do not read");
            }
        }
        None => ducktape_locale::forget(),
    }
    if let Some(languages) = cx.try_global::<Languages>().cloned() {
        speak(languages, cx);
    }
}

/// One network's words as the app takes them. No digit follows the last character there is, so numbers with no zero do not
/// read.
#[cfg(feature = "ui")]
fn put<'a>(
    (chain, said): &(&str, &'a NetworkSaid),
) -> Says<'a, impl Iterator<Item = Put> + use<'a>> {
    let NetworkSaid { numbers, lines, .. } = *said;
    let written = Written {
        plurals: &numbers.plurals,
        between: &numbers.between,
        zero: numbers.zero.chars().next().unwrap_or(char::MAX),
        last: numbers.last,
        others: numbers.others,
        least: numbers.least,
    };
    let lines = lines.iter().map(|line| Put {
        of: line.of.clone(),
        name: line.name.clone(),
        english: line.english.clone(),
        line: line.line.clone(),
    });
    Says {
        chain: (*chain).to_owned(),
        written,
        lines,
    }
}

#[cfg(feature = "ui")]
fn speak(languages: Languages, cx: &mut gpui_kit::App) {
    cx.set_global(languages);
    crate::contract::os().speaks(Tongue::of(cx));
    #[expect(
        clippy::disallowed_methods,
        reason = "every drawing reads the language"
    )]
    cx.refresh_windows();
}

/// What the windows last named with words of no Korean, save the words `as_is` in any language.
#[cfg(all(feature = "door", any(test, feature = "test-support")))]
pub fn left_in_english(as_is: &[&str], cx: &gpui_kit::App) -> Vec<String> {
    let korean = |said: &str| said.chars().any(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c));
    let words = |said: &str| {
        said.split(|c: char| !c.is_ascii_alphabetic())
            .any(|word| word.len() > 1 && !as_is.contains(&word))
    };
    let named = crate::ax::natives::drawn(cx)
        .into_iter()
        .filter_map(|drawn| Some(drawn.borrow().native.label.as_ref()?.to_string()));
    let left: std::collections::BTreeSet<String> =
        named.filter(|said| !korean(said) && words(said)).collect();
    left.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use gpui_kit::AppContext as _;
    use view_wire::methods::{NetworkLine, NetworkSaid, NumbersWritten};

    #[test]
    fn a_chosen_language_is_the_readers_only_one() {
        assert_eq!(super::of_reader(Some("ko")), vec!["ko".to_owned()]);
    }

    #[gpui_kit::test]
    fn the_shell_speaks_korean_once_korean_is_chosen_and_english_otherwise(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let spoken = |cx: &mut gpui_kit::TestAppContext| {
            cx.update(|cx| say!(super::Tongue::of(cx), it_stopped_answering))
        };
        assert_eq!(spoken(cx), "it stopped answering");
        cx.update(|cx| super::choose(Some("ko-KR"), cx));
        assert_eq!(spoken(cx), "응답이 멈췄습니다");
        cx.update(|cx| super::choose(Some("fr"), cx));
        assert_eq!(spoken(cx), "it stopped answering");
    }

    #[gpui_kit::test]
    fn the_networks_speak_without_one_whose_numbers_do_not_read_and_word_no_closed_sentence(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let says = |zero: &str, line: &str| NetworkSaid {
            language: "eo".into(),
            numbers: NumbersWritten {
                plurals: String::new(),
                between: ".".into(),
                zero: zero.into(),
                last: 3,
                others: 3,
                least: 1,
            },
            lines: vec![NetworkLine {
                of: "ducktape-host".into(),
                name: "it_stopped_answering".into(),
                english: "it stopped answering".into(),
                line: line.into(),
            }],
        };
        let (unread, read) = (says("", "ne"), says("0", "ne plu respondas"));
        cx.update(|cx| {
            super::choose(Some("eo"), cx);
            super::networks_say("", &[("one#1", &unread), ("two#2", &read)], cx);
            let t = super::Tongue::of(cx);
            let name = say!(t, it_stopped_answering);
            assert_eq!(name, "ne plu respondas");
            let asked = say!(t, forget_name, name);
            assert_eq!(asked, "Forget it stopped answering?");
            super::networks_say("", &[], cx);
        });
    }

    #[gpui_kit::test]
    fn a_derived_slice_speaks_again_once_a_language_is_chosen(cx: &mut gpui_kit::TestAppContext) {
        let slice = cx.new(|cx| crate::session::Derived::new(super::read, cx));
        let tongue = |cx: &mut gpui_kit::TestAppContext| cx.read(|cx| *slice.read(cx).get());
        assert_eq!(tongue(cx), super::Tongue::ENGLISH);
        cx.update(|cx| super::choose(Some("ko"), cx));
        assert_eq!(tongue(cx), super::Tongue::brought("ko"));
    }
}
