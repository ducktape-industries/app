//! The networks this device knows, one owner for the app: a record per chain (`backend::networks`)
//! in the order they stand on the rail, as prefs.json keeps them, and each one's logo as it is shown.
//! Every write of them reaches `Known`, whichever thread made it, and every list of networks reads it.

use super::SessionState;
use crate::backend;
use crate::locale::{Both, Phrase, Tongue};
use crate::render::{NetworkMark, Worn};
use crate::runtime::{Network, pictures};
use gpui_kit::{App, Context, Task};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const UNNAMED: Both<&str> = Both::new("the node", "이 노드");

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownState {
    pub networks: Vec<backend::NetworkRecord>,
    pub marks: BTreeMap<[u8; 32], NetworkMark>,
    pub unread_marks: BTreeSet<[u8; 32]>,
}

impl KnownState {
    pub fn load() -> Self {
        Self {
            networks: backend::networks(),
            ..Self::default()
        }
    }

    fn kept_logos(&self) -> Vec<([u8; 32], [u8; 32])> {
        (self.networks.iter())
            .filter_map(|record| Some((record.genesis?, record.picture?)))
            .collect()
    }

    fn knows(&self, genesis: &[u8; 32]) -> bool {
        (self.networks.iter()).any(|record| record.genesis.as_ref() == Some(genesis))
    }

    pub(super) fn worn_by(&self, genesis: &[u8; 32]) -> Worn {
        match self.marks.get(genesis) {
            Some(logo) => Worn::Logo(logo.clone()),
            None if self.unread_marks.contains(genesis) => Worn::Unread,
            None => Worn::Nothing,
        }
    }

    pub fn worn_in(&self, session: &SessionState) -> Worn {
        let reached_for = || self.record_at(&session.reaching)?.genesis;
        let network = session.genesis.or_else(reached_for);
        network.map_or(Worn::Nothing, |genesis| self.worn_by(&genesis))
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
        self.record_at(url)?.account
    }

    fn record_at(&self, url: &str) -> Option<&backend::NetworkRecord> {
        (self.networks.iter()).find(|record| record.nodes.iter().any(|node| node.url == url))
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
    new_marks: BTreeMap<[u8; 32], Task<()>>,
}

fn drawn(digest: [u8; 32], read: pictures::Read, cx: &App) -> Task<Option<NetworkMark>> {
    cx.background_executor().spawn(async move {
        let decoded = read.await.and_then(|bytes| {
            let unfit = "the picture does not decode within the device's picture memory setting";
            NetworkMark::decoded(digest, &bytes).ok_or_else(|| Phrase::as_is(unfit))
        });
        let undrawn = |why: &Phrase| {
            tracing::warn!(
                target: "ducktape::app",
                reason = "network_logo_unread",
                error = %why.of(Tongue::English),
                "a network's logo did not read or decode"
            );
        };
        decoded.inspect_err(undrawn).ok()
    })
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
        let kept = state.kept_logos();
        let mut known = Self {
            state,
            moves,
            new_marks: BTreeMap::new(),
        };
        for (genesis, digest) in kept {
            known.recall(genesis, digest, pictures::kept_logo(digest), cx);
        }
        known
    }

    fn recall(
        &mut self,
        genesis: [u8; 32],
        digest: [u8; 32],
        read: pictures::Read,
        cx: &mut Context<Self>,
    ) {
        self.state.unread_marks.insert(genesis);
        let drawn = drawn(digest, read, cx);
        cx.spawn(async move |this, cx| {
            let logo = drawn.await;
            let _ = this.update(cx, |known, cx| {
                let still_unread = known.state.unread_marks.remove(&genesis);
                if !still_unread {
                    return;
                }
                if let Some(logo) = logo {
                    known.state.marks.insert(genesis, logo);
                }
                cx.notify();
            });
        })
        .detach();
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
        self.new_marks.remove(&genesis);
        let shown = self.state.marks.get(&genesis).map(NetworkMark::digest);
        match picture {
            None => self.show(genesis, None, cx),
            Some(digest) if shown == Some(digest) => {}
            Some(digest) => self.bring(genesis, digest, pictures::logo_of(network, digest), cx),
        }
    }

    fn bring(
        &mut self,
        genesis: [u8; 32],
        digest: [u8; 32],
        read: pictures::Read,
        cx: &mut Context<Self>,
    ) {
        let drawn = drawn(digest, read, cx);
        let coming = cx.spawn(async move |this, cx| {
            if let Some(logo) = drawn.await {
                let _ = this.update(cx, |known, cx| known.show(genesis, Some(logo), cx));
            }
        });
        self.new_marks.insert(genesis, coming);
    }

    fn show(&mut self, genesis: [u8; 32], logo: Option<NetworkMark>, cx: &mut Context<Self>) {
        let digest = logo.as_ref().map(NetworkMark::digest);
        let record = (self.state.networks.iter()).find(|record| record.genesis == Some(genesis));
        if record.and_then(|record| record.picture) != digest {
            backend::note_picture(&genesis, digest);
        }
        let was_unread = self.state.unread_marks.remove(&genesis);
        if !was_unread && self.state.marks.get(&genesis) == logo.as_ref() {
            return;
        }
        let was = match logo {
            Some(logo) => self.state.marks.insert(genesis, logo),
            None => self.state.marks.remove(&genesis),
        };
        if let Some(was) = was {
            was.let_go(cx);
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
        let (marks, left): (BTreeMap<_, _>, BTreeMap<_, _>) =
            (self.state.marks.clone().into_iter()).partition(|(genesis, _)| next.knows(genesis));
        next.unread_marks = (self.state.unread_marks.iter().copied())
            .filter(|genesis| next.knows(genesis))
            .collect();
        next.marks = marks;
        self.new_marks.retain(|genesis, _| next.knows(genesis));
        for logo in left.into_values() {
            logo.let_go(cx);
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

#[cfg(test)]
mod tests {
    use super::*;
    use futures::channel::oneshot;
    use gpui_kit::{AppContext as _, Entity, TestAppContext};

    const NETWORK: [u8; 32] = [1; 32];
    const NODE: &str = "http://127.0.0.1:1";
    const SQUARE: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><path d="M0 0h8v8H0z"/></svg>"#;

    fn on_the_network() -> SessionState {
        SessionState {
            genesis: Some(NETWORK),
            ..SessionState::default()
        }
    }

    fn known(cx: &mut TestAppContext) -> Entity<Known> {
        let state = KnownState::reached(vec![backend::RecentEndpoint {
            url: NODE.into(),
            genesis: Some(NETWORK),
            ..backend::RecentEndpoint::default()
        }]);
        cx.new(|_| Known {
            state,
            moves: backend::network_moves::count(),
            new_marks: BTreeMap::new(),
        })
    }

    fn on_its_way() -> (oneshot::Sender<Result<Vec<u8>, Phrase>>, pictures::Read) {
        let (lands, read) = oneshot::channel();
        (lands, Box::pin(async { read.await.expect("it lands") }))
    }

    fn worn(known: &Entity<Known>, cx: &mut TestAppContext) -> Worn {
        cx.run_until_parked();
        known.read_with(cx, |known, _| known.get().worn_in(&on_the_network()))
    }

    fn logo(digest: [u8; 32]) -> Worn {
        Worn::Logo(NetworkMark::decoded(digest, SQUARE).expect("a square is drawn"))
    }

    #[gpui_kit::test]
    fn a_logo_is_worn_until_the_next_is_read_and_never_gives_way_to_nothing(
        cx: &mut TestAppContext,
    ) {
        let known = known(cx);
        let (first, second, third) = ([1; 32], [2; 32], [3; 32]);
        let (kept, read) = on_its_way();
        known.update(cx, |known, cx| known.recall(NETWORK, first, read, cx));
        assert_eq!(worn(&known, cx), Worn::Unread);
        kept.send(Ok(SQUARE.to_vec())).unwrap();
        assert_eq!(worn(&known, cx), logo(first));

        let (changed, read) = on_its_way();
        known.update(cx, |known, cx| known.bring(NETWORK, second, read, cx));
        assert_eq!(worn(&known, cx), logo(first), "the next is still read");
        changed.send(Ok(SQUARE.to_vec())).unwrap();
        assert_eq!(worn(&known, cx), logo(second));

        for unread in [Err(Phrase::as_is("no node")), Ok(b"no picture".to_vec())] {
            let (failed, read) = on_its_way();
            known.update(cx, |known, cx| known.bring(NETWORK, third, read, cx));
            failed.send(unread).unwrap();
            assert_eq!(worn(&known, cx), logo(second), "one that cannot be drawn");
        }
        known.update(cx, |known, cx| known.show(NETWORK, None, cx));
        assert_eq!(worn(&known, cx), Worn::Nothing, "the network has none now");
    }

    #[gpui_kit::test]
    fn what_the_network_says_stands_over_what_was_kept_and_read_after_it(cx: &mut TestAppContext) {
        let known = known(cx);
        let (none, newer) = (None, Some([2; 32]));
        for said in [none, newer] {
            let (kept, read) = on_its_way();
            known.update(cx, |known, cx| known.recall(NETWORK, [1; 32], read, cx));
            let says = said.and_then(|digest| NetworkMark::decoded(digest, SQUARE));
            known.update(cx, |known, cx| known.show(NETWORK, says, cx));
            kept.send(Ok(SQUARE.to_vec())).unwrap();
            assert_eq!(worn(&known, cx), said.map_or(Worn::Nothing, logo));
        }
    }

    #[gpui_kit::test]
    fn the_network_the_app_reaches_for_is_known_by_its_node(cx: &mut TestAppContext) {
        let known = known(cx);
        known.update(cx, |known, cx| {
            known.show(NETWORK, Some(NetworkMark::of_shade(1)), cx)
        });
        let reaching = |url: &str| SessionState {
            reaching: url.into(),
            ..SessionState::default()
        };
        known.read_with(cx, |known, _| {
            let worn = |url| known.get().worn_in(&reaching(url));
            assert_eq!(worn(NODE), Worn::Logo(NetworkMark::of_shade(1)));
            assert_eq!(worn("http://127.0.0.1:2"), Worn::Nothing);
        });
    }

    #[gpui_kit::test]
    fn a_network_with_a_kept_logo_is_unread_as_the_app_starts(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        backend::note_endpoint(
            backend::RecentEndpoint {
                url: NODE.into(),
                genesis: Some(NETWORK),
                ..backend::RecentEndpoint::default()
            },
            None,
        );
        backend::note_picture(&NETWORK, Some([9; 32]));
        let known = cx.update(|cx| cx.new(Known::load));
        let worn = known.read_with(cx, |known, _| known.get().worn_in(&on_the_network()));
        assert_eq!(worn, Worn::Unread);
    }
}
