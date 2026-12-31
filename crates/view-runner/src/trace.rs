//! What whoever makes a view is told of its stop: how it stopped, where in the source it panicked, and the stack.
//! What it said is left out, since a panic can hold the words somebody was writing.

use crate::Fault;

pub const MOST_STEPS: usize = 64;
const LONGEST_PLACE: usize = 200;

/// What our builds write in place of the folders they ran in. Any other path from the root is of somebody's own folder.
const NAMELESS_ROOTS: [&str; 6] = [
    "/app/", "/build/", "/cargo/", "/rustc/", "/sdk/", "/target/",
];

/// How each engine words a trap, in lower case: wasmtime, V8, JavaScriptCore and SpiderMonkey.
const TRAPS: [(&str, &[&str]); 8] = [
    ("unreachable", &["unreachable"]),
    ("fuel", &["fuel"]),
    ("stack", &["call stack", "too much recursion"]),
    (
        "call",
        &[
            "indirect call",
            "call_indirect",
            "signature mismatch",
            "undefined element",
            "uninitialized element",
        ],
    ),
    (
        "conversion",
        &["conversion to integer", "trunc", "in integer range"],
    ),
    (
        "division",
        &["divide by zero", "division by zero", "remainder by zero"],
    ),
    ("overflow", &["integer overflow", "divide result"]),
    ("bounds", &["out of bounds"]),
];

/// One step of a stack: a function of the code by its number, and how far into the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Step {
    pub function: Option<u32>,
    pub offset: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trace {
    /// One word for how it stopped.
    pub trap: &'static str,
    /// `<file>.rs:<line>`, where it panicked.
    pub place: Option<String>,
    /// The innermost first.
    pub stack: Vec<Step>,
}

impl Trace {
    pub fn of(fault: &Fault, mut stack: Vec<Step>) -> Self {
        stack.truncate(MOST_STEPS);
        let (trap, place) = match fault {
            Fault::Panicked(said) => ("panic", panicked_at(said)),
            Fault::Trap(said) => (trap(said), None),
            Fault::Memory => ("memory", None),
            Fault::Runner(_) => ("runner", None),
        };
        Self { trap, place, stack }
    }

    /// Of a view that ran metered in a JavaScript engine, whose stack is the lines after what it said. The meter puts
    /// one import before the view's own functions and moves its code, so each number is one less and no offset holds.
    pub fn of_metered(fault: &Fault) -> Self {
        let lines = match fault {
            Fault::Panicked(said) | Fault::Trap(said) => said.lines().skip(1),
            Fault::Memory | Fault::Runner(_) => "".lines().skip(1),
        };
        let own = |line: &str| {
            let (_, rest) = line.split_once("wasm-function[")?;
            let (number, _) = rest.split_once(']')?;
            let function = number.parse::<u32>().ok()?.checked_sub(1)?;
            Some(Step {
                function: Some(function),
                offset: None,
            })
        };
        Self::of(fault, lines.filter_map(own).collect())
    }
}

fn trap(said: &str) -> &'static str {
    let said = said.lines().next().unwrap_or_default().to_lowercase();
    let is_so = |(_, words): &&(&str, &[&str])| words.iter().any(|word| said.contains(word));
    TRAPS.iter().find(is_so).map_or("unknown", |(trap, _)| trap)
}

/// What a panic hook handed over (`<message> at <file>:<line>`) on one line: a longer message loses the rest and keeps where it was.
pub fn on_one_line(said: &str) -> String {
    let first = said.lines().next().unwrap_or_default();
    let where_it_was = match panicked_at(first) {
        Some(_) => None,
        None => said.lines().next_back().and_then(panicked_at),
    };
    match where_it_was {
        Some(place) => format!("{first} at {place}"),
        None => first.to_owned(),
    }
}

fn panicked_at(said: &str) -> Option<String> {
    let first = said.lines().next()?;
    place(first.rsplit_once(" at ")?.1)
}

/// `said` as a report spells a place, or none where it is no line of a source file or lies in somebody's own folder.
pub fn place(said: &str) -> Option<String> {
    let place = said.replace('\\', "/");
    let (file, line) = place.rsplit_once(':')?;
    let is_spelled = |letter: char| letter.is_ascii_alphanumeric() || "/._-+".contains(letter);
    let is_a_file =
        file.len() > ".rs".len() && file.ends_with(".rs") && file.chars().all(is_spelled);
    let is_a_line = matches!(line.len(), 1..=9) && line.bytes().all(|digit| digit.is_ascii_digit());
    let is_nobodys =
        !file.starts_with('/') || NAMELESS_ROOTS.iter().any(|root| file.starts_with(root));
    (is_a_file && is_a_line && is_nobodys && place.len() <= LONGEST_PLACE).then_some(place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_names_a_line_of_a_source_and_nobodys_folder() {
        for kept in [
            "orders-view/src/table.rs:212",
            "/cargo/registry/src/index-1/serde_json-1.0.140/src/de.rs:9",
            "/rustc/29483883/library/core/src/option.rs:2175",
        ] {
            assert_eq!(place(kept).as_deref(), Some(kept));
        }
        assert_eq!(
            place(r"crates\host\src\lib.rs:4").as_deref(),
            Some("crates/host/src/lib.rs:4")
        );
        for refused in [
            "/Users/mina/app/src/lib.rs:4",
            "C:/Users/mina/src/lib.rs:4",
            "src/lib.rs",
            "src/lib.rs:",
            "src/lib.rs:4:9",
            "src/notes.txt:4",
            "src/two words.rs:4",
            ".rs:4",
        ] {
            assert_eq!(place(refused), None, "{refused}");
        }
        assert_eq!(place(&format!("{}.rs:4", "a".repeat(200))), None);
    }

    #[test]
    fn what_a_panic_said_stays_out_of_its_trace() {
        let said =
            "byte index 1 is not a char boundary; it is inside '한' at chat-view/src/draft.rs:88";
        let trace = Trace::of(&Fault::Panicked(said.into()), Vec::new());
        assert_eq!(trace.trap, "panic");
        assert_eq!(trace.place.as_deref(), Some("chat-view/src/draft.rs:88"));
        assert!(!format!("{trace:?}").contains('한'));
        let elsewhere = Fault::Panicked("we met at noon".into());
        assert_eq!(Trace::of(&elsewhere, Vec::new()).place, None);
    }

    #[test]
    fn a_message_of_several_lines_keeps_where_it_was() {
        let several = "assertion `left == right` failed\n  left: 1\n right: 2 at src/table.rs:9";
        assert_eq!(
            on_one_line(several),
            "assertion `left == right` failed at src/table.rs:9"
        );
        assert_eq!(on_one_line("no at src/table.rs:9"), "no at src/table.rs:9");
        assert_eq!(on_one_line("one\ntwo"), "one");
        assert_eq!(on_one_line(""), "");
    }

    #[test]
    fn every_engines_words_name_one_trap() {
        for (said, trap) in [
            (
                "wasm trap: wasm `unreachable` instruction executed",
                "unreachable",
            ),
            (
                "Unreachable code should not be executed (evaluating 'view.tick()')",
                "unreachable",
            ),
            ("wasm trap: call stack exhausted", "stack"),
            ("Maximum call stack size exceeded", "stack"),
            ("too much recursion", "stack"),
            (
                "wasm trap: undefined element: out of bounds table access",
                "call",
            ),
            ("null function or function signature mismatch", "call"),
            (
                "Out of bounds call_indirect (evaluating 'view.tick()')",
                "call",
            ),
            ("indirect call to null", "call"),
            ("wasm trap: invalid conversion to integer", "conversion"),
            ("float unrepresentable in integer range", "conversion"),
            ("Out of bounds Trunc operation", "conversion"),
            ("wasm trap: integer divide by zero", "division"),
            ("Division by zero", "division"),
            ("divide result unrepresentable", "overflow"),
            ("wasm trap: integer overflow", "overflow"),
            ("memory access out of bounds", "bounds"),
            ("Out of bounds memory access", "bounds"),
            ("the view exports no tick", "unknown"),
        ] {
            let trace = Trace::of(&Fault::Trap(said.into()), Vec::new());
            assert_eq!((trace.trap, trace.place), (trap, None), "{said}");
        }
        assert_eq!(Trace::of(&Fault::Memory, Vec::new()).trap, "memory");
        assert_eq!(
            Trace::of(&Fault::Runner(String::new()), Vec::new()).trap,
            "runner"
        );
    }

    #[test]
    fn a_metered_stack_counts_the_views_own_functions() {
        let own = |functions: &[u32]| -> Vec<Step> {
            let step = |function: &u32| Step {
                function: Some(*function),
                offset: None,
            };
            functions.iter().map(step).collect()
        };
        for (stack, functions) in [
            (
                "RuntimeError: unreachable\n    at wasm://wasm/7a:wasm-function[813]:0x2cf9c\n    at wasm://wasm/7a:wasm-function[41]:0x99\n    at enter (blob:seat.js:70:20)",
                &[812, 40][..],
            ),
            (
                "<?>.wasm-function[813]@[wasm code]\n<?>.wasm-function[41]@[wasm code]\n@dt://app/seat.js:70:20",
                &[812, 40],
            ),
            ("wasm-function[0]@[wasm code]", &[]),
        ] {
            let fault = Fault::Trap(format!("unreachable\n{stack}"));
            assert_eq!(Trace::of_metered(&fault).stack, own(functions));
        }
        let deep = "wasm-function[9]@\n".repeat(MOST_STEPS + 1);
        let deep = Fault::Panicked(format!("no at src/lib.rs:3\n{deep}"));
        let trace = Trace::of_metered(&deep);
        assert_eq!(trace.stack.len(), MOST_STEPS);
        assert_eq!(trace.place.as_deref(), Some("src/lib.rs:3"));
    }
}
