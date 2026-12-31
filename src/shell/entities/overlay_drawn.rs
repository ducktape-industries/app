//! What one window's overlay layer draws, derived at the top: the dialog open over its desk, the
//! states that dialog or page of Settings shows and no other's, and what Spotlight found
//! (`spotlight.rs`), or whom it can ask. With none open it holds only the login question.
use super::spotlight::{Arranges, AskDrawn, AskNetwork, ForTheView, Mode, OnOffer, SpotlightState};
use super::spotlight_view::{Choice, SpotlightView};
use super::{
    Account, Desk, Known, Net, Notifications, Overlay, Overlays, Prefs, Questions, Rail, Reached,
    Screen, Session, SettingsPage, Slice, Spot, SpotNetwork, SpotRow, Spotlight, Teardown, Windows,
    listed,
};
use crate::runtime::menus::ProgramRow;
use crate::runtime::notify::Permission;
use crate::runtime::{RailRow, Ships};
use crate::shell::layouts::DrawnLayout;
use crate::shell::shortcuts::Listed;
use ducktape_host::locale::{Phrase, Words};
use ducktape_host::runtime::devices::{Allowed, allowed_on};
use ducktape_host::session::{
    Adding, CardNames, Derived, KnownNetwork, KnownState, Reads, Standing, TeardownState,
    networks_of,
};
use gpui_kit::{App, AppContext as _, Entity, WeakEntity};
use std::rc::Rc;
use view_wire::menus::Menu;

/// The updater's word that what it shows moved: set as it says so, followed by whatever reads it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct UpdaterMoved;

#[cfg(not(target_arch = "wasm32"))]
impl gpui_kit::Global for UpdaterMoved {}

/// What an open dialog draws, held only while one is open.
#[derive(Clone, PartialEq)]
pub(crate) struct DialogStates {
    pub(crate) prefs: Prefs,
    pub(crate) lists_devices: bool,
    pub(crate) shown: DialogShown,
}

/// The states the one dialog open, or the one page of Settings, shows beside the prefs.
#[derive(Clone, PartialEq)]
pub(crate) enum DialogShown {
    Itself,
    Card(CardNames, Option<Box<super::chrome_drawn::SeatDrawn>>),
    Spotlight(Box<SpotlightState>),
    Approve(Box<Adding>),
    /// Each view, its notices this week, and the person's word on them.
    Notifications(Vec<(RailRow, u32, Option<Permission>)>),
    /// The views Spotlight can be laid out by.
    SpotlightViews(Vec<Choice>),
    /// The languages the networks have beside those the app brings, each by its tag and its own name.
    Languages(Vec<(String, String)>),
    /// Every shortcut, the app's and the views'.
    Shortcuts(Option<Rc<Listed>>),
    Networks(Box<NetworksShown>),
    #[cfg(not(target_arch = "wasm32"))]
    Updates(Box<crate::update::Updates>),
    #[cfg(not(target_arch = "wasm32"))]
    Sessions(Vec<super::sessions::SessionRow>),
    /// The views of this network allowed the camera or microphone.
    Devices(String, Vec<Allowed>),
}

/// What Settings › Networks shows.
#[derive(Clone, PartialEq)]
pub(crate) struct NetworksShown {
    pub(crate) networks: Vec<KnownNetwork>,
    pub(crate) name: String,
    /// What the programs of the network in hand put on its page.
    pub(crate) rows: Vec<ProgramRow>,
    /// What they say of this computer, none until they are read.
    pub(crate) computer: Option<Vec<ProgramRow>>,
    pub(crate) teardown: TeardownState,
    pub(crate) halo: ducktape_host::session::HaloState,
    pub(crate) halo_on: bool,
    pub(crate) nodes: ducktape_host::session::LocalNodesShown,
    pub(crate) network: Option<super::NetworkShown>,
}

/// How the overlay layer frames whatever is open: the chrome it leaves room for, and its ink.
#[derive(Clone, PartialEq)]
pub(crate) struct Framing {
    pub(crate) on_desk: bool,
    pub(crate) layout: DrawnLayout,
    pub(crate) sidebar_width: Option<f32>,
    pub(crate) dark: bool,
}

/// What stands under Spotlight's field.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum SpotlightList {
    /// The act whose next value is being typed: the app draws it itself, since what a person types
    /// for an act is no view's to see.
    Filling(Box<SpotRow>),
    /// The view that lays Spotlight out draws it.
    ByTheView(ForTheView),
}

/// Everything one window's overlay layer draws.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct OverlayDrawn {
    pub(crate) open: Option<Overlay>,
    pub(crate) framing: Option<Framing>,
    pub(crate) states: Option<DialogStates>,
    pub(crate) spotlight: Option<SpotlightList>,
    pub(crate) ask: Option<AskDrawn>,
    pub(crate) login_ask: bool,
    pub(crate) question_may_be_covered: bool,
}

/// The entities a window's overlay layer is derived from.
#[derive(Clone)]
pub(crate) struct OverlaySources {
    pub(crate) windows: WeakEntity<Windows>,
    pub(crate) front_console: Entity<Slice<Option<crate::shell::WindowKey>>>,
    pub(crate) questions: Entity<Slice<Questions>>,
    pub(crate) held_nets: Entity<Slice<Vec<Net>>>,
    pub(crate) asked_nets: Entity<super::nets::AskedNets>,
    pub(crate) spotlight: Entity<Spotlight>,
    pub(crate) spotlight_view: Entity<SpotlightView>,
    pub(crate) overlays: Entity<Overlays>,
    pub(crate) card_names: Entity<Derived<Option<(u64, CardNames)>>>,
    pub(crate) seats: Entity<super::Seats>,
    pub(crate) desk: Entity<Desk>,
    pub(crate) session: Entity<Session>,
    pub(crate) account: Entity<Account>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) layout: Entity<Derived<DrawnLayout>>,
    pub(crate) screen: Entity<Slice<Screen>>,
    pub(crate) teardown: Entity<Teardown>,
    pub(crate) halo: Entity<ducktape_host::session::Halo>,
    pub(crate) nodes: Entity<ducktape_host::session::LocalNodes>,
    pub(crate) rail: Entity<Rail>,
    pub(crate) notifications: Entity<Notifications>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) sessions: Entity<super::Sessions>,
    pub(crate) known: Entity<Known>,
    pub(crate) allowed: Entity<Slice<Vec<Allowed>>>,
    pub(crate) keeps_above: bool,
    pub(crate) key: crate::shell::WindowKey,
    pub(crate) kind: crate::shell::WindowKind,
}

impl OverlaySources {
    fn drawn(&self, reads: &Reads) -> OverlayDrawn {
        let questions = reads.read(&self.questions).get();
        OverlayDrawn {
            question_may_be_covered: questions.another_may_cover.contains(&self.key),
            ..self.opened(reads)
        }
    }

    fn opened(&self, reads: &Reads) -> OverlayDrawn {
        let Some(open) = *reads.read(&self.overlays).get() else {
            return OverlayDrawn {
                login_ask: self.asks_login(reads),
                ..OverlayDrawn::default()
            };
        };
        let prefs = reads.read(&self.prefs).get();
        let framing = Some(Framing {
            on_desk: *reads.read(&self.screen).get() == Screen::Desk,
            layout: *reads.read(&self.layout).get(),
            sidebar_width: prefs.sidebar_width,
            dark: prefs.dark(),
        });
        if !open.covers() {
            return OverlayDrawn {
                open: Some(open),
                framing,
                ..OverlayDrawn::default()
            };
        }
        let shown = self.shown(open, prefs, reads);
        let (list, ask) = match &shown {
            DialogShown::Spotlight(spotlight) => {
                let ask = self.ask(spotlight, prefs, reads);
                let list = match spotlight.mode {
                    Mode::Search => self.spotlight_list(spotlight, prefs, reads),
                    Mode::Ask => ask.as_ref().map(|ask| {
                        let listed = ask.listed(spotlight, ducktape_host::locale::read(reads));
                        SpotlightList::ByTheView(ForTheView::Ask(Rc::new(listed)))
                    }),
                };
                (list, ask)
            }
            _ => (None, None),
        };
        OverlayDrawn {
            open: Some(open),
            framing,
            states: Some(DialogStates {
                prefs: prefs.clone(),
                lists_devices: self.lists_devices(open, reads),
                shown,
            }),
            spotlight: list,
            ask,
            ..OverlayDrawn::default()
        }
    }

    fn adding(&self, reads: &Reads) -> Adding {
        reads.read(&self.known);
        Adding::of(
            reads.read(&self.session),
            reads.read(&self.account),
            reads.read(&self.rail).placed(),
        )
    }

    fn shown(&self, open: Overlay, prefs: &Prefs, reads: &Reads) -> DialogShown {
        match open {
            Overlay::Spotlight => {
                DialogShown::Spotlight(Box::new(reads.read(&self.spotlight).get().clone()))
            }
            Overlay::Card(instance) => {
                let Some((_, names)) = reads
                    .read(&self.card_names)
                    .get()
                    .as_ref()
                    .filter(|(id, _)| *id == instance)
                else {
                    return DialogShown::Itself;
                };
                let seat = reads.read(&self.seats).seat(instance);
                let drawn =
                    seat.map(|seat| Box::new(super::chrome_drawn::SeatDrawn::of(seat, reads)));
                DialogShown::Card(names.clone(), drawn)
            }
            Overlay::Approve => DialogShown::Approve(Box::new(self.adding(reads))),
            Overlay::Settings(SettingsPage::Notifications) => {
                let now = crate::runtime::notify::wall();
                let notifications = reads.read(&self.notifications);
                let listed = (reads.read(&self.rail).rows().iter())
                    .filter(|row| row.ships == Ships::View)
                    .map(|row| {
                        let week = notifications.this_week(row.program, now);
                        let word = prefs.notify.word(notifications.chain(), row.program);
                        (row.clone(), week, word)
                    });
                DialogShown::Notifications(listed.collect())
            }
            Overlay::Settings(SettingsPage::Spotlight) => {
                DialogShown::SpotlightViews(reads.read(&self.spotlight_view).choices(reads))
            }
            Overlay::Settings(SettingsPage::Appearance) => {
                DialogShown::Languages(reads.read(&self.known).languages())
            }
            Overlay::Settings(SettingsPage::Shortcuts) => {
                DialogShown::Shortcuts(Listed::read(&self.held_nets, reads).map(Rc::new))
            }
            Overlay::Settings(SettingsPage::Networks) => {
                let session = reads.read(&self.session).get();
                let known = reads.read(&self.known).get();
                let rail = reads.read(&self.rail);
                let networks = networks_of(known, session);
                let network = reads.read(&self.overlays).network().cloned();
                DialogShown::Networks(Box::new(NetworksShown {
                    networks,
                    name: session.network.clone(),
                    rows: rail.placed().menu(Menu::Network),
                    computer: rail.placed().said(Menu::Computer),
                    teardown: reads.read(&self.teardown).get().clone(),
                    halo: reads.read(&self.halo).get().clone(),
                    halo_on: known.halo_on(&session.chain),
                    nodes: reads.read(&self.nodes).shown(),
                    network,
                }))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Overlay::Settings(SettingsPage::Updates) => {
                reads.global::<UpdaterMoved>();
                let t = ducktape_host::locale::read(reads);
                DialogShown::Updates(Box::new(crate::update::updates(t)))
            }
            #[cfg(not(target_arch = "wasm32"))]
            Overlay::Settings(SettingsPage::Sessions) => {
                DialogShown::Sessions(reads.read(&self.sessions).granted())
            }
            Overlay::Settings(SettingsPage::Devices) => {
                let network = reads.read(&self.session).get().network.clone();
                DialogShown::Devices(network, self.allowed_here(reads))
            }
            _ => DialogShown::Itself,
        }
    }

    fn allowed_here(&self, reads: &Reads) -> Vec<Allowed> {
        let chain = &reads.read(&self.session).get().chain;
        allowed_on(reads.read(&self.allowed).get(), chain)
    }

    fn lists_devices(&self, open: Overlay, reads: &Reads) -> bool {
        if !matches!(open, Overlay::Settings(_)) {
            return false;
        }
        let any_allowed = !self.allowed_here(reads).is_empty();
        reads.read(&self.overlays).lists_devices(any_allowed)
    }

    fn asks_login(&self, reads: &Reads) -> bool {
        if self.kind != crate::shell::WindowKind::Console {
            return false;
        }
        let prefs = reads.read(&self.prefs).get();
        if !reads.read(&self.nodes).asks_login(prefs) {
            return false;
        }
        let on_desk = *reads.read(&self.screen).get() == Screen::Desk;
        let connected = reads.read(&self.session).get().connected;
        let is_in_front = *reads.read(&self.front_console).get() == Some(self.key);
        on_desk && connected && is_in_front
    }

    fn spotlight_list(
        &self,
        spotlight: &SpotlightState,
        prefs: &Prefs,
        reads: &Reads,
    ) -> Option<SpotlightList> {
        if let Some(act) = spotlight.filling() {
            let about = act.asked().map(|(_, about)| about.clone());
            let filled = SpotRow {
                kind: Phrase::default(),
                title: Words::as_is(act.title.clone()),
                also: Words::default(),
                meta: about.map(Words::as_is).unwrap_or_default(),
                spot: Spot::Act(act.clone()),
                held: false,
                network: None,
            };
            return Some(SpotlightList::Filling(Box::new(filled)));
        }
        let windows = reads.read(&self.windows.upgrade()?);
        let arranges = self.kind == crate::shell::WindowKind::Console;
        let desk = arranges.then(|| Arranges::of(reads.read(&self.desk).get()));
        let known = reads.read(&self.known).get();
        let held = reads.read(&self.held_nets).get();
        let networks = spot_networks(windows, held, known, prefs, reads);
        let t = ducktape_host::locale::read(reads);
        let over = windows
            .spotlight_host(Some(self.key))
            .filter(|_| self.keeps_above);
        let offered = offered_on(&networks, windows, prefs, over, desk.flatten(), t);
        let chain_in_front = windows.chain_in_front(reads);
        let found = spotlight.found(offered, &chain_in_front);
        Some(SpotlightList::ByTheView(ForTheView::Found(Rc::new(found))))
    }

    fn ask(&self, spotlight: &SpotlightState, prefs: &Prefs, reads: &Reads) -> Option<AskDrawn> {
        let windows = reads.read(&self.windows.upgrade()?);
        let home = reads.read(&windows.home().session).get();
        let known = networks_of(reads.read(&self.known).get(), home);
        let mut held = reads.read(&self.asked_nets).get().clone();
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
                    agents: reads.read(&net.offers).askees(),
                    picked: (spotlight.ask_picked.as_ref())
                        .filter(|(picked_on, _)| *picked_on == chain)
                        .map(|(_, agent)| *agent),
                    chain,
                }
            })
            .collect();
        let picked = (spotlight.ask_picked.as_ref()).map(|(chain, _)| chain.as_str());
        AskDrawn::of(networks, picked, &prefs.spotlight_recent)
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
    keeps_above: Option<crate::shell::WindowKey>,
    desk: Option<Arranges>,
    t: ducktape_host::locale::Tongue,
) -> OnOffer {
    let headless = prefs.layout_or_default() == crate::backend::Layout::Headless;
    let on_top = keeps_above.map(|key| (key, windows.on_top(key)));
    listed(networks, t, headless, desk, on_top)
}

pub(crate) fn spot_networks<'a>(
    windows: &'a Windows,
    nets: &[Net],
    known: &KnownState,
    prefs: &Prefs,
    reads: &Reads<'a>,
) -> Vec<SpotNetwork<'a>> {
    let headless = prefs.layout_or_default() == crate::backend::Layout::Headless;
    let known = networks_of(known, reads.read(&windows.home().session).get());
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
            host: network.node_in_use().host(),
            node: network.node().to_owned(),
            reached: net.map(|(chain, net)| reached(windows, chain, &net, headless, reads)),
        });
    }
    for (chain, net) in held {
        let state = reads.read(&net.session).get();
        let label = match state.network.is_empty() {
            true => chain.clone(),
            false => state.network.clone(),
        };
        networks.push(SpotNetwork {
            label,
            host: crate::backend::named(&state.network, &state.connected_rpc),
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
    let offers = reads.read(&net.offers);
    Reached {
        chain,
        connected: reads.read(&net.session).get().connected,
        rail: reads.read(&net.rail).rows(),
        findable: offers.findable(),
        found: offers.found(),
        acts: offers.acts(),
        keyed: !account.signer_key().is_empty(),
        without_an_account: account.standing() == Standing::NoAccount,
        held,
    }
}
