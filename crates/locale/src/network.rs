//! What the networks say for the app's own sentences and for what their views' manifests show, in the one language the app
//! speaks. A line is taken only where it reads and takes the values its English does, and is said only over that English
//! and, of the app's own, for one a network may word (`pack/en.json`): none that allows, deletes, leaves or installs.

use std::collections::HashMap;
use std::sync::{PoisonError, RwLock};

use design::sentence::{Line, Pattern, Rules, Value, fits};
pub use design::sentence::{Put, Written};

use crate::{InPack, Text, speaks};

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

/// What the network of `chain` says, and how it writes numbers.
pub struct Says<'a, Lines> {
    pub chain: String,
    pub written: Written<'a>,
    pub lines: Lines,
}

type Place = [Text; 3];

struct Network {
    chain: String,
    rules: Rules,
    lines: HashMap<Place, Pattern>,
}

/// What each network says in `language`, the first on the rail first. A view's text is its own network's to word and a sentence of the app's the network's `in_front`. Where the view or the app brings no words in `language`, every other network is heard after that one.
struct Networks {
    revision: u64,
    language: Option<&'static str>,
    in_front: String,
    each: Vec<Network>,
}

impl Networks {
    const SILENT: Self = Self {
        revision: 0,
        language: None,
        in_front: String::new(),
        each: Vec::new(),
    };

    fn said(
        &self,
        chain: &str,
        place: &Place,
        values: &[Value],
        is_brought: bool,
    ) -> Option<String> {
        let own = self.each.iter().filter(|network| network.chain == chain);
        let others = (self.each.iter()).filter(|network| !is_brought && network.chain != chain);
        own.chain(others)
            .find_map(|network| Some(network.lines.get(place)?.said(values, &network.rules)))
    }
}

#[cfg(not(any(test, feature = "test-support")))]
fn networks() -> &'static RwLock<Networks> {
    static NETWORKS: RwLock<Networks> = RwLock::new(Networks::SILENT);
    &NETWORKS
}

#[cfg(any(test, feature = "test-support"))]
fn networks() -> &'static RwLock<Networks> {
    thread_local! {
        static NETWORKS: &'static RwLock<Networks> = Box::leak(Box::new(RwLock::new(Networks::SILENT)));
    }
    NETWORKS.with(|networks| *networks)
}

fn change(change: impl FnOnce(&mut Networks)) {
    change(&mut networks().write().unwrap_or_else(PoisonError::into_inner));
}

fn reading<T>(read: impl FnOnce(&Networks) -> T) -> T {
    read(&networks().read().unwrap_or_else(PoisonError::into_inner))
}

pub fn put<'a, Lines: IntoIterator<Item = Put>>(
    tag: &str,
    in_front: &str,
    networks: impl IntoIterator<Item = Says<'a, Lines>>,
) -> Vec<String> {
    let line = |put: Put| {
        fits(&put.line, &put.english).ok()?;
        let place = [put.of, put.name, put.english].map(Text::from);
        Some((place, Pattern::read(&put.line).ok()?))
    };
    let (mut each, mut unread) = (Vec::new(), Vec::new());
    for Says {
        chain,
        written,
        lines,
    } in networks
    {
        match Rules::read(written) {
            Ok(rules) => each.push(Network {
                chain,
                rules,
                lines: lines.into_iter().filter_map(line).collect(),
            }),
            Err(why) => unread.push(why),
        }
    }
    each.retain(|network| !network.lines.is_empty());
    change(|networks| {
        let language = match networks.language.filter(|known| *known == tag) {
            Some(known) => known,
            None => Box::leak(tag.into()),
        };
        *networks = Networks {
            revision: networks.revision + 1,
            language: Some(language).filter(|_| !each.is_empty()),
            in_front: in_front.to_owned(),
            each,
        };
    });
    unread
}

/// The app says its own words again.
pub fn forget() {
    change(|networks| {
        networks.language = None;
        networks.each.clear();
    });
}

pub(crate) fn put_for(tag: &str) -> Option<(&'static str, u64)> {
    reading(|networks| {
        let language = networks.language.filter(|language| speaks(language, tag))?;
        Some((language, networks.revision))
    })
}

pub(crate) fn said(line: Line, values: &[Value], is_brought: bool) -> Option<String> {
    let place = [line.pack.of, line.name, line.english()].map(Text::from);
    let place = line.is_open.then_some(place)?;
    reading(|networks| networks.said(&networks.in_front, &place, values, is_brought))
}

pub(crate) fn shown(pack: &InPack, english: &str, is_brought: bool) -> Option<String> {
    let place = [&pack.of, &pack.name, english].map(|part| Text::from(part.to_owned()));
    reading(|networks| networks.said(&pack.chain, &place, &[], is_brought))
}
