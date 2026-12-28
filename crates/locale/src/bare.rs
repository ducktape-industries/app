//! What no type here holds, read out of the sources: gpui's own calls draw and name an element with any `&str`,
//! `as_is` and `io::Error::other` take any text, and a page's script answers Rust with any string. None gives a
//! sentence in one language, and an error's own words are never the whole of what a reader gets. Nor do words hold
//! `··`: the app's face has no room beside that dot, so several are drawn as one bar. Every sentence stands in a pack,
//! in each language the app brings, and is said by code that ships. A network words only those that stand under
//! `a_network_may_word` in `pack/en.json`: none that allows, deletes, leaves, stops, installs or signs, or says who or
//! what asks for it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The screens still written in place in English and Korean ([`crate::Tongue::says`]), each until it leaves the app.
const IN_PLACE: [&str; 2] = ["src/shell/help.rs", "src/shell/layers/chrome/menus.rs"];

/// What draws a dialog, a sheet or a bar that waits for an answer.
const ASKS: [&str; 5] = [
    "Role::Dialog",
    "Role::AlertDialog",
    "sheet::title(",
    "t: Tongue,\n) -> Sheet {",
    "asks.borrow_mut().answer(",
];
/// What says a yes in the app's own words alone: a [`crate::Tongue::asking`], or a card said in each language the app
/// brings.
const IN_ITS_OWN_WORDS: [&str; 2] = [".asking()", "consent::card("];
/// The dialogs and sheets that ask for no yes: a menu, a list, a page, an address to type.
const ASKS_FOR_NO_YES: [&str; 7] = [
    "crates/host/src/render/accessibility.rs",
    "crates/phone/src/shell/networks.rs",
    "crates/phone/src/shell/sheet.rs",
    "src/shell/layers/chrome.rs",
    "src/shell/layers/chrome/bell.rs",
    "src/shell/layers/overlays/settings.rs",
    "src/shell/layers/overlays/spotlight.rs",
];

const CALLS: [&str; 5] = [
    ".child(",
    ".aria_label(",
    ".aria_description(",
    ".placeholder(",
    ".set_placeholder(",
];
const SHELLS: [&str; 5] = [
    "../../src/shell",
    "../phone/src/shell",
    "../web-shell/src",
    "../host/src/render",
    "../web/src",
];
const SPEAKERS: [&str; 14] = [
    "../../src",
    "../phone/src",
    "../web-shell/src",
    "../host/src",
    "../web/src",
    "../av/src",
    "../noded-client/src",
    "../founding/src",
    "../voice-call/src",
    "../push/src",
    "../wake/src",
    "../wake-extension/src",
    "../wake-web/src",
    "../reach/src",
];
const LIFTED: [&str; 7] = [
    "map_err(Phrase::as_is)",
    "map_err(own)",
    "map_err(words::own)",
    "as_is(error.to_string())",
    "as_is(refused.to_string())",
    "as_is(refusal.sentence)",
    "as_is(refusal.message)",
];

fn literal(argument: &str) -> Option<&str> {
    let argument = argument.trim_start();
    let argument = argument.strip_prefix("format!(").unwrap_or(argument);
    let (literal, _) = argument.trim_start().strip_prefix('"')?.split_once('"')?;
    Some(literal)
}

fn holds_words(literal: &str) -> bool {
    written(literal, |c| !c.is_alphabetic()) > 0
}

fn is_a_sentence(literal: &str) -> bool {
    written(literal, char::is_whitespace) > 1
}

fn written(literal: &str, between: fn(char) -> bool) -> usize {
    let mut inside = false;
    let text: String = literal
        .chars()
        .filter(|c| {
            inside = *c == '{' || inside && *c != '}';
            !inside
        })
        .collect();
    text.split(between)
        .filter(|word| word.chars().filter(|c| c.is_alphabetic()).count() > 1)
        .filter(|word| !word.eq_ignore_ascii_case("ducktape"))
        .count()
}

/// `source` in the parts its tests leave.
fn shipped(source: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = source;
    while let Some((before, after)) = beside_tests(rest) {
        parts.push(before);
        rest = after;
    }
    parts.push(rest);
    parts
}

/// What stands before and after the first item that is built for tests alone, a module of them or one function.
fn beside_tests(source: &str) -> Option<(&str, &str)> {
    let gates = ["#[cfg(test)]", "#[cfg(all(test,", "#[cfg(any(test,"].iter();
    let gated = gates.flat_map(|gate| source.match_indices(gate).map(|(at, _)| at));
    let at = gated
        .filter(|at| source[..*at].is_empty() || source[..*at].ends_with('\n'))
        .min()?;
    let is_above = |line: &str| {
        let above = ["#[", ")]", "//", "    "];
        above.iter().any(|starts| line.starts_with(starts))
    };
    let mut end = at;
    for line in source[at..].split_inclusive('\n') {
        end += line.len();
        if !is_above(line) {
            let line = line.trim_end();
            let opens = line.ends_with('{') || line.contains("fn ") && line.ends_with(['(', '<']);
            let closes = source[end..].find("\n}").filter(|_| opens);
            end += closes.map_or(0, |closes| closes + 2);
            break;
        }
    }
    Some((&source[..at], &source[end..]))
}

fn given<'a>(source: &'a str, call: &str, bare: fn(&str) -> bool) -> Vec<&'a str> {
    let in_part = |drawn: &'a str| {
        let calls = drawn.match_indices(call);
        calls.filter_map(move |(at, _)| literal(&drawn[at + call.len()..]))
    };
    let literals = shipped(source).into_iter().flat_map(in_part);
    literals.filter(|literal| bare(literal)).collect()
}

fn drawn_bare(source: &str) -> Vec<&str> {
    let each = CALLS
        .iter()
        .flat_map(|call| given(source, call, holds_words));
    each.collect()
}

fn escaped(source: &str) -> Vec<&str> {
    given(source, "as_is(", is_a_sentence)
}

/// What `as_is` is given that the app said itself: as a plain text it no longer tells whether a network worded it.
fn said_already(source: &str) -> Vec<&str> {
    let in_part = |part| after_each(part, "as_is(").map(argument);
    let given = shipped(source).into_iter().flat_map(in_part);
    given
        .filter(|given| given.contains("say!(") | given.contains(".said("))
        .collect()
}

fn after_each<'a>(source: &'a str, call: &'static str) -> impl Iterator<Item = &'a str> {
    let calls = source.match_indices(call);
    calls.map(move |(at, _)| &source[at + call.len()..])
}

fn argument(rest: &str) -> &str {
    let mut open = 0;
    let end = rest.find(|sign: char| {
        open += i32::from(sign == '(') - i32::from(sign == ')');
        open < 0
    });
    &rest[..end.unwrap_or(rest.len())]
}

fn refused(source: &str) -> Vec<&str> {
    given(source, "Error::other(", is_a_sentence)
}

fn lifted(source: &str) -> Vec<&str> {
    let parts = shipped(source);
    let whole = |given: &&str| parts.iter().any(|part| part.contains(*given));
    LIFTED.into_iter().filter(whole).collect()
}

fn scripted(source: &str) -> Vec<&str> {
    let code = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"));
    code.flat_map(|line| line.split(['"', '\'', '`']))
        .filter(|text| text.ends_with('.') && is_a_sentence(text))
        .collect()
}

fn run_together(source: &str) -> Vec<&str> {
    let lines = shipped(source).into_iter().flat_map(str::lines);
    let code = lines.filter(|line| !line.trim_start().starts_with("//"));
    code.filter(|line| line.contains("··")).collect()
}

fn written_in_korean(source: &str) -> Vec<&str> {
    let of_a_language = |line: &&str| line.contains("as_is(\"한국어\")");
    let lines = shipped(source).into_iter().flat_map(str::lines);
    lines
        .filter(|line| line.chars().any(|c| ('가'..='힣').contains(&c)))
        .filter(|line| !of_a_language(line))
        .collect()
}

fn here(folder: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(folder)
}

fn pack(speaker: &str, file: &str) -> Option<String> {
    std::fs::read_to_string(here(speaker).join("../pack").join(file)).ok()
}

fn sources(speaker: &str) -> Vec<(PathBuf, String)> {
    let mut read = Vec::new();
    walk(&[speaker], "rs", |path, source| {
        read.push((path.to_owned(), source));
    });
    read
}

fn found_in(roots: &[&str], kind: &str, bare: fn(&str) -> Vec<&str>) -> Vec<String> {
    let mut found = Vec::new();
    walk(roots, kind, |path, source| {
        let said = bare(&source).into_iter();
        found.extend(said.map(|said| format!("{}: {said}", path.display())));
    });
    found
}

fn walk(roots: &[&str], kind: &str, mut read: impl FnMut(&Path, String)) {
    let mut folders: Vec<_> = roots.iter().map(|root| here(root)).collect();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy();
            let plays = ["tests", "fake", "played"];
            if plays.iter().any(|part| name.contains(part)) {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            if path.extension().is_some_and(|ext| ext == kind) {
                read(&path, std::fs::read_to_string(&path).unwrap());
            }
        }
    }
}

#[test]
fn words_in_one_language_are_told_from_marks_names_and_numbers() {
    assert_eq!(drawn_bare(".child(\"Try again\")"), ["Try again"]);
    assert_eq!(
        drawn_bare(".child(\n    format!(\"{count} unread\"),\n)"),
        ["{count} unread"]
    );
    assert_eq!(drawn_bare(".aria_label(\"다시\")"), ["다시"]);
    for marked in [
        ".child(\"›\")",
        ".child(\"\\u{2726}\")",
        ".child(\"Ducktape\")",
        ".child(format!(\"{major}.{minor}\"))",
        ".child(say!(t, try_again))",
        "#[cfg(test)]\nmod tests {\n.child(\"Try again\")\n}\n",
        "#[cfg(any(test, feature = \"test-support\"))]\npub fn seat(\n    name: &str,\n) {\n.child(\"Try again\")\n}\n",
    ] {
        assert!(drawn_bare(marked).is_empty(), "{marked}");
        let after = format!("{marked}\n.child(\"Close\")");
        assert_eq!(drawn_bare(&after), ["Close"], "{marked}");
    }
}

#[test]
fn a_sentence_is_told_from_a_name_in_the_escape() {
    assert_eq!(
        escaped("Phrase::as_is(\n    \"The node did not answer.\",\n)"),
        ["The node did not answer."]
    );
    for named in [
        "Words::as_is(\"English\")",
        "Words::as_is(\"XXXX-XXXX\")",
        "Words::as_is(name)",
        "Words::as_is(format!(\"{path}: {error}\"))",
        "Words::as_is(format!(\"ducktape mobile {version}\"))",
    ] {
        assert!(escaped(named).is_empty(), "{named}");
    }
}

#[test]
fn no_shell_draws_words_in_one_language() {
    let found = found_in(&SHELLS, "rs", drawn_bare);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn no_sentence_of_the_apps_is_passed_as_no_word_of_its() {
    let found = found_in(&SPEAKERS, "rs", escaped);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn what_the_app_said_is_passed_as_no_word_of_its_nowhere() {
    let named = "Words::as_is(format!(\"{} ({at})\", name.said(t)))";
    assert_eq!(
        said_already(named),
        ["format!(\"{} ({at})\", name.said(t))"]
    );
    assert!(said_already("Words::as_is(name).said(t)").is_empty());
    let found = found_in(&SPEAKERS, "rs", said_already);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn an_error_the_app_makes_says_why_in_the_readers_language() {
    assert_eq!(
        refused("Err(Error::other(\"the browser gave no lock\"))"),
        ["the browser gave no lock"]
    );
    assert!(refused("Err(Error::other(Told(phrase!(no_lock))))").is_empty());
    let found = found_in(&SPEAKERS, "rs", refused);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn no_error_is_all_a_reader_gets() {
    assert_eq!(
        lifted("ask().map_err(Phrase::as_is)?"),
        ["map_err(Phrase::as_is)"]
    );
    let said = "phrase!(it_failed, error)";
    assert!(lifted(said).is_empty());
    let found = found_in(&SPEAKERS, "rs", lifted);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn no_words_hold_dots_that_are_drawn_as_one_bar() {
    assert_eq!(run_together("\"··· opens it.\""), ["\"··· opens it.\""]);
    assert!(run_together("/// Its `···` opens it.\n\"⋯ opens it · here.\"").is_empty());
    let found = found_in(&SPEAKERS, "rs", run_together);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn a_pages_script_answers_with_a_code_and_never_a_sentence() {
    assert_eq!(
        scripted("throw new Error(\"No worker runs. Reload the page.\");"),
        ["No worker runs. Reload the page."]
    );
    for coded in [
        "throw new Error(\"untaken\");",
        "// No worker runs, so a \"film\" fails. Reload the page.",
        "const url = new URL(`movie/${id}`, worker.scriptURL).href;",
    ] {
        assert!(scripted(coded).is_empty(), "{coded}");
    }
    let found = found_in(&SPEAKERS, "js", scripted);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn only_a_screen_on_its_way_out_says_korean_in_its_code() {
    assert_eq!(written_in_korean("t.says(\"Now\", \"방금\")").len(), 1);
    assert!(written_in_korean("(Words::as_is(\"한국어\"), Some(\"ko\"))").is_empty());
    let mut found = BTreeSet::new();
    walk(&SPEAKERS, "rs", |path, source| {
        if !written_in_korean(&source).is_empty() {
            found.insert(path.canonicalize().unwrap());
        }
    });
    let root = here("../..").canonicalize().unwrap();
    let in_place: BTreeSet<PathBuf> = IN_PLACE.iter().map(|file| root.join(file)).collect();
    assert_eq!(found, in_place);
}

#[test]
fn every_pack_says_each_sentence_in_every_language_the_app_brings() {
    for speaker in SPEAKERS {
        let Some(english) = english(speaker) else {
            continue;
        };
        let names: BTreeSet<_> = english
            .into_values()
            .flat_map(BTreeMap::into_keys)
            .collect();
        for tag in crate::BRINGS.into_iter().filter(|tag| *tag != "en") {
            let said = pack(speaker, &format!("{tag}.json"));
            let said = said.unwrap_or_else(|| panic!("{speaker} says nothing in {tag}"));
            let said: BTreeMap<String, serde_json::Value> = serde_json::from_str(&said).unwrap();
            assert!(said.keys().eq(&names), "{speaker} in {tag}");
        }
        let brought = std::fs::read_dir(here(speaker).join("../pack")).unwrap();
        let tags = brought.filter_map(|file| {
            let file = file.unwrap().file_name().into_string().unwrap();
            file.strip_suffix(".json").map(str::to_owned)
        });
        let tags: BTreeSet<String> = tags.collect();
        assert_eq!(tags, crate::BRINGS.map(str::to_owned).into(), "{speaker}");
    }
    let held = SPEAKERS.map(|speaker| here(speaker).join("../pack").canonicalize().ok());
    for folder in std::fs::read_dir(here("..")).unwrap() {
        let Ok(pack) = folder.unwrap().path().join("pack").canonicalize() else {
            continue;
        };
        assert!(held.contains(&Some(pack.clone())), "{}", pack.display());
    }
}

fn in_code(source: &str) -> BTreeSet<&str> {
    let is_between = |c: char| !(c.is_ascii_alphanumeric() || c == '_');
    let parts = shipped(source).into_iter();
    parts.flat_map(|part| part.split(is_between)).collect()
}

/// A pack's English: its sentences by name, under whether a network may word them.
fn english(speaker: &str) -> Option<BTreeMap<String, BTreeMap<String, String>>> {
    let said = pack(speaker, "en.json")?;
    Some(serde_json::from_str(&said).unwrap())
}

fn opened(speaker: &str) -> BTreeSet<String> {
    let mut english = english(speaker).unwrap_or_default();
    let open = english.remove("a_network_may_word").unwrap_or_default();
    open.into_keys().collect()
}

#[test]
fn what_asks_for_a_yes_says_it_in_the_apps_own_words() {
    let mut found = BTreeSet::new();
    walk(&SPEAKERS, "rs", |path, source| {
        let shipped = shipped(&source).concat();
        let holds = |calls: &[&str]| calls.iter().any(|call| shipped.contains(call));
        if holds(&ASKS) && !holds(&IN_ITS_OWN_WORDS) {
            found.insert(path.canonicalize().unwrap());
        }
    });
    let root = here("../..").canonicalize().unwrap();
    let ask_nothing = ASKS_FOR_NO_YES.iter().map(|file| root.join(file));
    assert_eq!(found, ask_nothing.collect());
}

#[test]
fn the_networks_are_asked_for_the_packs_that_open_a_sentence() {
    let open = SPEAKERS
        .into_iter()
        .filter(|speaker| !opened(speaker).is_empty());
    let named = open.map(|speaker| {
        let manifest = std::fs::read_to_string(here(speaker).join("../Cargo.toml")).unwrap();
        let (_, package) = manifest.split_once("[package]").unwrap();
        literal(package.split_once("name =").unwrap().1)
            .unwrap()
            .to_owned()
    });
    let named: BTreeSet<String> = named.collect();
    assert_eq!(named, crate::OPEN_IN.map(str::to_owned).into());
    assert!(opened("../../src").contains(crate::OWN_NAME));
}

#[test]
fn every_sentence_is_said_by_code_that_ships() {
    let mut unsaid = Vec::new();
    for speaker in SPEAKERS {
        let Some(english) = english(speaker) else {
            continue;
        };
        let names = english.into_values().flat_map(BTreeMap::into_keys);
        let sources = sources(speaker);
        let said: BTreeSet<&str> = sources
            .iter()
            .flat_map(|(_, source)| in_code(source))
            .collect();
        let silent = names.filter(|name| !said.contains(&**name));
        unsaid.extend(silent.map(|name| format!("{speaker}: {name}")));
    }
    assert!(unsaid.is_empty(), "{unsaid:#?}");
}
