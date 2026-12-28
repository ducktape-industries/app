//! What a network says for the app's own sentences, in a language the app does not bring. The app speaks one such
//! language at a time, of one network, so all of it stands here. A line is taken only where it reads and takes the values
//! its English does, and is said only over that English and for one its crate says a network may word (`pack/en.json`): a
//! network words no button that allows, deletes, leaves, stops or installs.

use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};

use design::sentence::{Line, Pattern, Rules, Value, fits};
pub use design::sentence::{Put, Written};

use crate::{Text, Tongue, speaks};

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

/// The app says a sentence as `lines` has it wherever its reader's language is `tag`, until it is told otherwise.
/// Refused where the network writes numbers in no way that reads.
pub fn put(
    tag: &str,
    written: Written,
    lines: impl IntoIterator<Item = Put>,
) -> Result<(), String> {
    let rules = Rules::read(written)?;
    let line = |put: Put| {
        fits(&put.line, &put.english).ok()?;
        let place = [put.of, put.name, put.english].map(Text::from);
        Some((place, Pattern::read(&put.line).ok()?))
    };
    let lines: HashMap<_, _> = lines.into_iter().filter_map(line).collect();
    change(|network| {
        let known = network.lines.take().map(|lines| lines.tongue.language());
        let tag = match known.filter(|known| *known == tag) {
            Some(known) => known,
            None => Box::leak(tag.into()),
        };
        network.revision += 1;
        let tongue = Tongue::put(tag, network.revision);
        network.lines = (!lines.is_empty()).then_some(Lines {
            tongue,
            rules,
            lines,
        });
    });
    Ok(())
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
    let put = line.is_open.then_some(place)?;
    reading(|Lines { rules, lines, .. }| Some(lines.get(&put)?.said(values, rules)))
}
