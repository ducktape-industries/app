//! What a sentence of the app's says to a reader: in a language the app brings, in one only a network has, and read back
//! from the disk.

use design::sentence::{Line, Pack, Put, Written};

use crate::kit::{Given, Shown, Value, said_with};
use crate::{InPack, Phrase, Tongue, Words, forget, put};

const ENGLISH: Written<'static> = Written {
    plurals: "one: i = 1 and v = 0",
    between: ",",
    zero: '0',
    last: 3,
    others: 3,
    least: 1,
};
const KOREAN: Written<'static> = Written {
    plurals: "",
    ..ENGLISH
};
const APP: Pack = Pack {
    of: "app",
    languages: &[("en", ENGLISH), ("ko", KOREAN)],
    manifest: &[],
};

const fn line(name: &'static str, lines: &'static [&'static str], is_open: bool) -> Line {
    Line {
        pack: &APP,
        name,
        lines,
        is_open,
    }
}

const SETTINGS: Line = line("settings", &["Settings", "설정"], true);
const LEAVE: Line = line("leave", &["Leave", "나가기"], false);
const REMOVE: Line = line(
    "remove",
    &["Remove {name}?", "{name}을(를) 삭제할까요?"],
    false,
);
const REFUSED: Line = line(
    "refused",
    &[
        "The network refused: {why}",
        "네트워크가 거절했습니다: {why}",
    ],
    true,
);
const DAYS: Line = line(
    "days",
    &["{n, plural, one {# day} other {# days}}", "{n}일"],
    true,
);

fn days(n: u64) -> Phrase {
    said_with(DAYS, &[("n", Given::Number(n))])
}

fn refused(why: Phrase) -> Phrase {
    said_with(REFUSED, &[("why", Given::Shown(&&why))])
}

fn remove(name: &dyn Shown) -> Phrase {
    said_with(REMOVE, &[("name", Given::Shown(name))])
}

fn shown(of: &str, english: &'static str, lines: &[(&str, &str)]) -> Phrase {
    let pack = InPack {
        of: of.to_owned(),
        name: english.to_lowercase(),
        lines: (lines.iter())
            .map(|(tag, line)| ((*tag).to_owned(), (*line).to_owned()))
            .collect(),
    };
    Phrase::shown(english, Some(pack))
}

#[test]
fn a_reader_hears_the_first_of_their_languages_the_app_brings_as_a_view_picks_it() {
    let readers: [&[&str]; 8] = [
        &[],
        &["fr"],
        &["fr-FR", "ko-KR", "en"],
        &["en_US", "ko"],
        &["KO"],
        &["ko-Kore-KR", "en-GB"],
        &["", "ko"],
        &["kok", "en", "ko"],
    ];
    for wanted in readers {
        let tags: Vec<String> = wanted.iter().map(|tag| (*tag).to_owned()).collect();
        let view = view_wire::locale::pick(&tags, "en", &["ko"]);
        assert_eq!(Tongue::among(wanted).language(), view, "{wanted:?}");
    }
}

#[test]
fn a_sentence_inside_another_is_said_to_the_same_reader() {
    let said = refused(days(2));
    assert_eq!(said.english(), "The network refused: 2 days");
    let korean = said.said(Tongue::brought("ko"));
    assert_eq!(korean, "네트워크가 거절했습니다: 2일");
    let theirs = refused(Phrase::as_is("no room"));
    let korean = theirs.said(Tongue::brought("ko"));
    assert_eq!(korean, "네트워크가 거절했습니다: no room");
    assert_ne!(said, theirs);
}

#[test]
fn a_sentence_read_back_from_the_disk_says_what_it_said_in_each_language() {
    let kept = serde_json::to_string(&refused(days(1))).unwrap();
    let back: Phrase = serde_json::from_str(&kept).unwrap();
    let korean = back.said(Tongue::brought("ko"));
    assert_eq!(korean, "네트워크가 거절했습니다: 1일");
    assert_eq!(back.english(), "The network refused: 1 day");
    let as_an_older_app_kept_it = r#"{"en":"","ko":""}"#;
    let back: Phrase = serde_json::from_str(as_an_older_app_kept_it).unwrap();
    assert!(back.is_empty());
}

#[test]
fn a_text_of_a_manifest_is_said_as_its_view_brings_it_and_in_english_where_it_does_not() {
    let korean = Tongue::brought("ko");
    let chat = shown("chat", "Chat", &[("en", "Chat"), ("ko-KR", "채팅")]);
    assert_eq!(chat.said(korean), "채팅");
    assert_eq!(chat.english(), "Chat");
    assert_eq!(chat.translated(Tongue::ENGLISH), None);
    let town = shown("town", "Town", &[("en", "Town")]);
    assert_eq!(town.said(korean), "Town");
    assert_eq!(town.translated(korean), None);
    assert_eq!(Phrase::shown("Forge", None).said(korean), "Forge");
}

#[test]
fn what_several_views_show_with_one_english_reads_as_the_first_that_has_it_in_the_readers_language()
{
    let korean = Tongue::brought("ko");
    let english_alone = shown("one", "Monitor", &[("en", "Monitor")]);
    let korean_too = |of, korean| shown(of, "Monitor", &[("en", "Monitor"), ("ko", korean)]);
    let monitor = Phrase::alike([
        english_alone.clone(),
        korean_too("two", "모니터링"),
        korean_too("three", "감시"),
    ]);
    assert_eq!(monitor.said(korean), "모니터링");
    assert_eq!(monitor.english(), "Monitor");
    assert_eq!(Phrase::alike([english_alone]).said(korean), "Monitor");
    let own = Phrase::alike([Phrase::of(SETTINGS), Phrase::as_is("Settings")]);
    assert_eq!(own.said(korean), "설정");
}

#[test]
fn a_network_says_the_open_sentences_that_fit_in_a_language_the_app_does_not_bring() {
    let says = |line: Line, says: &str| Put {
        of: line.pack.of.to_owned(),
        name: line.name.to_owned(),
        english: line.english().to_owned(),
        line: says.to_owned(),
    };
    let languages = ["pl-PL", "ko-KR", "en"].map(str::to_owned);
    let speaks = || Tongue::among(&languages);
    assert_eq!(Tongue::wanted(&languages), ["pl-PL"]);
    assert_eq!(speaks(), Tongue::brought("ko"));
    let polish = Written {
        plurals: "one: i = 1 and v = 0",
        between: "\u{a0}",
        least: 2,
        ..ENGLISH
    };
    let elsewhere = Put {
        english: "Preferences".to_owned(),
        ..says(SETTINGS, "Preferencje")
    };
    let lines = [
        says(DAYS, "{n, plural, one {# dzień} other {# dni}}"),
        says(REFUSED, "Sieć odmówiła"),
        says(LEAVE, "Zostań"),
        elsewhere,
    ];
    let says_alone = |lines: Vec<Put>| assert!(put("pl", [(polish, lines)]).is_empty());
    says_alone(lines.into());
    let said = |phrase: Phrase| phrase.said(speaks()).to_string();
    assert_eq!(said(days(2)), "2 dni");
    let refused = said(refused(days(1)));
    let without_its_why = "The network refused: 1 dzień";
    assert_eq!(refused, without_its_why, "the line left out the reason");
    let closed = "whoever words this button has a person press it for another";
    assert_eq!(said(Phrase::of(LEAVE)), "Leave", "{closed}");
    let asked = days(2).said(speaks().asking());
    assert_eq!(asked, "2 days", "a question holds no word of the network's");
    assert_eq!(said(Phrase::of(SETTINGS)), "Settings");
    assert_eq!(Tongue::among(["ko"]), Tongue::brought("ko"));
    let before = speaks();
    says_alone(vec![says(SETTINGS, "Ustawienia")]);
    assert_ne!(speaks(), before, "what was drawn is drawn again");
    assert_eq!(said(Phrase::of(SETTINGS)), "Ustawienia");
    let chat = || shown("chat", "Chat", &[("en", "Chat"), ("ko", "채팅")]);
    let named = |of: &str, line: &str| Put {
        of: of.to_owned(),
        name: "chat".to_owned(),
        english: "Chat".to_owned(),
        line: line.to_owned(),
    };
    let without_a_zero = Written {
        zero: char::MAX,
        ..polish
    };
    let networks = [
        (without_a_zero, vec![named("chat", "Gadka")]),
        (
            polish,
            vec![named("chat", "Czat"), says(REMOVE, "Usuń {name}")],
        ),
        (
            ENGLISH,
            vec![named("chat", "Rozmowa"), named("pages", "Strony")],
        ),
    ];
    assert_eq!(put("pl", networks).len(), 1, "one's numbers do not read");
    assert_eq!(said(chat()), "Czat", "the first network's that reads");
    assert_eq!(said(shown("town", "Chat", &[])), "Chat", "another view's");
    assert_eq!(said(remove(&&chat())), "Remove Chat?", "{closed}");
    let called = chat().said(speaks());
    let both = Words::joined([called.clone(), Words::as_is("7")], " ");
    assert_eq!((&*called, &*both), ("Czat", "Czat 7"));
    let given = Value::of(&called).given();
    assert_eq!(said(remove(&given)), "Remove Chat?", "{closed}");
    let given = Value::of(&&both).given();
    assert_eq!(said(remove(&given)), "Remove Chat 7?", "{closed}");
    let why = said_with(REFUSED, &[("why", Given::Shown(&given))]);
    assert_eq!(said(why.clone()), "The network refused: Czat 7");
    let deeper = said(remove(&&why));
    assert_eq!(deeper, "Remove The network refused: Chat 7?", "{closed}");
    forget();
    assert_eq!(speaks(), Tongue::brought("ko"));
    assert_eq!(said(chat()), "채팅");
}
