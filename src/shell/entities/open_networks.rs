//! The networks this app has open on screen, front first, as `open.json` keeps them: one a window
//! shows joins once it connects, one no window shows any more leaves, and the launch opens each one
//! again. A network connected in the background is never one of them.
use ducktape_host::kept::Keeper;
use gpui_kit::App;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const OPEN: &str = "open.json";
const WINDOWS: &str = "windows.json";

/// One open network: the node it was last reached on, and how recently it was in front.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Opened {
    pub(crate) node: String,
    pub(crate) fronted: u64,
}

/// What a release before `open.json` kept of a network in `windows.json`: whether its windows were
/// open at quit, its node, and which quit found it in front.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Before {
    #[serde(default)]
    pub(crate) open: bool,
    #[serde(default)]
    pub(crate) node: Option<String>,
    #[serde(default)]
    pub(crate) fronted: u64,
}

/// The one owner of the networks open on screen.
pub(crate) struct OpenNetworks {
    kept: Keeper<Opened>,
    fronts: u64,
    waiting: BTreeSet<String>,
    quitting: bool,
}

impl OpenNetworks {
    pub(crate) fn load(cx: &App) -> Self {
        Self::of(Keeper::load(OPEN), Keeper::load(WINDOWS), cx)
    }

    pub(crate) fn of(mut kept: Keeper<Opened>, before: Keeper<Before>, cx: &App) -> Self {
        if !kept.found() {
            for (chain, opened) in seeded(before.records()) {
                kept.keep(&chain, opened, cx);
            }
        }
        let fronts = (kept.records()).map(|(_, opened)| opened.fronted).max();
        let waiting = (kept.records())
            .map(|(chain, _)| chain.to_owned())
            .collect();
        Self {
            kept,
            fronts: fronts.unwrap_or_default(),
            waiting,
            quitting: false,
        }
    }

    pub(crate) fn in_front(&self) -> Option<(String, String)> {
        (self.kept.records())
            .max_by_key(|(_, opened)| opened.fronted)
            .map(|(chain, opened)| (chain.to_owned(), opened.node.clone()))
    }

    pub(crate) fn waiting(&self) -> Vec<(String, String)> {
        (self.kept.records())
            .filter(|(chain, _)| self.waiting.contains(*chain))
            .map(|(chain, opened)| (chain.to_owned(), opened.node.clone()))
            .collect()
    }

    pub(crate) fn waits(&self, chain: &str) -> bool {
        self.waiting.contains(chain)
    }

    /// The person moved on from `chain` before it connected: it is not opened again.
    pub(crate) fn passed_over(&mut self, chain: &str) {
        self.waiting.remove(chain);
    }

    pub(crate) fn chain_of_node(&self, node: &str) -> Option<String> {
        (self.kept.records())
            .find(|(_, opened)| opened.node == node)
            .map(|(chain, _)| chain.to_owned())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn reopen(&mut self, chain: &str, node: String, cx: &App) {
        if self.quitting {
            return;
        }
        let fronted = self.kept.of(chain).map_or(0, |opened| opened.fronted);
        self.kept.keep(chain, Opened { node, fronted }, cx);
        self.waiting.insert(chain.to_owned());
    }

    pub(crate) fn opened(&mut self, chain: &str, node: String, in_front: bool, cx: &App) {
        if self.quitting {
            return;
        }
        self.waiting.remove(chain);
        let fronted = self.kept.of(chain).map_or(0, |opened| opened.fronted);
        self.kept.keep(chain, Opened { node, fronted }, cx);
        if in_front {
            self.front(chain, cx);
        }
    }

    pub(crate) fn front(&mut self, chain: &str, cx: &App) {
        let Some(opened) = self.kept.of(chain).cloned() else {
            return;
        };
        let already_in_front = (opened.fronted > 0) & (opened.fronted == self.fronts);
        if self.quitting | already_in_front {
            return;
        }
        self.fronts += 1;
        let fronted = self.fronts;
        self.kept.keep(chain, Opened { fronted, ..opened }, cx);
    }

    pub(crate) fn close_all_but(&mut self, shown: &[String], cx: &App) {
        if self.quitting {
            return;
        }
        let closed: Vec<String> = (self.kept.records())
            .map(|(chain, _)| chain.to_owned())
            .filter(|chain| !shown.contains(chain) & !self.waiting.contains(chain))
            .collect();
        for chain in closed {
            self.kept.forget(&chain, cx);
        }
    }

    pub(crate) fn quit(&mut self) {
        self.quitting = true;
        self.kept.flush();
    }

    #[cfg(test)]
    pub(crate) fn in_front_order(&self) -> Vec<String> {
        let mut open: Vec<(&str, u64)> = (self.kept.records())
            .map(|(chain, opened)| (chain, opened.fronted))
            .collect();
        open.sort_by_key(|(_, fronted)| std::cmp::Reverse(*fronted));
        open.into_iter()
            .map(|(chain, _)| chain.to_owned())
            .collect()
    }
}

pub(crate) fn seeded<'a>(
    before: impl Iterator<Item = (&'a str, &'a Before)>,
) -> Vec<(String, Opened)> {
    let reachable: Vec<(&str, &Before, String)> = before
        .filter_map(|(chain, before)| Some((chain, before, before.node.clone()?)))
        .collect();
    let in_front = (reachable.iter())
        .max_by_key(|(_, before, _)| (before.open, before.fronted))
        .map(|(chain, _, _)| *chain);
    (reachable.into_iter())
        .filter(|(chain, before, _)| before.open | (Some(*chain) == in_front))
        .map(|(chain, before, node)| {
            let fronted = before.fronted + u64::from(Some(chain) == in_front);
            (chain.to_owned(), Opened { node, fronted })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;

    fn before(open: bool, fronted: u64, node: Option<&str>) -> Before {
        Before {
            open,
            fronted,
            node: node.map(str::to_owned),
        }
    }

    fn chains(opened: &[(String, Opened)]) -> Vec<&str> {
        opened.iter().map(|(chain, _)| chain.as_str()).collect()
    }

    #[test]
    fn an_update_opens_what_the_release_before_it_would_have_opened() {
        let duckpond = before(true, 3, Some("https://duckpond.example"));
        let reached_later = before(false, 9, Some("https://other.example"));
        let open_earlier = before(true, 1, Some("https://third.example"));
        let no_node = before(true, 5, None);
        let kept = [
            ("duckpond", &duckpond),
            ("no-node", &no_node),
            ("other", &reached_later),
            ("third", &open_earlier),
        ];
        let opened = seeded(kept.into_iter());
        assert_eq!(
            chains(&opened),
            ["duckpond", "third"],
            "the open ones with a node, never one only reached"
        );
        let front = opened.iter().max_by_key(|(_, opened)| opened.fronted);
        assert_eq!(front.map(|(chain, _)| chain.as_str()), Some("duckpond"));

        let closed_at_quit = before(false, 4, Some("https://duckpond.example"));
        let closed_earlier = before(false, 2, Some("https://first.example"));
        let kept = [("duckpond", &closed_at_quit), ("first", &closed_earlier)];
        assert_eq!(
            chains(&seeded(kept.into_iter())),
            ["duckpond"],
            "its last window closed by the quit: the one the quit found in front"
        );
    }

    fn open_networks(dir: &std::path::Path, cx: &TestAppContext) -> OpenNetworks {
        let open = Keeper::at(dir.join(OPEN));
        let before = Keeper::at(dir.join(WINDOWS));
        cx.update(|cx| OpenNetworks::of(open, before, cx))
    }

    #[gpui_kit::test]
    fn a_launch_reads_back_what_the_person_opened_and_closed_front_first(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().expect("a folder");
        let mut first = open_networks(dir.path(), cx);
        assert_eq!(first.in_front(), None, "a first launch opened a network");
        cx.update(|cx| {
            first.opened("duckpond", "https://duckpond.example".into(), true, cx);
            first.opened("other", "https://other.example".into(), false, cx);
            first.opened("third", "https://third.example".into(), true, cx);
            first.front("duckpond", cx);
            first.close_all_but(&["duckpond".into(), "other".into()], cx);
        });
        first.quit();
        cx.update(|cx| first.opened("late", "https://late.example".into(), true, cx));

        let mut second = open_networks(dir.path(), cx);
        assert_eq!(second.in_front_order(), ["duckpond", "other"]);
        assert_eq!(
            second.in_front(),
            Some(("duckpond".into(), "https://duckpond.example".into()))
        );
        cx.update(|cx| second.close_all_but(&[], cx));
        assert_eq!(
            second.in_front_order(),
            ["duckpond", "other"],
            "one still waiting to connect was closed"
        );
        assert!(second.waits("other"));
        cx.update(|cx| {
            second.opened("other", "https://other.example".into(), false, cx);
            second.close_all_but(&[], cx);
        });
        assert!(!second.waits("other"), "one a window showed still waits");
        assert_eq!(
            second.in_front_order(),
            ["duckpond"],
            "one connected that no window shows stayed open"
        );
    }
}
