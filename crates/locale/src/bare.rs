//! What no type here holds, read out of the sources: gpui's own calls draw and name an element with any `&str`,
//! `as_is` and `io::Error::other` take any text, and a page's script answers Rust with any string. None gives a
//! sentence in one language, and an error's own words are never the whole of what a reader gets. Nor do words hold
//! `··`: the app's face has no room beside that dot, so several are drawn as one bar.

use std::path::Path;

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
const SPEAKERS: [&str; 15] = [
    "../../src",
    "../phone/src",
    "../web-shell/src",
    "../host/src",
    "../web/src",
    "../av/src",
    "../noded-client/src",
    "../founding/src",
    "../teardown/src",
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

fn shipped(source: &str) -> &str {
    let tests = ["#[cfg(test)]", "#[cfg(all(test,"]
        .iter()
        .flat_map(|gate| source.match_indices(gate).map(|(at, _)| at))
        .filter(|at| {
            let gated = source[*at..].lines().nth(1);
            gated.is_some_and(|line| line.contains("mod ") && line.ends_with('{'))
        })
        .min();
    tests.map_or(source, |at| &source[..at])
}

fn given<'a>(source: &'a str, call: &str, bare: fn(&str) -> bool) -> Vec<&'a str> {
    let drawn = shipped(source);
    drawn
        .match_indices(call)
        .filter_map(|(at, _)| literal(&drawn[at + call.len()..]))
        .filter(|literal| bare(literal))
        .collect()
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

fn refused(source: &str) -> Vec<&str> {
    given(source, "Error::other(", is_a_sentence)
}

fn lifted(source: &str) -> Vec<&str> {
    let whole = |given: &&str| shipped(source).contains(*given);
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
    let code = shipped(source)
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"));
    code.filter(|line| line.contains("··")).collect()
}

fn found_in(roots: &[&str], kind: &str, bare: fn(&str) -> Vec<&str>) -> Vec<String> {
    let mut folders: Vec<_> = roots
        .iter()
        .map(|root| Path::new(env!("CARGO_MANIFEST_DIR")).join(root))
        .collect();
    let mut found = Vec::new();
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
                let source = std::fs::read_to_string(&path).unwrap();
                let said = bare(&source).into_iter();
                found.extend(said.map(|said| format!("{}: {said}", path.display())));
            }
        }
    }
    found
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
        ".child(t.says(\"Try again\", \"다시 시도\"))",
        "#[cfg(test)]\nmod tests {\n.child(\"Try again\")",
    ] {
        assert!(drawn_bare(marked).is_empty(), "{marked}");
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
fn an_error_the_app_makes_says_why_in_both_languages() {
    assert_eq!(
        refused("Err(Error::other(\"the browser gave no lock\"))"),
        ["the browser gave no lock"]
    );
    assert!(refused("Err(Error::other(Told(phrase(\"No lock.\", \"잠금 없음\"))))").is_empty());
    let found = found_in(&SPEAKERS, "rs", refused);
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn no_error_is_all_a_reader_gets() {
    assert_eq!(
        lifted("ask().map_err(Phrase::as_is)?"),
        ["map_err(Phrase::as_is)"]
    );
    let said = "phrase(format!(\"It failed: {error}\"), format!(\"실패했습니다: {error}\"))";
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
