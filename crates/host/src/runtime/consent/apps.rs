//! What a card calls an app: the name its view gives itself, as the rail does. That is the view's own word, so its id
//! stands beside it, but for a plain name that is known to be no other app's here.
use super::words::clip;
use crate::locale::{InEach, Phrase, Words};
use crate::runtime::name_as_read;

/// What the view of an app calls it, as far as this device has read that view.
pub enum Itself {
    Unread,
    Nothing,
    Named(Phrase),
}

/// What a card calls `program`, by what the view of each app calls `itself`, among those `listed` on its network. One
/// whose view names nothing goes by its id.
pub fn called(program: &str, listed: &[String], itself: impl Fn(&str) -> Itself) -> InEach<Words> {
    let Itself::Named(own) = itself(program) else {
        return InEach::made(|_| Words::as_is(program.to_owned()));
    };
    let others = listed.iter().filter(|other| *other != program);
    let others: Vec<(&String, Itself)> = others.map(|other| (other, itself(other))).collect();
    let every_view_is_read = !others
        .iter()
        .any(|(_, itself)| matches!(itself, Itself::Unread));
    let taken: Vec<String> = others
        .iter()
        .flat_map(|(other, itself)| {
            let names = match itself {
                Itself::Named(name) => name.in_any_language(),
                Itself::Unread | Itself::Nothing => Vec::new(),
            };
            let names = names.into_iter().map(|name| as_seen(&name));
            names.chain([as_seen(other), as_seen(&name_as_read(other))])
        })
        .collect();
    InEach::made(|t| {
        let said = clip(&own.said(t));
        if said.trim().is_empty() {
            return Words::as_is(program.to_owned());
        }
        let is_known_to_be_its_own =
            every_view_is_read && is_plain(&said) && !taken.contains(&as_seen(&said));
        match is_known_to_be_its_own {
            true => Words::as_is(said),
            // Round brackets are the card's own here: those in the name are written square.
            false => {
                let said = said.replace(['(', '（'], "[").replace([')', '）'], "]");
                Words::as_is(format!("{said} ({program})"))
            }
        }
    })
}

/// Hangul as it is typed, a syllable a letter.
const SYLLABLES: std::ops::RangeInclusive<char> = '\u{ac00}'..='\u{d7a3}';

/// Letters and digits of the languages the app speaks, a space between two words. Many others are drawn just like one of
/// these, and a mark or a gap can make a name read as two.
fn is_plain(name: &str) -> bool {
    let is_known = |letter: char| letter.is_ascii_alphanumeric() || SYLLABLES.contains(&letter);
    let is_a_word = |word: &str| !word.is_empty() && word.chars().all(is_known);
    name.split(' ').all(is_a_word)
}

/// A name with nothing left that an eye passes over: no space, no mark, no capital, one letter for those drawn alike.
fn as_seen(name: &str) -> String {
    let letters = name.chars().filter(|letter| letter.is_alphanumeric());
    let one_for_alike = |letter: char| match letter {
        '0' => 'o',
        '1' | 'i' => 'l',
        other => other,
    };
    (letters.flat_map(char::to_lowercase))
        .map(one_for_alike)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::locale::Tongue;
    use ducktape_locale::InPack;

    const LISTED: [&str; 4] = [
        "ducktape-industries/updates",
        "ducktape-industries/chat",
        "somebody/new-chat",
        "valset",
    ];

    fn network(program: &str, somebodys: &str) -> Itself {
        let in_korean = InPack {
            chain: String::new(),
            of: String::new(),
            name: String::new(),
            lines: vec![("ko".to_owned(), "소프트웨어".to_owned())],
        };
        match program {
            "ducktape-industries/updates" => {
                Itself::Named(Phrase::shown("Software", Some(in_korean)))
            }
            "ducktape-industries/chat" => Itself::Named(Phrase::as_is("Chat")),
            "somebody/new-chat" => Itself::Named(Phrase::as_is(somebodys.to_owned())),
            _ => Itself::Nothing,
        }
    }

    fn said_among(itself: impl Fn(&str) -> Itself) -> String {
        let called = called("somebody/new-chat", &LISTED.map(str::to_owned), itself);
        called.said(Tongue::ENGLISH).to_string()
    }

    /// What the card calls somebody's app that names itself `itself`.
    fn new_chat(itself: &str) -> String {
        said_among(|program| network(program, itself))
    }

    #[test]
    fn an_app_goes_by_the_name_its_view_gives_itself() {
        assert_eq!(new_chat("Kanban"), "Kanban");
        assert_eq!(new_chat("칸반 보드"), "칸반 보드");
    }

    #[test]
    fn one_whose_name_could_be_taken_for_another_apps_has_its_id_beside_it() {
        let names = [
            "Software",
            "software.",
            "S0ftware",
            "Sоftware",
            "Valset",
            "소프트웨어",
            "ducktape-industries/updates",
            "ducktape industries updates",
            "Kanban  board",
        ];
        for name in names {
            let with_its_id = format!("{name} (somebody/new-chat)");
            assert_eq!(new_chat(name), with_its_id);
        }
    }

    #[test]
    fn a_name_that_brings_an_id_along_shows_it_apart_from_the_real_one() {
        let with_its_id = "Software [ducktape-industries/updates] (somebody/new-chat)";
        assert_eq!(
            new_chat("Software (ducktape-industries/updates)"),
            with_its_id
        );
    }

    #[test]
    fn no_name_stands_alone_until_every_view_was_read() {
        let one_is_unread = |program: &str| match program {
            "ducktape-industries/chat" => Itself::Unread,
            _ => network(program, "Kanban"),
        };
        assert_eq!(said_among(one_is_unread), "Kanban (somebody/new-chat)");
    }

    #[test]
    fn one_that_names_itself_nothing_goes_by_its_id() {
        for name in ["", " \u{202e}"] {
            assert_eq!(new_chat(name), "somebody/new-chat");
        }
    }
}
