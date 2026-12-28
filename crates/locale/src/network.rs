//! What the networks say for the app's own sentences and for what their views' manifests show, in a language the app does
//! not bring. The app speaks one such language at a time, so all of it stands here. A line is taken only where it reads
//! and takes the values its English does, and is said only over that English and, of the app's own, for one its crate says
//! a network may word (`pack/en.json`): a network words no button that allows, deletes, leaves, stops or installs.

use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};

use design::sentence::{Line, Pattern, Rules, Value, fits};
pub use design::sentence::{Put, Written};

use crate::{InPack, Text, Tongue, speaks};

/// The crates with a sentence a network may word, the app's own first.
pub const OPEN_IN: [&str; 10] = [
    "ducktape-app",
    "ducktape-host",
    "ducktape-phone",
    "ducktape-web-shell",
    "ducktape-av",
    "ducktape-web",
    "ducktape-push",
    "ducktape-wake",
    "ducktape-reach",
    "noded-client",
];

/// The sentence of the app's own pack that says a language's own name.
pub const OWN_NAME: &str = "this_language";

struct Lines {
    tongue: Tongue,
    rules: Rules,
    lines: HashMap<[Text; 3], Pattern>,
}

struct Network {
    revision: u64,
    lines: Option<Lines>,
}

static NETWORK: RwLock<Network> = RwLock::new(Network {
    revision: 0,
    lines: None,
});

fn change(change: impl FnOnce(&mut Network)) {
    change(&mut NETWORK.write().unwrap_or_else(PoisonError::into_inner));
}

/// The app says a sentence as the first of `networks` that has it does, and writes numbers as the first of them does,
/// wherever its reader's language is `tag`, until it is told otherwise. One whose numbers do not read is left out, and
/// why is answered.
pub fn put<'a, Said: IntoIterator<Item = Put>>(
    tag: &str,
    networks: impl IntoIterator<Item = (Written<'a>, Said)>,
) -> Vec<String> {
    let line = |put: Put| {
        fits(&put.line, &put.english).ok()?;
        let place = [put.of, put.name, put.english].map(Text::from);
        Some((place, Pattern::read(&put.line).ok()?))
    };
    let (mut rules, mut said, mut unread) = (None, HashMap::new(), Vec::new());
    for (written, lines) in networks {
        match Rules::read(written) {
            Ok(read) => rules = rules.or(Some(read)),
            Err(why) => {
                unread.push(why);
                continue;
            }
        }
        for (place, line) in lines.into_iter().filter_map(line) {
            said.entry(place).or_insert(line);
        }
    }
    change(|network| {
        let known = network.lines.take().map(|lines| lines.tongue.language());
        let Some(rules) = rules.filter(|_| !said.is_empty()) else {
            return;
        };
        let tag = match known.filter(|known| *known == tag) {
            Some(known) => known,
            None => Box::leak(tag.into()),
        };
        network.revision += 1;
        let tongue = Tongue::put(tag, network.revision);
        network.lines = Some(Lines {
            tongue,
            rules,
            lines: said,
        });
    });
    unread
}

/// The app says its own words again.
pub fn forget() {
    change(|network| network.lines = None);
}

fn reading<T>(read: impl FnOnce(&Lines) -> Option<T>) -> Option<T> {
    let network = NETWORK.read().unwrap_or_else(PoisonError::into_inner);
    network.lines.as_ref().and_then(read)
}

pub(crate) fn tongue(tag: &str) -> Option<Tongue> {
    reading(|Lines { tongue, .. }| speaks(tongue.language(), tag).then_some(*tongue))
}

pub(crate) fn said(line: Line, values: &[Value]) -> Option<String> {
    let place = [line.pack.of, line.name, line.english()].map(Text::from);
    said_at(line.is_open.then_some(place)?, values)
}

pub(crate) fn shown(pack: &InPack, english: &str) -> Option<String> {
    let place = [&pack.of, &pack.name, english].map(|part| Text::from(part.to_owned()));
    said_at(place, &[])
}

fn said_at(place: [Text; 3], values: &[Value]) -> Option<String> {
    reading(|Lines { rules, lines, .. }| Some(lines.get(&place)?.said(values, rules)))
}
