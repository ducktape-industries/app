//! `host.pages`: the app's own pages, named in the person's language by the shell that has them, for a
//! view to list and have shown (`host.show`).
use super::*;
use crate::locale::{Both, Tongue};
use methods::{HostPage, HostPages};

/// A page of the app's own: the key a view shows it by, its name, and the words that find it beside that.
#[derive(Clone, Copy)]
pub struct Named {
    pub key: &'static str,
    pub name: Both<&'static str>,
    pub beside: Both<&'static str>,
}

pub const RECOVERY_WORDS: Named = Named {
    key: "recovery-words",
    name: Both::new("Make recovery words", "복구 단어 만들기"),
    beside: Both::new(
        "a recovery key, for when no other device is at hand",
        "다른 기기가 없을 때 쓰는 복구 키",
    ),
};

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
    told.pages.iter().any(|page| page.key == key)
}

pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    match methods::WatchHostPages::decode_request(payload) {
        Ok(()) => slot::follow_watched(view, id, pages().subscribe()),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}
