//! `host.pages`: the app's own pages, named in the person's language by the shell that has them, for a
//! view to list and have shown (`host.show`).
use super::*;
use crate::locale::{Phrase, Tongue};
use methods::{HostPage, HostPages};

/// A page of the app's own: the key a view shows it by, its name, and the words that find it beside that.
#[derive(Clone)]
pub struct Named {
    pub key: &'static str,
    pub name: Phrase,
    pub beside: Phrase,
}

pub const RECOVERY_WORDS: Named = Named {
    key: "recovery-words",
    name: crate::sentences::make_recovery_words,
    beside: crate::sentences::recovery_key_for_when_no,
};

/// How this device checks that it is its person, and when (`session::checks`).
pub const CHECK: Named = Named {
    key: "check",
    name: crate::sentences::check_its_you,
    beside: crate::sentences::by_what_and_when,
};

/// Where recovery words are typed that let this device approve as its person (`backend::recovery::approve_here`). No
/// list names it, since it is for a device that could and doesn't yet, which the view that shows it knows.
pub const APPROVE_HERE: &str = "approve-here";

/// `page`, which no app that only reads has: it opens no key.
fn of_a_key(page: Named) -> Option<Named> {
    let opens_a_key = !crate::contract::os().reads_only();
    opens_a_key.then_some(page)
}

pub fn recovery_words() -> Option<Named> {
    of_a_key(RECOVERY_WORDS)
}

pub fn check() -> Option<Named> {
    of_a_key(CHECK)
}

type Watch = tokio::sync::watch::Sender<HostPages>;

fn pages() -> &'static Watch {
    static PAGES: OnceLock<Watch> = OnceLock::new();
    PAGES.get_or_init(|| tokio::sync::watch::channel(HostPages::default()).0)
}

pub fn publish(named: impl IntoIterator<Item = Named>, t: Tongue) {
    let page = |page: Named| HostPage {
        key: page.key.to_owned(),
        name: page.name.said(t).to_string(),
        beside: page.beside.said(t).to_string(),
    };
    let told = HostPages {
        pages: named.into_iter().map(page).collect(),
    };
    pages().send_if_modified(|now| {
        let moved = *now != told;
        *now = told;
        moved
    });
}

pub(super) fn has(key: &str) -> bool {
    let told = pages().borrow();
    let checks_its_person = crate::contract::os().person_keys().is_some();
    (key == APPROVE_HERE && checks_its_person) || told.pages.iter().any(|page| page.key == key)
}

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    match methods::WatchHostPages::decode_request(payload) {
        Ok(()) => slot::follow_watched(view, id, pages().subscribe()),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}
