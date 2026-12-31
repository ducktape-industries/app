//! The networks this device knows, one owner for the app: a record per chain (`backend::networks`) in the order they
//! stand on the rail, as prefs.json keeps them, and the pictures worn there as they are shown (`Wearer`). Every write of
//! them reaches `Known`, whichever thread made it, and every list of networks reads it. It keeps what each network says
//! for the app's own sentences and its programs' names too, and which of them is in front, whose words the app speaks.

use super::{End, SessionState};
use crate::backend::{self, WayThere};
use crate::locale::{self, Phrase, Tongue};
use crate::render::{FACE_SIDES, KeptPicture, LOGO_SIDES, Worn};
use crate::runtime::{Network, pictures};
use gpui_kit::{App, Context, Task};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use view_wire::methods::NetworkWords;

const UNNAMED: Phrase = crate::sentences::node;

/// Whose picture this device keeps, by the genesis of a network.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Wearer {
    /// The network itself: its logo.
    Network([u8; 32]),
    /// The account this device holds there.
    Holder([u8; 32]),
}

impl Wearer {
    fn sides(self) -> &'static [u32] {
        match self {
            Self::Network(_) => LOGO_SIDES,
            Self::Holder(_) => FACE_SIDES,
        }
    }

    fn stood_in_for_only_once_it_has_none(self) -> bool {
        matches!(self, Self::Holder(_))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnownState {
    pub networks: Vec<backend::NetworkRecord>,
    pub pictures: BTreeMap<Wearer, KeptPicture>,
    pub unread: BTreeSet<Wearer>,
}

impl KnownState {
    pub fn load() -> Self {
        Self {
            networks: backend::networks(),
            ..Self::default()
        }
    }

    fn chains(&self) -> BTreeSet<String> {
        (self.networks.iter())
            .filter_map(|record| record.chain())
            .collect()
    }

    fn unread_as_the_app_starts(&self) -> Vec<(Wearer, Option<[u8; 32]>)> {
        (self.networks.iter())
            .filter_map(|record| Some((record, record.genesis?)))
            .flat_map(|(record, genesis)| {
                let logo = record
                    .picture
                    .map(|digest| (Wearer::Network(genesis), Some(digest)));
                let holder = Wearer::Holder(genesis);
                let face = match (record.account, record.face) {
                    (None, _) | (Some(_), Some(backend::Face { picture: None })) => None,
                    (Some(_), None) => Some((holder, None)),
                    (Some(_), Some(face)) => Some((holder, face.picture)),
                };
                logo.into_iter().chain(face)
            })
            .collect()
    }

    fn of_genesis(&self, genesis: &[u8; 32]) -> Option<&backend::NetworkRecord> {
        (self.networks.iter()).find(|record| record.genesis.as_ref() == Some(genesis))
    }

    fn still_there(&self, wearer: Wearer, before: &Self) -> bool {
        let account = |known: &Self, genesis| known.of_genesis(genesis)?.account;
        match wearer {
            Wearer::Network(genesis) => self.of_genesis(&genesis).is_some(),
            Wearer::Holder(genesis) => {
                let held = account(self, &genesis);
                held.is_some() && held == account(before, &genesis)
            }
        }
    }

    pub(super) fn worn_by(&self, wearer: Wearer) -> Worn {
        match self.pictures.get(&wearer) {
            Some(picture) => Worn::Picture(picture.clone()),
            None if self.unread.contains(&wearer) => Worn::Unread,
            None => Worn::Nothing,
        }
    }

    pub fn network_of(&self, session: &SessionState) -> Option<[u8; 32]> {
        let reached_for = || self.record_at(&session.reaching)?.genesis;
        session.genesis.or_else(reached_for)
    }

    pub fn worn_in(&self, session: &SessionState) -> Worn {
        (self.network_of(session)).map_or(Worn::Nothing, |genesis| {
            self.worn_by(Wearer::Network(genesis))
        })
    }

    pub fn face_in(&self, session: &SessionState, account: u64) -> Worn {
        let held = self.network_of(session).filter(|genesis| {
            (self.of_genesis(genesis)).is_some_and(|record| record.account == Some(account))
        });
        held.map_or(Worn::Unread, |genesis| {
            self.worn_by(Wearer::Holder(genesis))
        })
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
            return Phrase::as_is(noded_client::endpoint::address_now(url));
        }
        self.network_at(url)
    }

    /// The network of the node at `url`, as a sentence names it.
    pub fn network_at(&self, url: &str) -> Phrase {
        (self.node(url))
            .map(|node| node.network)
            .filter(|network| !network.is_empty())
            .map_or_else(|| UNNAMED, Phrase::as_is)
    }

    /// Whether the node at `url` is one its network's link leads this device to.
    pub fn is_led_by_the_link(&self, url: &str) -> bool {
        backend::is_led_by_the_link(&self.networks, url)
    }

    /// What leads any other device to the network of the node at `url`, if anything does.
    pub fn lead_to(&self, url: &str) -> WayThere {
        backend::lead_to(&self.networks, url)
    }

    /// What opens `network` before a link to something in it does: none where this device keeps a node of it, or
    /// opens no network by its link.
    pub fn opens_first(&self, network: &ducklink::ChainId) -> Option<backend::BareLink> {
        let kept = super::nodes_of_chain(&self.networks, &network.to_string());
        backend::bare_link(network).filter(|_| kept.is_empty())
    }

    /// Whether this device knows by which computers the network of `genesis` is run.
    pub(super) fn knows_the_computers_of(&self, genesis: &[u8; 32]) -> bool {
        let mut networks = self.networks.iter();
        networks.any(|record| record.genesis.as_ref() == Some(genesis) && record.seated.is_some())
    }

    /// The account this device last held on the network of the node at `url`.
    pub fn account_at(&self, url: &str) -> Option<u64> {
        self.record_at(url)?.account
    }

    /// Whether the person said "Not now" to an account on the network of the node at `url`.
    pub(super) fn without_account(&self, url: &str) -> bool {
        (self.record_at(url)).is_some_and(|record| record.without_account)
    }

    fn record_at(&self, url: &str) -> Option<&backend::NetworkRecord> {
        (self.networks.iter()).find(|record| record.nodes.iter().any(|node| node.url == url))
    }

    pub(super) fn answered(&self, genesis: &[u8; 32]) -> Option<i64> {
        self.of_genesis(genesis)?.answered
    }

    pub(super) fn is_over(&self, genesis: &[u8; 32]) -> bool {
        let record = self.of_genesis(genesis);
        record.is_some_and(|record| record.ended.is_some())
    }

    pub fn end_in(&self, session: &SessionState) -> Option<End> {
        End::of(self.of_genesis(&self.network_of(session)?)?)
    }

    pub(super) fn block_time_at(&self, url: &str) -> Option<u64> {
        self.record_at(url)?.block_time_ms
    }

    pub fn door(&self, url: &str) -> Option<&backend::HeardDoor> {
        let nodes = &self.record_at(url)?.nodes;
        nodes.iter().find(|node| node.url == url)?.door.as_ref()
    }

    fn of_chain(&self, chain: &str) -> Option<&backend::NetworkRecord> {
        (self.networks.iter()).find(|record| record.chain().as_deref() == Some(chain))
    }

    #[cfg(feature = "reach")]
    pub(super) fn unvouched(&self, chain: &str, key: &str) -> Vec<(String, [u8; 32])> {
        let record = self.of_chain(chain).map(std::slice::from_ref);
        let held = backend::held_in(record.unwrap_or_default());
        let halo = (!held.is_empty()).then(backend::reach::key).flatten();
        let Some(halo) = halo else {
            return Vec::new();
        };
        held.into_iter()
            .filter(|held| !held.is_vouched_by(key, &halo))
            .map(|held| (held.url, held.pass.signed.access.node))
            .collect()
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

struct Coming {
    digest: [u8; 32],
    _read: Task<()>,
}

pub struct Known {
    state: KnownState,
    moves: u64,
    recalled: BTreeMap<Wearer, Task<()>>,
    coming: BTreeMap<Wearer, Coming>,
    words: backend::NetworksWords,
    in_front: Option<[u8; 32]>,
    spoken: Spoken,
}

/// What the app speaks with: the words of each network that has them in the language spoken, by its chain, and which of these is in front, if any.
#[derive(Default, PartialEq)]
struct Spoken {
    in_front: Option<String>,
    words: Vec<(String, Arc<NetworkWords>)>,
}

fn drawn(
    wearer: Wearer,
    digest: [u8; 32],
    read: pictures::Read,
    cx: &App,
) -> Task<Option<KeptPicture>> {
    cx.background_executor().spawn(async move {
        let decoded = read.await.and_then(|bytes| {
            let unfit = "the picture does not decode within the device's picture memory setting";
            let picture = KeptPicture::decoded(digest, &bytes, wearer.sides());
            picture.ok_or_else(|| Phrase::as_is(unfit))
        });
        let undrawn = |why: &Phrase| {
            tracing::warn!(
                target: "ducktape::app",
                reason = "kept_picture_unread",
                ?wearer,
                error = %why.english(),
                "the picture of a network or an account did not read or decode"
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
        cx.observe_global::<locale::Languages>(Self::speak).detach();
        let moves = backend::network_moves::count();
        let state = KnownState::load();
        tend(&state);
        let unread = state.unread_as_the_app_starts();
        let mut known = Self {
            state,
            moves,
            recalled: BTreeMap::new(),
            coming: BTreeMap::new(),
            words: backend::NetworksWords::load(),
            in_front: None,
            spoken: Spoken::default(),
        };
        known.speak(cx);
        for (wearer, kept) in unread {
            match kept {
                Some(digest) => known.recall(wearer, digest, pictures::kept_picture(digest), cx),
                None => _ = known.state.unread.insert(wearer),
            }
        }
        known
    }

    fn recall(
        &mut self,
        wearer: Wearer,
        digest: [u8; 32],
        read: pictures::Read,
        cx: &mut Context<Self>,
    ) {
        self.state.unread.insert(wearer);
        let drawn = drawn(wearer, digest, read, cx);
        let read = cx.spawn(async move |this, cx| {
            let picture = drawn.await;
            let _ = this.update(cx, |known, cx| {
                known.recalled.remove(&wearer);
                let waits_for_its_network =
                    picture.is_none() && wearer.stood_in_for_only_once_it_has_none();
                if waits_for_its_network {
                    return;
                }
                let still_unread = known.state.unread.remove(&wearer);
                if !still_unread {
                    return;
                }
                if let Some(picture) = picture {
                    known.state.pictures.insert(wearer, picture);
                }
                cx.notify();
            });
        });
        self.recalled.insert(wearer, read);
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

    pub(super) fn note_block_time(&mut self, genesis: &[u8; 32], ms: u64, cx: &mut Context<Self>) {
        let is_news =
            (self.state.of_genesis(genesis)).is_some_and(|record| record.block_time_ms != Some(ms));
        if is_news {
            backend::note_block_time(genesis, ms);
            self.reread(cx);
        }
    }

    pub(super) fn note_answered(
        &mut self,
        genesis: &[u8; 32],
        at: Option<i64>,
        cx: &mut Context<Self>,
    ) {
        let known = self.state.of_genesis(genesis);
        let is_news = known.is_some_and(|record| record.answered != at);
        if is_news {
            backend::note_answered(genesis, at);
            self.reread(cx);
        }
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

    pub(super) fn note_ways_there(
        &mut self,
        chain: &str,
        ways: &noded_client::identity::WaysThere,
        cx: &mut Context<Self>,
    ) {
        if backend::note_ways_there(chain, ways) {
            self.reread(cx);
        }
    }

    pub(super) fn note_ended(
        &mut self,
        chain: &str,
        ended: Option<noded_client::identity::Ended>,
        cx: &mut Context<Self>,
    ) -> bool {
        let ended = ended.map(|ended| backend::NetworkEnded {
            by: ended.by,
            name: ended.name,
            at: ended.at,
        });
        let is_news = backend::note_ended(chain, ended);
        if is_news {
            self.reread(cx);
        }
        is_news
    }

    #[cfg(feature = "reach")]
    pub(super) fn note_whereabouts(
        &mut self,
        chain: &str,
        said: &noded_client::wire::Whereabouts,
        cx: &mut Context<Self>,
    ) {
        if backend::by_link::note_whereabouts(chain, said) {
            self.reread(cx);
        }
    }

    pub fn note_without_account(&mut self, url: &str, cx: &mut Context<Self>) {
        backend::note_without_account(url);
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
        self.forget_all(&[url.to_owned()], cx);
    }

    pub fn forget_all(&mut self, urls: &[String], cx: &mut Context<Self>) {
        let known = self.state.chains();
        for url in urls {
            backend::forget_endpoint(url);
        }
        self.reread(cx);
        for left in known.difference(&self.state.chains()) {
            drop(crate::runtime::forget_writes(left));
        }
    }

    /// `node` answered at `url`: what is held to reach another node there is let go.
    #[cfg(feature = "reach")]
    pub(super) fn answered(&mut self, url: &str, node: &[u8], cx: &mut Context<Self>) {
        backend::drop_another(url, node);
        if let Ok(node) = node.try_into() {
            backend::note_node(url, node);
        }
        self.reread(cx);
    }

    /// A node of the network of `genesis` gave `card`.
    #[cfg(feature = "known-by")]
    pub(super) fn hears(
        &mut self,
        genesis: &[u8; 32],
        card: &backend::Card,
        cx: &mut Context<Self>,
    ) {
        backend::note_card(genesis, card);
        self.reread(cx);
    }

    #[cfg(not(feature = "known-by"))]
    pub(super) fn hears(&mut self, _: &[u8; 32], card: &backend::Card, _: &mut Context<Self>) {
        match *card {}
    }

    pub fn move_network(&mut self, node: &str, before: usize, cx: &mut Context<Self>) {
        backend::move_network(node, before);
        self.reread(cx);
    }

    pub(super) fn face(
        &mut self,
        chain: &str,
        network: &Arc<Network>,
        picture: Option<[u8; 32]>,
        cx: &mut Context<Self>,
    ) {
        let genesis = (self.state.of_chain(chain)).and_then(|record| record.genesis);
        if let Some(genesis) = genesis {
            self.wears(Wearer::Holder(genesis), network, picture, cx);
        }
    }

    pub(super) fn wears(
        &mut self,
        wearer: Wearer,
        network: &Arc<Network>,
        picture: Option<[u8; 32]>,
        cx: &mut Context<Self>,
    ) {
        let coming = self.coming.get(&wearer).map(|coming| coming.digest);
        let on_its_way = picture.is_some() && picture == coming;
        if on_its_way {
            return;
        }
        self.coming.remove(&wearer);
        let shown = self.state.pictures.get(&wearer).map(KeptPicture::digest);
        match picture {
            None => self.show(wearer, None, cx),
            Some(digest) if shown == Some(digest) => {}
            Some(digest) => self.bring(wearer, digest, pictures::picture_of(network, digest), cx),
        }
    }

    fn bring(
        &mut self,
        wearer: Wearer,
        digest: [u8; 32],
        read: pictures::Read,
        cx: &mut Context<Self>,
    ) {
        let drawn = drawn(wearer, digest, read, cx);
        let _read = cx.spawn(async move |this, cx| {
            let picture = drawn.await;
            let _ = this.update(cx, |known, cx| {
                known.coming.remove(&wearer);
                match picture {
                    Some(picture) => known.show(wearer, Some(picture), cx),
                    None => known.cannot_draw(wearer, cx),
                }
            });
        });
        self.coming.insert(wearer, Coming { digest, _read });
    }

    fn cannot_draw(&mut self, wearer: Wearer, cx: &mut Context<Self>) {
        let nothing_stood_in =
            wearer.stood_in_for_only_once_it_has_none() && self.state.unread.remove(&wearer);
        if nothing_stood_in {
            cx.notify();
        }
    }

    fn keep(&self, wearer: Wearer, digest: Option<[u8; 32]>) {
        match wearer {
            Wearer::Network(genesis) => {
                let record = self.state.of_genesis(&genesis);
                if record.and_then(|record| record.picture) != digest {
                    backend::note_picture(&genesis, digest);
                }
            }
            Wearer::Holder(genesis) => {
                let record = self.state.of_genesis(&genesis);
                let face = Some(backend::Face { picture: digest });
                if record.and_then(|record| record.face) != face {
                    backend::note_face(&genesis, digest);
                }
            }
        }
    }

    fn show(&mut self, wearer: Wearer, picture: Option<KeptPicture>, cx: &mut Context<Self>) {
        self.keep(wearer, picture.as_ref().map(KeptPicture::digest));
        let was_unread = self.state.unread.remove(&wearer);
        let stands = !was_unread && self.state.pictures.get(&wearer) == picture.as_ref();
        if stands {
            return;
        }
        let was = match picture {
            Some(picture) => self.state.pictures.insert(wearer, picture),
            None => self.state.pictures.remove(&wearer),
        };
        if let Some(was) = was {
            was.let_go(cx);
        }
        cx.notify();
    }

    /// The network of `genesis` has `words` now for the app's own sentences and for what its views' manifests show.
    pub fn says(&mut self, genesis: &[u8; 32], words: NetworkWords, cx: &mut Context<Self>) {
        if self.state.of_genesis(genesis).is_some() {
            self.words.note(genesis, words);
            self.speak(cx);
            cx.notify();
        }
    }

    /// The languages a reader may choose beside those the app brings, each by its tag and its own name.
    pub fn languages(&self) -> Vec<(String, String)> {
        self.words.languages(&self.state.networks)
    }

    pub fn stands_in_front(&mut self, network: Option<[u8; 32]>, cx: &mut Context<Self>) {
        if self.in_front != network {
            self.in_front = network;
            self.speak(cx);
        }
    }

    fn speak(&mut self, cx: &mut Context<Self>) {
        let wanted = Tongue::wanted(&locale::languages(cx));
        let words = self.words.wanted_most(&self.state.networks, &wanted);
        let record = (self.in_front).and_then(|genesis| self.state.of_genesis(&genesis));
        let in_front = record.and_then(backend::NetworkRecord::chain);
        let in_front = in_front.filter(|front| words.iter().any(|(chain, _)| chain == front));
        let speaks = Spoken { in_front, words };
        if speaks == self.spoken {
            return;
        }
        let said: Vec<_> = (speaks.words.iter())
            .filter_map(|(chain, words)| Some((chain.as_str(), words.said.as_ref()?)))
            .collect();
        locale::networks_say(speaks.in_front.as_deref().unwrap_or_default(), &said, cx);
        self.spoken = speaks;
    }

    /// The records as they stand, when they moved since they were read.
    pub fn reread(&mut self, cx: &mut Context<Self>) {
        let moves = backend::network_moves::count();
        if moves == self.moves {
            return;
        }
        self.moves = moves;
        let mut next = KnownState::load();
        tend(&next);
        let stays = |wearer: &Wearer| next.still_there(*wearer, &self.state);
        let (pictures, left): (BTreeMap<_, _>, BTreeMap<_, _>) =
            (self.state.pictures.clone().into_iter()).partition(|(wearer, _)| stays(wearer));
        let newly_held = (next.unread_as_the_app_starts().into_iter())
            .map(|(wearer, _)| wearer)
            .filter(|wearer| wearer.stood_in_for_only_once_it_has_none() && !stays(wearer));
        let unread = (self.state.unread.iter().copied().filter(stays))
            .chain(newly_held)
            .collect();
        self.recalled.retain(|wearer, _| stays(wearer));
        self.coming.retain(|wearer, _| stays(wearer));
        (next.pictures, next.unread) = (pictures, unread);
        for picture in left.into_values() {
            picture.let_go(cx);
        }
        if next != self.state {
            self.state = next;
            self.words.keep(&self.state.networks);
            self.speak(cx);
            cx.notify();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, state: KnownState, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }
}

/// Has what this device signs at each network name its own blocks, and each reached from anywhere.
#[cfg(feature = "known-by")]
fn tend(known: &KnownState) {
    backend::known_by::tend(&known.networks);
    #[cfg(feature = "reach")]
    backend::reach::tend(&known.networks);
}

#[cfg(not(feature = "known-by"))]
fn tend(_: &KnownState) {}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::channel::oneshot;
    use gpui_kit::{AppContext as _, Entity, TestAppContext};
    use view_wire::methods::{NetworkLine, NetworkSaid, NumbersWritten};

    const NETWORK: [u8; 32] = [1; 32];
    const LOGO: Wearer = Wearer::Network(NETWORK);
    const FACE: Wearer = Wearer::Holder(NETWORK);
    const NODE: &str = "http://127.0.0.1:1";
    const SQUARE: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><path d="M0 0h8v8H0z"/></svg>"#;

    fn on_the_network() -> SessionState {
        SessionState {
            genesis: Some(NETWORK),
            ..SessionState::default()
        }
    }

    fn state() -> KnownState {
        KnownState::reached(vec![backend::RecentEndpoint {
            url: NODE.into(),
            genesis: Some(NETWORK),
            ..backend::RecentEndpoint::default()
        }])
    }

    fn known(cx: &mut TestAppContext) -> Entity<Known> {
        cx.new(|_| Known {
            state: state(),
            moves: backend::network_moves::count(),
            recalled: BTreeMap::new(),
            coming: BTreeMap::new(),
            words: backend::NetworksWords::default(),
            in_front: None,
            spoken: Spoken::default(),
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
        Worn::Picture(KeptPicture::decoded(digest, SQUARE, LOGO_SIDES).expect("a square is drawn"))
    }

    #[gpui_kit::test]
    fn a_logo_is_worn_until_the_next_is_read_and_never_gives_way_to_nothing(
        cx: &mut TestAppContext,
    ) {
        let known = known(cx);
        let (first, second, third) = ([1; 32], [2; 32], [3; 32]);
        let (kept, read) = on_its_way();
        known.update(cx, |known, cx| known.recall(LOGO, first, read, cx));
        assert_eq!(worn(&known, cx), Worn::Unread);
        kept.send(Ok(SQUARE.to_vec())).unwrap();
        assert_eq!(worn(&known, cx), logo(first));

        let (changed, read) = on_its_way();
        known.update(cx, |known, cx| known.bring(LOGO, second, read, cx));
        assert_eq!(worn(&known, cx), logo(first), "the next is still read");
        changed.send(Ok(SQUARE.to_vec())).unwrap();
        assert_eq!(worn(&known, cx), logo(second));

        for unread in [Err(Phrase::as_is("no node")), Ok(b"no picture".to_vec())] {
            let (failed, read) = on_its_way();
            known.update(cx, |known, cx| known.bring(LOGO, third, read, cx));
            failed.send(unread).unwrap();
            assert_eq!(worn(&known, cx), logo(second), "one that cannot be drawn");
        }
        known.update(cx, |known, cx| known.show(LOGO, None, cx));
        assert_eq!(worn(&known, cx), Worn::Nothing, "the network has none now");
    }

    #[gpui_kit::test]
    fn what_the_network_says_stands_over_what_was_kept_and_read_after_it(cx: &mut TestAppContext) {
        let known = known(cx);
        let (none, newer) = (None, Some([2; 32]));
        for said in [none, newer] {
            let (kept, read) = on_its_way();
            known.update(cx, |known, cx| known.recall(LOGO, [1; 32], read, cx));
            let says = said.and_then(|digest| KeptPicture::decoded(digest, SQUARE, LOGO_SIDES));
            known.update(cx, |known, cx| known.show(LOGO, says, cx));
            kept.send(Ok(SQUARE.to_vec())).unwrap();
            assert_eq!(worn(&known, cx), said.map_or(Worn::Nothing, logo));
        }
    }

    fn words(language: &str, line: &str) -> NetworkWords {
        NetworkWords {
            languages: Vec::new(),
            said: Some(NetworkSaid {
                language: language.into(),
                numbers: NumbersWritten {
                    plurals: String::new(),
                    between: ".".into(),
                    zero: "0".into(),
                    last: 3,
                    others: 3,
                    least: 1,
                },
                lines: vec![NetworkLine {
                    of: "ducktape-host".into(),
                    name: "it_stopped_answering".into(),
                    english: "it stopped answering".into(),
                    line: line.into(),
                }],
            }),
        }
    }

    #[gpui_kit::test]
    fn a_language_chosen_later_is_spoken_in_the_words_a_network_left_here(cx: &mut TestAppContext) {
        let dutch = words("nl", "het antwoordt niet meer");
        let known = cx.new(Known::load);
        let reached = state();
        known.update(cx, |known, cx| {
            known.seed(reached, cx);
            known.says(&NETWORK, dutch, cx);
        });
        let spoken = |cx: &mut TestAppContext, language: &str| {
            cx.update(|cx| locale::choose(Some(language), cx));
            cx.run_until_parked();
            cx.update(|cx| say!(Tongue::of(cx), it_stopped_answering))
        };
        assert_eq!(spoken(cx, "en"), "it stopped answering");
        assert_eq!(spoken(cx, "nl-BE"), "het antwoordt niet meer");
        assert_eq!(spoken(cx, "en"), "it stopped answering");
    }

    #[gpui_kit::test]
    fn the_app_speaks_korean_as_the_network_in_front_words_it_until_that_takes_its_line_back(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| locale::choose(Some("ko"), cx));
        let known = cx.new(Known::load);
        let reached = state();
        let spoken = |cx: &mut TestAppContext| {
            cx.run_until_parked();
            cx.update(|cx| say!(Tongue::of(cx), it_stopped_answering))
        };
        known.update(cx, |known, cx| {
            known.seed(reached, cx);
            known.says(&NETWORK, words("ko", "대답이 없네요"), cx);
        });
        assert_eq!(spoken(cx), "응답이 멈췄습니다", "another is in front");
        known.update(cx, |known, cx| known.stands_in_front(Some(NETWORK), cx));
        assert_eq!(spoken(cx), "대답이 없네요");
        known.update(cx, |known, cx| {
            known.says(&NETWORK, NetworkWords::default(), cx)
        });
        assert_eq!(spoken(cx), "응답이 멈췄습니다");
    }

    #[gpui_kit::test]
    fn the_network_the_app_reaches_for_is_known_by_its_node(cx: &mut TestAppContext) {
        let known = known(cx);
        known.update(cx, |known, cx| {
            known.show(LOGO, Some(KeptPicture::of_shade(1)), cx)
        });
        let reaching = |url: &str| SessionState {
            reaching: url.into(),
            ..SessionState::default()
        };
        known.read_with(cx, |known, _| {
            let worn = |url| known.get().worn_in(&reaching(url));
            assert_eq!(worn(NODE), Worn::Picture(KeptPicture::of_shade(1)));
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

    fn holds(known: &Entity<Known>, account: u64, cx: &mut TestAppContext) {
        let holder = backend::Holder {
            key: "ab".into(),
            name: "ada".into(),
        };
        known.update(cx, |known, cx| {
            known.note_account(NODE, Some((account, holder)), cx)
        });
    }

    fn face_of(account: u64, known: &Entity<Known>, cx: &mut TestAppContext) -> Worn {
        cx.run_until_parked();
        known.read_with(cx, |known, _| {
            known.get().face_in(&on_the_network(), account)
        })
    }

    fn reached_and_held(account: u64, cx: &mut TestAppContext) -> Entity<Known> {
        cx.executor().allow_parking();
        let node = backend::RecentEndpoint {
            url: NODE.into(),
            network: "home".into(),
            genesis: Some(NETWORK),
            ..backend::RecentEndpoint::default()
        };
        backend::note_endpoint(node, None);
        let known = cx.update(|cx| cx.new(Known::load));
        holds(&known, account, cx);
        known
    }

    fn started_again(cx: &mut TestAppContext) -> Entity<Known> {
        cx.update(|cx| cx.new(Known::load))
    }

    #[gpui_kit::test]
    fn nothing_stands_in_for_a_face_until_its_network_says_it_has_none(cx: &mut TestAppContext) {
        let known = reached_and_held(18, cx);
        assert_eq!(face_of(18, &known, cx), Worn::Unread, "nobody has said yet");
        known.update(cx, |known, cx| known.show(FACE, None, cx));
        assert_eq!(face_of(18, &known, cx), Worn::Nothing);
        assert_eq!(face_of(7, &known, cx), Worn::Unread, "another's");
        let known = started_again(cx);
        assert_eq!(
            face_of(18, &known, cx),
            Worn::Nothing,
            "as it was last said"
        );
        holds(&known, 7, cx);
        assert_eq!(
            face_of(7, &known, cx),
            Worn::Unread,
            "nobody has said of it"
        );
        assert_eq!(
            backend::networks()[0].face,
            None,
            "and what was said of the last one is not kept for it"
        );
    }

    #[gpui_kit::test]
    fn a_face_is_awaited_while_it_is_read_and_stays_until_the_next_is(cx: &mut TestAppContext) {
        let known = reached_and_held(18, cx);
        let (first, second) = ([2; 32], [3; 32]);
        let (lands, read) = on_its_way();
        known.update(cx, |known, cx| known.bring(FACE, first, read, cx));
        assert_eq!(face_of(18, &known, cx), Worn::Unread, "it is still read");
        assert_eq!(backend::networks()[0].face, None, "kept before it is drawn");
        lands.send(Ok(SQUARE.to_vec())).unwrap();
        assert_eq!(face_of(18, &known, cx), logo(first));
        let kept = backend::networks()[0].face.expect("it is kept");
        assert_eq!(kept.picture, Some(first));

        let (changed, read) = on_its_way();
        known.update(cx, |known, cx| known.bring(FACE, second, read, cx));
        holds(&known, 18, cx);
        assert_eq!(
            face_of(18, &known, cx),
            logo(first),
            "the next is still read"
        );
        changed.send(Ok(SQUARE.to_vec())).unwrap();
        assert_eq!(face_of(18, &known, cx), logo(second));

        known.update(cx, |known, cx| known.show(FACE, None, cx));
        assert_eq!(face_of(18, &known, cx), Worn::Nothing, "it was taken off");
    }

    #[gpui_kit::test]
    fn what_stands_for_a_face_shows_once_its_first_picture_cannot_be_drawn(
        cx: &mut TestAppContext,
    ) {
        let known = reached_and_held(18, cx);
        let not_held = || Err(Phrase::as_is("not held"));
        let none_yet = [
            (Worn::Unread, not_held()),
            (Worn::Nothing, not_held()),
            (Worn::Nothing, Ok(b"no picture".to_vec())),
        ];
        for (while_it_is_read, unread) in none_yet {
            let (failed, read) = on_its_way();
            known.update(cx, |known, cx| known.bring(FACE, [2; 32], read, cx));
            assert_eq!(face_of(18, &known, cx), while_it_is_read);
            failed.send(unread).unwrap();
            assert_eq!(face_of(18, &known, cx), Worn::Nothing);
        }
        let (lands, read) = on_its_way();
        known.update(cx, |known, cx| known.bring(FACE, [2; 32], read, cx));
        assert_eq!(face_of(18, &known, cx), Worn::Nothing, "asked for again");
        lands.send(Ok(SQUARE.to_vec())).unwrap();
        assert_eq!(face_of(18, &known, cx), logo([2; 32]));
    }

    #[gpui_kit::test]
    fn a_kept_face_whose_file_is_gone_waits_for_its_network_with_nothing_in_its_place(
        cx: &mut TestAppContext,
    ) {
        let known = reached_and_held(18, cx);
        backend::note_face(&NETWORK, Some([9; 32]));
        let (gone, read) = on_its_way();
        known.update(cx, |known, cx| known.recall(FACE, [9; 32], read, cx));
        gone.send(Err(Phrase::as_is("not kept"))).unwrap();
        assert_eq!(face_of(18, &known, cx), Worn::Unread);
        known.update(cx, |known, cx| known.show(FACE, None, cx));
        assert_eq!(face_of(18, &known, cx), Worn::Nothing);
    }

    #[gpui_kit::test]
    fn a_kept_face_still_being_read_is_let_go_with_the_account_that_wore_it(
        cx: &mut TestAppContext,
    ) {
        let known = reached_and_held(18, cx);
        let (kept, read) = on_its_way();
        known.update(cx, |known, cx| known.recall(FACE, [9; 32], read, cx));
        holds(&known, 7, cx);
        assert_eq!(face_of(7, &known, cx), Worn::Unread);
        assert!(
            kept.is_canceled(),
            "another account's picture is still read"
        );
        let (failed, read) = on_its_way();
        known.update(cx, |known, cx| known.bring(FACE, [2; 32], read, cx));
        failed.send(Err(Phrase::as_is("not held"))).unwrap();
        assert_eq!(face_of(7, &known, cx), Worn::Nothing);
    }

    #[gpui_kit::test]
    fn a_picture_on_its_way_is_not_asked_for_again_by_the_same_word(cx: &mut TestAppContext) {
        let known = reached_and_held(18, cx);
        let chain = crate::runtime::chain_named("home", &NETWORK);
        let network = Network::new();
        let (lands, read) = on_its_way();
        known.update(cx, |known, cx| {
            known.bring(FACE, [2; 32], read, cx);
            known.face(&chain, &network, Some([2; 32]), cx);
        });
        lands.send(Ok(SQUARE.to_vec())).unwrap();
        assert_eq!(face_of(18, &known, cx), logo([2; 32]));
        let (stopped, read) = on_its_way();
        known.update(cx, |known, cx| {
            known.bring(FACE, [3; 32], read, cx);
            known.face(&chain, &network, Some([2; 32]), cx);
        });
        assert_eq!(face_of(18, &known, cx), logo([2; 32]));
        assert!(
            stopped.is_canceled(),
            "a picture no longer named is still read"
        );
    }
}
