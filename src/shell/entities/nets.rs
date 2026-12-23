//! Every network this app process holds, one `Net` for each by its chain: the launch's, each one the
//! device keeps, and each a window asks for, let go once none shows it and none is kept. Which one is
//! in front and which ones show are `Windows`' to say, read there as it moves and never kept here.
use super::open_networks::OpenNetworks;
use super::{Common, Net, OpenedUp, Slice, Teardown, Windows};
use crate::backend::NodeStatus;
use ducktape_host::backend::{NetworkPlace, quickchat};
use ducktape_host::session::{Derived, Reads, StatusSource, Visit};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EntityId, EventEmitter, Subscription, WeakEntity,
};
use std::collections::BTreeMap;

pub(crate) type AskedNets = Derived<Vec<(String, Net)>>;

fn asked_nets(held: &[Net], reads: &Reads) -> Vec<(String, Net)> {
    let mut asked: Vec<(String, Net)> = Vec::new();
    for net in held {
        if !reads.read(&net.rail).runs(quickchat::PROGRAM) {
            continue;
        }
        let chain = reads.read(&net.session).get().chain.clone();
        let unlisted = asked.iter().all(|(other, _)| *other != chain);
        if unlisted & !chain.is_empty() {
            asked.push((chain, net.clone()));
        }
    }
    asked
}

/// What moved among the Nets held.
pub(crate) enum NetsEvent {
    /// A Net is held from now on.
    Held(Net),
    /// A Net is held no more: disconnected, its seats placed nowhere.
    Dropped(Net),
    /// A Net's teardown ended: its network left and its node forgotten.
    TornDown(Net),
    /// A Net reached a network open on screen that has not connected since the app started.
    Reopened(Net, String),
}

/// One Net held: the chain it was asked for, the chain the device keeps it for, and what this
/// entity hears of it.
struct Held {
    net: Net,
    asked_for: Option<String>,
    kept_for: Option<String>,
    _heard: [Subscription; 2],
}

/// The one owner of the Nets this app process holds.
pub(crate) struct Nets {
    common: Common,
    held: Vec<Held>,
    windows: Option<(WeakEntity<Windows>, [Subscription; 2])>,
    open: OpenNetworks,
    copies: BTreeMap<String, Option<std::path::PathBuf>>,
    slice: Entity<Slice<Vec<Net>>>,
    asked: Entity<AskedNets>,
    _known: Subscription,
}

impl EventEmitter<NetsEvent> for Nets {}

pub(super) fn chain_bound_to(net: &Net, cx: &App) -> Option<String> {
    let session_chain = net.session.read(cx).get().chain.clone();
    let network_chain = net.network.chain().map(str::to_owned);
    network_chain.or_else(|| Some(session_chain).filter(|chain| !chain.is_empty()))
}

fn is_bound_to(net: &Net, chain: &str, cx: &App) -> bool {
    let network_chain = net.network.chain() == Some(chain);
    let session_chain = net.session.read(cx).get().chain == chain;
    network_chain | session_chain
}

impl Nets {
    pub(crate) fn new(common: Common, launch: Net, cx: &mut Context<Self>) -> Self {
        let known = cx.observe(&common.known, |this, _, cx| this.known_moved(cx));
        let slice = cx.new(|_| Slice::new(Vec::new()));
        let held = slice.clone();
        let asked =
            cx.new(|cx| Derived::new(move |reads| asked_nets(reads.read(&held).get(), reads), cx));
        let mut this = Self {
            common,
            held: Vec::new(),
            windows: None,
            open: OpenNetworks::load(cx),
            copies: BTreeMap::new(),
            slice,
            asked,
            _known: known,
        };
        this.hold_net(launch, None, None, cx);
        this
    }

    pub(super) fn follow(&mut self, windows: &Entity<Windows>, cx: &mut Context<Self>) {
        let heard = [
            cx.observe(windows, |this, _, cx| {
                this.drop_unheld(cx);
                this.keep_open(cx);
            }),
            cx.subscribe(windows, |this, _, _: &OpenedUp, cx| {
                for net in this.held() {
                    this.reopen_moved(net.session.entity_id(), cx);
                }
            }),
        ];
        self.windows = Some((windows.downgrade(), heard));
    }

    fn app_waits_to_be_opened(&self, cx: &App) -> bool {
        let windows = (self.windows.as_ref()).and_then(|(windows, _)| windows.upgrade());
        windows.is_some_and(|windows| windows.read(cx).waits_to_be_opened())
    }

    fn shown(&self, cx: &App) -> Vec<Net> {
        let windows = self
            .windows
            .as_ref()
            .and_then(|(windows, _)| windows.upgrade());
        windows.map_or_else(Vec::new, |windows| windows.read(cx).shown_nets())
    }

    pub(crate) fn held(&self) -> Vec<Net> {
        self.held.iter().map(|held| held.net.clone()).collect()
    }

    pub(crate) fn slice(&self) -> Entity<Slice<Vec<Net>>> {
        self.slice.clone()
    }

    pub(crate) fn asked(&self) -> Entity<AskedNets> {
        self.asked.clone()
    }

    pub(crate) fn of_chain(&self, chain: &str, cx: &App) -> Option<Net> {
        let asked = (self.held.iter()).find(|held| held.asked_for.as_deref() == Some(chain));
        let bound = || (self.held.iter()).find(|held| is_bound_to(&held.net, chain, cx));
        asked.or_else(bound).map(|held| held.net.clone())
    }

    pub(crate) fn copy_of(&self, chain: &str) -> Option<Option<std::path::PathBuf>> {
        #[cfg(not(target_arch = "wasm32"))]
        let profile = crate::profile::of_chain(chain).ok()?;
        #[cfg(target_arch = "wasm32")]
        let profile = chain.to_owned();
        self.copies.get(&profile).cloned()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn copy_held(&mut self, profile: String, socket: Option<std::path::PathBuf>) {
        self.copies.insert(profile, socket);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn copy_freed(&mut self, profile: &str) {
        self.copies.remove(profile);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn reopen(&mut self, chain: String, node: String, cx: &mut Context<Self>) {
        self.open.reopen(&chain, node, cx);
    }

    pub(crate) fn in_front(&self) -> Option<(String, String)> {
        self.open.in_front()
    }

    pub(crate) fn open_chain_of_node(&self, node: &str) -> Option<String> {
        self.open.chain_of_node(node)
    }

    pub(crate) fn quit(&mut self) {
        self.open.quit();
    }

    fn chain_of_net(&self, net: &Net, cx: &App) -> Option<String> {
        let held = self.held.iter().find(|held| held.net == *net);
        let asked = held.and_then(|held| held.asked_for.clone().or_else(|| held.kept_for.clone()));
        asked.or_else(|| chain_bound_to(net, cx))
    }

    pub(crate) fn make(&mut self, asked_for: Option<String>, cx: &mut Context<Self>) -> Net {
        let net = Net::new(&self.common, crate::runtime::Network::new(), cx);
        self.hold_net(net.clone(), asked_for, None, cx);
        net
    }

    pub(crate) fn kept(&mut self, chain: String, node: String, cx: &mut Context<Self>) -> Net {
        match self.of_chain(&chain, cx) {
            Some(net) => net,
            None => self.connect_kept(chain, node, cx),
        }
    }

    /// `chain`'s Net for a click that names it: the one held, or one made now of a network this
    /// device keeps, which a launch connects only after the one in front.
    pub(crate) fn known_by_chain(&mut self, chain: &str, cx: &mut Context<Self>) -> Option<Net> {
        if let Some(net) = self.of_chain(chain, cx) {
            return Some(net);
        }
        let node = self.kept_networks(cx).remove(chain)?;
        Some(self.connect_kept(chain.to_owned(), node, cx))
    }

    /// `net` had a window open at the last quit and has not connected since.
    pub(crate) fn reopens(&self, net: &Net, cx: &App) -> bool {
        (self.chain_of_net(net, cx)).is_some_and(|chain| self.open.waits(&chain))
    }

    /// The console moved on from `net`: a network still to open again since the launch is not.
    pub(crate) fn passed_over(&mut self, net: &Net, cx: &App) {
        if let Some(chain) = self.chain_of_net(net, cx) {
            self.open.passed_over(&chain);
        }
    }

    pub(crate) fn visit(
        &mut self,
        guest: crate::runtime::Guest,
        visit: Visit,
        cx: &mut Context<Self>,
    ) -> Net {
        let net = self.make(None, cx);
        net.network.host_as_guest(guest);
        net.account
            .update(cx, |held, cx| held.host_as_guest(visit, cx));
        net
    }

    pub(crate) fn connect_at(
        net: &Net,
        node: String,
        source: StatusSource,
        answered: Option<NodeStatus>,
        cx: &mut App,
    ) {
        net.session.update(cx, |session, cx| match answered {
            Some(status) => session.connect_answered_by(node, source, status, cx),
            None => session.connect_through(node, source, cx),
        });
    }

    pub(crate) fn start(
        &mut self,
        launch: &Net,
        node: Option<String>,
        chain: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let held = self.held.iter_mut().find(|held| held.net == *launch);
        if let Some(held) = held.filter(|_| chain.is_some()) {
            held.asked_for = chain;
        }
        if let Some(node) = node {
            (launch.session).update(cx, |session, cx| session.connect(node, cx));
        }
        self.sync_recent(launch, cx);
    }

    pub(crate) fn sync_recent(&mut self, front: &Net, cx: &mut Context<Self>) {
        if front.session.read(cx).get().connecting {
            return;
        }
        for (chain, node) in self.kept_networks(cx) {
            let held = self.copy_of(&chain).is_some() | self.of_chain(&chain, cx).is_some();
            if !held {
                self.connect_kept(chain, node, cx);
            }
        }
    }

    fn known_moved(&mut self, cx: &mut Context<Self>) {
        self.drop_unheld(cx);
        self.sync_shown(cx);
    }

    fn sync_shown(&mut self, cx: &mut Context<Self>) {
        if let Some(front) = self.shown(cx).first() {
            self.sync_recent(front, cx);
        }
    }

    fn kept_networks(&self, cx: &App) -> BTreeMap<String, String> {
        let networks = &self.common.known.read(cx).get().networks;
        let known = ducktape_host::session::known_networks(networks)
            .into_iter()
            .filter_map(|network| Some((network.chain()?, network.node().to_owned())));
        self.open.waiting().into_iter().chain(known).collect()
    }

    fn connect_kept(&mut self, chain: String, node: String, cx: &mut Context<Self>) -> Net {
        let net = Net::new(&self.common, crate::runtime::Network::new(), cx);
        net.account.update(cx, |account, _| account.hold_key());
        self.hold_net(net.clone(), Some(chain.clone()), Some(chain), cx);
        net.session
            .update(cx, |session, cx| session.connect(node, cx));
        net
    }

    fn hold_net(
        &mut self,
        net: Net,
        asked_for: Option<String>,
        kept_for: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let id = net.session.entity_id();
        let heard = [
            cx.observe(&net.session, move |this, _, cx| {
                this.reopen_moved(id, cx);
                this.keep_open(cx);
                this.sync_shown(cx);
            }),
            cx.observe(&net.teardown, move |this, teardown, cx| {
                this.teardown_moved(id, &teardown, cx)
            }),
        ];
        self.held.push(Held {
            net: net.clone(),
            asked_for,
            kept_for,
            _heard: heard,
        });
        self.held_moved(cx);
        cx.emit(NetsEvent::Held(net));
    }

    pub(super) fn held_of(&self, id: EntityId) -> Option<Net> {
        (self.held.iter())
            .map(|held| &held.net)
            .find(|net| net.session.entity_id() == id)
            .cloned()
    }

    fn held_moved(&mut self, cx: &mut Context<Self>) {
        let held = self.held();
        (self.slice).update(cx, |slice, cx| _ = slice.set(held, cx));
        cx.notify();
    }

    fn drop_unheld(&mut self, cx: &mut Context<Self>) {
        let shown = self.shown(cx);
        if shown.is_empty() {
            return;
        }
        let gone = self.unheld(&shown, cx);
        if gone.is_empty() {
            return;
        }
        self.held_moved(cx);
        for net in gone {
            net.seats
                .update(cx, |seats, cx| seats.place(BTreeMap::new(), cx));
            net.session.update(cx, |session, cx| session.disconnect(cx));
            cx.emit(NetsEvent::Dropped(net));
        }
    }

    fn unheld(&mut self, on_screen: &[Net], cx: &App) -> Vec<Net> {
        let kept = self.kept_networks(cx);
        let (mut held, mut gone, mut claimed) = (Vec::new(), Vec::new(), Vec::new());
        for one in std::mem::take(&mut self.held) {
            let chain = (one.kept_for.clone()).or_else(|| chain_bound_to(&one.net, cx));
            let kept_for = chain
                .filter(|chain| kept.contains_key(chain))
                .filter(|chain| !claimed.contains(chain));
            let shown = on_screen.contains(&one.net);
            match (kept_for, shown) {
                (Some(chain), _) => {
                    claimed.push(chain);
                    held.push(one);
                }
                (None, true) => held.push(one),
                (None, false) => gone.push(one.net),
            }
        }
        self.held = held;
        gone
    }

    fn reopen_moved(&mut self, id: EntityId, cx: &mut Context<Self>) {
        if self.app_waits_to_be_opened(cx) {
            return;
        }
        let Some(net) = self.held_of(id) else {
            return;
        };
        let state = net.session.read(cx).get();
        if !state.connected {
            return;
        }
        let chain = state.chain.clone();
        if !self.open.waits(&chain) {
            return;
        }
        cx.emit(NetsEvent::Reopened(net, chain));
    }

    fn keep_open(&mut self, cx: &mut Context<Self>) {
        let mut shown_chains = Vec::new();
        let shown = self.shown(cx);
        let Some(front) = shown.first().cloned() else {
            return;
        };
        self.tell_the_center(&front, cx);
        if self.app_waits_to_be_opened(cx) {
            return;
        }
        for net in shown {
            let guest = net.account.read(cx).is_guest();
            let Some(chain) = chain_bound_to(&net, cx).filter(|_| !guest) else {
                continue;
            };
            let state = net.session.read(cx).get();
            let node = Some(state.connected_rpc.clone()).filter(|_| state.connected);
            let node = node.filter(|node| !node.is_empty());
            if let Some(node) = node {
                let in_front = net == front;
                self.open.opened(&chain, node, in_front, cx);
            }
            shown_chains.push(chain);
        }
        if let Some(chain) = self.chain_of_net(&front, cx) {
            self.open.front(&chain, cx);
        }
        self.open.close_all_but(&shown_chains, cx);
    }

    /// The notification centre hears which network the console shows: a banner of another one has
    /// a button for the other place it may open in. In separate windows nothing opens in a console,
    /// and a browser's tab has no other place.
    fn tell_the_center(&self, front: &Net, cx: &App) {
        let windows = (self.windows.as_ref()).and_then(|(windows, _)| windows.upgrade());
        let has_windows = cfg!(not(target_arch = "wasm32"));
        let in_a_console =
            has_windows & windows.is_some_and(|windows| !windows.read(cx).headless());
        let shown = || chain_bound_to(front, cx).or_else(|| self.chain_of_net(front, cx));
        self.common.center.lock().console = in_a_console.then(shown).flatten();
    }

    fn teardown_moved(
        &mut self,
        id: EntityId,
        teardown: &Entity<Teardown>,
        cx: &mut Context<Self>,
    ) {
        if !teardown.read(cx).get().all_gone() {
            return;
        }
        let Some(net) = self.held_of(id) else {
            return;
        };
        let Some(ended) = teardown.read(cx).get().ends.clone() else {
            return;
        };
        teardown.update(cx, |teardown, cx| teardown.close(cx));
        let state = net.session.read(cx).get();
        let in_hand = NetworkPlace {
            network: state.network.clone(),
            founded: state.founded,
            genesis: state.genesis,
        };
        let ended = NetworkPlace::from(&ended);
        if !ended.is(&in_hand) {
            return self.forget_network(&ended, cx);
        }
        let url = state.connected_rpc.clone();
        net.session
            .update(cx, |session, cx| session.forget(&url, cx));
        let in_front = self.shown(cx).first() == Some(&net);
        if !in_front {
            net.session.update(cx, |session, cx| session.disconnect(cx));
        }
        cx.emit(NetsEvent::TornDown(net));
    }

    fn forget_network(&self, ended: &NetworkPlace, cx: &mut Context<Self>) {
        let known = self.common.known.clone();
        let networks = ducktape_host::session::known_networks(&known.read(cx).get().networks);
        let of_it = networks.iter().filter(|network| network.place().is(ended));
        let nodes = of_it.flat_map(|network| &network.nodes);
        let urls: Vec<String> = nodes.map(|node| node.url.clone()).collect();
        for url in urls {
            known.update(cx, |known, cx| known.forget(&url, cx));
        }
    }

    #[cfg(test)]
    pub(in crate::shell) fn open_in_front_order(&self) -> Vec<String> {
        self.open.in_front_order()
    }

    #[cfg(test)]
    pub(in crate::shell) fn recent_held(&self, cx: &App) -> usize {
        let kept = self.kept_networks(cx);
        let chains = (self.held.iter())
            .filter_map(|held| (held.kept_for.clone()).or_else(|| chain_bound_to(&held.net, cx)));
        chains
            .filter(|chain| kept.contains_key(chain))
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }
}
