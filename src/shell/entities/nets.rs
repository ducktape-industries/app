//! Every network this app process holds, one `Net` for each by its chain, whatever the windows
//! show: the launch's, each one the device keeps (connected whether shown or not, its key opened
//! once a window shows it), and each a window asks for, let go once none shows it and none is kept.
//! It owns the networks open on screen (`OpenNetworks`): what its windows show, never what it holds.
use super::open_networks::OpenNetworks;
use super::{Common, Net, Slice, Teardown};
use crate::backend::NodeStatus;
use ducktape_host::session::{StatusSource, Visit};
use gpui_kit::{App, AppContext as _, Context, Entity, EntityId, EventEmitter, Subscription};
use std::collections::BTreeMap;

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
    console: Net,
    shown: Vec<Net>,
    open: OpenNetworks,
    copies: BTreeMap<String, Option<std::path::PathBuf>>,
    slice: Entity<Slice<Vec<Net>>>,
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
        let mut this = Self {
            common,
            held: Vec::new(),
            console: launch.clone(),
            shown: Vec::new(),
            open: OpenNetworks::load(cx),
            copies: BTreeMap::new(),
            slice: cx.new(|_| Slice::new(Vec::new())),
            _known: known,
        };
        this.hold_net(launch, None, None, cx);
        this
    }

    pub(crate) fn console(&self) -> Net {
        self.console.clone()
    }

    pub(crate) fn held(&self) -> Vec<Net> {
        self.held.iter().map(|held| held.net.clone()).collect()
    }

    pub(crate) fn slice(&self) -> Entity<Slice<Vec<Net>>> {
        self.slice.clone()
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

    pub(crate) fn front(&mut self, net: &Net, cx: &mut Context<Self>) {
        self.console = net.clone();
        if let Some(chain) = self.chain_of_net(net, cx) {
            self.open.front(&chain, cx);
        }
    }

    fn chain_of_net(&self, net: &Net, cx: &App) -> Option<String> {
        let held = self.held.iter().find(|held| held.net == *net);
        let asked = held.and_then(|held| held.asked_for.clone().or_else(|| held.kept_for.clone()));
        asked.or_else(|| chain_bound_to(net, cx))
    }

    pub(crate) fn show(&mut self, net: &Net, cx: &mut Context<Self>) {
        net.account.update(cx, |account, cx| account.ask_key(cx));
        if !self.shown.contains(net) {
            self.shown.push(net.clone());
        }
        self.keep_open(cx);
    }

    pub(crate) fn hold(&mut self, shown: Vec<Net>, cx: &mut Context<Self>) {
        self.shown = shown;
        self.drop_unheld(cx);
        self.keep_open(cx);
    }

    pub(crate) fn make(&mut self, asked_for: Option<String>, cx: &mut Context<Self>) -> Net {
        let net = Net::new(&self.common, crate::runtime::Network::new(), cx);
        self.shown.push(net.clone());
        self.hold_net(net.clone(), asked_for, None, cx);
        net
    }

    pub(crate) fn kept(&mut self, chain: String, node: String, cx: &mut Context<Self>) -> Net {
        match self.of_chain(&chain, cx) {
            Some(net) => net,
            None => self.connect_kept(chain, node, cx),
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
        node: Option<String>,
        front: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let console = self.console.clone();
        let held = self.held.iter_mut().find(|held| held.net == console);
        if let Some(held) = held.filter(|_| front.is_some()) {
            held.asked_for = front;
        }
        if let Some(node) = node {
            self.console
                .session
                .update(cx, |session, cx| session.connect(node, cx));
        }
        self.sync_recent(cx);
    }

    pub(crate) fn sync_recent(&mut self, cx: &mut Context<Self>) {
        if self.console.session.read(cx).get().connecting {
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
        self.sync_recent(cx);
    }

    fn kept_networks(&self, cx: &App) -> BTreeMap<String, String> {
        let recent = &self.common.known.read(cx).get().recent_endpoints;
        let known = ducktape_host::session::known_networks(recent)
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
                this.sync_recent(cx);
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

    fn held_of(&self, id: EntityId) -> Option<Net> {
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
        let gone = self.unheld(cx);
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

    fn unheld(&mut self, cx: &App) -> Vec<Net> {
        let kept = self.kept_networks(cx);
        let (mut held, mut gone, mut claimed) = (Vec::new(), Vec::new(), Vec::new());
        for one in std::mem::take(&mut self.held) {
            let chain = (one.kept_for.clone()).or_else(|| chain_bound_to(&one.net, cx));
            let kept_for = chain
                .filter(|chain| kept.contains_key(chain))
                .filter(|chain| !claimed.contains(chain));
            let shown = (one.net == self.console) | self.shown.contains(&one.net);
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
        let Some(net) = self.held_of(id) else {
            return;
        };
        let state = net.session.read(cx).get();
        if !state.connected {
            return;
        }
        let chain = state.chain.clone();
        if !self.open.reached(&chain) {
            return;
        }
        if !self.shown.contains(&net) {
            self.shown.push(net.clone());
        }
        cx.emit(NetsEvent::Reopened(net, chain));
    }

    fn keep_open(&mut self, cx: &mut Context<Self>) {
        let mut shown_chains = Vec::new();
        let shown: Vec<Net> = std::iter::once(self.console.clone())
            .chain(self.shown.iter().cloned())
            .collect();
        for net in shown {
            let guest = net.account.read(cx).is_guest();
            let Some(chain) = chain_bound_to(&net, cx).filter(|_| !guest) else {
                continue;
            };
            let state = net.session.read(cx).get();
            let node = Some(state.connected_rpc.clone()).filter(|_| state.connected);
            let node = node.filter(|node| !node.is_empty());
            if let Some(node) = node {
                let in_front = net == self.console;
                self.open.opened(&chain, node, in_front, cx);
            }
            shown_chains.push(chain);
        }
        self.open.close_all_but(&shown_chains, cx);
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
        let url = net.session.read(cx).get().connected_rpc.clone();
        teardown.update(cx, |teardown, cx| teardown.close(cx));
        net.session
            .update(cx, |session, cx| session.forget(&url, cx));
        if net != self.console {
            net.session.update(cx, |session, cx| session.disconnect(cx));
        }
        cx.emit(NetsEvent::TornDown(net));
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
