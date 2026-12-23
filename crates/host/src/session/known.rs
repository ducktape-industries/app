//! The networks this device knows, one owner for the app: a record per chain (`backend::networks`)
//! in the order they stand on the rail, as prefs.json keeps them. Every write of them reaches
//! `Known`, whichever thread made it, and every list of networks reads it.

use crate::backend;
use crate::locale::{Both, Phrase};
use crate::runtime::{Network, pictures::NetworkMark};
use gpui_kit::Context;
use std::collections::BTreeMap;
use std::sync::{Arc, Weak};

const UNNAMED: Both<&str> = Both::new("the node", "이 노드");

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownState {
    pub networks: Vec<backend::NetworkRecord>,
    /// Each network's picture by its genesis, with the network it is read from while one is held.
    pub marks: BTreeMap<[u8; 32], NetworkMark>,
}

impl KnownState {
    pub fn load() -> Self {
        let networks = backend::networks();
        let marks = (networks.iter())
            .filter_map(|record| {
                let mark = NetworkMark {
                    digest: record.picture?,
                    network: Weak::new(),
                };
                Some((record.genesis?, mark))
            })
            .collect();
        Self { networks, marks }
    }

    /// The nodes this device reached, most recent first.
    pub fn recent(&self) -> Vec<backend::RecentEndpoint> {
        backend::recent_of(&self.networks)
    }

    /// The node at `url`, once this device reached it.
    pub fn node(&self, url: &str) -> Option<backend::RecentEndpoint> {
        self.recent().into_iter().find(|node| node.url == url)
    }

    /// How a screen names the node at `url`: its address, or its network where it has none.
    pub fn named(&self, url: &str) -> Phrase {
        if backend::has_address(url) {
            return Phrase::as_is(url.to_owned());
        }
        (self.node(url))
            .map(|node| node.network)
            .filter(|network| !network.is_empty())
            .map_or_else(|| UNNAMED.into(), Phrase::as_is)
    }

    /// The account this device last held on the network of the node at `url`.
    pub(super) fn account_at(&self, url: &str) -> Option<u64> {
        (self.networks.iter())
            .find(|record| record.nodes.iter().any(|node| node.url == url))
            .and_then(|record| record.account)
    }

    fn of_chain(&self, chain: &str) -> Option<&backend::NetworkRecord> {
        (self.networks.iter()).find(|record| record.chain().as_deref() == Some(chain))
    }

    pub fn account_of(&self, chain: &str, key: &str) -> Option<(u64, String)> {
        let record = self.of_chain(chain)?;
        let holder = (record.holder.as_ref()).filter(|holder| holder.key == key)?;
        Some((record.account?, holder.name.clone()))
    }

    /// Whether the person has everything the node at `url` answers verified.
    pub fn verifies(&self, url: &str) -> bool {
        (self.node(url))
            .and_then(|node| Some(crate::runtime::chain_named(&node.network, &node.genesis?)))
            .is_some_and(|chain| backend::verified_in(&self.networks, &chain, url))
    }

    /// Whether this computer runs `chain`'s halo while it is open: until the person turns it off.
    pub fn halo_on(&self, chain: &str) -> bool {
        self.of_chain(chain).is_none_or(|record| !record.halo_off)
    }

    /// Another network this device knows carries `chain`'s name.
    pub fn shares_its_name(&self, chain: &str) -> bool {
        self.of_chain(chain).is_some_and(|record| {
            (self.networks.iter())
                .any(|other| other.network == record.network && other.genesis != record.genesis)
        })
    }

    /// The networks `nodes` are of, reached in this order from the last to the first.
    #[cfg(any(test, feature = "test-support"))]
    pub fn reached(nodes: Vec<backend::RecentEndpoint>) -> Self {
        Self {
            networks: backend::records_of(nodes),
            ..Self::default()
        }
    }
}

pub struct Known {
    state: KnownState,
    moves: u64,
}

impl Known {
    pub fn load(cx: &mut Context<Self>) -> Self {
        let moved = backend::network_moves::watch();
        cx.spawn(async move |this, cx| {
            while moved.recv().await.is_ok() {
                if this.update(cx, |known, cx| known.reread(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        let moves = backend::network_moves::count();
        let state = KnownState::load();
        tend_reach(&state);
        Self { state, moves }
    }

    pub fn get(&self) -> &KnownState {
        &self.state
    }

    /// A node answered as one of `entry`'s network. False when it does not stand as `verify` chose.
    pub fn note(
        &mut self,
        entry: backend::RecentEndpoint,
        verify: Option<bool>,
        cx: &mut Context<Self>,
    ) -> bool {
        let url = entry.url.clone();
        backend::note_endpoint(entry, verify);
        self.reread(cx);
        verify.is_none_or(|on| self.state.verifies(&url) == on)
    }

    pub fn note_account(
        &mut self,
        url: &str,
        account: Option<(u64, backend::Holder)>,
        cx: &mut Context<Self>,
    ) {
        backend::note_account(url, account);
        self.reread(cx);
    }

    /// False when the node at `url` does not stand as chosen.
    pub fn verify(&mut self, chain: &str, url: &str, on: bool, cx: &mut Context<Self>) -> bool {
        backend::save_verification(chain, url, on);
        self.reread(cx);
        self.state.verifies(url) == on
    }

    pub fn set_halo_on(&mut self, chain: &str, on: bool, cx: &mut Context<Self>) {
        backend::save_halo_on(chain, on);
        self.reread(cx);
    }

    pub fn forget(&mut self, url: &str, cx: &mut Context<Self>) {
        backend::forget_endpoint(url);
        self.reread(cx);
    }

    /// `node` answered at `url`: what is held to reach another node there is let go.
    #[cfg(feature = "reach")]
    pub(super) fn answered(&mut self, url: &str, node: &[u8], cx: &mut Context<Self>) {
        if backend::drop_another(url, node) {
            self.reread(cx);
        }
    }

    pub fn move_network(&mut self, node: &str, before: usize, cx: &mut Context<Self>) {
        backend::move_network(node, before);
        self.reread(cx);
    }

    pub(super) fn mark(
        &mut self,
        genesis: [u8; 32],
        network: &Arc<Network>,
        picture: Option<[u8; 32]>,
        cx: &mut Context<Self>,
    ) {
        let next = picture.map(|digest| NetworkMark {
            digest,
            network: Arc::downgrade(network),
        });
        let was = self.state.marks.get(&genesis);
        if was == next.as_ref() {
            return;
        }
        if was.map(|mark| mark.digest) != picture {
            backend::note_picture(&genesis, picture);
        }
        match next {
            Some(mark) => {
                self.state.marks.insert(genesis, mark);
            }
            None => {
                self.state.marks.remove(&genesis);
            }
        }
        cx.notify();
    }

    /// The records as they stand, when they moved since they were read.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        let moves = backend::network_moves::count();
        if moves == self.moves {
            return;
        }
        self.moves = moves;
        let mut next = KnownState::load();
        tend_reach(&next);
        for (genesis, mark) in &mut next.marks {
            let last = self.state.marks.get(genesis);
            if let Some(last) = last.filter(|last| last.digest == mark.digest) {
                mark.network = last.network.clone();
            }
        }
        if next != self.state {
            self.state = next;
            cx.notify();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, state: KnownState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }
}

#[cfg(feature = "reach")]
fn tend_reach(known: &KnownState) {
    backend::reach::tend(&backend::held_in(&known.networks));
}

#[cfg(not(feature = "reach"))]
fn tend_reach(_: &KnownState) {}
