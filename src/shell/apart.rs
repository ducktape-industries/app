//! Networks opened separately: each one's chain is a copy of the app's own, under the profile
//! named for it, which this copy watches over that profile's socket. While the watch holds, its
//! links, notices and switches go to that copy, and the copies it lists start again with this one.
#![cfg_attr(target_arch = "wasm32", allow(dead_code))]

use crate::backend::RecentEndpoint;
use ducktape_host::kept::Keeper;
use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::{Context, EventEmitter, Task};
use std::collections::BTreeMap;
use std::rc::Rc;

#[cfg(not(target_arch = "wasm32"))]
mod processes;

const REOPEN: &str = "apart.json";

/// What a copy opened separately was heard to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// It answered the watch, and holds it until it quits.
    Watching { chain: String, node: String },
    /// The watch it answered closed: it quit.
    Ended(String),
    /// It closed the watch without a word: an earlier release, which can't be watched.
    Unwatchable(String),
    /// It could not be reached or started.
    Failed { chain: String, reason: String },
}

/// Where the copies opened separately are reached, started and handed what is theirs.
pub(crate) trait Copies {
    fn reach(&self, chain: &str, node: &str, link: Option<String>);
    fn hand(&self, chain: &str, handed: Handed);
}

/// What a copy opened separately is handed to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Handed {
    /// Nothing to open: it comes forward.
    Forward,
    /// A `duck://` link of its chain.
    Link(String),
    /// A row of its chain's notification log, as a click on its banner names it.
    Row(u64),
}

impl Handed {
    pub(crate) fn launch(self, chain: &str) -> crate::shell::Launch {
        match self {
            Handed::Forward => crate::shell::Launch::default(),
            Handed::Link(link) => crate::shell::Launch {
                args: vec![link],
                ..crate::shell::Launch::default()
            },
            Handed::Row(row) => crate::shell::Launch {
                notice: Some(crate::shell::NoticeRow {
                    chain: chain.to_owned(),
                    row,
                }),
                ..crate::shell::Launch::default()
            },
        }
    }
}

/// Where a chain opened separately stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum State {
    /// Its copy is being reached or started.
    Reaching,
    /// Its copy is watched: the chain is that copy's.
    Watching,
    /// Its copy can't be watched: this copy follows the chain as before.
    Unwatchable,
}

/// A chain to open separately again as the app starts: the node its copy was opened on.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Reopen {
    pub(crate) node: String,
}

/// What a person is told of a copy opened separately.
pub(crate) struct Said(pub(crate) String);

/// The chains opened separately, each with where it stands, and the list started again.
pub(crate) struct Apart {
    copies: Rc<dyn Copies>,
    states: BTreeMap<String, State>,
    reopen: Keeper<Reopen>,
    _hearing: Task<()>,
}

impl EventEmitter<Said> for Apart {}

impl Apart {
    pub(crate) fn new(
        copies: Rc<dyn Copies>,
        mut heard: UnboundedReceiver<Heard>,
        reopen: Keeper<Reopen>,
        cx: &mut Context<Self>,
    ) -> Self {
        let hearing = cx.spawn(async move |this, cx| {
            while let Some(heard) = heard.next().await {
                if this.update(cx, |apart, cx| apart.heard(heard, cx)).is_err() {
                    break;
                }
            }
        });
        let listed: Vec<(String, String)> = reopen
            .records()
            .map(|(chain, kept)| (chain.to_owned(), kept.node.clone()))
            .collect();
        let mut this = Self {
            copies,
            states: BTreeMap::new(),
            reopen,
            _hearing: hearing,
        };
        for (chain, node) in listed {
            this.open(&chain, &node, None, cx);
        }
        this
    }

    pub(crate) fn open(
        &mut self,
        chain: &str,
        node: &str,
        link: Option<String>,
        cx: &mut Context<Self>,
    ) {
        match self.states.get(chain) {
            Some(State::Watching) => self
                .copies
                .hand(chain, link.map_or(Handed::Forward, Handed::Link)),
            Some(State::Reaching) => {}
            Some(State::Unwatchable) | None => {
                self.states.insert(chain.to_owned(), State::Reaching);
                self.copies.reach(chain, node, link);
                cx.notify();
            }
        }
    }

    pub(crate) fn takes(&self, chain: &str, handed: Handed) -> bool {
        let watched = self.watches(chain);
        if watched {
            self.copies.hand(chain, handed);
        }
        watched
    }

    pub(crate) fn watches(&self, chain: &str) -> bool {
        self.states.get(chain) == Some(&State::Watching)
    }

    pub(crate) fn watched(&self) -> impl Iterator<Item = &str> {
        self.states
            .iter()
            .filter(|(_, state)| **state == State::Watching)
            .map(|(chain, _)| chain.as_str())
    }

    pub(crate) fn heard(&mut self, heard: Heard, cx: &mut Context<Self>) {
        match heard {
            Heard::Watching { chain, node } => {
                self.reopen.keep(&chain, Reopen { node }, cx);
                self.states.insert(chain, State::Watching);
            }
            Heard::Ended(chain) => {
                self.reopen.forget(&chain, cx);
                self.states.remove(&chain);
            }
            Heard::Unwatchable(chain) => {
                cx.emit(Said(format!(
                    "{chain} is open in an earlier Ducktape that can't say when it quits, so this window keeps its notices too."
                )));
                self.states.insert(chain, State::Unwatchable);
            }
            Heard::Failed { chain, reason } => {
                cx.emit(Said(format!(
                    "{chain} could not be opened separately: {reason}."
                )));
                self.states.remove(&chain);
            }
        }
        cx.notify();
    }
}

pub(crate) fn separable(entry: &RecentEndpoint, in_hand: &str) -> Option<String> {
    chain_of(entry).filter(|chain| chain != in_hand)
}

pub(crate) fn chain_of(entry: &RecentEndpoint) -> Option<String> {
    let genesis = entry.genesis?;
    ducklink::ChainId::of(&entry.network, &genesis).map(|chain| chain.to_string())
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn by_processes(cx: &mut gpui_kit::App) -> gpui_kit::Entity<Apart> {
    use gpui_kit::AppContext as _;
    let (said, heard) = futures::channel::mpsc::unbounded();
    let copies: Rc<dyn Copies> = Rc::new(processes::Processes::new(said));
    cx.new(|cx| Apart::new(copies, heard, Keeper::load(REOPEN), cx))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use gpui_kit::{AppContext as _, Entity, TestAppContext};
    use std::cell::RefCell;
    use std::path::PathBuf;

    type Reached = (String, String, Option<String>);

    #[derive(Default)]
    pub(crate) struct Fake {
        reached: RefCell<Vec<Reached>>,
        handed: RefCell<Vec<(String, Handed)>>,
    }

    impl Fake {
        pub(crate) fn reached(&self) -> Vec<Reached> {
            self.reached.borrow().clone()
        }

        pub(crate) fn handed(&self) -> Vec<(String, Handed)> {
            self.handed.borrow().clone()
        }
    }

    impl Copies for Fake {
        fn reach(&self, chain: &str, node: &str, link: Option<String>) {
            let reached = (chain.to_owned(), node.to_owned(), link);
            self.reached.borrow_mut().push(reached);
        }

        fn hand(&self, chain: &str, handed: Handed) {
            self.handed.borrow_mut().push((chain.to_owned(), handed));
        }
    }

    fn apart_at(path: PathBuf, cx: &mut TestAppContext) -> (Entity<Apart>, Rc<Fake>) {
        let fake = Rc::new(Fake::default());
        let (_said, heard) = futures::channel::mpsc::unbounded();
        let copies: Rc<dyn Copies> = fake.clone();
        let apart = cx.new(|cx| Apart::new(copies, heard, Keeper::at(path), cx));
        (apart, fake)
    }

    pub(crate) fn apart(cx: &mut TestAppContext) -> (Entity<Apart>, Rc<Fake>, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("a folder");
        let (apart, fake) = apart_at(dir.path().join(REOPEN), cx);
        (apart, fake, dir)
    }

    fn watching(chain: &str, node: &str) -> Heard {
        Heard::Watching {
            chain: chain.into(),
            node: node.into(),
        }
    }

    #[gpui_kit::test]
    fn a_watched_copy_is_listed_to_start_again_and_one_that_quit_is_not(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().expect("a folder");
        let path = dir.path().join(REOPEN);
        let (apart, fake) = apart_at(path.clone(), cx);
        let link = Some("duck://one/chat".to_owned());
        apart.update(cx, |apart, cx| {
            apart.open("one", "http://one", link.clone(), cx);
            apart.open("one", "http://one", None, cx);
        });
        assert_eq!(
            fake.reached(),
            [("one".into(), "http://one".into(), link)],
            "a copy being reached is reached once"
        );
        apart.update(cx, |apart, cx| {
            apart.heard(watching("one", "http://one"), cx);
            apart.heard(watching("two", "http://two"), cx);
            apart.heard(Heard::Ended("two".into()), cx);
        });
        let watched: Vec<String> =
            apart.read_with(cx, |apart, _| apart.watched().map(str::to_owned).collect());
        assert_eq!(watched, ["one"]);
        cx.run_until_parked();
        let (again, fake) = apart_at(path, cx);
        assert_eq!(
            fake.reached(),
            [("one".into(), "http://one".into(), None)],
            "the next start reaches only the copy still open"
        );
        assert!(
            again.read_with(cx, |apart, _| !apart.watches("one")),
            "a copy reached is not watched until it answers"
        );
    }

    #[test]
    fn only_a_known_chain_other_than_the_one_in_hand_opens_separately() {
        let entry = |url: &str, genesis| RecentEndpoint {
            url: url.into(),
            network: "net".into(),
            genesis,
            ..Default::default()
        };
        let in_hand = chain_of(&entry("http://a", Some([1; 32]))).expect("its chain");
        assert_eq!(
            separable(&entry("http://b", Some([1; 32])), &in_hand),
            None,
            "the chain in hand through another of its nodes"
        );
        assert!(separable(&entry("http://c", Some([2; 32])), &in_hand).is_some());
        assert_eq!(separable(&entry("http://d", None), &in_hand), None);
    }

    #[gpui_kit::test]
    fn a_watched_chain_is_handed_to_its_copy_and_any_other_is_not(cx: &mut TestAppContext) {
        let (apart, fake, _dir) = apart(cx);
        apart.update(cx, |apart, cx| {
            apart.heard(watching("one", "http://one"), cx)
        });
        let link = Handed::Link("duck://one/chat".to_owned());
        let (one, other) = apart.update(cx, |apart, _| {
            (
                apart.takes("one", link.clone()),
                apart.takes("other", Handed::Forward),
            )
        });
        assert!(one && !other);
        apart.update(cx, |apart, cx| apart.open("one", "http://one", None, cx));
        assert_eq!(
            fake.handed(),
            [("one".into(), link), ("one".into(), Handed::Forward)],
            "opening a watched chain again brings its copy forward"
        );
        assert!(fake.reached().is_empty());
    }

    #[gpui_kit::test]
    fn a_copy_that_cannot_be_watched_or_started_is_said_and_takes_nothing(cx: &mut TestAppContext) {
        let (apart, fake, _dir) = apart(cx);
        let said = Rc::new(RefCell::new(Vec::<String>::new()));
        let _hearing = cx.update(|cx| {
            let said = said.clone();
            cx.subscribe(&apart, move |_, heard: &Said, _| {
                said.borrow_mut().push(heard.0.clone())
            })
        });
        apart.update(cx, |apart, cx| {
            apart.open("earlier", "http://earlier", None, cx);
            apart.heard(Heard::Unwatchable("earlier".into()), cx);
            apart.heard(
                Heard::Failed {
                    chain: "gone".into(),
                    reason: "it did not start".into(),
                },
                cx,
            );
        });
        let took = apart.update(cx, |apart, _| apart.takes("earlier", Handed::Forward));
        assert!(!took, "a copy that can't be watched took its chain");
        assert!(fake.handed().is_empty());
        assert_eq!(said.borrow().len(), 2);
        apart.update(cx, |apart, cx| {
            apart.open("earlier", "http://earlier", None, cx)
        });
        assert_eq!(
            fake.reached().len(),
            2,
            "it is reached again when opened again"
        );
    }
}
