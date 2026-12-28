//! What a sentence of the app's says to a reader: in a language the app brings, in one only a network has, and read back
//! from the disk.

use design::sentence::{Line, Pack, Put, Written};

use crate::kit::{Given, said_with};
use crate::{Phrase, Tongue, forget, put};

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
    put("pl", polish, lines).unwrap();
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
    put("pl", polish, [says(SETTINGS, "Ustawienia")]).unwrap();
    assert_ne!(speaks(), before, "what was drawn is drawn again");
    assert_eq!(said(Phrase::of(SETTINGS)), "Ustawienia");
    forget();
    assert_eq!(speaks(), Tongue::brought("ko"));
}
