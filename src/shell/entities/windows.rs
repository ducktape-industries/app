//! The app's OS windows: every one open (its handle, its root view and its
//! own entities: `Desk`, `Front`, `Overlays`, `DotSlot`), the app's one `Spotlight`,
//! which is the console, which is in front, and the program in front
//! (`active`: the one an untouched console desk opens). Its methods open,
//! raise and close windows, keep one above other apps' windows (Keep on
//! Top), move a pane between two desks (pop-out, pop-in), float a view's
//! pane at its view's ask (`float`, `unfloat`), open links and
//! programs on the console's desk (a program in a pop-out comes forward
//! there) or, at a view's ask, a link in a pop-out of its own
//! (`open_link_window`), and resize the console as the launcher gives way
//! to the desk and back. Notifies when the list, the front or the active
//! program moved; a window's own entities notify on their own, and
//! `Popped` (the pop-outs' windows, as the console's chrome lists them)
//! when it moved.
//! Keep on Top moves only the macOS menu bar's check (`sync_menu`); Search
//! reads it as it draws.
//!
//! What it hears: the session leaving its network (every desk cleared),
//! a node answering (the console comes forward), a device approved (its
//! dialog closes), a new account (Help opens), the screen crossing
//! (`swap_console`), the appearance chosen (`sync_appearance`), and each
//! window's activation (`front`, a hold let go, the notification centre
//! told). A link a banner's click or the passkey page asks for off the
//! window thread comes over the `Posted` channel (`posted`); a banner or a
//! link of another network's opens in that network's own console, brought
//! forward or opened, never the one in front switched (`front_console`).
//! Every Recent network has its Net, connected whether a window shows it
//! or not (`sync_recent`), its device key opened once one does (`make_own`).
use super::arrangement::{self, Arrangement, Placement, Seen};
use super::spotlight::{ASK, Mode as SpotlightMode};
use super::{
    AccountEvent, Common, Desk, DeskSeats, Entities, Front, Listed, Net, Overlay, Overlays, Popped,
    Screen, Session, SessionEvent, SettingsPage, Shared, Slice, Spotlight, Teardown,
    WindowEntities, spawn_on_runtime,
};
use crate::runtime::notify::{CenterHandle, Entry};
use crate::runtime::{ItemAsked, WindowKey};
use crate::shell::address::Address;
use crate::shell::layers::{self, WindowRoot};
use crate::shell::windows::{release_window_input, remove};
use crate::shell::{WindowKind, theme, windows};
use crate::ui::layout::{self, Layout, Pane};
use ducktape_host::backend::quickchat::{self as asking, Asked};
use ducktape_host::backend::search;
use ducktape_host::contract::NewWindow;
use ducktape_host::history::Arrival;
use ducktape_host::runtime::Link;
use ducktape_host::session::{Identified, Opening, StatusSource};
use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Entity, EntityId, Pixels,
    Size, Subscription, WeakEntity, Window, WindowBounds, WindowId, px, size,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};

/// Timed as `reducer.desk`, the name qa's hang rule reads (docs/perf/shell.md).
fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.desk")
}

fn chain_bound_to(net: &Net, cx: &App) -> Option<String> {
    let session_chain = net.session.read(cx).get().chain.clone();
    let network_chain = net.network.chain().map(str::to_owned);
    network_chain.or_else(|| Some(session_chain).filter(|chain| !chain.is_empty()))
}

fn lets_close(
    windows: &WeakEntity<Windows>,
    key: WindowKey,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let closes = windows
        .update(cx, |this, cx| this.floated_closes(key, window, cx))
        .unwrap_or(true);
    if closes {
        release_window_input(window, cx);
    }
    closes
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn close(windows: &Entity<Windows>, key: WindowKey, cx: &mut App) -> bool {
    let Some(handle) = windows.read(cx).handles.get(&key).copied() else {
        return false;
    };
    let windows = windows.downgrade();
    handle
        .update(cx, |_, window, cx| {
            let closes = lets_close(&windows, key, window, cx);
            if closes {
                window.remove_window();
            }
            closes
        })
        .unwrap_or(false)
}

pub(crate) struct Windows {
    common: Common,
    home: Net,
    nets: Vec<(Net, Vec<Subscription>)>,
    candidate: Option<Candidate>,
    center: CenterHandle,
    handles: BTreeMap<WindowKey, AnyWindowHandle>,
    /// Each OS window's root view (not a program's view).
    views: BTreeMap<WindowKey, WeakEntity<WindowRoot>>,
    /// Each window's own entities, made as the window is asked for and
    /// dropped as it closes.
    by_window: BTreeMap<WindowKey, WindowEntities>,
    /// The main window, once opened; the launcher and the desk both live
    /// in it.
    console: Option<WindowKey>,
    /// The OS window in front, when it is one of ours.
    front: Option<WindowKey>,
    spotlight: Entity<Spotlight>,
    spotlight_hands_back_to: Option<windows::FrontApp>,
    #[cfg(test)]
    handed_back: usize,
    /// The windows kept above other apps' windows, once the platform took
    /// it (`set_on_top`).
    on_top: BTreeSet<WindowKey>,
    /// Keep on Top asked of a window still opening: told once it has.
    pending_on_top: BTreeMap<WindowKey, bool>,
    /// The windows a view floated its pane into (`float`).
    floats: BTreeMap<WindowKey, Floated>,
    /// Where each program's float was last, for its next float in this
    /// run. Not saved.
    left: BTreeMap<&'static str, Bounds<Pixels>>,
    linked: BTreeMap<u64, (&'static str, Option<String>)>,
    slot_feed: Option<Entity<super::SlotFeed>>,
    /// The macOS Window menu's Keep on Top check, as last set: the front
    /// window's state (`sync_menu`).
    menu_on_top: bool,
    /// The pop-outs' windows, derived (`popped_moved`): the console's
    /// chrome lists them.
    popped: Entity<Slice<Popped>>,
    /// Every Net held, as the chrome's network rail reads them (`held_moved`).
    held_nets: Entity<Slice<Vec<Net>>>,
    #[cfg(not(target_arch = "wasm32"))]
    sessions: Entity<super::Sessions>,
    /// The program in front: the focused pane's, wherever it is, or the
    /// one just opened. An untouched console desk opens it.
    active: Option<&'static str>,
    /// Where the desk window goes, opened or back from the launcher: its
    /// kept place, or where it was when it last gave way to the launcher.
    desk_bounds: Option<WindowBounds>,
    /// The console shows the launcher (else the desk), as last seen.
    launcher: bool,
    /// The appearance the theme was last synced to.
    appearance: crate::backend::Appearance,
    layout: crate::backend::Layout,
    subscriptions: Vec<Subscription>,
    /// Follows this list and every desk into the shared seats.
    desk_seats: Option<Entity<DeskSeats>>,
    /// Every other network's console, its window open, while one is in
    /// front (`front_console`).
    parked: Vec<Console>,
    /// Links waiting for their network's console to be ready: a launch's
    /// (no chain) open in the console in front.
    held: Vec<(Option<String>, String, Opens)>,
    held_addresses: Vec<Address>,
    links_asking_their_item: BTreeMap<u64, (&'static str, String, Opens)>,
    origins: BTreeMap<u64, (Option<String>, u64)>,
    starting: Option<String>,
    recent: BTreeMap<String, Net>,
    /// The chains whose windows were open as the app last ran: each comes
    /// back once its Net connects.
    reopen: BTreeSet<String>,
    /// The copies an earlier release opened separately that still run, by
    /// profile, each with its socket: their networks are theirs until they
    /// quit.
    copies: BTreeMap<String, Option<std::path::PathBuf>>,
    kept: ducktape_host::kept::Keeper<Arrangement>,
    taken_up: Option<String>,
    keeping: Vec<(Net, String)>,
    placed: BTreeMap<WindowKey, Seen>,
    moves: BTreeMap<WindowKey, Subscription>,
    hidden: BTreeSet<WindowKey>,
    asked: Option<Size<Pixels>>,
    compositor_sizes: bool,
    settings: Entity<Overlays>,
}

/// A window a view floated its pane into: the program, whose next float
/// opens where this one was left, and the float's minimum width, which its
/// view is laid out down to.
struct Floated {
    program: &'static str,
    instance: u64,
    min_width: f32,
    /// Keeps where the window is, for the next float (`watch_float`);
    /// it goes with the float.
    moves: Option<Subscription>,
}

#[derive(Clone, Copy)]
enum Opens {
    Desk(Option<(&'static str, u64)>),
    Tagged(Option<(&'static str, u64)>, u64),
    Window,
    Pane(Option<(&'static str, u64)>, bool),
}

/// A network's console behind the one in front: its Net, its window, and
/// the chain it took its kept windows up under.
struct Console {
    net: Net,
    key: Option<WindowKey>,
    launcher: bool,
    desk_bounds: Option<WindowBounds>,
    taken_up: Option<String>,
}

fn console_of(net: &Net, cx: &App) -> Console {
    Console {
        net: net.clone(),
        key: None,
        launcher: *net.screen.read(cx).get() != Screen::Desk,
        desk_bounds: None,
        taken_up: None,
    }
}

struct Candidate {
    net: Net,
    chain: Option<String>,
}

fn quit_mode(layout: crate::backend::Layout) -> gpui_kit::QuitMode {
    match layout {
        crate::backend::Layout::Headless => gpui_kit::QuitMode::Explicit,
        _ => gpui_kit::QuitMode::Default,
    }
}

pub(super) fn next_window(
    order: &[WindowKey],
    from: WindowKey,
    forward: bool,
) -> Option<WindowKey> {
    let at = order.iter().position(|key| *key == from)?;
    let step = match forward {
        true => 1,
        false => order.len() - 1,
    };
    let next = order[(at + step) % order.len()];
    (next != from).then_some(next)
}

impl Windows {
    pub(crate) fn new(common: Common, home: Net, cx: &mut Context<Self>) -> Self {
        let center = home.notifications.read(cx).center().clone();
        let launcher = *home.screen.read(cx).get() != Screen::Desk;
        let appearance = common.prefs.read(cx).get().appearance;
        let layout = common.prefs.read(cx).get().layout_or_default();
        cx.set_quit_mode(quit_mode(layout));
        let subscriptions = vec![
            cx.observe(&common.prefs, |this, prefs, cx| {
                let appearance = prefs.read(cx).get().appearance;
                if appearance != this.appearance {
                    this.appearance = appearance;
                    this.sync_appearance(cx);
                }
                let layout = prefs.read(cx).get().layout_or_default();
                if layout != this.layout {
                    this.layout = layout;
                    this.layout_moved(cx);
                }
            }),
            cx.on_app_quit(|this, cx| {
                this.stop_keeping(cx);
                async {}
            }),
            cx.observe(&common.known, |this, _, cx| this.sync_recent(cx)),
        ];
        let mut this = Self {
            common,
            home: home.clone(),
            nets: Vec::new(),
            candidate: None,
            center,
            handles: BTreeMap::new(),
            views: BTreeMap::new(),
            by_window: BTreeMap::new(),
            console: None,
            front: None,
            spotlight: cx.new(|_| Spotlight::default()),
            spotlight_hands_back_to: None,
            #[cfg(test)]
            handed_back: 0,
            on_top: BTreeSet::new(),
            pending_on_top: BTreeMap::new(),
            floats: BTreeMap::new(),
            left: BTreeMap::new(),
            linked: BTreeMap::new(),
            slot_feed: None,
            menu_on_top: false,
            popped: cx.new(|_| Slice::new(Popped::default())),
            held_nets: cx.new(|_| Slice::new(Vec::new())),
            #[cfg(not(target_arch = "wasm32"))]
            sessions: cx.new(|_| super::Sessions::new()),
            active: None,
            desk_bounds: None,
            launcher,
            appearance,
            layout,
            subscriptions,
            desk_seats: None,
            parked: Vec::new(),
            links_asking_their_item: BTreeMap::new(),
            origins: BTreeMap::new(),
            held: Vec::new(),
            held_addresses: Vec::new(),
            starting: None,
            recent: BTreeMap::new(),
            reopen: BTreeSet::new(),
            copies: BTreeMap::new(),
            kept: ducktape_host::kept::Keeper::load("windows.json"),
            taken_up: None,
            keeping: Vec::new(),
            placed: BTreeMap::new(),
            moves: BTreeMap::new(),
            hidden: BTreeSet::new(),
            asked: None,
            compositor_sizes: windows::compositor_sizes(cx),
            settings: cx.new(|_| Overlays::of_the_app()),
        };
        this.reopen = (this.kept.records())
            .filter(|(_, kept)| kept.open)
            .map(|(chain, _)| chain.to_owned())
            .collect();
        this.hear(&home, cx);
        let settings = this.settings.clone();
        this.subscriptions
            .push(cx.observe(&settings, |this, settings, cx| {
                if settings.read(cx).get().is_none() {
                    this.close_settings(cx);
                }
            }));
        let spotlight = this.spotlight.clone();
        (this.subscriptions).push(cx.observe(&spotlight, |this, _, cx| this.search_bodies(cx)));
        this
    }

    fn hear(&mut self, net: &Net, cx: &mut Context<Self>) {
        let id = net.session.entity_id();
        let heard = vec![
            cx.subscribe(&net.session, move |this, _, event: &SessionEvent, cx| {
                this.session_said(id, event, cx)
            }),
            cx.subscribe(&net.session, move |this, _, event: &Identified, cx| {
                this.identified(id, event, cx)
            }),
            cx.subscribe(
                &net.founding,
                move |this, founding, event: &Identified, cx| {
                    if this.home.session.entity_id() != id {
                        return;
                    }
                    let chain = crate::runtime::chain_of(&event.status);
                    let net = this.reach(
                        chain,
                        event.origin.clone(),
                        event.source.clone(),
                        Some(event.status.clone()),
                        cx,
                    );
                    founding.update(cx, |source, cx| source.open_on(&net.founding, cx));
                },
            ),
            cx.observe(&net.session, move |this, session, cx| {
                this.candidate_moved(id, &session, cx);
                this.reopen_moved(id, cx);
                this.sync_recent(cx);
            }),
            cx.subscribe(&net.account, move |this, _, event: &AccountEvent, cx| {
                if this.home.session.entity_id() == id {
                    this.account_said(event, cx)
                }
            }),
            cx.observe(&net.screen, move |this, screen, cx| {
                if this.home.session.entity_id() == id {
                    this.screen_moved(&screen, cx)
                }
            }),
            cx.observe(&net.rail, move |this, _, cx| {
                if this.home.session.entity_id() == id {
                    this.open_held(cx);
                }
            }),
            cx.observe(&net.teardown, move |this, teardown, cx| {
                this.teardown_moved(id, &teardown, cx)
            }),
        ];
        self.nets.push((net.clone(), heard));
        self.held_moved(cx);
        cx.notify();
    }

    fn teardown_moved(
        &mut self,
        id: EntityId,
        teardown: &Entity<Teardown>,
        cx: &mut Context<Self>,
    ) {
        let state = teardown.read(cx).get();
        let all_gone = state.all_gone();
        if !all_gone {
            return;
        }
        let mut ended = self.nets.iter().map(|(net, _)| net);
        let Some(net) = ended.find(|net| net.session.entity_id() == id).cloned() else {
            return;
        };
        let url = net.session.read(cx).get().connected_rpc.clone();
        teardown.update(cx, |teardown, cx| teardown.close(cx));
        net.session
            .update(cx, |session, cx| session.forget(&url, cx));
        match net == self.home {
            true => self.leave(cx),
            false => net.session.update(cx, |session, cx| session.disconnect(cx)),
        }
    }

    fn session_said(&mut self, id: EntityId, event: &SessionEvent, cx: &mut Context<Self>) {
        let candidate = self
            .candidate
            .as_ref()
            .is_some_and(|it| it.net.session.entity_id() == id);
        if candidate {
            if let SessionEvent::Connected = event {
                self.console_answered(cx);
            }
            return;
        }
        let home = self.home.session.entity_id() == id;
        match event {
            SessionEvent::LeftNetwork => self.left_network(id, cx),
            SessionEvent::Connected if home => {
                let console_placed = !self.launcher && self.take_up(cx);
                if console_placed {
                    self.swap_console(cx);
                }
                let headless_desk = self.headless() && !self.launcher;
                match headless_desk {
                    true => self.settle_console(cx),
                    false => self.raise_console(cx),
                }
                self.open_held(cx);
            }
            SessionEvent::OtherChain { origin, chain } => self.notice(
                format!("{origin} is a node of {chain}, not of this network."),
                cx,
            ),
            SessionEvent::Connected | SessionEvent::Toast(_) => {}
        }
    }

    fn account_said(&mut self, event: &AccountEvent, cx: &mut Context<Self>) {
        match event {
            AccountEvent::Welcome => {
                self.open_view(layout::CHAT, None, cx);
                self.open_help(cx);
            }
            AccountEvent::Approved => {
                for own in self.by_window.values() {
                    own.overlays
                        .update(cx, |overlays, cx| overlays.close(Overlay::Approve, cx));
                }
            }
            AccountEvent::Toast(_) => {}
        }
    }

    fn screen_moved(&mut self, screen: &Entity<Slice<Screen>>, cx: &mut Context<Self>) {
        let now = *screen.read(cx).get() != Screen::Desk;
        if now == self.launcher {
            return;
        }
        self.launcher = now;
        if !now {
            crate::perf::mark("desk");
            self.take_up(cx);
        }
        self.swap_console(cx);
        if now {
            self.raise_console(cx);
        }
        self.open_held(cx);
        self.settle_console(cx);
    }

    fn layout_moved(&mut self, cx: &mut Context<Self>) {
        cx.set_quit_mode(quit_mode(self.layout));
        let consoleless = !self.headless() && !self.launcher && self.console.is_none();
        match consoleless {
            true => self.raise_console(cx),
            false => self.settle_console(cx),
        }
    }

    pub(crate) fn headless(&self) -> bool {
        self.layout == crate::backend::Layout::Headless
    }

    fn headless_desk(&self) -> bool {
        self.headless() && !self.launcher
    }

    fn in_dialog(&mut self, overlay: Overlay, cx: &mut Context<Self>) -> WindowKey {
        let home = self.home.clone();
        self.in_dialog_on(&home, overlay, cx)
    }

    fn in_dialog_on(&mut self, net: &Net, overlay: Overlay, cx: &mut Context<Self>) -> WindowKey {
        let kind = WindowKind::Dialog(overlay.sort());
        let open = (self.by_window.iter())
            .find_map(|(key, own)| (own.kind == kind && own.net == *net).then_some(*key));
        let key = match open {
            Some(key) => {
                self.raise(key, cx);
                key
            }
            None => self.open_at(net, kind, None, None, cx),
        };
        self.by_window[&key]
            .overlays
            .update(cx, |overlays, cx| overlays.open(overlay, cx));
        key
    }

    fn consent_window(&mut self, front: Option<u64>, cx: &mut Context<Self>) -> Option<WindowKey> {
        let kind = WindowKind::Dialog(Overlay::Consent(0));
        let open = self
            .by_window
            .iter()
            .find_map(|(key, own)| (own.kind == kind).then_some(*key));
        match (open, front) {
            (Some(key), _) => Some(key),
            (None, Some(front)) => Some(self.in_dialog(Overlay::Consent(front), cx)),
            (None, None) => None,
        }
    }

    pub(crate) fn cycled(&self) -> Vec<WindowKey> {
        self.by_window
            .iter()
            .filter(|(key, own)| {
                self.handles.contains_key(key) && !matches!(own.kind, WindowKind::Dialog(_))
            })
            .map(|(key, _)| *key)
            .collect()
    }

    pub(crate) fn cycle(&mut self, from: WindowKey, forward: bool, cx: &mut Context<Self>) {
        let order = self.cycled();
        if let Some(next) = next_window(&order, from, forward) {
            self.raise(next, cx);
        }
    }

    fn settle_console(&mut self, cx: &mut Context<Self>) {
        if !self.headless_desk() {
            return;
        }
        let Some(console) = self.console else {
            return;
        };
        let programs: Vec<&'static str> = self.by_window.get(&console).map_or(Vec::new(), |own| {
            let layout = own.desk.read(cx).get();
            layout.panes.iter().map(|pane| pane.program).collect()
        });
        for (index, program) in programs.into_iter().enumerate().rev() {
            match program == layout::EMPTY {
                true => {
                    let desk = self.by_window[&console].desk.clone();
                    desk.update(cx, |desk, cx| drop(desk.close(index, cx)));
                }
                false => drop(self.move_out(console, index, None, None, cx)),
            }
        }
        let Some(own) = self.by_window.get(&console) else {
            return;
        };
        if !own.desk.read(cx).get().panes.is_empty() {
            return;
        }
        let showing = (*own.overlays.read(cx).get()).filter(|open| open.alone());
        if let Some(Overlay::Settings(page)) = showing {
            if self.move_settings_from(console, page, cx) {
                self.remove(console, cx);
            }
            return;
        }
        self.remove(console, cx);
        match showing {
            Some(Overlay::Consent(_)) => self.sync_consent(cx),
            Some(open) => drop(self.in_dialog(open, cx)),
            None => {}
        }
    }

    fn candidate_moved(&mut self, id: EntityId, session: &Entity<Session>, cx: &mut Context<Self>) {
        let candidate = self
            .candidate
            .as_ref()
            .is_some_and(|it| it.net.session.entity_id() == id);
        let state = session.read(cx).get();
        let failed = candidate && !state.connecting && !state.connected;
        if !failed {
            return;
        }
        let error = state.error.clone();
        self.candidate = None;
        self.drop_unshown(cx);
        self.common
            .toast
            .update(cx, |toast, cx| toast.show(error, cx));
    }

    #[cfg(test)]
    pub(crate) fn compositor_sizes_for_test(&mut self) {
        self.compositor_sizes = true;
    }

    /// Every Recent network no Net holds yet gets one, connected to its
    /// most recent node (D4), and so does every network whose windows
    /// come back, its device key held until a window shows it. None
    /// is asked while the console in front connects. A network is known by
    /// its chain, so it never gets a second Net.
    fn sync_recent(&mut self, cx: &mut Context<Self>) {
        let kept = self.kept_networks(cx);
        let forgotten = self.recent.keys().any(|chain| !kept.contains_key(chain));
        if forgotten {
            self.drop_unshown(cx);
        }
        if self.home.session.read(cx).get().connecting {
            return;
        }
        for (chain, node) in kept {
            let held = self.copy_of(&chain).is_some() | self.net_of_chain(&chain, cx).is_some();
            if !held {
                self.recent_net(chain, node, cx);
            }
        }
    }

    fn kept_networks(&self, cx: &App) -> BTreeMap<String, String> {
        let recent = &self.common.known.read(cx).get().recent_endpoints;
        let known = ducktape_host::session::known_networks(recent)
            .into_iter()
            .filter_map(|network| Some((network.chain()?, network.node().to_owned())));
        let reopened = (self.kept.records())
            .filter(|(chain, _)| self.reopen.contains(*chain))
            .filter_map(|(chain, kept)| Some((chain.to_owned(), kept.node.clone()?)));
        reopened.chain(known).collect()
    }

    fn hold_kept_networks(&mut self, cx: &App) {
        let kept = self.kept_networks(cx);
        self.recent.retain(|chain, _| kept.contains_key(chain));
        let bound: Vec<(String, Net)> = (self.nets.iter())
            .filter_map(|(net, _)| Some((chain_bound_to(net, cx)?, net.clone())))
            .filter(|(chain, _)| kept.contains_key(chain))
            .collect();
        for (chain, net) in bound {
            self.recent.entry(chain).or_insert(net);
        }
    }

    fn recent_net(&mut self, chain: String, node: String, cx: &mut Context<Self>) -> Net {
        let net = Net::new(&self.common, crate::runtime::Network::new(), cx);
        self.hear(&net, cx);
        self.recent.insert(chain, net.clone());
        net.account.update(cx, |account, _| account.hold_key());
        net.session
            .update(cx, |session, cx| session.connect(node, cx));
        net
    }

    /// What moving an earlier release's data in said: a copy that still
    /// runs keeps its network, and a network that moved in opens again.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn moved(&mut self, moved: crate::migrate::Moved, cx: &mut Context<Self>) {
        self.take_move(moved, cx);
        self.sync_recent(cx);
    }

    /// A move taken up before the launch connects anything, so the first
    /// connections know which networks a copy holds and which come back.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn take_move(&mut self, moved: crate::migrate::Moved, cx: &mut Context<Self>) {
        use crate::migrate::Moved;
        (self.common.known.clone()).update(cx, |known, cx| known.reread(cx));
        match moved {
            Moved::Held { profile, socket } => {
                self.copies.insert(profile, socket);
            }
            Moved::Freed { profile, open } => {
                self.copies.remove(&profile);
                if let Some(open) = open {
                    self.moved_open(open, cx);
                }
            }
            Moved::Open(open) => self.moved_open(open, cx),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn moved_open(&mut self, open: crate::migrate::Open, cx: &mut Context<Self>) {
        let windows = open
            .windows
            .and_then(|windows| serde_json::from_value(windows).ok());
        let mut arrangement: Arrangement = windows
            .or_else(|| self.kept.of(&open.chain).cloned())
            .unwrap_or_default();
        arrangement.open = true;
        arrangement.node = open.node.or(arrangement.node);
        self.kept.keep(&open.chain, arrangement, cx);
        self.reopen.insert(open.chain);
    }

    /// The socket of the copy still running `chain`, if one does.
    fn copy_of(&self, chain: &str) -> Option<Option<std::path::PathBuf>> {
        #[cfg(not(target_arch = "wasm32"))]
        let profile = crate::profile::of_chain(chain).ok()?;
        #[cfg(target_arch = "wasm32")]
        let profile = chain.to_owned();
        self.copies.get(&profile).cloned()
    }

    /// What a copy that still runs is handed: a link, or nothing to come
    /// forward. One it can't take is said once.
    fn hand_to_copy(
        &mut self,
        socket: Option<std::path::PathBuf>,
        args: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let launch = crate::shell::Launch {
                args,
                ..crate::shell::Launch::default()
            };
            let handed = cx.background_executor().spawn(async move {
                let socket = socket.ok_or_else(|| "it has no socket".to_owned())?;
                crate::profile::hand_over(&socket, &launch)
            });
            cx.spawn(async move |this, cx| {
                let Err(reason) = handed.await else {
                    return;
                };
                tracing::warn!(target: "ducktape::app", event = "copy_unhanded", %reason, "the copy an earlier release opened separately took nothing");
                let said = "This network is held by an old window. Close that window and it opens here.";
                let _ = this.update(cx, |this, cx| this.notice(said.to_owned(), cx));
            })
            .detach();
        }
        #[cfg(target_arch = "wasm32")]
        let _ = (socket, args, cx);
    }

    /// A network whose windows were open as the app last ran connected:
    /// its console comes back with its kept windows, and it is kept from
    /// here, so it closes once it is let go.
    fn reopen_moved(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let moved = self.nets.iter().map(|(net, _)| net);
        let Some(net) = moved
            .clone()
            .find(|net| net.session.entity_id() == id)
            .cloned()
        else {
            return;
        };
        let state = net.session.read(cx).get();
        if !state.connected {
            return;
        }
        let chain = state.chain.clone();
        if !self.reopen.remove(&chain) {
            return;
        }
        self.keeping.retain(|(held, _)| *held != net);
        self.keeping.push((net.clone(), chain));
        if (net != self.home) & self.console_showing(&net).is_none() {
            self.front_console(&net, cx);
        }
    }

    /// The Net bound to `chain`, if one is held.
    pub(crate) fn net_of_chain(&self, chain: &str, cx: &App) -> Option<Net> {
        let made = (self.recent.get(chain)).or_else(|| {
            (self.candidate.as_ref())
                .filter(|it| it.chain.as_deref() == Some(chain))
                .map(|it| &it.net)
        });
        let bound = |net: &&Net| {
            let session = net.session.read(cx).get();
            net.network.chain() == Some(chain) || session.chain == chain
        };
        (made.cloned()).or_else(|| (self.nets.iter().map(|(net, _)| net)).find(bound).cloned())
    }

    /// The Net of `node`'s network, by the chain Recent or a kept network names for it.
    fn net_of_node(&self, node: &str, cx: &App) -> Option<Net> {
        self.net_of_chain(&self.chain_of_node(node, cx)?, cx)
    }

    /// `net`'s console to the front: the one in front parked while its
    /// window is open, and `net`'s own brought back, or made, its window
    /// raised or opened and its kept windows taken up.
    fn front_console(&mut self, net: &Net, cx: &mut Context<Self>) {
        if *net != self.home {
            let at = self.parked.iter().position(|console| console.net == *net);
            let next = match at {
                Some(at) => self.parked.remove(at),
                None => console_of(net, cx),
            };
            let was = self.swap_in(next, cx);
            if was.key.is_some() {
                self.parked.push(was);
            }
        }
        self.raise_console(cx);
        let console_placed = !self.launcher && self.take_up(cx);
        if console_placed {
            self.swap_console(cx);
        }
        cx.notify();
    }

    fn set_home(&mut self, net: Net, cx: &mut Context<Self>) -> Net {
        let was = std::mem::replace(&mut self.home, net.clone());
        self.settings_follow_the_console(&net, cx);
        was
    }

    fn swap_in(&mut self, console: Console, cx: &mut Context<Self>) -> Console {
        Console {
            net: self.set_home(console.net, cx),
            key: std::mem::replace(&mut self.console, console.key),
            launcher: std::mem::replace(&mut self.launcher, console.launcher),
            desk_bounds: std::mem::replace(&mut self.desk_bounds, console.desk_bounds),
            taken_up: std::mem::replace(&mut self.taken_up, console.taken_up),
        }
    }

    /// A link a banner named, in its chain's console: the one in front
    /// when it shows that chain (or none is named), else that network's
    /// own, brought forward or opened (D2).
    fn open_in(&mut self, chain: Option<String>, link: &str, cx: &mut Context<Self>) {
        let here = self.home.session.read(cx).get().chain.clone();
        let Some(chain) = chain.filter(|chain| *chain != here) else {
            self.home
                .notifications
                .update(cx, |notifications, cx| _ = notifications.refresh(cx));
            return self.open_link_into(link, Opens::Desk(None), cx);
        };
        if let Some(socket) = self.copy_of(&chain) {
            return self.hand_to_copy(socket, vec![link.to_owned()], cx);
        }
        let Some(net) = self.net_of_chain(&chain, cx) else {
            return self.notice(format!("{chain} is not a network this device keeps."), cx);
        };
        self.front_console(&net, cx);
        self.held
            .push((Some(chain), link.to_owned(), Opens::Desk(None)));
        self.open_held(cx);
    }

    /// Open separately: `node`'s network in its own console, beside the
    /// one in front.
    pub(crate) fn open_apart(&mut self, node: String, cx: &mut Context<Self>) {
        let Some(chain) = self.chain_of_node(&node, cx) else {
            return;
        };
        if let Some(socket) = self.copy_of(&chain) {
            return self.hand_to_copy(socket, Vec::new(), cx);
        }
        let net = match self.net_of_chain(&chain, cx) {
            Some(net) => net,
            None => self.recent_net(chain, node, cx),
        };
        self.front_console(&net, cx);
    }

    /// `node`'s chain, as Recent knows it or a kept network names it.
    fn chain_of_node(&self, node: &str, cx: &App) -> Option<String> {
        let recent = &self.common.known.read(cx).get().recent_endpoints;
        ducktape_host::session::chain_of_node(recent, node).or_else(|| {
            (self.kept.records())
                .find(|(_, kept)| kept.node.as_deref() == Some(node))
                .map(|(chain, _)| chain.to_owned())
        })
    }

    pub(crate) fn entities(&self, net: &Net, cx: &Context<Self>) -> Entities {
        Entities {
            shared: Shared::of(&self.common, net),
            windows: cx.entity(),
            #[cfg(not(target_arch = "wasm32"))]
            sessions: self.sessions(),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn sessions(&self) -> Entity<super::Sessions> {
        self.sessions.clone()
    }

    pub(crate) fn home(&self) -> &Net {
        &self.home
    }

    pub(crate) fn nets(&self) -> Vec<Net> {
        self.nets.iter().map(|(net, _)| net.clone()).collect()
    }

    /// The seats follow this window list from now on (`DeskSeats` lives
    /// as long as the windows do).
    pub(crate) fn followed_by(&mut self, desk_seats: Entity<DeskSeats>) {
        self.desk_seats = Some(desk_seats);
    }

    pub(crate) fn fed_by(&mut self, slot_feed: Entity<super::SlotFeed>) {
        self.slot_feed = Some(slot_feed);
    }

    pub(crate) fn console(&self) -> Option<WindowKey> {
        self.console
    }

    /// Whether `key` is a console: the one in front or a parked one.
    fn is_console(&self, key: WindowKey) -> bool {
        let parked = self.parked.iter().any(|console| console.key == Some(key));
        parked | (self.console == Some(key))
    }

    /// The console showing `net`, once its window is open.
    fn console_showing(&self, net: &Net) -> Option<WindowKey> {
        match *net == self.home {
            true => self.console,
            false => (self.parked.iter())
                .find(|console| console.net == *net)
                .and_then(|console| console.key),
        }
    }

    pub(crate) fn active(&self) -> Option<&'static str> {
        self.active
    }

    /// The OS window in front, when it is one of ours: its panes are the
    /// ones the person is looking at (`Seats`).
    pub(crate) fn front(&self) -> Option<WindowKey> {
        self.front
    }

    pub(crate) fn presented(&self, key: WindowKey) -> bool {
        !self.hidden.contains(&key)
    }

    /// Window `key`'s own entities; none for a window that is not ours.
    pub(crate) fn own(&self, key: WindowKey) -> Option<&WindowEntities> {
        self.by_window.get(&key)
    }

    /// Every window's own entities, by key.
    pub(crate) fn by_window(&self) -> &BTreeMap<WindowKey, WindowEntities> {
        &self.by_window
    }

    pub(crate) fn handles(&self) -> &BTreeMap<WindowKey, AnyWindowHandle> {
        &self.handles
    }

    /// The console's own entities, once it is open.
    fn console_own(&self) -> Option<&WindowEntities> {
        self.console.and_then(|key| self.by_window.get(&key))
    }

    #[cfg(test)]
    pub(crate) fn settings_over(&self, key: WindowKey) -> Option<&Entity<Overlays>> {
        let own = self.by_window.get(&key)?;
        match own.kind {
            WindowKind::Console => Some(&own.overlays),
            WindowKind::View { program } if program == layout::SETTINGS => Some(&self.settings),
            _ => None,
        }
    }

    /// The windows as the AX door names them, each name kept for the
    /// window's life: the console "console", any other "console<key>"; in a
    /// run, "console2", "console3", … as they open, a closed one's name
    /// never reused.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn served(&self) -> Vec<crate::ax::Served> {
        self.handles
            .iter()
            .map(|(key, handle)| {
                let name = match self.console == Some(*key) {
                    true => "console".to_owned(),
                    false => format!("console{}", key.0),
                };
                (name, *key, *handle)
            })
            .collect()
    }

    // ---------- opening, raising, closing ----------

    /// A window of `kind`, opened at `at` (`None`: the display's centre),
    /// never sized under `min` (`None`: its kind's own minimum).
    /// Its key and its own entities exist now; the OS window follows
    /// (deferred: the caller is most often mid-update).
    pub(crate) fn open(
        &mut self,
        kind: WindowKind,
        at: Option<Bounds<Pixels>>,
        min: Option<Size<Pixels>>,
        cx: &mut Context<Self>,
    ) -> WindowKey {
        let home = self.home.clone();
        self.open_at(&home, kind, at.map(Placement::windowed), min, cx)
    }

    fn open_at(
        &mut self,
        net: &Net,
        kind: WindowKind,
        at: Option<Placement>,
        min: Option<Size<Pixels>>,
        cx: &mut Context<Self>,
    ) -> WindowKey {
        let _timed = timed();
        let key = WindowKey::unique();
        self.make_own(key, kind, net, cx);
        if kind == WindowKind::Console {
            self.console = Some(key);
        }
        self.open_window(key, kind, at, min, cx);
        cx.notify();
        key
    }

    /// `--live`: `program` in a window of its own, the only window, and so
    /// the one dialogs (a consent card) open in.
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    pub(crate) fn open_live(&mut self, program: &'static str, cx: &mut Context<Self>) {
        let key = self.open(WindowKind::View { program }, None, None, cx);
        self.console = Some(key);
        self.active = Some(program);
        self.by_window[&key]
            .desk
            .update(cx, |desk, cx| desk.seed(program, cx));
    }

    /// Window `key`'s own entities, and what follows them here: the
    /// program in front and the notification centre follow its desk;
    /// anything opening over the desk lets go of the keyboard's hold, and
    /// "Add a device…" closing, however it did, forgets what it found.
    fn make_own(&mut self, key: WindowKey, kind: WindowKind, net: &Net, cx: &mut Context<Self>) {
        net.account.update(cx, |account, cx| account.ask_key(cx));
        let network = net.network.clone();
        let desk = cx.new(|_| Desk::new(Layout::default(), network));
        let session = net.session.clone();
        let (front, overlays) = (
            Front::of_desk(&desk, cx),
            cx.new(|cx| Overlays::new(&session, cx)),
        );
        let sidebar = cx.new(|_| super::SidebarSlot::default());
        let is_settings = kind
            == WindowKind::View {
                program: layout::SETTINGS,
            };
        let chrome = super::ChromeSources {
            session: net.session.clone(),
            chain: net.chain.clone(),
            account: net.account.clone(),
            rail: net.rail.clone(),
            notifications: net.notifications.clone(),
            prefs: self.common.prefs.clone(),
            overlays: match is_settings {
                true => self.settings.clone(),
                false => overlays.clone(),
            },
            front: front.clone(),
            popped: self.popped.clone(),
            sidebar: sidebar.clone(),
            seats: net.seats.clone(),
            held_nets: self.held_nets.clone(),
            known: self.common.known.clone(),
        }
        .derive(cx);
        let overlay = super::OverlaySources {
            windows: cx.weak_entity(),
            spotlight: self.spotlight.clone(),
            overlays: match is_settings {
                true => self.settings.clone(),
                false => overlays.clone(),
            },
            desk: desk.clone(),
            session: net.session.clone(),
            account: net.account.clone(),
            prefs: self.common.prefs.clone(),
            screen: net.screen.clone(),
            teardown: net.teardown.clone(),
            halo: net.halo.clone(),
            nodes: self.common.local_nodes.clone(),
            rail: net.rail.clone(),
            notifications: net.notifications.clone(),
            chain: net.chain.clone(),
            known: self.common.known.clone(),
            keeps_above: crate::shell::windows::can_keep_above(cx),
            key,
        }
        .derive(cx);
        let panes = {
            let sources = super::PaneSources {
                kind,
                desk: desk.clone(),
                rail: net.rail.clone(),
                notifications: net.notifications.clone(),
                prefs: self.common.prefs.clone(),
            };
            cx.new(|cx| super::Panes::new(sources, cx))
        };
        let root = super::RootSources {
            screen: net.screen.clone(),
            overlays: overlays.clone(),
            prefs: self.common.prefs.clone(),
            account: net.account.clone(),
        }
        .derive(cx);
        let dot = cx.new(|_| Slice::new(None));
        let dot_drawn = super::DotSources {
            slot: dot.clone(),
            session: net.session.clone(),
            prefs: self.common.prefs.clone(),
        }
        .derive(cx);
        let own = WindowEntities {
            kind,
            net: net.clone(),
            overlays,
            root,
            dot,
            dot_drawn,
            toast: super::ToastSources {
                toast: self.common.toast.clone(),
                session: net.session.clone(),
                screen: net.screen.clone(),
                prefs: self.common.prefs.clone(),
            }
            .derive(cx),
            programs: super::ProgramsSources {
                rail: net.rail.clone(),
                prefs: self.common.prefs.clone(),
            }
            .derive(cx),
            help: super::HelpSources {
                account: net.account.clone(),
                prefs: self.common.prefs.clone(),
            }
            .derive(cx),
            dark: {
                let prefs = self.common.prefs.clone();
                cx.new(|cx| {
                    let read = prefs.clone();
                    super::Derived::new(move |reads| reads.read(&read).get().dark(), cx)
                })
            },
            sidebar,
            chrome,
            panes,
            overlay,
            desk,
        };
        self.subscriptions
            .push(cx.observe(&own.desk, move |this, desk, cx| {
                // the window in front is the active program, however it got
                // there (a frame or a fill moves no front: `shown` stands)
                if let Some(program) = desk.read(cx).get().shown()
                    && this.active != Some(program)
                {
                    this.active = Some(program);
                    cx.notify();
                }
                this.set_front(key, cx);
                if !this.is_console(key) {
                    this.popped_moved(cx);
                }
                this.keep(key, cx);
            }));
        let dialog = matches!(kind, WindowKind::Dialog(_));
        let (desk, account) = (own.desk.clone(), net.account.clone());
        let mut was = None;
        self.subscriptions
            .push(cx.observe(&own.overlays, move |this, overlays, cx| {
                let open = *overlays.read(cx).get();
                let before = std::mem::replace(&mut was, open);
                let draws = dialog || this.is_console(key);
                if before == Some(Overlay::Approve) && open != before && draws {
                    account.update(cx, |account, cx| account.approve_closed(cx));
                }
                // a consent card closed any way but its own Approve or
                // Cancel (Escape, the backdrop): its ask is refused
                if let Some(Overlay::Consent(asked)) = before
                    && open != before
                    && draws
                {
                    crate::runtime::consent::answer(asked, false);
                }
                // a view's ask waits its turn behind whatever the person has
                // open (`sync_consent`): the desk clear, the front ask shows
                if open.is_none() && this.is_console(key) {
                    let front = crate::runtime::consent::front_asker();
                    overlays.update(cx, |overlays, cx| overlays.follow_consent(front, cx));
                }
                if open.is_some() && desk.read(cx).get().held.is_some() {
                    desk.update(cx, |desk, cx| desk.release(true, cx));
                }
                let console_cleared = open.is_none() && this.is_console(key);
                if console_cleared {
                    this.settle_console(cx);
                }
                let foreign = open.filter(|open| match kind {
                    WindowKind::Dialog(_) => WindowKind::Dialog(open.sort()) != kind,
                    WindowKind::View { .. } => {
                        let headless = this.headless_desk() && !this.is_console(key);
                        headless && !matches!(open, Overlay::Menu(_))
                    }
                    WindowKind::Console => false,
                });
                if let Some(foreign) = foreign {
                    match foreign {
                        Overlay::Settings(page) => {
                            if !this.move_settings_from(key, page, cx) {
                                return;
                            }
                        }
                        foreign => drop(this.in_dialog(foreign, cx)),
                    }
                    match dialog {
                        true => this.remove(key, cx),
                        false => overlays.update(cx, |overlays, cx| overlays.close(foreign, cx)),
                    }
                }
                let dialog_closed = open.is_none() && dialog;
                if dialog_closed {
                    this.hand_back_from(key);
                    this.remove(key, cx);
                }
            }));
        self.by_window.insert(key, own);
    }

    /// Opens the OS window for `key` (deferred: the caller is mid-update)
    /// and remembers its handle and view. On failure a pane on its way
    /// there goes back to the desk and the window is forgotten. Opened, it
    /// takes the Keep on Top asked of it meanwhile; a float's joins every
    /// Space on macOS, and its close sends its pane back (`floated_closes`).
    fn open_window(
        &mut self,
        key: WindowKey,
        kind: WindowKind,
        at: Option<Placement>,
        min: Option<Size<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::{TitlebarOptions, WindowOptions};
        if kind != WindowKind::Dialog(Overlay::Spotlight) {
            self.spotlight_hands_back_to = None;
        }
        let net = self
            .by_window
            .get(&key)
            .map_or_else(|| self.home.clone(), |own| own.net.clone());
        let title = match kind {
            WindowKind::Console => "Ducktape".to_owned(),
            WindowKind::Dialog(overlay) => overlay.title().to_owned(),
            WindowKind::View { program } => {
                crate::shell::panes::label(net.rail.read(cx).rows(), program)
            }
        };
        // the launcher is a small window of a fixed size; the desk grows
        let launcher = kind == WindowKind::Console && self.launcher;
        let extent = match kind {
            WindowKind::Console if launcher => {
                size(px(layers::LAUNCHER_SIZE.0), px(layers::LAUNCHER_SIZE.1))
            }
            WindowKind::Console => size(px(windows::WINDOW_SIZE.0), px(windows::WINDOW_SIZE.1)),
            WindowKind::View { program } => match self.last_size(&net, program, cx) {
                Some(last) => last.max(&windows::min_size(&net.network, kind)),
                None => windows::popout_extent(&net.network, Some(program)),
            },
            WindowKind::Dialog(overlay) => {
                let (wide, tall) = layers::dialog_size(overlay);
                size(px(wide), px(tall))
            }
        };
        let spotlight = kind == WindowKind::Dialog(Overlay::Spotlight);
        let dialog = matches!(kind, WindowKind::Dialog(_));
        let desk = kind == WindowKind::Console && !launcher;
        let desk_place = desk.then_some(self.desk_bounds).flatten();
        let filled = desk
            .then(|| cx.primary_display())
            .flatten()
            .map(|display| WindowBounds::Windowed(display.visible_bounds()));
        let options = WindowOptions {
            window_bounds: Some(
                at.map(|at| at.bounds)
                    .or(desk_place)
                    .or(filled)
                    .unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(None, extent, cx))),
            ),
            display_id: at.and_then(|at| at.display),
            titlebar: (!spotlight).then(|| TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: cfg!(target_os = "macos") && !dialog,
                traffic_light_position: Some(windows::traffic_lights(kind)),
            }),
            is_resizable: !dialog,
            // a pop-out goes down to its view's minimum, as it stands when
            // the window opens (there is no setting it later), a float to
            // its own
            window_min_size: Some(min.unwrap_or_else(|| windows::min_size(&net.network, kind))),
            app_id: Some("dev.ducktape.app".into()),
            kind: match (spotlight, cfg!(target_os = "macos")) {
                (true, true) => gpui_kit::WindowKind::PopUp,
                _ => gpui_kit::WindowKind::Normal,
            },
            window_decorations: (spotlight && cfg!(target_os = "linux"))
                .then_some(gpui_kit::WindowDecorations::Client),
            icon: image::RgbaImage::from_raw(
                128,
                128,
                include_bytes!("../../../assets/icon.rgba").to_vec(),
            )
            .map(std::sync::Arc::new),
            ..Default::default()
        };
        if kind == WindowKind::Console {
            self.asked = options
                .window_bounds
                .as_ref()
                .map(|at| at.get_bounds().size);
        }
        let entities = self.entities(&net, cx);
        let this = cx.entity();
        cx.defer(move |cx| {
            let requested = this.read(cx).pending_address(key, cx);
            let handled = requested.is_some_and(|address| {
                ducktape_host::contract::os().open_window(&address.to_string()) == NewWindow::Shown
            });
            if handled {
                return this.update(cx, |this, cx| this.closed(key, cx));
            }
            let mut opened_view = None;
            let (root_entities, windows) = (entities.clone(), this.clone());
            let closing = this.downgrade();
            let opened = cx.open_window(options, |window, cx| {
                let view = cx.new(|cx| WindowRoot::new(root_entities, key, kind, window, cx));
                opened_view = Some(view.downgrade());
                windows.update(cx, |this, cx| {
                    this.watch_activation(key, window, cx);
                    this.watch_visibility(key, window, cx);
                    this.watch_bounds(key, window, cx);
                });
                window.on_window_should_close(cx, move |window, cx| {
                    lets_close(&closing, key, window, cx)
                });
                // the self-update's healthy signal: the window drew, and the
                // platform's frame loop came round for it
                #[cfg(not(target_arch = "wasm32"))]
                window.on_next_frame(|_, _| crate::update::rendered());
                if launcher
                    && let Err(error) =
                        windows::set_resizable(window, false, Some(windows::traffic_lights(kind)))
                {
                    tracing::warn!(target: "ducktape::app", reason = "set_resizable_failed", %error, "the launcher's size was not fixed");
                }
                cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
            });
            match opened {
                Ok(handle) => {
                    crate::perf::mark("window");
                    this.update(cx, |this, cx| {
                        this.handles.insert(key, handle.into());
                        if let Some(view) = opened_view {
                            this.views.insert(key, view);
                        }
                        if let Some(on) = this.pending_on_top.remove(&key) {
                            this.set_on_top(key, on, cx);
                        }
                        this.activate_starting(cx);
                        if this.floats.contains_key(&key) {
                            this.watch_float(key, handle.into(), cx);
                        }
                        // `Seats` hears the list move: a popped-out pane's
                        // seat moves into its window now
                        cx.notify();
                        this.keep(key, cx);
                    });
                }
                Err(error) => {
                    tracing::error!(target: "ducktape::app", reason = "native_window_open_failed", %error, "window could not be opened");
                    this.update(cx, |this, cx| {
                        let error = format!("The window could not be opened: {error}");
                        entities
                            .session
                            .update(cx, |session, cx| session.note_error(error, cx));
                        // a pane on its way to this window goes back to the desk
                        this.pop_in(key, cx);
                        this.closed(key, cx);
                    });
                }
            }
        });
    }

    fn pending_address(&self, key: WindowKey, cx: &App) -> Option<Address> {
        if self.handles.is_empty() {
            return None;
        }
        let own = self.by_window.get(&key)?;
        let chain =
            Some(own.net.session.read(cx).get().chain.clone()).filter(|chain| !chain.is_empty());
        let address = match own.kind {
            WindowKind::Console => Address::Desk(chain),
            WindowKind::Dialog(asked) => {
                let open = (*own.overlays.read(cx).get()).unwrap_or(asked);
                Address::of_overlay(open, chain)
            }
            WindowKind::View {
                program: layout::SETTINGS,
            } => return None,
            WindowKind::View {
                program: layout::HELP,
            } => Address::Help,
            WindowKind::View {
                program: layout::MEMORY,
            } => Address::Memory,
            WindowKind::View { program } => {
                let desk = own.desk.read(cx).get();
                let pane = desk.panes.iter().find(|pane| pane.program == program);
                let link = pane.and_then(|pane| pane.link(chain.as_deref().unwrap_or_default()));
                link.map_or(Address::Desk(chain), Address::Link)
            }
        };
        Some(address)
    }

    /// Window `key` gains or loses the front: the front moves, the keys
    /// leaving a window end a hold on one of its panes, and the
    /// notification centre hears which window is in front.
    fn watch_activation(&mut self, key: WindowKey, window: &mut Window, cx: &mut Context<Self>) {
        self.subscriptions.push(
            cx.observe_window_activation(window, move |this, window, cx| {
                this.activation(key, window.is_window_active(), cx)
            }),
        );
        self.activation(key, window.is_window_active(), cx);
    }

    fn watch_visibility(&mut self, key: WindowKey, window: &mut Window, cx: &mut Context<Self>) {
        self.subscriptions.push(
            cx.observe_window_visibility(window, move |this, visibility, _, cx| {
                this.visibility(key, visibility.is_visible(), cx)
            }),
        );
        self.visibility(key, window.is_visible(), cx);
    }

    fn visibility(&mut self, key: WindowKey, visible: bool, cx: &mut Context<Self>) {
        let moved = match visible {
            true => self.hidden.remove(&key),
            false => self.hidden.insert(key),
        };
        if moved {
            cx.notify();
        }
    }

    fn watch_bounds(&mut self, key: WindowKey, window: &mut Window, cx: &mut Context<Self>) {
        let moves = cx.observe_window_bounds(window, move |this, window, cx| {
            this.placed.insert(key, Seen::of(window, cx));
            this.keep(key, cx);
        });
        self.placed.insert(key, Seen::of(window, cx));
        self.moves.insert(key, moves);
    }

    fn activation(&mut self, key: WindowKey, active: bool, cx: &mut Context<Self>) {
        let left = !active && self.front == Some(key);
        let spotlight_left = left
            && self
                .by_window
                .get(&key)
                .is_some_and(|own| own.kind == WindowKind::Dialog(Overlay::Spotlight));
        if spotlight_left {
            self.remove(key, cx);
        }
        let front = match active {
            true => Some(key),
            false => self.front.filter(|front| *front != key),
        };
        if front != self.front {
            self.front = front;
            self.popped_moved(cx);
            self.sync_menu(cx);
            cx.notify();
        }
        if !active && let Some(own) = self.by_window.get(&key) {
            own.desk.update(cx, |desk, cx| desk.drop_hold(cx));
        }
        let parked = (self.parked.iter())
            .find(|console| console.key == Some(key))
            .map(|console| console.net.clone());
        if let Some(net) = parked.filter(|_| active) {
            self.front_console(&net, cx);
        }
        self.set_front(key, cx);
        #[cfg(not(target_arch = "wasm32"))]
        ducktape_host::runtime::notify::attend::front(self.front.is_some());
    }

    /// Tells the notification centre whether window `key` is in front and
    /// which view is focused in it: that view's banners stay away (unless
    /// asked for).
    fn set_front(&self, key: WindowKey, cx: &mut App) {
        let Some(own) = self.by_window.get(&key) else {
            return;
        };
        let layout = own.desk.read(cx).get();
        let pane = layout.panes.get(layout.focused);
        let focused = pane.map_or(layout::EMPTY, |pane| pane.program);
        let item = pane.and_then(|pane| pane.item.clone());
        let chain = own.net.session.read(cx).get().chain.clone();
        let front = self.front == Some(key);
        let read = (self.center.lock()).set_front(key, front, &chain, focused, item);
        if read {
            (own.net.notifications).update(cx, |notifications, cx| _ = notifications.refresh(cx));
        }
    }

    /// `Popped` again: every desk's windows but the console's, and the one
    /// in front while a pop-out is.
    fn held_moved(&self, cx: &mut App) {
        let held = self.nets();
        (self.held_nets).update(cx, |slice, cx| _ = slice.set(held, cx));
    }

    fn popped_moved(&self, cx: &mut App) {
        let mut popped = Popped::default();
        for (key, own) in &self.by_window {
            if self.is_console(*key) {
                continue;
            }
            let layout = own.desk.read(cx).get();
            let panes = layout.panes.iter();
            popped
                .open
                .extend(panes.map(|pane| Listed::of(pane, Some(*key))));
            if self.front == Some(*key) {
                popped.front = layout.panes.get(layout.focused).map(|pane| pane.instance);
            }
        }
        self.popped
            .update(cx, |slice, cx| _ = slice.set(popped, cx));
    }

    /// Window `key` to the front. A frame follows even when it is already
    /// active (the switch is timed to it).
    pub(crate) fn raise(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let _timed = timed();
        if !self.is_spotlight(key) {
            self.spotlight_hands_back_to = None;
        }
        if let Some(view) = self.views.get(&key) {
            let _ = view.update(cx, |view, cx| {
                view.start_switch();
                cx.notify()
            });
        }
        if let Some(handle) = self.handles.get(&key) {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
    }

    /// Window `key` is kept above other apps' windows.
    pub(crate) fn on_top(&self, key: WindowKey) -> bool {
        self.on_top.contains(&key)
    }

    /// Keep on Top (the Window menu, ⌘⇧T, Search) on window `key`: on if
    /// it was off, off if it was on.
    pub(crate) fn toggle_on_top(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let on = !self.on_top(key);
        self.set_on_top(key, on, cx);
    }

    /// Window `key` kept above other apps' windows (`on`), or let back
    /// among them. The platform is told a step later (the caller is most
    /// often inside that very window's update), and the state is kept only
    /// once it took it: where it can't (Wayland), nothing changes and the
    /// log says why. A window still opening takes it as it opens. Raising
    /// the window, its activation and its panes moving leave it as it is;
    /// closing it forgets it.
    pub(crate) fn set_on_top(&mut self, key: WindowKey, on: bool, cx: &mut Context<Self>) {
        let Some(handle) = self.handles.get(&key).copied() else {
            // a window still opening takes it once it has (`open_window`)
            if self.by_window.contains_key(&key) {
                self.pending_on_top.insert(key, on);
            }
            return;
        };
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            let told = handle.update(cx, |_, window, _| windows::keep_above(window, on));
            match told {
                Ok(Ok(())) => {
                    let _ = this.update(cx, |this, cx| this.kept_on_top(key, on, cx));
                }
                Ok(Err(error)) => {
                    tracing::error!(target: "ducktape::app", reason = "keep_on_top_failed", %error, on, "the window could not be kept on top");
                }
                // the window closed first
                Err(_) => {}
            }
        });
    }

    /// The platform took window `key`'s Keep on Top.
    fn kept_on_top(&mut self, key: WindowKey, on: bool, cx: &mut Context<Self>) {
        if !self.handles.contains_key(&key) {
            return;
        }
        match on {
            true => self.on_top.insert(key),
            false => self.on_top.remove(&key),
        };
        self.sync_menu(cx);
        self.keep(key, cx);
        // `DeskSeats` hears it: a floated view's pin follows
        cx.notify();
    }

    /// The macOS Window menu's Keep on Top shows the front window's state:
    /// the menu bar is made again when that moved (gpui sets a whole menu
    /// bar, not one item).
    fn sync_menu(&mut self, cx: &mut App) {
        let on = self.front.is_some_and(|front| self.on_top.contains(&front));
        if on != self.menu_on_top {
            self.menu_on_top = on;
            crate::shell::keys::menus(on, cx);
        }
    }

    pub(crate) fn open_settings(&mut self, page: Option<SettingsPage>, cx: &mut Context<Self>) {
        let home = self.home.clone();
        self.settings_seat(&home, page, None, false, None, cx);
    }

    fn settings_seat(
        &mut self,
        on: &Net,
        page: Option<SettingsPage>,
        showing: Option<WindowKey>,
        another: bool,
        at: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) -> NewWindow {
        let current = showing
            .or(self.console)
            .or(self.front)
            .or_else(|| self.handles.keys().next().copied());
        if let Some(own) = current.and_then(|key| self.own(key)) {
            let address = Address::Settings(page).to_string();
            match ducktape_host::contract::os().open_window(&address) {
                NewWindow::OverCurrent => {
                    if showing.is_none() {
                        Overlays::show_settings(&own.overlays, page, cx);
                    }
                    return NewWindow::OverCurrent;
                }
                NewWindow::Shown => return NewWindow::Shown,
                NewWindow::Os => {}
            }
        }
        Overlays::show_settings(&self.settings, page, cx);
        self.own_window_seat(on, layout::SETTINGS, None, another, at, cx);
        NewWindow::Os
    }

    fn move_settings_from(
        &mut self,
        key: WindowKey,
        page: SettingsPage,
        cx: &mut Context<Self>,
    ) -> bool {
        let home = self.home.clone();
        let placed = self.settings_seat(&home, Some(page), Some(key), false, None, cx);
        placed != NewWindow::OverCurrent
    }

    fn open_address(&mut self, address: Address, cx: &mut Context<Self>) {
        match address {
            Address::Link(link) => self.open_link(&link, None, cx),
            Address::Desk(chain) => {
                let kept = chain.and_then(|chain| self.net_of_chain(&chain, cx));
                match kept {
                    Some(net) => self.front_console(&net, cx),
                    None => self.raise_console(cx),
                }
            }
            Address::Help => self.open_help(cx),
            Address::Memory => self.open_memory(cx),
            Address::Settings(page) => self.open_settings(page, cx),
            Address::Spotlight => self.show_spotlight(cx),
            Address::AddDevice => self.show_add_device(cx),
            Address::Consent => self.sync_consent(cx),
            Address::Account => {
                let home = self.home.clone();
                self.show_account_of(&home, cx);
            }
            Address::Notifications => self.show_notifications(cx),
        }
    }

    pub(crate) fn settings_entities(&self, key: WindowKey) -> Option<WindowEntities> {
        let own = self.own(key)?;
        Some(WindowEntities {
            overlays: self.settings.clone(),
            ..own.clone()
        })
    }

    fn close_settings(&mut self, cx: &mut Context<Self>) {
        let settings = WindowKind::View {
            program: layout::SETTINGS,
        };
        for (key, own) in &self.by_window {
            if own.kind == settings {
                self.remove(*key, cx);
            }
        }
    }

    /// The reader's account (`host.show`): the console bar's account menu,
    /// over the console, raised.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn show_account(&mut self, cx: &mut Context<Self>) {
        let home = self.home.clone();
        self.show_account_of(&home, cx);
    }

    pub(crate) fn show_account_asked_by(
        &mut self,
        seats: &Entity<super::Seats>,
        cx: &mut Context<Self>,
    ) {
        let asking = std::iter::once(self.home.clone())
            .chain(self.nets())
            .find(|net| net.seats == *seats);
        if let Some(asking) = asking {
            self.show_account_of(&asking, cx);
        }
    }

    pub(crate) fn show_account_of(&mut self, net: &Net, cx: &mut Context<Self>) {
        let account = net.account.clone();
        let no_key_signs = account.read(cx).signer().is_empty();
        if no_key_signs {
            let opens_the_key = match account.read(cx).is_guest() {
                true => self.home.account.clone(),
                false => account,
            };
            return opens_the_key.update(cx, |account, cx| account.sign_in(cx));
        }
        if self.headless_desk() {
            self.in_dialog_on(net, Overlay::Menu(super::Popover::Account), cx);
            return;
        }
        self.raise_console(cx);
        if let Some(own) = self.console_own() {
            own.overlays.update(cx, |overlays, cx| {
                overlays.open(Overlay::Menu(super::Popover::Account), cx)
            });
        }
    }

    pub(crate) fn show_add_device(&mut self, cx: &mut Context<Self>) {
        if self.headless_desk() {
            self.in_dialog(Overlay::Approve, cx);
            let account = self.home.account.clone();
            return account.update(cx, |account, cx| account.approve_open(cx));
        }
        self.raise_console(cx);
        if let Some(own) = self.console_own() {
            let (overlays, account) = (own.overlays.clone(), own.net.account.clone());
            overlays.update(cx, |overlays, cx| overlays.open(Overlay::Approve, cx));
            account.update(cx, |account, cx| account.approve_open(cx));
        }
    }

    fn is_spotlight(&self, key: WindowKey) -> bool {
        (self.by_window.get(&key))
            .is_some_and(|own| own.kind == WindowKind::Dialog(Overlay::Spotlight))
    }

    #[cfg(test)]
    pub(crate) fn handed_back(&self) -> usize {
        self.handed_back
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn titled(&self, cx: &App) -> Vec<(u64, String)> {
        let rail = self.home.rail.read(cx).rows();
        self.by_window
            .iter()
            .filter(|(key, _)| !self.is_console(**key))
            .filter_map(|(key, own)| {
                let program = own.desk.read(cx).get().panes.first()?.program;
                Some((key.0, crate::shell::panes::label(rail, program)))
            })
            .collect()
    }

    pub(crate) fn held(&self, on: &Net, reads: &super::Reads) -> Vec<&'static str> {
        self.by_window
            .iter()
            .filter(|(key, own)| !self.is_console(**key) && own.net == *on)
            .flat_map(|(_, own)| {
                let layout = reads.read(&own.desk).get();
                layout
                    .panes
                    .iter()
                    .map(|pane| pane.program)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub(crate) fn spotlight(&self) -> &Entity<Spotlight> {
        &self.spotlight
    }

    pub(crate) fn show_spotlight(&mut self, cx: &mut Context<Self>) {
        self.show_spotlight_in(SpotlightMode::Search, cx);
    }

    /// ⌘E: Spotlight in Ask, opening it when it is shut.
    pub(crate) fn ask_spotlight(&mut self, cx: &mut Context<Self>) {
        let spotlight = self.spotlight.clone();
        match self.shown_spotlight(cx) {
            Some(_) => spotlight.update(cx, |spotlight, cx| {
                spotlight.set_mode(SpotlightMode::Ask, cx)
            }),
            None => self.show_spotlight_in(SpotlightMode::Ask, cx),
        }
    }

    fn show_spotlight_in(&mut self, mode: SpotlightMode, cx: &mut Context<Self>) {
        let spotlight = self.spotlight.clone();
        spotlight.update(cx, |spotlight, cx| spotlight.opened(mode, cx));
        if self.spotlight_over_the_console() {
            self.raise_console(cx);
            if let Some(own) = self.console_own() {
                own.overlays
                    .update(cx, |overlays, cx| overlays.open(Overlay::Spotlight, cx));
            }
            return;
        }
        if self.front.is_none() {
            self.spotlight_hands_back_to = windows::front_app();
            if cfg!(target_os = "macos") {
                cx.activate(true);
            }
        }
        let kind = WindowKind::Dialog(Overlay::Spotlight);
        let open =
            (self.by_window.iter()).find_map(|(key, own)| (own.kind == kind).then_some(*key));
        let key = match open {
            Some(key) => {
                self.raise(key, cx);
                key
            }
            None => {
                let host = self.home.clone();
                self.open_at(&host, kind, None, None, cx)
            }
        };
        self.by_window[&key]
            .overlays
            .update(cx, |overlays, cx| overlays.open(Overlay::Spotlight, cx));
    }

    pub(crate) fn toggle_spotlight(&mut self, cx: &mut Context<Self>) {
        match self.shown_spotlight(cx) {
            Some(overlays) => overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx)),
            None => self.show_spotlight(cx),
        }
    }

    fn shown_spotlight(&self, cx: &App) -> Option<Entity<Overlays>> {
        let dialog = WindowKind::Dialog(Overlay::Spotlight);
        let home = match self.spotlight_over_the_console() {
            true => self.console_own(),
            false => self.by_window.values().find(|own| own.kind == dialog),
        };
        (home.map(|own| own.overlays.clone()))
            .filter(|overlays| *overlays.read(cx).get() == Some(Overlay::Spotlight))
    }

    /// Closes Spotlight wherever it is shown.
    pub(crate) fn close_spotlight(&mut self, cx: &mut Context<Self>) {
        if let Some(overlays) = self.shown_spotlight(cx) {
            overlays.update(cx, |it, cx| it.close(Overlay::Spotlight, cx));
        }
    }

    /// Sends Ask's text to `agent` on `chain` as a new quickchat and opens it once the node
    /// names it; a refusal or a lost answer stays in Spotlight beside the text.
    pub(crate) fn ask(&mut self, chain: String, agent: u64, text: String, cx: &mut Context<Self>) {
        let Some(net) = self.net_of_chain(&chain, cx) else {
            return;
        };
        let spotlight = self.spotlight.clone();
        let kept_id = spotlight.read(cx).get().message_id();
        let message_id = kept_id.unwrap_or_else(asking::message_id);
        let op = asking::ask_op(agent, &message_id, &text);
        let (client, seat) = {
            let account = net.account.read(cx);
            (account.client(), account.seat().clone())
        };
        spotlight.update(cx, |spotlight, cx| {
            spotlight.sending(message_id.clone(), cx)
        });
        let work = async move { asking::ask(&client, &seat, op).await };
        spawn_on_runtime(cx, work, move |windows, asked, cx| {
            (windows.spotlight.clone()).update(cx, |spotlight, cx| {
                spotlight.landed(&message_id, &asked, cx)
            });
            let Asked::Opened(quickchat) = asked else {
                return;
            };
            (windows.common.prefs.clone())
                .update(cx, |prefs, cx| prefs.note_spotlight(Some(&chain), ASK, cx));
            windows.close_spotlight(cx);
            if let Some(link) = asking::link(&chain, quickchat) {
                windows.open_link(&link, None, cx);
            }
        })
        .detach();
    }

    /// Searches the bodies of messages and pages on every network the app holds for Search's
    /// typed text, once per text; each network's answer lands beside the text it answers.
    fn search_bodies(&mut self, cx: &mut Context<Self>) {
        let spotlight = self.spotlight.clone();
        let Some(text) = spotlight.read(cx).get().to_search() else {
            return;
        };
        let mut chains: Vec<String> = Vec::new();
        for net in self.nets() {
            let chain = net.session.read(cx).get().chain.clone();
            if chain.is_empty() || chains.contains(&chain) {
                continue;
            }
            let account = net.account.read(cx);
            let reader = (account.get().account.clone())
                .flatten()
                .map(|(number, _)| number);
            let (client, seat) = (account.client(), account.seat().clone());
            let (asked, on) = (text.clone(), chain.clone());
            let work = async move { search::bodies(&client, &seat, &on, reader, &asked).await };
            let (asked, on) = (text.clone(), chain.clone());
            spawn_on_runtime(cx, work, move |windows, bodies, cx| {
                (windows.spotlight.clone()).update(cx, |spotlight, cx| {
                    spotlight.searched(&asked, &on, bodies, cx)
                });
            })
            .detach();
            chains.push(chain);
        }
        spotlight.update(cx, |spotlight, cx| spotlight.searching(text, chains, cx));
    }

    fn spotlight_over_the_console(&self) -> bool {
        !self.headless() & self.console.is_some()
    }

    pub(crate) fn bring(&mut self, net: &Net, cx: &mut Context<Self>) {
        let another_networks_console = !self.headless() & (*net != self.home);
        if another_networks_console {
            self.front_console(net, cx);
        }
    }

    pub(crate) fn front_network(&mut self, node: String, cx: &mut Context<Self>) {
        let Some(net) = self.net_of_node(&node, cx) else {
            return self.switch(node, cx);
        };
        self.front_console(&net, cx);
        let idle = {
            let state = net.session.read(cx).get();
            !state.connected & !state.connecting
        };
        if idle {
            net.session
                .update(cx, |session, cx| session.connect(node, cx));
        }
    }

    pub(crate) fn show_notifications(&mut self, cx: &mut Context<Self>) {
        if self.headless_desk() {
            self.in_dialog(Overlay::Menu(super::Popover::Notifications), cx);
            return;
        }
        self.raise_console(cx);
        if let Some(own) = self.console_own() {
            own.overlays.update(cx, |overlays, cx| {
                overlays.open(Overlay::Menu(super::Popover::Notifications), cx)
            });
        }
    }

    pub(crate) fn raise_console(&mut self, cx: &mut Context<Self>) {
        match self.console {
            Some(key) => self.raise(key, cx),
            None => drop(self.open(WindowKind::Console, None, None, cx)),
        }
    }

    /// The console's card follows the consent queue (`runtime::consent`):
    /// a view's op waits on the person, and the console shows the front of
    /// the queue; the front withdrawn (its request gone), its card closes
    /// and the next ask waiting opens as a new card
    /// (`Overlays::follow_consent`). With no console to ask in, every ask is
    /// refused at once. A view's ask never replaces a dialog the person has
    /// open: its card is the same frame as "Add a device…"'s second screen,
    /// Approve in the same spot, and a view in a pop-out window could land
    /// it under a press meant for that. It opens over a bare desk, or once
    /// the open dialog closes (`make_own`'s observer).
    pub(crate) fn sync_consent(&mut self, cx: &mut Context<Self>) {
        let front = crate::runtime::consent::front_asker();
        let host = match self.headless_desk() {
            true => self.consent_window(front.map(|(ask, _)| ask), cx),
            false => self.console,
        };
        let Some(own) = host.and_then(|key| self.by_window.get(&key)) else {
            return crate::runtime::consent::refuse_all();
        };
        own.overlays
            .update(cx, |overlays, cx| overlays.follow_consent(front, cx));
    }

    /// The OS window `key` off the screen (`closed` follows, from the
    /// platform's word that it went).
    fn remove(&self, key: WindowKey, cx: &mut App) {
        if let Some(handle) = self.handles.get(&key) {
            remove(*handle, cx);
        }
    }

    /// Forgets each window the platform closes ([`Self::closed_id`]), a
    /// step after the close.
    pub(crate) fn forget_closed(this: &Entity<Self>, cx: &mut App) {
        let windows = this.downgrade();
        cx.on_window_closed(move |cx, id| {
            let windows = windows.clone();
            cx.defer(move |cx| {
                let _ = windows.update(cx, |windows, cx| windows.closed_id(id, cx));
            });
        })
        .detach();
    }

    /// The platform says window `id` is gone: it is forgotten, its own
    /// entities with it.
    fn closed_id(&mut self, id: WindowId, cx: &mut Context<Self>) {
        let key = self
            .handles
            .iter()
            .find_map(|(key, handle)| (handle.window_id() == id).then_some(*key));
        if let Some(key) = key {
            self.closed(key, cx);
        }
    }

    fn hand_back_from(&mut self, key: WindowKey) {
        if !self.is_spotlight(key) {
            return;
        }
        let hands_back_to = self.spotlight_hands_back_to.take();
        let hands_back = hands_back_to.is_some();
        tracing::info!(target: "ducktape::app", reason = "spotlight_closed", hands_back, "Spotlight's dialog closed");
        if let Some(app) = hands_back_to {
            windows::hand_activation_back(app);
            #[cfg(test)]
            {
                self.handed_back += 1;
            }
        }
    }

    fn closed(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let _timed = timed();
        let net = self.net_of(key);
        if self.is_spotlight(key) {
            self.spotlight_hands_back_to = None;
        }
        let left = self.by_window.get(&key).and_then(|own| {
            let open = (*own.overlays.read(cx).get())?;
            (own.kind == WindowKind::Dialog(open.sort())).then_some(open)
        });
        match left {
            Some(Overlay::Consent(asked)) => {
                crate::runtime::consent::answer(asked, false);
            }
            Some(Overlay::Approve) => {
                let account = self.home.account.clone();
                account.update(cx, |account, cx| account.approve_closed(cx));
            }
            _ => {}
        }
        self.handles.remove(&key);
        self.views.remove(&key);
        self.by_window.remove(&key);
        self.on_top.remove(&key);
        self.pending_on_top.remove(&key);
        self.floats.remove(&key);
        self.placed.remove(&key);
        self.moves.remove(&key);
        self.hidden.remove(&key);
        if let Some(net) = &net {
            self.shown_moved(net, cx);
        }
        if self.console == Some(key) {
            self.console = None;
        }
        self.parked.retain(|console| console.key != Some(key));
        let next = match self.console {
            None => self.parked.pop(),
            Some(_) => None,
        };
        if let Some(next) = next {
            self.swap_in(next, cx);
        }
        if self.front == Some(key) {
            self.front = None;
        }
        self.drop_unshown(cx);
        self.popped_moved(cx);
        self.sync_menu(cx);
        if let Some(net) = net {
            self.keep_of(&net, cx);
        }
        cx.notify();
    }

    /// Every window off the screen, its input let go first, then the app.
    pub(crate) fn quit(&mut self, cx: &mut Context<Self>) {
        self.stop_keeping(cx);
        let windows = self.handles.values().copied().collect::<Vec<_>>();
        cx.defer(move |cx| {
            for handle in windows {
                let _ = handle.update(cx, |_, window, cx| release_window_input(window, cx));
            }
            cx.quit();
        });
    }

    // ---------- panes across windows ----------

    pub(crate) fn close_item(
        &mut self,
        slotted: u64,
        program: &str,
        item: &str,
        cx: &mut Context<Self>,
    ) {
        let chain = self.by_window.values().find_map(|own| {
            let hosted = own.sidebar.read(cx).hosted()?;
            (hosted.instance == slotted).then(|| own.net.session.read(cx).get().chain.clone())
        });
        let Some(chain) = chain else {
            return;
        };
        let showing: Vec<(WindowKey, usize)> = self
            .by_window
            .iter()
            .filter(|(_, own)| own.net.session.read(cx).get().chain == chain)
            .flat_map(|(key, own)| {
                let panes = own.desk.read(cx).get().panes.iter().enumerate();
                let shown = panes.filter(|(_, pane)| {
                    (pane.program == program) & (pane.item.as_deref() == Some(item))
                });
                shown.map(|(index, _)| (*key, index)).collect::<Vec<_>>()
            })
            .collect();
        for (key, index) in showing.into_iter().rev() {
            self.close_pane(key, index, cx);
        }
    }

    /// Pane `index` of window `key` closed. A pop-out is its one pane: it
    /// goes with it.
    pub(crate) fn close_pane(&mut self, key: WindowKey, index: usize, cx: &mut Context<Self>) {
        let _timed = timed();
        let Some(own) = self.by_window.get(&key) else {
            return;
        };
        own.desk.update(cx, |desk, cx| _ = desk.close(index, cx));
        if !self.is_console(key) {
            self.remove(key, cx);
        }
    }

    /// Pane `index` of window `from` into a window of its own, opened `at`
    /// (where it sat), never sized under `min` (`None`: its view's): the
    /// new window's key. An empty or Help window has no view to carry out.
    pub(crate) fn pop_out(
        &mut self,
        from: WindowKey,
        index: usize,
        at: Option<Bounds<Pixels>>,
        min: Option<Size<Pixels>>,
        cx: &mut Context<Self>,
    ) -> Option<WindowKey> {
        let _timed = timed();
        let own = self.by_window.get(&from)?;
        if !own
            .desk
            .read(cx)
            .get()
            .panes
            .get(index)
            .is_some_and(|pane| pane.pops_out())
        {
            return None;
        }
        self.move_out(from, index, at, min, cx)
    }

    fn move_out(
        &mut self,
        from: WindowKey,
        index: usize,
        at: Option<Bounds<Pixels>>,
        min: Option<Size<Pixels>>,
        cx: &mut Context<Self>,
    ) -> Option<WindowKey> {
        let own = self.by_window.get(&from)?;
        let net = own.net.clone();
        let pane = own.desk.update(cx, |desk, cx| desk.close(index, cx))?;
        let min = min.or_else(|| Some(windows::popout_size(&net.network, pane.program)));
        let kind = WindowKind::View {
            program: pane.program,
        };
        let key = self.open_at(&net, kind, at.map(Placement::windowed), min, cx);
        self.by_window[&key]
            .desk
            .update(cx, |desk, cx| desk.popin(pane, cx));
        Some(key)
    }

    // ---------- a view's float ----------

    /// The window, place and program of the view pane with this
    /// `instance`, wherever it is.
    fn pane_of(&self, instance: u64, cx: &App) -> Option<(WindowKey, usize, &'static str)> {
        self.by_window.iter().find_map(|(key, own)| {
            let layout = own.desk.read(cx).get();
            let index = layout
                .panes
                .iter()
                .position(|pane| pane.instance == instance && pane.is_view())?;
            Some((*key, index, layout.panes[index].program))
        })
    }

    /// The minimum width a view floated in window `key` is laid out down
    /// to; none for a window no view floated.
    pub(crate) fn float_min(&self, key: WindowKey) -> Option<f32> {
        self.floats.get(&key).map(|floated| floated.min_width)
    }

    /// A view's float (`host.float`) of the pane with this `instance`: the
    /// pane into a window of its own whose body is `body`, never under
    /// `min`, kept above other windows when `on_top` and this platform
    /// can; both fit the display the pane was on (a pane on no display
    /// does not float). It opens where this program's float was last left
    /// in this run, else at that display's bottom-right
    /// (`windows::corner`). Floating already, Keep on Top alone follows
    /// `on_top`. The shell knows nothing of what the view does in it.
    pub(crate) fn float(
        &mut self,
        instance: u64,
        body: Size<Pixels>,
        min: Size<Pixels>,
        on_top: bool,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        let Some((from, index, program)) = self.pane_of(instance, cx) else {
            return;
        };
        let above = windows::can_keep_above(cx);
        if self.floats.contains_key(&from) {
            if above {
                self.set_on_top(from, on_top, cx);
            }
            return;
        }
        let display = self.handles.get(&from).and_then(|handle| {
            handle
                .update(cx, |_, window, cx| {
                    window.display(cx).map(|display| display.visible_bounds())
                })
                .ok()
                .flatten()
        });
        let Some(display) = display else {
            return;
        };
        // the body is the float's: its window adds the strip above it, and
        // the two fit the display (a view asks any size)
        let room = size(display.size.width, display.size.height - px(layers::TITLE));
        let body = size(body.width.min(room.width), body.height.min(room.height));
        let min = size(min.width.min(body.width), min.height.min(body.height));
        let window = |body: Size<Pixels>| size(body.width, body.height + px(layers::TITLE));
        let at = self.left.get(program).copied();
        let at = at.or_else(|| Some(windows::corner(window(body), display)));
        let Some(key) = self.pop_out(from, index, at, Some(window(min)), cx) else {
            return;
        };
        // a pop-out is its one pane: it goes with it
        if !self.is_console(from) {
            self.remove(from, cx);
        }
        let min_width = f32::from(min.width);
        let floated = Floated {
            program,
            instance,
            min_width,
            moves: None,
        };
        self.floats.insert(key, floated);
        if on_top && above {
            self.set_on_top(key, true, cx);
        }
        self.keep(key, cx);
    }

    /// A view's unfloat (`host.unfloat`) of the pane with this `instance`:
    /// its float's pane back on the desk (`pop_in`). Nothing while it does
    /// not float.
    pub(crate) fn unfloat(&mut self, instance: u64, cx: &mut Context<Self>) {
        let Some((key, _, _)) = self.pane_of(instance, cx) else {
            return;
        };
        match (self.floats.contains_key(&key), self.across(key)) {
            (true, true) => self.stays_out(key, cx),
            (true, false) => self.pop_in(key, cx),
            (false, _) => {}
        }
    }

    /// The OS closes window `key`: a float's pane goes back on the desk
    /// first (a call does not end at a small window's close button; its
    /// view's own Leave ends it), and its place is kept for the next. Any
    /// other window closes with its pane.
    pub(crate) fn floated_closes(
        &mut self,
        key: WindowKey,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(program) = self.floats.get(&key).map(|floated| floated.program) else {
            return true;
        };
        self.left.insert(program, window.bounds());
        if self.across(key) {
            self.stays_out(key, cx);
            return false;
        }
        self.send_home(key, cx);
        true
    }

    fn across(&self, key: WindowKey) -> bool {
        let console = self
            .console
            .and_then(|console| self.by_window.get(&console));
        let own = self.by_window.get(&key);
        console
            .zip(own)
            .is_some_and(|(console, own)| console.net != own.net)
    }

    fn stays_out(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let floated = self
            .floats
            .remove(&key)
            .map(|floated| (floated.program, floated.instance));
        let net = self.net_of(key).unwrap_or_else(|| self.home.clone());
        let extent = windows::popout_extent(&net.network, floated.map(|(program, _)| program));
        if self.on_top.contains(&key) {
            self.set_on_top(key, false, cx);
        }
        if let Some(handle) = self.handles.get(&key).copied() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let to = Bounds::new(window.bounds().origin, extent);
                    if let Err(error) = windows::set_bounds(window, to, cx) {
                        tracing::warn!(target: "ducktape::app", reason = "set_bounds_failed", %error, "a float stayed at its size as it became a pop-out");
                    }
                });
            });
        }
        self.keep(key, cx);
        cx.notify();
    }

    /// Float `key`'s place, kept as it moves for the program's next float
    /// in this run; on macOS the float is on every Space and over full
    /// screen apps.
    fn watch_float(&mut self, key: WindowKey, handle: AnyWindowHandle, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                windows::join_all_spaces(window);
                let _ = this.update(cx, |this, cx| {
                    let moves = cx.observe_window_bounds(window, move |this, window, _| {
                        if let Some(floated) = this.floats.get(&key) {
                            this.left.insert(floated.program, window.bounds());
                        }
                    });
                    if let Some(floated) = this.floats.get_mut(&key) {
                        floated.moves = Some(moves);
                    }
                });
            });
        });
    }

    /// `program` asked for on window `key`'s desk (a tab, a pick in an empty
    /// window, Spotlight, a link): where `Layout::open` puts it, but a
    /// program that desk does not show and a pop-out does brings the
    /// pop-out forward rather than opening it again (the desk's focused
    /// empty window still takes it). The instance of the one pane brought
    /// forward: a link's route is for its seat alone.
    pub(crate) fn open_program(
        &mut self,
        key: WindowKey,
        program: &'static str,
        seat: layout::Seat,
        arrival: Arrival,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let _timed = timed();
        let (desk, net) = self
            .by_window
            .get(&key)
            .map(|own| (own.desk.clone(), own.net.clone()))?;
        let pane_of = |layout: &Layout| {
            let pane = layout.panes.iter().find(|pane| seat.takes(pane, program));
            pane.map(|pane| pane.instance)
        };
        let layout = desk.read(cx).get();
        let here = layout
            .panes
            .get(layout.focused)
            .is_some_and(|pane| pane.is_empty())
            || pane_of(layout).is_some();
        let away = self
            .by_window
            .iter()
            .filter(|(other, own)| !self.is_console(**other) && **other != key && own.net == net)
            .find_map(|(other, own)| Some((*other, pane_of(own.desk.read(cx).get())?)));
        match away.filter(|_| !here) {
            Some((away, instance)) => {
                self.raise(away, cx);
                Some(instance)
            }
            None => {
                desk.update(cx, |desk, cx| match arrival {
                    Arrival::Front => desk.open(program, seat, cx),
                    Arrival::Link => desk.open_for_link(program, seat, cx),
                });
                // `Layout::open` leaves the pane it opened or found focused
                let layout = desk.read(cx).get();
                let pane = layout.panes.get(layout.focused)?;
                (pane.program == program).then_some(pane.instance)
            }
        }
    }

    /// `program`'s pane opened in the window whose sidebar is `asker`, for an ask to make one
    /// thing there: the network it is on and the pane's instance.
    pub(crate) fn open_to_create(
        &mut self,
        asker: u64,
        program: &'static str,
        cx: &mut Context<Self>,
    ) -> Option<(String, u64)> {
        let (key, chain) = self.by_window.iter().find_map(|(key, own)| {
            let hosted = own.sidebar.read(cx).hosted()?;
            let chain = own.net.session.read(cx).get().chain.clone();
            (hosted.instance == asker).then_some((*key, chain))
        })?;
        let instance = self.open_program(key, program, layout::Seat::Any, Arrival::Link, cx)?;
        Some((chain, instance))
    }

    pub(crate) fn open_to_act(
        &mut self,
        asker: u64,
        program: &'static str,
        item: &str,
        link: &str,
        cx: &mut Context<Self>,
    ) -> Option<(String, u64)> {
        let (key, chain) = self.by_window.iter().find_map(|(key, own)| {
            let hosted = own.sidebar.read(cx).hosted()?;
            let chain = own.net.session.read(cx).get().chain.clone();
            (hosted.instance == asker).then_some((*key, chain))
        })?;
        let Opening::Seat {
            program: opened,
            route: Some(route),
            ..
        } = self.home.rail.read(cx).opening(link, &chain, cx)
        else {
            return None;
        };
        let its_program = opened == program;
        if !its_program {
            return None;
        }
        let own = self.by_window.get(&key)?;
        let (desk, net) = (own.desk.clone(), own.net.clone());
        let shown = (desk.read(cx).get().panes.iter())
            .enumerate()
            .find(|(_, pane)| (pane.program == program) & (pane.item.as_deref() == Some(item)))
            .map(|(index, pane)| (index, pane.instance));
        let instance = match shown {
            Some((index, instance)) => {
                desk.update(cx, |desk, cx| desk.focus(index, cx));
                instance
            }
            None => {
                let instance = desk.update(cx, |desk, cx| desk.open_new(program, None, true, cx));
                crate::runtime::route_to(&net.network, program, instance, route);
                instance
            }
        };
        self.raise(key, cx);
        Some((chain, instance))
    }

    /// Pop-out `key`'s pane back onto the console's desk; its window goes.
    pub(crate) fn pop_in(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.across(key) {
            let network = self
                .by_window
                .get(&key)
                .map(|own| own.net.session.read(cx).get().network.clone())
                .unwrap_or_default();
            let said =
                format!("This window is on {network}, not the console's network, so it stays out.");
            return self.notice(said, cx);
        }
        if self.send_home(key, cx) {
            self.remove(key, cx);
        }
    }

    /// Pop-out `key`'s pane onto the console's desk; false where there is
    /// no console to go back to (or `key` is it).
    fn send_home(&mut self, key: WindowKey, cx: &mut Context<Self>) -> bool {
        let net = self.by_window.get(&key).map(|own| own.net.clone());
        let console = net.and_then(|net| self.console_showing(&net));
        let Some(console) = console.filter(|console| *console != key) else {
            return false;
        };
        let (Some(own), Some(console)) = (self.by_window.get(&key), self.by_window.get(&console))
        else {
            return false;
        };
        if let Some(pane) = own.desk.update(cx, |desk, cx| desk.close(0, cx)) {
            console.desk.update(cx, |desk, cx| desk.popin(pane, cx));
        }
        true
    }

    // ---------- the console's desk ----------

    /// Show a program on the desk (Spotlight, a menu), as the bar's click
    /// does: into an empty focused window, else the window it is in, else
    /// one of its own.
    pub(crate) fn select_view(&mut self, program: &'static str, on: &Net, cx: &mut Context<Self>) {
        let _timed = timed();
        self.open_seat(program, None, None, on, cx);
    }

    pub(crate) fn open_another(
        &mut self,
        program: &'static str,
        on: &Net,
        at: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        if program == layout::SETTINGS {
            self.settings_seat(on, None, None, true, at, cx);
            return;
        }
        self.own_window_seat(on, program, None, true, at, cx);
    }

    fn own_window_seat(
        &mut self,
        on: &Net,
        program: &'static str,
        route: Option<String>,
        another: bool,
        at: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        let held = self
            .by_window
            .iter()
            .filter(|(key, own)| !self.is_console(**key) && own.net == *on)
            .find_map(|(key, own)| {
                let layout = own.desk.read(cx).get();
                let pane = layout.panes.iter().find(|pane| pane.program == program)?;
                Some((*key, pane.instance))
            })
            .filter(|_| !another);
        let instance = match held {
            Some((key, instance)) => {
                self.raise(key, cx);
                instance
            }
            None => {
                let pane = Pane::new(program);
                let instance = pane.instance;
                let kind = WindowKind::View { program };
                let key = self.open_at(on, kind, at.map(Placement::windowed), None, cx);
                self.by_window[&key]
                    .desk
                    .update(cx, |desk, cx| desk.popin(pane, cx));
                instance
            }
        };
        if let Some(route) = route {
            crate::runtime::route_to(&on.network, program, instance, route);
        }
    }

    /// Help on the desk: into the focused window if it is empty, else
    /// where it already is, else a window of its own. (Whether it greets a
    /// new account is `Account.welcome`.)
    pub(crate) fn open_help(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let on_the_desk = self.headless() && !self.launcher;
        if on_the_desk {
            let net = self.net_showing(layout::HELP, cx);
            return self.own_window_seat(&net, layout::HELP, None, false, None, cx);
        }
        if let Some(own) = self.console_own() {
            own.desk.update(cx, |desk, cx| {
                desk.open(layout::HELP, layout::Seat::Any, cx)
            });
        }
    }

    pub(crate) fn open_view(
        &mut self,
        program: &'static str,
        route: Option<&'static str>,
        cx: &mut Context<Self>,
    ) {
        let home = self.home.clone();
        self.open_seat(program, route.map(str::to_owned), None, &home, cx);
    }

    pub(crate) fn open_memory(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if let Some(own) = self.console_own() {
            own.desk.update(cx, |desk, cx| {
                desk.open(layout::MEMORY, layout::Seat::Any, cx)
            });
        }
    }

    pub(crate) fn open_artifact(
        &mut self,
        beside: Option<Entity<Desk>>,
        link: &str,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        if self.headless_desk() {
            return self.artifact_window(link, cx);
        }
        let desk = beside.or_else(|| self.console_own().map(|own| own.desk.clone()));
        if let Some(desk) = desk {
            desk.update(cx, |desk, cx| {
                desk.open_beside(layout::ARTIFACT, link.to_owned(), cx)
            });
        }
    }

    fn artifact_window(&mut self, link: &str, cx: &mut Context<Self>) {
        let program = layout::ARTIFACT;
        let held = self.by_window.iter().find_map(|(key, own)| {
            let panes = &own.desk.read(cx).get().panes;
            let shows =
                |pane: &Pane| pane.program == program && pane.showing.as_deref() == Some(link);
            (!self.is_console(*key) && panes.iter().any(shows)).then_some(*key)
        });
        if let Some(key) = held {
            return self.raise(key, cx);
        }
        let mut pane = Pane::new(program);
        pane.showing = Some(link.to_owned());
        let key = self.open(WindowKind::View { program }, None, None, cx);
        self.by_window[&key]
            .desk
            .update(cx, |desk, cx| desk.popin(pane, cx));
    }

    /// Help asked for (⌘/, a menu): it greets a new account only until
    /// then (`Account.welcome`).
    pub(crate) fn help_asked(&mut self, cx: &mut Context<Self>) {
        self.home
            .account
            .update(cx, |account, cx| account.help_asked(cx));
        self.open_help(cx);
    }

    /// A link, read against the chain in hand:
    /// `duck://<chain>/<program>/<tail>` on this chain, or the short
    /// `duck://<view>/<route>`: the seat opens and its view is handed the
    /// route. The window coming forward is the answer; a notice only says
    /// what there is nothing to see of. `from` is the pane (its program and
    /// instance) whose view opened the link, `None` from anywhere else.
    pub(crate) fn open_link(
        &mut self,
        link: &str,
        from: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        self.open_link_into(link, Opens::Desk(from), cx);
    }

    pub(crate) fn open_link_from(
        &mut self,
        link: &str,
        from: Option<(&'static str, u64)>,
        origin: u64,
        cx: &mut Context<Self>,
    ) {
        self.open_link_into(link, Opens::Tagged(from, origin), cx);
    }

    pub(crate) fn origin_of_opening(&mut self, instance: u64, item: &str) -> Option<u64> {
        let its_own = (self.origins.get(&instance))
            .is_some_and(|(opened, _)| opened.as_deref().is_none_or(|opened| opened == item));
        match its_own {
            true => self.origins.remove(&instance).map(|(_, origin)| origin),
            false => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn opened_by_for_test(&mut self, instance: u64, item: Option<&str>, origin: u64) {
        self.origins
            .insert(instance, (item.map(str::to_owned), origin));
    }

    pub(crate) fn open_link_window(
        &mut self,
        link: &str,
        from: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        let web = matches!(self.home.rail.read(cx).parse_link(link), Link::Web(_));
        let opens = match web {
            true => Opens::Desk(from),
            false => Opens::Window,
        };
        self.open_link_into(link, opens, cx);
    }

    pub(crate) fn open_link_pane(
        &mut self,
        link: &str,
        from: Option<(&'static str, u64)>,
        in_front: bool,
        cx: &mut Context<Self>,
    ) {
        self.open_link_into(link, Opens::Pane(from, in_front), cx);
    }

    /// The launch: home connects to `connect` unless a copy holds its
    /// network, and only then do the Recent networks no Net holds.
    pub(crate) fn started(
        &mut self,
        connect: Option<String>,
        launch: crate::shell::Launch,
        cx: &mut Context<Self>,
    ) {
        let copied = |node: &String| {
            let chain = self.chain_of_node(node, cx);
            chain.and_then(|chain| self.copy_of(&chain)).is_some()
        };
        let connect = connect.filter(|node| !copied(node));
        if let Some(node) = connect {
            self.home
                .session
                .update(cx, |session, cx| session.connect(node, cx));
        }
        self.sync_recent(cx);
        self.starting = launch.activation;
        self.activate_starting(cx);
        self.open_node_of(&launch.args, cx);
        self.hold_links(launch.args, cx);
    }

    /// A launch's `--node <url>`: that node's network in its own console
    /// (an earlier release's restart names the network it was opened for so).
    fn open_node_of(&mut self, args: &[String], cx: &mut Context<Self>) {
        let at = args.iter().position(|arg| arg == "--node");
        if let Some(node) = at.and_then(|at| args.get(at + 1)) {
            self.open_apart(node.clone(), cx);
        }
    }

    fn activate_starting(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.console.and_then(|key| self.handles.get(&key).copied()) else {
            return;
        };
        let Some(token) = self.starting.take() else {
            return;
        };
        cx.defer(move |cx| {
            let told = handle.update(cx, |_, window, _| windows::activate(window, Some(&token)));
            if let Ok(Err(error)) = told {
                tracing::warn!(target: "ducktape::app", reason = "activate_failed", %error, "the console did not end its launch's startup");
            }
        });
    }

    pub(crate) fn hold_links(&mut self, args: Vec<String>, cx: &mut Context<Self>) {
        let addresses = args.iter().filter_map(|arg| Address::read(arg));
        self.held_addresses.extend(addresses);
        let links = args.into_iter().filter(|arg| a_link(arg));
        self.held
            .extend(links.map(|link| (None, link, Opens::Desk(None))));
        self.open_held(cx);
    }

    fn open_held(&mut self, cx: &mut Context<Self>) {
        let nothing_held = self.held.is_empty() & self.held_addresses.is_empty();
        if nothing_held {
            return;
        }
        let session = self.home.session.read(cx).get();
        let ready = session.connected
            && !session.connecting
            && *self.home.screen.read(cx).get() == Screen::Desk;
        if !ready {
            return;
        }
        let here = session.chain.clone();
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.held)
            .into_iter()
            .partition(|(chain, _, _)| chain.as_deref().is_none_or(|chain| chain == here));
        self.held = later;
        for (_, link, opens) in now {
            self.open_link_into(&link, opens, cx);
        }
        for address in std::mem::take(&mut self.held_addresses) {
            self.open_address(address, cx);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn launched(&mut self, launch: crate::shell::Launch, cx: &mut Context<Self>) {
        self.come_forward(launch.activation, cx);
        let linked = launch
            .args
            .iter()
            .any(|arg| a_link(arg) | (arg == "--node"));
        let opens_nothing = !linked && launch.notice.is_none();
        let shows_spotlight = self.headless_desk() && opens_nothing;
        if shows_spotlight {
            self.show_spotlight(cx);
        }
        if let Some(notice) = launch.notice {
            self.open_notice_row(notice, cx);
        }
        self.open_node_of(&launch.args, cx);
        self.hold_links(launch.args, cx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_notice_row(&mut self, notice: crate::shell::NoticeRow, cx: &mut Context<Self>) {
        let Some(net) = self.net_of_chain(&notice.chain, cx) else {
            tracing::info!(target: "ducktape::app", chain = notice.chain, "a launch's notice is of no network held here");
            return;
        };
        let entry = net
            .notifications
            .update(cx, |notifications, cx| notifications.open(notice.row, cx));
        let opened = entry.and_then(|entry| crate::runtime::notify::row_opens(notice.chain, entry));
        if let Some(opened) = opened {
            self.open_opened(opened, cx);
        }
    }

    fn come_forward(&mut self, token: Option<String>, cx: &mut Context<Self>) {
        if cfg!(target_os = "macos") {
            cx.activate(true);
        }
        if self.headless_desk() {
            return;
        }
        self.raise_console(cx);
        if let Some(handle) = self.console.and_then(|key| self.handles.get(&key).copied()) {
            cx.defer(move |cx| {
                let told = handle.update(cx, |_, window, _| windows::activate(window, token.as_deref()));
                if let Ok(Err(error)) = told {
                    tracing::warn!(target: "ducktape::app", reason = "activate_failed", %error, "the console was not brought to the front");
                }
            });
        }
    }

    fn open_link_into(&mut self, link: &str, opens: Opens, cx: &mut Context<Self>) {
        let _timed = timed();
        let chain = self.home.session.read(cx).get().chain.clone();
        match self.home.rail.read(cx).opening(link, &chain, cx) {
            Opening::Seat {
                program,
                route,
                notice,
            } => {
                self.seat_opens(program, route, opens, cx);
                if let Some(said) = notice {
                    self.notice(said, cx);
                }
            }
            Opening::Elsewhere { chain, .. }
                if self.net_of_chain(&chain.to_string(), cx).is_some() =>
            {
                self.open_in(Some(chain.to_string()), link, cx)
            }
            Opening::Elsewhere { chain, .. }
                if self.visit_as_guest(link, &chain.to_string(), cx) => {}
            // another chain's page is not this chain's to show
            Opening::Elsewhere { program, chain } => {
                self.seat_opens(program, None, opens, cx);
                let label = chain.label;
                self.notice(
                    format!("That link is to {label}, not this network; opened {program}."),
                    cx,
                );
            }
            Opening::Browser(url) => ducktape_host::contract::open_web_page(&url, cx),
            Opening::Nothing(said) => self.notice(said, cx),
            Opening::Waiting => self.held.push((Some(chain), link.to_owned(), opens)),
        }
    }

    fn visit_as_guest(&mut self, link: &str, there: &str, cx: &mut Context<Self>) -> bool {
        let recent = &self.common.known.read(cx).get().recent_endpoints;
        let known = ducktape_host::session::known_networks(recent)
            .into_iter()
            .find(|network| network.chain().as_deref() == Some(there))
            .and_then(|network| Some((network.node().to_owned(), network.genesis?)));
        let account = self.home.account.read(cx).get().account.clone().flatten();
        let home = self.home.network.reached_client();
        let seen = (known.is_some(), account.is_some(), home.is_some());
        let (Some((node, to)), Some((account, name)), Some(home)) = (known, account, home) else {
            tracing::info!(target: "ducktape::app", there, ?seen, "not visited as a guest (its node known, an account in hand, home reached)");
            return false;
        };
        tracing::info!(target: "ducktape::app", there, %node, "visiting as a guest");
        let held = link.to_owned();
        let work = crate::runtime::visit(home, to, account);
        spawn_on_runtime(cx, work, move |this, visited, cx| match visited {
            Ok(guest) => this.enter_as_guest(guest, node, name, held, cx),
            Err(said) => this.notice(said, cx),
        })
        .detach();
        true
    }

    fn enter_as_guest(
        &mut self,
        guest: crate::runtime::Guest,
        node: String,
        name: String,
        link: String,
        cx: &mut Context<Self>,
    ) {
        let home = guest.home_seat.network().to_owned();
        let ducktape_host::backend::KeySeat::Open(signer) = guest.home_seat.key_seat() else {
            return self.notice(format!("Sign in to {home} first."), cx);
        };
        let visit = ducktape_host::session::Visit {
            link: guest.peer,
            account: guest.account,
            label: format!("{name}@{home}"),
            signer,
            home_seat: guest.home_seat.clone(),
        };
        let net = Net::new(&self.common, crate::runtime::Network::new(), cx);
        net.network.host_as_guest(guest);
        net.account
            .update(cx, |held, cx| held.host_as_guest(visit, cx));
        self.hear(&net, cx);
        self.candidate = Some(Candidate {
            net: net.clone(),
            chain: None,
        });
        self.held.push((None, link, Opens::Desk(None)));
        net.session
            .update(cx, |session, cx| session.switch(node, cx));
    }

    /// A notification centre row picked: its link opened, else its view's
    /// seat brought forward; one of the host's update notices (`update…`),
    /// Settings › Updates or, in a page, the newer page.
    pub(crate) fn open_notice(&mut self, entry: &Entry, cx: &mut Context<Self>) {
        let update = entry.host().then(|| entry.opens_updates());
        match update {
            Some(true) => self.open_opened(crate::runtime::notify::Opened::Updates, cx),
            Some(false) => {}
            None if !entry.link.is_empty() => self.open_link(&entry.link, None, cx),
            None if self.home.rail.read(cx).lists(&entry.program) => {
                let home = self.home.clone();
                self.open_seat(
                    crate::runtime::intern(&entry.program),
                    None,
                    None,
                    &home,
                    cx,
                )
            }
            None => {}
        }
    }

    fn seat_opens(
        &mut self,
        program: &'static str,
        route: Option<String>,
        opens: Opens,
        cx: &mut Context<Self>,
    ) {
        let by_item = match opens {
            Opens::Desk(from) | Opens::Tagged(from, _) => {
                from.is_none_or(|(from, _)| from != program)
            }
            Opens::Window => true,
            Opens::Pane(..) => false,
        };
        let asked = (route.as_deref())
            .filter(|_| by_item)
            .and_then(|route| self.ask_item_of(program, route, cx));
        match (asked, route) {
            (Some(ask), Some(route)) => {
                (self.links_asking_their_item).insert(ask, (program, route, opens));
            }
            (_, route) => {
                let item = route.clone().filter(|_| by_item);
                self.seat_opens_at(program, item, route, opens, cx);
            }
        }
    }

    pub(crate) fn item_named(&mut self, ask: u64, item: String, cx: &mut Context<Self>) {
        let Some((program, route, opens)) = self.links_asking_their_item.remove(&ask) else {
            return;
        };
        self.seat_opens_at(program, Some(item), Some(route), opens, cx);
    }

    fn ask_item_of(
        &mut self,
        program: &'static str,
        route: &str,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let home = self.home.clone();
        let seats: Vec<_> = (self.by_window.values())
            .filter(|own| own.net == home)
            .flat_map(|own| {
                let layout = own.desk.read(cx).get();
                let seats = own.net.seats.read(cx);
                (layout.panes.iter())
                    .filter(|pane| pane.program == program)
                    .filter_map(|pane| seats.seat(pane.instance))
                    .collect::<Vec<_>>()
            })
            .collect();
        seats.into_iter().find_map(|seat| {
            match seat.update(cx, |seat, cx| seat.ask_item(route.to_owned(), cx)) {
                ItemAsked::Asked(ask) => Some(ask),
                _ => None,
            }
        })
    }

    fn seat_opens_at(
        &mut self,
        program: &'static str,
        item: Option<String>,
        route: Option<String>,
        opens: Opens,
        cx: &mut Context<Self>,
    ) {
        let raised = (item.as_deref().zip(route.as_deref()))
            .is_some_and(|(item, route)| self.raise_item(program, item, route, cx));
        let origin = match opens {
            Opens::Tagged(_, origin) => Some(origin),
            _ => None,
        };
        let slot = match opens {
            Opens::Desk(Some((_, instance))) | Opens::Tagged(Some((_, instance)), _)
                if route.is_some() =>
            {
                self.slot_window(instance, cx)
            }
            _ => None,
        };
        match (raised, slot) {
            (true, _) => {}
            (false, Some(key)) => self.open_row_pane(key, program, item, route, origin, cx),
            (false, None) => self.open_as_asked(program, route, opens, cx),
        }
    }

    fn slot_window(&self, instance: u64, cx: &App) -> Option<WindowKey> {
        self.by_window.iter().find_map(|(key, own)| {
            let hosted = own.sidebar.read(cx).hosted()?;
            (hosted.instance == instance).then_some(*key)
        })
    }

    fn open_row_pane(
        &mut self,
        key: WindowKey,
        program: &'static str,
        item: Option<String>,
        route: Option<String>,
        origin: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let Some(own) = self.by_window.get(&key) else {
            return;
        };
        let (desk, net) = (own.desk.clone(), own.net.clone());
        let instance = desk.update(cx, |desk, cx| desk.open_new(program, None, true, cx));
        if let Some(origin) = origin {
            let by_window = &self.by_window;
            self.origins.retain(|held, _| {
                by_window.values().any(|own| {
                    let panes = &own.desk.read(cx).get().panes;
                    panes.iter().any(|pane| pane.instance == *held)
                })
            });
            self.origins.insert(instance, (item, origin));
        }
        if let Some(route) = route {
            crate::runtime::route_to(&net.network, program, instance, route);
        }
        self.raise(key, cx);
        if self.active != Some(program) {
            self.active = Some(program);
            cx.notify();
        }
    }

    fn raise_item(
        &mut self,
        program: &'static str,
        item: &str,
        route: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let home = self.home.clone();
        let mut here = self.by_window.iter().filter(|(_, own)| own.net == home);
        let shown = here.find_map(|(key, own)| {
            let layout = own.desk.read(cx).get();
            let index = (layout.panes.iter()).position(|pane| {
                (pane.program == program) & (pane.item.as_deref() == Some(item))
            })?;
            let instance = layout.panes[index].instance;
            Some((*key, index, instance, own.desk.clone(), own.net.clone()))
        });
        let Some((key, index, instance, desk, net)) = shown else {
            return false;
        };
        desk.update(cx, |desk, cx| desk.focus_for_link(index, cx));
        self.raise(key, cx);
        if self.active != Some(program) {
            self.active = Some(program);
            cx.notify();
        }
        crate::runtime::route_to(&net.network, program, instance, route.to_owned());
        true
    }

    fn open_as_asked(
        &mut self,
        program: &'static str,
        route: Option<String>,
        opens: Opens,
        cx: &mut Context<Self>,
    ) {
        match opens {
            Opens::Desk(from) | Opens::Tagged(from, _) => {
                self.open_seat(program, route, from, &self.home.clone(), cx)
            }
            Opens::Window => self.open_window_seat(program, route, cx),
            Opens::Pane(from, in_front) => self.open_pane_seat(program, route, from, in_front, cx),
        }
    }

    fn open_pane_seat(
        &mut self,
        program: &'static str,
        route: Option<String>,
        from: Option<(&'static str, u64)>,
        in_front: bool,
        cx: &mut Context<Self>,
    ) {
        if in_front && self.active != Some(program) {
            self.active = Some(program);
            cx.notify();
        }
        if self.headless() {
            let home = self.home.clone();
            return self.own_window_seat(&home, program, route, true, None, cx);
        }
        let beside = from.map(|(_, instance)| instance);
        let key = beside
            .and_then(|instance| self.pane_of(instance, cx))
            .map(|(key, _, _)| key)
            .or(self.console);
        let Some(own) = key.and_then(|key| self.by_window.get(&key)) else {
            return;
        };
        let (desk, net) = (own.desk.clone(), own.net.clone());
        let instance = desk.update(cx, |desk, cx| desk.open_new(program, beside, in_front, cx));
        if let Some(route) = route {
            crate::runtime::route_to(&net.network, program, instance, route);
        }
    }

    fn open_window_seat(
        &mut self,
        program: &'static str,
        route: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let popped: BTreeMap<u64, WindowKey> = self
            .by_window
            .iter()
            .filter(|(key, _)| !self.is_console(**key))
            .flat_map(|(key, own)| {
                let layout = own.desk.read(cx).get();
                layout
                    .panes
                    .iter()
                    .map(|pane| (pane.instance, *key))
                    .collect::<Vec<_>>()
            })
            .collect();
        self.linked
            .retain(|instance, _| popped.contains_key(instance));
        let open = self
            .linked
            .iter()
            .filter(|(_, (linked, at))| *linked == program && *at == route)
            .find_map(|(instance, _)| Some((*popped.get(instance)?, *instance)));
        if self.active != Some(program) {
            self.active = Some(program);
            cx.notify();
        }
        let instance = match open {
            Some((key, instance)) => {
                self.raise(key, cx);
                instance
            }
            None => {
                let pane = Pane::new(program);
                let instance = pane.instance;
                let key = self.open(WindowKind::View { program }, None, None, cx);
                self.by_window[&key]
                    .desk
                    .update(cx, |desk, cx| desk.popin(pane, cx));
                self.linked.insert(instance, (program, route.clone()));
                instance
            }
        };
        if let Some(route) = route {
            crate::runtime::route_to(&self.home.network, program, instance, route);
        }
    }

    /// `program` beside the view in front on the console's desk, not in
    /// place of it, or its pop-out forward (`open_program`), and that one
    /// seat handed `route`. A view's link into its own program (`from`)
    /// goes to its own seat, and nothing comes forward or moves.
    fn open_seat(
        &mut self,
        program: &'static str,
        route: Option<String>,
        from: Option<(&'static str, u64)>,
        on: &Net,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, instance)) = from.filter(|(from, _)| *from == program) {
            if let Some(route) = route {
                let net = self.net_holding(instance, cx);
                crate::runtime::route_to(&net.network, program, instance, route);
            }
            return;
        }
        if self.active != Some(program) {
            self.active = Some(program);
            cx.notify();
        }
        if self.headless() {
            return self.own_window_seat(on, program, route, false, None, cx);
        }
        let (taken, arrival) = match route.is_some() {
            true => (layout::Seat::Any, Arrival::Link),
            false => (layout::Seat::Root, Arrival::Front),
        };
        let seat = self
            .console
            .and_then(|console| self.open_program(console, program, taken, arrival, cx));
        if let Some((route, instance)) = route.zip(seat) {
            crate::runtime::route_to(&self.home.network, program, instance, route);
        }
    }

    /// A link's notice up; the same one again while it is up says nothing
    /// new, so it is not restarted either.
    fn notice(&self, said: String, cx: &mut App) {
        if self.common.toast.read(cx).get() == &said {
            return;
        }
        self.common
            .toast
            .update(cx, |toast, cx| toast.show(said, cx));
    }

    fn left_network(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let _timed = timed();
        let left: Vec<Net> = (self.keeping.iter())
            .filter(|(net, _)| net.session.entity_id() == id)
            .map(|(net, _)| net.clone())
            .collect();
        for net in left {
            self.let_go(&net, cx);
        }
        if self.home.session.entity_id() == id {
            self.taken_up = None;
            if self.active.take().is_some() {
                cx.notify();
            }
        }
        let left = self
            .by_window
            .values()
            .filter(|own| own.net.session.entity_id() == id);
        for own in left {
            own.desk.update(cx, |desk, cx| desk.clear(cx));
            own.overlays.update(cx, |overlays, cx| {
                if let Some(open) = *overlays.get() {
                    overlays.close(open, cx);
                }
            });
        }
    }

    /// A link or a page asked for off the window thread (a banner's click,
    /// the passkey page).
    fn open_opened(&mut self, opened: crate::runtime::notify::Opened, cx: &mut Context<Self>) {
        use crate::runtime::notify::Opened;
        match opened {
            Opened::Link { chain, link } => self.open_in(chain, &link, cx),
            Opened::Updates => {
                if !ducktape_host::contract::os().take_update() {
                    self.open_settings(Some(SettingsPage::Updates), cx)
                }
            }
        }
    }

    pub(crate) fn posted(&mut self, posted: Posted, cx: &mut Context<Self>) {
        match posted {
            Posted::Banner(opened, activation) => {
                self.open_opened(opened, cx);
                self.come_forward(activation, cx);
            }
            #[cfg(not(target_arch = "wasm32"))]
            Posted::Url(url) => cx.open_url(&url),
            #[cfg(not(target_arch = "wasm32"))]
            Posted::UpdatesMoved => {
                // its notices' rows too: the bell's count and list
                self.home
                    .notifications
                    .update(cx, |notifications, cx| notifications.refresh(cx));
                cx.refresh_windows()
            }
        }
    }

    pub(crate) fn switch(&mut self, node: String, cx: &mut Context<Self>) {
        let source = (self.common.reach.status)(&node);
        self.switch_by(node, source, cx);
    }

    pub(crate) fn connect_typed(&mut self, typed: &Entity<Session>, cx: &mut Context<Self>) {
        if let Some(node) = typed.update(cx, |session, cx| session.typed_origin(cx)) {
            self.switch(node, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn connect_typed_through(
        &mut self,
        typed: &Entity<Session>,
        source: StatusSource,
        cx: &mut Context<Self>,
    ) {
        if let Some(node) = typed.update(cx, |session, cx| session.typed_origin(cx)) {
            self.switch_by(node, source, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn switch_through(
        &mut self,
        node: String,
        source: StatusSource,
        cx: &mut Context<Self>,
    ) {
        self.switch_by(node, source, cx);
    }

    /// `node` reached from the console: its network is known first, by Recent or by the console's
    /// Session asking the node once, and that network's one Net is brought forward and moved to
    /// `node`; a network no Net holds gets one.
    fn switch_by(&mut self, node: String, source: StatusSource, cx: &mut Context<Self>) {
        self.candidate = None;
        let Some(chain) = self.chain_of_node(&node, cx) else {
            return self
                .home
                .session
                .update(cx, |session, cx| session.identify(node, source, cx));
        };
        self.reach(chain, node, source, None, cx);
    }

    fn identified(&mut self, id: EntityId, event: &Identified, cx: &mut Context<Self>) {
        if self.home.session.entity_id() != id {
            return;
        }
        let chain = crate::runtime::chain_of(&event.status);
        let answered = Some(event.status.clone());
        self.reach(
            chain,
            event.origin.clone(),
            event.source.clone(),
            answered,
            cx,
        );
    }

    fn reach(
        &mut self,
        chain: String,
        node: String,
        source: StatusSource,
        answered: Option<crate::backend::NodeStatus>,
        cx: &mut Context<Self>,
    ) -> Net {
        let Some(net) = self.net_of_chain(&chain, cx) else {
            return self.reach_new(chain, node, source, answered, cx);
        };
        if net != self.home {
            match self.parked.iter().any(|console| console.net == net) {
                true => self.front_console(&net, cx),
                false => self.move_console(net.clone(), cx),
            }
        }
        let here = {
            let state = net.session.read(cx).get();
            let answering = matches!(state.link, ducktape_host::session::Link::Connected);
            node == state.connected_rpc && !state.connecting && answering
        };
        if !here {
            Self::connect_at(&net, node, source, answered, cx);
        }
        self.drop_unshown(cx);
        net
    }

    fn reach_new(
        &mut self,
        chain: String,
        node: String,
        source: StatusSource,
        answered: Option<crate::backend::NodeStatus>,
        cx: &mut Context<Self>,
    ) -> Net {
        let unbound = self.home.network.chain().is_none() & !self.shows(&self.home);
        let net = match unbound {
            true => self.home.clone(),
            false => {
                let net = Net::new(&self.common, crate::runtime::Network::new(), cx);
                self.hear(&net, cx);
                let chain = Some(chain);
                let candidate = net.clone();
                self.candidate = Some(Candidate {
                    net: candidate,
                    chain,
                });
                net
            }
        };
        self.drop_unshown(cx);
        Self::connect_at(&net, node, source, answered, cx);
        net
    }

    fn connect_at(
        net: &Net,
        node: String,
        source: StatusSource,
        answered: Option<crate::backend::NodeStatus>,
        cx: &mut Context<Self>,
    ) {
        net.session.update(cx, |session, cx| match answered {
            Some(status) => session.connect_answered_by(node, source, status, cx),
            None => session.connect_through(node, source, cx),
        });
    }

    pub(crate) fn act(
        &mut self,
        action: ducktape_host::session::NetworkAction,
        from: &Entity<Session>,
        cx: &mut Context<Self>,
    ) {
        use ducktape_host::session::NetworkAction;
        match action {
            NetworkAction::Switch(node) => self.switch(node, cx),
            NetworkAction::Add => self.leave(cx),
            NetworkAction::Manage => self.open_settings(Some(SettingsPage::Networks), cx),
            NetworkAction::Apart(node) => self.open_apart(node, cx),
            NetworkAction::Move(node, before) => (self.common.known.clone())
                .update(cx, |known, cx| known.move_network(&node, before, cx)),
            NetworkAction::Forget(node) => from.update(cx, |session, cx| session.forget(&node, cx)),
            NetworkAction::Verify(on) => {
                from.update(cx, |session, cx| session.set_verification(on, cx))
            }
        }
    }

    pub(crate) fn switch_to_network_at(
        &mut self,
        key: WindowKey,
        place: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(net) = self.net_of(key) else {
            return;
        };
        if let Some(switch) = self.network_switch_at(&net, place, cx) {
            self.act(switch, &net.session, cx);
        }
    }

    pub(crate) fn network_switch_at(
        &self,
        net: &Net,
        place: usize,
        cx: &App,
    ) -> Option<ducktape_host::session::NetworkAction> {
        let known = self.common.known.read(cx).get();
        let session = net.session.read(cx).get();
        let networks = ducktape_host::session::networks_of(known, session);
        let network = networks.get(place)?;
        let switcher = ducktape_host::session::Surface::Switcher;
        network.offers(switcher, false).into_iter().next()
    }

    pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
        let net = Net::new(&self.common, crate::runtime::Network::new(), cx);
        self.hear(&net, cx);
        self.move_console(net, cx);
        self.drop_unshown(cx);
        self.raise_console(cx);
    }

    fn console_answered(&mut self, cx: &mut Context<Self>) {
        let Some(candidate) = self.candidate.take() else {
            return;
        };
        self.move_console(candidate.net, cx);
        self.drop_unshown(cx);
    }

    fn move_console(&mut self, net: Net, cx: &mut Context<Self>) {
        let _timed = timed();
        self.taken_up = None;
        self.active = None;
        let left = self.set_home(net.clone(), cx);
        if let Some(console) = self.console {
            let kind = self
                .by_window
                .get(&console)
                .map_or(WindowKind::Console, |own| own.kind);
            self.make_own(console, kind, &net, cx);
            self.draw_over(console, &net, cx);
        }
        self.shown_moved(&left, cx);
        let launcher = *net.screen.read(cx).get() != Screen::Desk;
        let launcher_moved = launcher != self.launcher;
        self.launcher = launcher;
        let console_placed = !self.launcher && self.take_up(cx);
        let console_moves = launcher_moved || console_placed;
        if console_moves {
            self.swap_console(cx);
        }
        self.drop_unshown(cx);
        self.open_held(cx);
        cx.notify();
    }

    fn draw_over(&self, key: WindowKey, net: &Net, cx: &mut Context<Self>) {
        let entities = self.entities(net, cx);
        let handle = self.handles.get(&key).copied();
        let view = self.views.get(&key).cloned();
        if let (Some(handle), Some(view)) = (handle, view) {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    view.update(cx, |root, cx| root.over(entities, window, cx))
                });
            });
        }
    }

    fn settings_follow_the_console(&mut self, net: &Net, cx: &mut Context<Self>) {
        let settings = WindowKind::View {
            program: layout::SETTINGS,
        };
        let elsewhere: Vec<WindowKey> = (self.by_window.iter())
            .filter(|(_, own)| own.kind == settings)
            .filter(|(_, own)| own.net != *net)
            .map(|(key, _)| *key)
            .collect();
        for key in elsewhere {
            self.make_own(key, settings, net, cx);
            self.by_window[&key]
                .desk
                .update(cx, |desk, cx| desk.popin(Pane::new(layout::SETTINGS), cx));
            self.draw_over(key, net, cx);
        }
    }

    fn shows(&self, net: &Net) -> bool {
        self.by_window
            .iter()
            .any(|(key, own)| !self.is_console(*key) && own.net == *net)
    }

    fn shows_program(&self, program: &'static str, cx: &App) -> bool {
        self.by_window.iter().any(|(key, own)| {
            !self.is_console(*key) && own.net == self.home && own.desk.read(cx).holds(program)
        })
    }

    fn net_holding(&self, instance: u64, cx: &App) -> Net {
        self.pane_of(instance, cx)
            .and_then(|(key, _, _)| self.by_window.get(&key))
            .map_or_else(|| self.home.clone(), |own| own.net.clone())
    }

    fn net_showing(&self, program: &'static str, cx: &App) -> Net {
        (self.by_window.iter())
            .filter(|(key, _)| !self.is_console(**key))
            .find(|(_, own)| own.desk.read(cx).holds(program))
            .map_or_else(|| self.home.clone(), |(_, own)| own.net.clone())
    }

    pub(crate) fn net_of(&self, key: WindowKey) -> Option<Net> {
        self.by_window.get(&key).map(|own| own.net.clone())
    }

    fn live(&self, net: &Net) -> bool {
        *net == self.home
            || self.candidate.as_ref().is_some_and(|it| it.net == *net)
            || self.by_window.values().any(|own| own.net == *net)
            || self.recent.values().any(|held| held == net)
    }

    fn drop_unshown(&mut self, cx: &mut Context<Self>) {
        self.hold_kept_networks(cx);
        let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut self.nets)
            .into_iter()
            .partition(|(net, _)| self.live(net));
        self.nets = kept;
        for (net, _) in &gone {
            self.let_go(net, cx);
        }
        self.held_moved(cx);
        cx.notify();
        for (net, heard) in gone {
            drop(heard);
            net.seats
                .update(cx, |seats, cx| seats.place(BTreeMap::new(), cx));
            net.session.update(cx, |session, cx| session.disconnect(cx));
        }
    }

    // ---------- the console's shape ----------

    /// The appearance chosen, onto the app's theme; the OS's word back
    /// into `Prefs`.
    pub(crate) fn sync_appearance(&mut self, cx: &mut Context<Self>) {
        use gpui_kit::component::{Theme, ThemeMode};
        let _timed = timed();
        match self.common.prefs.read(cx).get().appearance {
            crate::backend::Appearance::Light => Theme::change(ThemeMode::Light, None, cx),
            crate::backend::Appearance::Dark => Theme::change(ThemeMode::Dark, None, cx),
            crate::backend::Appearance::System => Theme::sync_system_appearance(None, cx),
        }
        let dark = Theme::global(cx).is_dark();
        self.common
            .prefs
            .update(cx, |prefs, cx| prefs.set_system_dark(dark, cx));
        theme::configure_native_theme(cx);
    }

    /// The launcher and the desk are one window: crossing from one to
    /// the other resizes it in place rather than closing it and opening
    /// another. The launcher comes up centred on the window's display, at
    /// its fixed size; the desk comes back where it was, at its size,
    /// maximized or fullscreen again if it had been, and resizes again.
    /// The first desk fills its display's work area.
    fn swap_console(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.console else {
            return;
        };
        let (Some(handle), Some(view)) = (
            self.handles.get(&key).copied(),
            self.views.get(&key).cloned(),
        ) else {
            return;
        };
        let launcher = self.launcher;
        let desk = self.desk_bounds;
        let (asked, compositor_sizes) = (self.asked, self.compositor_sizes);
        // deferred: the crossing is often heard from inside this very
        // window's update (a click on Lock), where it can't be updated again
        cx.spawn(async move |this, cx| {
            // the frames the window reports, `None` while still full size
            let (heard, frames) = mpsc::unbounded();
            // a full-size window ignores (or the window manager overrides) a
            // new frame, so leave that state first
            let left = handle
                .update(cx, |_, window, cx| {
                    let bounds = window.window_bounds().get_bounds();
                    let left = if window.is_fullscreen() {
                        window.toggle_fullscreen();
                        WindowBounds::Fullscreen(bounds)
                    } else if window.is_maximized() {
                        // macOS "maximized" is only a size a new frame replaces
                        if !cfg!(target_os = "macos") {
                            window.zoom_window();
                        }
                        WindowBounds::Maximized(bounds)
                    } else {
                        return (WindowBounds::Windowed(bounds), None);
                    };
                    let observing = view
                        .update(cx, |_, cx| {
                            cx.observe_window_bounds(window, move |_, window, _| {
                                let frame = (!window.is_fullscreen() && !window.is_maximized())
                                    .then(|| window.bounds());
                                let _ = heard.unbounded_send(frame);
                            })
                        })
                        .ok();
                    (left, observing)
                })
                .ok();
            // held until the wait is over
            let (mut left, _observing) = left.unzip();
            let full = matches!(left, Some(WindowBounds::Fullscreen(_)))
                || matches!(left, Some(WindowBounds::Maximized(_))) && !cfg!(target_os = "macos");
            if full {
                // the window manager (or macOS's animation) puts back the
                // frame the window had before it went full size: wait for it,
                // and keep it as the frame the desk goes full size from again
                let restored = match left_full_size(frames, cx).await {
                    Some(restored) => Some(restored),
                    // it never said: take the window as it is
                    None => handle
                        .update(cx, |_, window, _| {
                            (!window.is_fullscreen() && !window.is_maximized())
                                .then(|| window.bounds())
                        })
                        .ok()
                        .flatten(),
                };
                if let Some(restored) = restored {
                    left = left.map(|left| match left {
                        WindowBounds::Fullscreen(_) => WindowBounds::Fullscreen(restored),
                        _ => WindowBounds::Maximized(restored),
                    });
                }
            }
            let resized = handle.update(cx, |_, window, cx| {
                let given = compositor_sizes
                    && asked.is_some_and(|asked| asked != window.window_bounds().get_bounds().size);
                let display = window.display(cx).map(|display| display.visible_bounds());
                let centred = |extent: gpui_kit::Size<Pixels>| match display {
                    Some(display) => windows::centered(extent, display),
                    None => Bounds::new(window.bounds().origin, extent),
                };
                let to = match (launcher, desk) {
                    (true, _) => centred(size(
                        px(layers::LAUNCHER_SIZE.0),
                        px(layers::LAUNCHER_SIZE.1),
                    )),
                    (false, Some(desk)) => desk.get_bounds(),
                    (false, None) => display.unwrap_or_else(|| {
                        centred(size(px(windows::WINDOW_SIZE.0), px(windows::WINDOW_SIZE.1)))
                    }),
                };
                // the launcher is fixed at its size, the desk resizes; set
                // first: a fixed window still takes the new size, and the
                // desk's zoom or full screen needs a resizable one
                let lights = Some(windows::traffic_lights(WindowKind::Console));
                if let Err(error) = windows::set_resizable(window, !launcher, lights) {
                    tracing::warn!(target: "ducktape::app", reason = "set_resizable_failed", %error, launcher, "the console's resizing was not switched");
                }
                if !given && let Err(error) = windows::set_bounds(window, to, cx) {
                    tracing::warn!(target: "ducktape::app", reason = "set_bounds_failed", %error, launcher, "the console was not moved");
                }
                match (launcher, desk) {
                    (false, Some(WindowBounds::Fullscreen(_))) => window.toggle_fullscreen(),
                    (false, Some(WindowBounds::Maximized(_))) if !cfg!(target_os = "macos") => {
                        window.zoom_window()
                    }
                    _ => {}
                }
                (!given).then_some(to.size)
            });
            if let Ok(Some(size)) = resized {
                let _ = this.update(cx, |this, _| this.asked = Some(size));
            }
            if launcher {
                let _ = this.update(cx, |this, _| this.desk_bounds = left);
            }
        })
        .detach();
    }

    fn take_up(&mut self, cx: &mut Context<Self>) -> bool {
        let chain = self.home.session.read(cx).get().chain.clone();
        let unknown_or_taken_up = chain.is_empty() || self.taken_up.as_ref() == Some(&chain);
        let live = (self.console_own()).is_some_and(|own| own.kind != WindowKind::Console);
        let nothing_to_take_up = unknown_or_taken_up || live;
        if nothing_to_take_up {
            return false;
        }
        self.taken_up = Some(chain.clone());
        let home = self.home.clone();
        let elsewhere = (self.keeping.iter()).any(|(net, kept)| *net == home && *kept != chain);
        if elsewhere {
            self.let_go(&home, cx);
        }
        self.keeping.retain(|(net, _)| *net != home);
        self.keeping.push((home, chain.clone()));
        let Some(arrangement) = self.kept.of(&chain).cloned() else {
            return false;
        };
        let displays: Vec<arrangement::Display> = (cx.displays().iter())
            .map(|display| arrangement::Display::of(display.as_ref()))
            .collect();
        let primary =
            (cx.primary_display()).map(|display| arrangement::Display::of(display.as_ref()));
        let mut console_placed = false;
        for window in arrangement.windows {
            let placement = window.placement(&displays, primary.as_ref());
            let on_top = window.on_top && windows::can_keep_above(cx);
            let layout = window.desk.layout();
            let routes: Vec<(&'static str, u64, String)> = layout
                .panes
                .iter()
                .filter_map(|pane| Some((pane.program, pane.instance, pane.showing.clone()?)))
                .collect();
            let desk = match window.console {
                true => {
                    if self.desk_bounds.is_none() {
                        let min = windows::min_size(&self.home.network, WindowKind::Console);
                        self.desk_bounds = Some(arrangement::at_least(placement.bounds, min));
                        console_placed = self.console.is_some();
                    }
                    if let Some(console) = self.console.filter(|_| on_top) {
                        self.set_on_top(console, true, cx);
                    }
                    self.console_own().map(|own| own.desk.clone())
                }
                false => {
                    let alone = layout.panes.first().filter(|_| layout.panes.len() == 1);
                    let Some(program) = alone
                        .filter(|pane| pane.pops_out())
                        .map(|pane| pane.program)
                    else {
                        continue;
                    };
                    if program != layout::ARTIFACT && self.shows_program(program, cx) {
                        continue;
                    }
                    let kind = WindowKind::View { program };
                    let min = windows::min_size(&self.home.network, kind);
                    let placement = Placement {
                        bounds: arrangement::at_least(placement.bounds, min),
                        ..placement
                    };
                    let home = self.home.clone();
                    let key = self.open_at(&home, kind, Some(placement), None, cx);
                    if on_top {
                        self.set_on_top(key, true, cx);
                    }
                    self.by_window.get(&key).map(|own| own.desk.clone())
                }
            };
            if let Some(desk) = desk {
                desk.update(cx, |desk, cx| desk.take_up(layout, cx));
                for (program, instance, route) in routes {
                    crate::runtime::route_to(&self.home.network, program, instance, route);
                }
            }
        }
        console_placed
    }

    fn keep(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        if let Some(net) = self.net_of(key) {
            self.keep_of(&net, cx);
        }
    }

    fn keep_of(&mut self, net: &Net, cx: &mut Context<Self>) {
        if let Some(chain) = self.keeping_of(net) {
            self.keep_net(net, &chain, cx);
        }
    }

    /// The chain `net` keeps its windows under, while it keeps and no
    /// console of its shows the launcher.
    fn keeping_of(&self, net: &Net) -> Option<String> {
        let launcher = match *net == self.home {
            true => self.launcher,
            false => (self.parked.iter())
                .find(|console| console.net == *net)
                .is_some_and(|console| console.launcher),
        };
        let kept = self.keeping.iter().find(|(held, _)| held == net);
        kept.map(|(_, chain)| chain.clone()).filter(|_| !launcher)
    }

    /// `net`'s windows kept under `chain`, with the node it is on; with none
    /// shown, what was kept stays, and with no console shown, its kept
    /// console stays.
    fn keep_net(&mut self, net: &Net, chain: &str, cx: &mut Context<Self>) {
        let shown: Vec<(WindowKey, &WindowEntities)> = (self.by_window.iter())
            .filter(|(_, own)| (own.net == *net) & !matches!(own.kind, WindowKind::Dialog(_)))
            .map(|(key, own)| (*key, own))
            .collect();
        let consoleless = !shown.is_empty() & !shown.iter().any(|(key, _)| self.is_console(*key));
        let carried = (self.kept.of(chain).filter(|_| consoleless))
            .and_then(|before| before.windows.iter().find(|window| window.console))
            .map(|window| {
                let seen = Seen {
                    display: window.display.clone(),
                    bounds: window.bounds(),
                };
                (seen, window.desk.layout(), window.on_top)
            });
        let carried = carried
            .as_ref()
            .map(|(seen, layout, on_top)| arrangement::Open {
                console: true,
                floated: false,
                on_top: *on_top,
                seen,
                layout,
            });
        let open = shown.iter().filter_map(|(key, own)| {
            Some(arrangement::Open {
                console: self.is_console(*key),
                floated: self.floats.contains_key(key),
                on_top: self.on_top.contains(key),
                seen: self.placed.get(key)?,
                layout: own.desk.read(cx).get(),
            })
        });
        let mut arrangement = Arrangement::of(carried.into_iter().chain(open));
        let before = self.kept.of(chain);
        if !arrangement.open {
            let Some(before) = before.cloned() else {
                return;
            };
            arrangement = before;
        } else {
            arrangement.keep_sizes_of(before);
            let node = net.session.read(cx).get().connected_rpc.clone();
            let node = Some(node).filter(|node| !node.is_empty());
            arrangement.node = node.or_else(|| before.and_then(|before| before.node.clone()));
        }
        self.kept.keep(chain, arrangement, cx);
    }

    fn last_size(&self, net: &Net, program: &str, cx: &App) -> Option<Size<Pixels>> {
        let chain = &net.session.read(cx).get().chain;
        self.kept.of(chain)?.last_size(program)
    }

    /// A window of `net` closed or went to another network: with none of
    /// its own left, its chain is kept closed, and `net` stays kept for the
    /// windows it opens next.
    fn shown_moved(&mut self, net: &Net, cx: &mut Context<Self>) {
        let shown = self.by_window.values().any(|own| own.net == *net);
        let kept = self.keeping.iter().find(|(held, _)| held == net);
        if let Some(chain) = kept.map(|(_, chain)| chain.clone()).filter(|_| !shown) {
            self.kept_closed(&chain, cx);
        }
    }

    /// `net` keeps its chain's windows no more (it left the network, went
    /// to another chain, or was dropped): every way out of `keeping` but a
    /// quit. That chain stays closed as the app starts again, with its
    /// windows kept for when it opens.
    fn let_go(&mut self, net: &Net, cx: &mut Context<Self>) {
        let Some(at) = self.keeping.iter().position(|(held, _)| held == net) else {
            return;
        };
        let (_, chain) = self.keeping.remove(at);
        self.kept_closed(&chain, cx);
    }

    fn kept_closed(&mut self, chain: &str, cx: &mut Context<Self>) {
        if let Some(mut arrangement) = self.kept.of(chain).cloned() {
            arrangement.open = false;
            self.kept.keep(chain, arrangement, cx);
        }
    }

    fn stop_keeping(&mut self, cx: &mut Context<Self>) {
        let keeping: Vec<Net> = self.keeping.iter().map(|(net, _)| net.clone()).collect();
        for net in keeping {
            self.keep_of(&net, cx);
        }
        self.keeping.clear();
        self.kept.flush();
    }

    // ---------- tests' seams ----------

    #[cfg(test)]
    pub(in crate::shell) fn kept_open(&self, chain: &str) -> Option<bool> {
        self.kept.of(chain).map(|kept| kept.open)
    }

    #[cfg(test)]
    pub(in crate::shell) fn kept(&self, chain: &str) -> Option<Arrangement> {
        self.kept.of(chain).cloned()
    }

    #[cfg(test)]
    pub(in crate::shell) fn recent_held(&self) -> usize {
        self.recent.len()
    }

    #[cfg(test)]
    pub(in crate::shell) fn forget_every_network(&self, cx: &mut App) {
        (self.common.known.clone()).update(cx, |known, cx| known.seed(Default::default(), cx));
    }

    /// The program in front, as a test seeds it.
    #[cfg(test)]
    pub(in crate::shell) fn set_active(&mut self, program: Option<&'static str>) {
        self.active = program;
    }

    /// Each window's root view.
    #[cfg(test)]
    pub(in crate::shell) fn views(&self) -> &BTreeMap<WindowKey, WeakEntity<WindowRoot>> {
        &self.views
    }

    /// The macOS Window menu's Keep on Top check, as last set.
    #[cfg(test)]
    pub(in crate::shell) fn menu_on_top(&self) -> bool {
        self.menu_on_top
    }
}

/// How long a window leaving full size has to report its frame.
const LEAVE_FULL_SIZE: std::time::Duration = std::time::Duration::from_secs(3);
/// How long a frame has to stand before it is the one: a window manager
/// can send the state and the frame as separate events, in either order.
const FRAME_SETTLES: std::time::Duration = std::time::Duration::from_millis(100);

/// The frame a window leaving full size went back to, from the frames it
/// reports (`None` while still full size): the last one once no other
/// follows for a moment, or whatever it last said when time runs out.
async fn left_full_size(
    mut frames: UnboundedReceiver<Option<Bounds<Pixels>>>,
    cx: &AsyncApp,
) -> Option<Bounds<Pixels>> {
    let clock = cx.background_executor();
    let give_up = clock.now() + LEAVE_FULL_SIZE;
    let mut last = None;
    loop {
        let left = give_up.saturating_duration_since(clock.now());
        let wait = if last.is_some() {
            FRAME_SETTLES.min(left)
        } else {
            left
        };
        let timer = std::pin::pin!(clock.timer(wait));
        match futures::future::select(frames.next(), timer).await {
            futures::future::Either::Left((Some(frame), _)) => last = frame.or(last),
            _ => return last,
        }
    }
}

// ---------- links and pages asked for off the window thread ----------

/// Something asked for from a thread with no `&mut App`: a banner's click
/// (`runtime::notify`), the passkey ceremony's page (`backend::auth_page`)
/// or the self-update's word (`update`).
pub(crate) enum Posted {
    Banner(crate::runtime::notify::Opened, Option<String>),
    /// A web page, for the system browser.
    #[cfg(not(target_arch = "wasm32"))]
    Url(String),
    /// The updater's reading moved, or its notices' rows: whatever shows
    /// them draws again.
    #[cfg(not(target_arch = "wasm32"))]
    UpdatesMoved,
}

fn poster() -> &'static Mutex<Option<UnboundedSender<Posted>>> {
    static POSTER: OnceLock<Mutex<Option<UnboundedSender<Posted>>>> = OnceLock::new();
    POSTER.get_or_init(Mutex::default)
}

/// Installs the hooks the runtime and the backend post through, once per
/// process, and hands back what they post for `Windows::posted`.
pub(crate) fn posted() -> UnboundedReceiver<Posted> {
    let (send, receive) = mpsc::unbounded();
    let mut current = poster().lock().expect("the shell's posts");
    assert!(current.is_none(), "one native shell per process");
    // backend::auth_page and update cannot depend on shell: they call these
    // hooks instead (the host's banner opener is `Boot::open`,
    // `open_banner`)
    #[cfg(not(target_arch = "wasm32"))]
    crate::backend::auth_page::on_open_url(|url| post(Posted::Url(url)));
    #[cfg(not(target_arch = "wasm32"))]
    crate::update::on_moved(|| post(Posted::UpdatesMoved));
    *current = Some(send);
    receive
}

/// The desktop's `Boot::open`: what a banner click names, posted to
/// `Windows::posted`.
pub(crate) fn open_banner(opened: crate::runtime::notify::Opened, activation: Option<String>) {
    post(Posted::Banner(opened, activation))
}

fn post(posted: Posted) {
    let sent = poster()
        .lock()
        .expect("the shell's posts")
        .as_ref()
        .is_some_and(|sender| sender.unbounded_send(posted).is_ok());
    if !sent {
        tracing::error!(target: "ducktape::app", reason = "native_shell_closed", "a link could not be delivered");
    }
}

fn a_link(arg: &str) -> bool {
    ["duck:", "http://", "https://"].iter().any(|scheme| {
        arg.get(..scheme.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
    })
}

#[cfg(test)]
mod swap_tests {
    use super::*;
    use gpui_kit::{point, px, size};

    #[gpui_kit::test]
    async fn a_window_leaving_full_size_is_taken_at_the_frame_it_settles_on(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let frame = |x: f32| Bounds::new(point(px(x), px(0.)), size(px(800.), px(600.)));
        let (heard, frames) = mpsc::unbounded();
        let wait = cx.spawn(async move |cx| left_full_size(frames, &cx).await);
        // the state first, still at full size, then two frames
        for reported in [None, Some(frame(1.)), Some(frame(2.))] {
            heard.unbounded_send(reported).unwrap();
        }
        cx.run_until_parked();
        cx.executor().advance_clock(FRAME_SETTLES);
        assert_eq!(wait.await, Some(frame(2.)));

        // a window that never says: given up on, not waited for forever
        let (_heard, frames) = mpsc::unbounded();
        let wait = cx.spawn(async move |cx| left_full_size(frames, &cx).await);
        cx.run_until_parked();
        cx.executor().advance_clock(LEAVE_FULL_SIZE);
        assert_eq!(wait.await, None);
    }
}
