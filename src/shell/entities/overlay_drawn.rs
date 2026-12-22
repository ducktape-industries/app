//! What one window's overlay layer draws, derived at the top: the dialog open over its desk, the
//! states it reads, and Spotlight's rows as `spotlight.rs` orders them, or the networks Ask sends
//! to. With none open it holds only whether the console asks about opening at login.
use super::spotlight::{AskDrawn, AskNetwork, Mode, SpotlightState, row_networks};
use super::{
    Account, Chain, Desk, Known, Net, Notifications, Overlay, Overlays, Prefs, Rail, Reached,
    Screen, Session, Slice, Spot, SpotNetwork, SpotRow, Spotlight, Teardown, Windows, listed,
};
use crate::runtime::RailRow;
use ducktape_host::session::{
    AccountState, Derived, KnownState, Reads, SessionState, Standing, TeardownState,
};
use gpui_kit::{App, AppContext as _, Entity, WeakEntity};
use std::collections::BTreeMap;

/// The states an open dialog reads, held only while one is open.
#[derive(Clone, PartialEq)]
pub(crate) struct DialogStates {
    pub(crate) session: SessionState,
    pub(crate) known: KnownState,
    pub(crate) account: AccountState,
    pub(crate) prefs: Prefs,
    pub(crate) screen: Screen,
    pub(crate) teardown: TeardownState,
    pub(crate) rows: Vec<RailRow>,
    pub(crate) badges: BTreeMap<&'static str, i64>,
    pub(crate) notices: (usize, u64, usize),
    pub(crate) spotlight: SpotlightState,
    pub(crate) roles: Option<abi::Roles>,
    pub(crate) account_network: String,
    pub(crate) halo: ducktape_host::session::HaloState,
    pub(crate) nodes: ducktape_host::session::LocalNodesShown,
    pub(crate) network: Option<ducktape_host::backend::NetworkPlace>,
}

/// How the overlay layer frames whatever is open: the chrome it leaves room for, and its ink.
#[derive(Clone, PartialEq)]
pub(crate) struct Framing {
    pub(crate) on_desk: bool,
    pub(crate) layout: crate::backend::Layout,
    pub(crate) sidebar_width: Option<f32>,
    pub(crate) dark: bool,
}

/// Everything one window's overlay layer draws.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct OverlayDrawn {
    pub(crate) open: Option<Overlay>,
    pub(crate) framing: Option<Framing>,
    pub(crate) states: Option<DialogStates>,
    pub(crate) spotlight: Option<Vec<SpotRow>>,
    pub(crate) ask: Option<AskDrawn>,
    pub(crate) login_ask: bool,
}

/// The entities a window's overlay layer is derived from.
#[derive(Clone)]
pub(crate) struct OverlaySources {
    pub(crate) windows: WeakEntity<Windows>,
    pub(crate) held_nets: Entity<Slice<Vec<Net>>>,
    pub(crate) spotlight: Entity<Spotlight>,
    pub(crate) overlays: Entity<Overlays>,
    pub(crate) desk: Entity<Desk>,
    pub(crate) session: Entity<Session>,
    pub(crate) account: Entity<Account>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) screen: Entity<Slice<Screen>>,
    pub(crate) teardown: Entity<Teardown>,
    pub(crate) halo: Entity<ducktape_host::session::Halo>,
    pub(crate) nodes: Entity<ducktape_host::session::LocalNodes>,
    pub(crate) rail: Entity<Rail>,
    pub(crate) notifications: Entity<Notifications>,
    pub(crate) chain: Entity<Chain>,
    pub(crate) known: Entity<Known>,
    pub(crate) keeps_above: bool,
    pub(crate) key: crate::shell::WindowKey,
}

impl OverlaySources {
    fn drawn(&self, reads: &Reads) -> OverlayDrawn {
        let Some(open) = *reads.read(&self.overlays).get() else {
            return OverlayDrawn {
                login_ask: self.asks_login(reads),
                ..OverlayDrawn::default()
            };
        };
        let prefs = reads.read(&self.prefs).get();
        let framing = Some(Framing {
            on_desk: *reads.read(&self.screen).get() == Screen::Desk,
            layout: prefs.layout_or_default(),
            sidebar_width: prefs.sidebar_width,
            dark: prefs.dark(),
        });
        let a_menu = matches!(open, Overlay::Network | Overlay::Menu(_));
        if a_menu {
            return OverlayDrawn {
                open: Some(open),
                framing,
                ..OverlayDrawn::default()
            };
        }
        let (rail, notifications) = (reads.read(&self.rail), reads.read(&self.notifications));
        let spotlight = reads.read(&self.spotlight).get().clone();
        let rows = match (open, spotlight.mode) {
            (Overlay::Spotlight, Mode::Search) => self.spotlight_rows(&spotlight, prefs, reads),
            _ => None,
        };
        let ask = match (open, spotlight.mode) {
            (Overlay::Spotlight, Mode::Ask) => self.ask(&spotlight, prefs, reads),
            _ => None,
        };
        OverlayDrawn {
            open: Some(open),
            framing,
            states: Some(DialogStates {
                session: reads.read(&self.session).get().clone(),
                known: reads.read(&self.known).get().clone(),
                account: reads.read(&self.account).get().clone(),
                prefs: prefs.clone(),
                screen: *reads.read(&self.screen).get(),
                teardown: reads.read(&self.teardown).get().clone(),
                rows: rail.rows().to_vec(),
                badges: rail.badges().clone(),
                notices: (
                    notifications.unread(),
                    notifications.entries_rev(),
                    notifications.row_count(),
                ),
                spotlight: spotlight.clone(),
                roles: (reads.read(&self.chain).node.as_ref()).map(|node| node.roles.clone()),
                account_network: reads.read(&self.account).network().to_owned(),
                halo: reads.read(&self.halo).get().clone(),
                nodes: reads.read(&self.nodes).shown(),
                network: reads.read(&self.overlays).network().cloned(),
            }),
            spotlight: rows,
            ask,
            login_ask: false,
        }
    }

    fn asks_login(&self, reads: &Reads) -> bool {
        let prefs = reads.read(&self.prefs).get();
        if !reads.read(&self.nodes).asks_login(prefs) {
            return false;
        }
        let on_desk = *reads.read(&self.screen).get() == Screen::Desk;
        let connected = reads.read(&self.session).get().connected;
        let console = (self.windows.upgrade())
            .is_some_and(|windows| reads.read(&windows).console() == Some(self.key));
        on_desk && connected && console
    }

    fn spotlight_rows(
        &self,
        spotlight: &SpotlightState,
        prefs: &Prefs,
        reads: &Reads,
    ) -> Option<Vec<SpotRow>> {
        if let Some(act) = spotlight.filling() {
            let about = act.asked().map(|(_, about)| about.clone());
            let filled = SpotRow {
                kind: String::new(),
                title: act.title.clone(),
                meta: about.unwrap_or_default(),
                spot: Spot::Act(act.clone()),
                held: false,
                section: None,
                network: None,
            };
            return Some(vec![filled]);
        }
        let windows = reads.read(&self.windows.upgrade()?);
        let framed = framed(reads.read(&self.desk).get());
        let known = reads.read(&self.known).get();
        let held = reads.read(&self.held_nets).get();
        let networks = spot_networks(windows, held, known, prefs, reads);
        let t = ducktape_host::locale::Tongue::read(reads);
        let offered = offered_on(&networks, windows, prefs, self.keeps_above, framed, t);
        let chain_in_front = windows.chain_in_front(reads);
        let mut rows = spotlight.found(offered, &prefs.spotlight_recent, &chain_in_front);
        let bodies = spotlight.bodies(&row_networks(&networks), &rows);
        rows.extend(bodies);
        Some(rows)
    }

    fn ask(&self, spotlight: &SpotlightState, prefs: &Prefs, reads: &Reads) -> Option<AskDrawn> {
        let windows = reads.read(&self.windows.upgrade()?);
        let home = reads.read(&windows.home().session).get();
        let known = ducktape_host::session::networks_of(reads.read(&self.known).get(), home);
        let mut held: Vec<(String, Net)> = Vec::new();
        for net in reads.read(&self.held_nets).get().iter().cloned() {
            let chain = reads.read(&net.session).get().chain.clone();
            let unheld = held.iter().all(|(other, _)| *other != chain);
            if unheld & !chain.is_empty() {
                held.push((chain, net));
            }
        }
        let mut in_order: Vec<(String, Net, Option<String>)> = Vec::new();
        for network in &known {
            let at = (network.chain())
                .and_then(|chain| held.iter().position(|(other, _)| *other == chain));
            if let Some(at) = at {
                let (chain, net) = held.remove(at);
                in_order.push((chain, net, Some(network.label())));
            }
        }
        in_order.extend(held.into_iter().map(|(chain, net)| (chain, net, None)));
        let networks = (in_order.into_iter())
            .map(|(chain, net, label)| {
                let session = reads.read(&net.session).get();
                AskNetwork {
                    label: label.unwrap_or_else(|| session.network.clone()),
                    connected: session.connected,
                    agents: (reads.read(&net.account).get().askable.as_ref())
                        .map(|askable| askable.read.clone()),
                    picked: (spotlight.ask_picked.as_ref())
                        .filter(|(picked_on, _)| *picked_on == chain)
                        .map(|(_, agent)| *agent),
                    chain,
                }
            })
            .collect();
        let picked = (spotlight.ask_picked.as_ref()).map(|(chain, _)| chain.as_str());
        Some(AskDrawn::of(networks, picked, &prefs.spotlight_recent))
    }

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<OverlayDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}

pub(crate) fn offered_on(
    networks: &[SpotNetwork<'_>],
    windows: &Windows,
    prefs: &Prefs,
    keeps_above: bool,
    framed: bool,
    t: ducktape_host::locale::Tongue,
) -> Vec<SpotRow> {
    let headless = prefs.layout_or_default() == crate::backend::Layout::Headless;
    let on_top = keeps_above.then(|| windows.console().is_some_and(|key| windows.on_top(key)));
    listed(networks, t, headless, framed, on_top)
}

pub(crate) fn spot_networks<'a>(
    windows: &'a Windows,
    nets: &[Net],
    known: &KnownState,
    prefs: &Prefs,
    reads: &Reads<'a>,
) -> Vec<SpotNetwork<'a>> {
    let headless = prefs.layout_or_default() == crate::backend::Layout::Headless;
    let known =
        ducktape_host::session::networks_of(known, reads.read(&windows.home().session).get());
    let mut held: Vec<(String, Net)> = Vec::new();
    for net in nets.iter().cloned() {
        let chain = reads.read(&net.session).get().chain.clone();
        let unheld = held.iter().all(|(other, _)| *other != chain);
        if unheld & !chain.is_empty() {
            held.push((chain, net));
        }
    }
    let mut networks: Vec<SpotNetwork<'_>> = Vec::new();
    for network in &known {
        let at =
            (network.chain()).and_then(|chain| held.iter().position(|(other, _)| *other == chain));
        let net = at.map(|at| held.remove(at));
        networks.push(SpotNetwork {
            label: network.label(),
            host: network.node_in_use().host().to_owned(),
            node: network.node().to_owned(),
            reached: net.map(|(chain, net)| reached(windows, chain, &net, headless, reads)),
        });
    }
    for (chain, net) in held {
        let state = reads.read(&net.session).get();
        networks.push(SpotNetwork {
            label: state.network.clone(),
            host: state.connected_rpc.clone(),
            node: state.connected_rpc.clone(),
            reached: Some(reached(windows, chain, &net, headless, reads)),
        });
    }
    networks
}

fn reached<'a>(
    windows: &Windows,
    chain: String,
    net: &Net,
    headless: bool,
    reads: &Reads<'a>,
) -> Reached<'a> {
    let account = reads.read(&net.account).get();
    let held = match headless {
        true => windows.held(net, reads),
        false => Vec::new(),
    };
    Reached {
        chain,
        connected: reads.read(&net.session).get().connected,
        rail: reads.read(&net.rail).rows(),
        keyed: !account.signer_key().is_empty(),
        without_an_account: account.standing() == Standing::NoAccount,
        held,
    }
}

pub(crate) fn framed(layout: &crate::ui::layout::Layout) -> bool {
    layout
        .panes
        .get(layout.focused)
        .is_some_and(|pane| pane.frame.is_some())
}
