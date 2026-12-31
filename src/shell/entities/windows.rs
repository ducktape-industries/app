//! The app's OS windows: each one open with its own entities, the consoles among them, which one is in
//! front, and where what a person asks for opens. A press in a window is told with that window's network
//! (`on`); the network in front stands in only where no window was pressed. A network the console
//! leaves in its own window keeps its desk and sidebar beneath the one shown (`Covered`), its views
//! open, until the console comes back to it, that window closes, the network is left or forgotten, or
//! every view gets a window of its own.
use super::arrangement::{self, Arrangement, Placement, Seen};
use super::consoles::{Console, Consoles, Form, Trying, signed_in};
use super::desk::Lands;
use super::spotlight::{ASK, Mode as SpotlightMode};
use super::{
    AccountEvent, Common, Desk, DeskSeats, Entities, Forgets, Front, Listed, Net, Nets, NetsEvent,
    Overlay, Overlays, Popped, Screen, SeatSlot, Session, SessionEvent, SettingsPage, Shared,
    Slice, Spotlight, WindowEntities, spawn_on_runtime,
};
use crate::runtime::notify::{CenterHandle, Entry, OpensIn};
use crate::runtime::{ItemAsked, Seat, WindowKey};
use crate::shell::address::{Address, asks_for_a_network};
use crate::shell::ink::Ink;
use crate::shell::layers::{self, WindowRoot};
use crate::shell::layouts::{self, DrawnLayout};
use crate::shell::windows::{release_window_input, remove};
use crate::shell::{WindowKind, theme, windows};
use crate::ui::layout::{self, Content, Layout, Pane};
use ducktape_host::backend::NetworkPlace;
use ducktape_host::contract::NewWindow;
use ducktape_host::history::{Arrival, Kept};
use ducktape_host::locale::Phrase;
use ducktape_host::runtime::devices::allowed_on;
use ducktape_host::runtime::{Link, ProgramList, Until, pages, slot};
use ducktape_host::session::slot_feed::has_no_sidebar;
use ducktape_host::session::{Elsewhere, Identified, Opening, Standing, StatusSource};
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use futures::{FutureExt as _, StreamExt as _};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, Bounds, Context, Entity, EntityId,
    EventEmitter, PictureHold, Pixels, Size, Subscription, Task, WeakEntity, Window, WindowBounds,
    WindowDecorations, WindowHandle, WindowId, px, size,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, OnceLock};
use std::task::Poll;
use view_wire::methods::{LinkPlace, SlotEnd, SlotQuestion};

fn tell_own_pages(cx: &App) {
    let settings = SettingsPage::every().map(|page| pages::Named {
        key: page.slug(),
        name: page.name(),
        beside: page.beside(),
    });
    let named = settings.chain(pages::recovery_words());
    pages::publish(named, ducktape_host::locale::Tongue::of(cx));
}

/// A window the platform is making: dropped, it never opens.
type Making = Task<gpui_kit::Result<WindowHandle<gpui_kit::component::Root>>>;

/// Timed as `reducer.desk`, the name qa's hang rule reads (docs/perf/shell.md).
fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.desk")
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

/// The window a person asked for comes to the front, drawn anew though it was already there.
pub(crate) struct Raised {
    pub(crate) window: WindowKey,
    /// The person looked at another window, or at Settings over this one's desk.
    pub(crate) lay_behind: bool,
}

impl EventEmitter<Raised> for Windows {}

/// A person opened the app the OS had started at login, so what it kept closed may open.
pub(crate) struct OpenedUp;

impl EventEmitter<OpenedUp> for Windows {}

/// The windows where the app waits on the person's yes, and which of them another window may lie over.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Questions {
    pub(crate) asked_in: BTreeSet<WindowKey>,
    pub(crate) another_may_cover: BTreeSet<WindowKey>,
}

pub(crate) struct Windows {
    common: Common,
    consoles: Consoles,
    nets: Entity<Nets>,
    heard: BTreeMap<EntityId, Vec<Subscription>>,
    center: CenterHandle,
    handles: BTreeMap<WindowKey, AnyWindowHandle>,
    /// The window the AX door calls "console" (`served`).
    known_as_the_console: Option<WindowKey>,
    /// The windows asked for that the platform has not made yet, each with
    /// its making once begun.
    opening: BTreeMap<WindowKey, Option<Making>>,
    /// The windows to go once none is opening, so the one that takes
    /// another's place stands before the other goes (`let_leaving_go`).
    leaving: BTreeSet<WindowKey>,
    kept_pictures: Vec<(AnyWindowHandle, PictureHold)>,
    /// Each window's own entities, made as the window is asked for and
    /// dropped as it closes.
    by_window: BTreeMap<WindowKey, WindowEntities>,
    followed: BTreeMap<WindowKey, [Subscription; 5]>,
    covered: Vec<Covered>,
    /// The OS window in front, when it is one of ours.
    front: Option<WindowKey>,
    shown_in_front: Option<WindowKey>,
    last_window_in_front: Option<WindowKey>,
    spotlight: Entity<Spotlight>,
    spotlight_view: Entity<super::SpotlightView>,
    spotlight_hands_back_to: Option<windows::FrontApp>,
    #[cfg(test)]
    handed_back: usize,
    /// The windows kept above other apps' windows, once the platform took
    /// it (`set_on_top`).
    on_top: BTreeSet<WindowKey>,
    give_way: BTreeSet<WindowKey>,
    question_in_front: Option<WindowKey>,
    questions: Entity<Slice<Questions>>,
    /// Keep on Top asked of a window still opening: told once it has.
    pending_on_top: BTreeMap<WindowKey, bool>,
    pending_swap: BTreeSet<WindowKey>,
    moved_out: BTreeSet<WindowKey>,
    /// The windows a view floated its pane into (`float`).
    floats: BTreeMap<WindowKey, Floated>,
    /// Where each program's float was last, for its next float in this
    /// run. Not saved.
    left: BTreeMap<&'static str, Bounds<Pixels>>,
    slot_feed: Option<Entity<super::SlotFeed>>,
    /// The macOS Window menu's Keep on Top check, as last set: the front
    /// window's state (`sync_menu`).
    menu_on_top: bool,
    opens_with_the_mark: Option<WindowKey>,
    menu_tongue: Option<ducktape_host::locale::Tongue>,
    /// The pop-outs' windows, derived (`popped_moved`): the console's
    /// chrome lists them.
    popped: Entity<Slice<Popped>>,
    /// The front console's window, for what a window derives while this opens it and can't be read.
    front_console_window: Entity<Slice<Option<WindowKey>>>,
    #[cfg(not(target_arch = "wasm32"))]
    sessions: Entity<super::Sessions>,
    /// The appearance the theme was last synced to.
    appearance: crate::backend::Appearance,
    layout: crate::backend::Layout,
    subscriptions: Vec<Subscription>,
    /// Follows this list and every desk into the shared seats.
    desk_seats: Option<Entity<DeskSeats>>,
    held: Vec<HeldLink>,
    held_addresses: Vec<Address>,
    behind: Option<Behind>,
    welcomes: Vec<Net>,
    link_that_waits: Option<(LinkAsking, Pressed)>,
    opened_ahead: Vec<OpenedAhead>,
    origins: BTreeMap<u64, (Option<String>, u64)>,
    starting: Option<String>,
    kept: ducktape_host::kept::Keeper<Arrangement>,
    launch_front: Option<String>,
    keeping: Vec<(Net, String)>,
    placed: BTreeMap<WindowKey, Seen>,
    watched: BTreeMap<WindowKey, [Subscription; 4]>,
    hidden: BTreeSet<WindowKey>,
    compositor_sizes: bool,
    settings: Entity<Overlays>,
    /// The OS started the app at login and nobody has opened it since: no window opens by itself.
    waits_to_be_opened: bool,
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
    Card(u64),
    Window(Option<u64>),
    Pane(Option<(&'static str, u64)>),
    /// To the right of what the person reads, which stays.
    Aside(Option<(&'static str, u64)>),
    /// Where it was let go over that window's desk.
    At(layout::Landing, WindowKey),
}

impl Opens {
    fn source(self) -> Option<u64> {
        match self {
            Self::Card(instance) => Some(instance),
            Self::Window(from) => from,
            Self::Desk(from) | Self::Tagged(from, _) | Self::Pane(from) | Self::Aside(from) => {
                from.map(|(_, instance)| instance)
            }
            Self::At(..) => None,
        }
    }

    fn turns_to_what_is_open(&self) -> bool {
        !matches!(self, Self::Aside(_) | Self::At(..) | Self::Card(_))
    }
}

/// Where a pressed link opens, and the window whose sidebar held it when it was a row of one.
#[derive(Clone, Copy)]
struct Pressed {
    opens: Opens,
    row: Option<WindowKey>,
}

/// A view can be busy, have no item reader, or not yet have started.
#[derive(Clone, Copy)]
enum ItemAsk {
    Asked { ask: u64, is_answered_next: bool },
    NoItems,
    Loading,
}

/// A link into `program` whose item a view of it was asked, by the number of that ask.
struct LinkAsking {
    ask: u64,
    on: Net,
    program: &'static str,
    route: String,
}

/// The pane a link opened before its item was named, for as long as it is headed where that link leads.
struct OpenedAhead {
    link: LinkAsking,
    pane: u64,
}

/// A pending link needs a pane of its own: a late answer can give that pane up, never an existing one.
enum LinkItem {
    Pending,
    Named(String),
    None,
}

/// A link waiting for its network to list what it opens: `on` the network it was pressed in, or
/// none for a launch's, which the one in front takes.
struct HeldLink {
    on: Option<Net>,
    link: String,
    opens: Opens,
}

/// A link pressed into a network this computer kept no node of: `on` opens that network first.
struct Behind {
    on: Net,
    chain: ducklink::ChainId,
    link: String,
}

fn not_kept_here(chain: &str) -> Phrase {
    phrase!(chain_is_not_network_this, chain)
}

fn sign_in_first(home: &str) -> Phrase {
    phrase!(sign_in_to_home_first, home)
}

#[derive(Clone)]
pub(crate) struct Seating {
    pub(crate) key: WindowKey,
    pub(crate) kind: WindowKind,
    pub(crate) net: Net,
    pub(crate) desk: Entity<Desk>,
    pub(crate) sidebar: Entity<SeatSlot>,
    pub(crate) bell: Entity<SeatSlot>,
    pub(crate) over_all: Entity<SeatSlot>,
    pub(crate) layout: Entity<super::Derived<DrawnLayout>>,
    pub(crate) overlays: Entity<Overlays>,
    pub(crate) covered: bool,
}

impl Seating {
    fn of(key: WindowKey, own: &WindowEntities) -> Self {
        Self {
            key,
            kind: own.kind,
            net: own.net.clone(),
            desk: own.desk.clone(),
            sidebar: own.sidebar.clone(),
            bell: own.bell.clone(),
            over_all: own.over_all.clone(),
            layout: own.layout.clone(),
            overlays: own.overlays.clone(),
            covered: false,
        }
    }

    pub(crate) fn holds(&self, instance: u64, cx: &App) -> bool {
        let layout = self.desk.read(cx).get();
        let on_desk = layout.panes.iter().any(|pane| pane.instance == instance);
        on_desk | self.hosted(cx).any(|hosted| hosted == instance)
    }

    /// The views seated in its chrome, and the one over every screen.
    fn hosted(&self, cx: &App) -> impl Iterator<Item = u64> + use<> {
        let slots = [&self.sidebar, &self.bell, &self.over_all];
        let hosted = slots.map(|slot| slot.read(cx).hosted());
        hosted
            .into_iter()
            .flatten()
            .chain(self.overlays.read(cx).card())
            .map(|hosted| hosted.instance)
    }

    /// Whether the view `instance` stands here, on the desk or in the chrome, or framed in one that
    /// does.
    fn seats_the_view(&self, instance: u64, cx: &App) -> bool {
        let seats = self.net.seats.read(cx);
        let panes = self.desk.read(cx).get().panes.iter();
        (panes.map(|pane| pane.instance).chain(self.hosted(cx)))
            .filter_map(|seated| seats.seat(seated))
            .any(|seat| seat.read(cx).seats_the_view(instance, cx))
    }
}

struct Covered {
    seating: Seating,
    taken_up: Option<String>,
    last_shown: Option<&'static str>,
}

fn ready(net: &Net, cx: &App) -> bool {
    let session = net.session.read(cx).get();
    let settled = session.connected && !session.connecting;
    settled && signed_in(net, cx)
}

fn welcomes_now(net: &Net, cx: &App) -> bool {
    let rail = net.rail.read(cx);
    let listed = !rail.rows().is_empty() || rail.list() == ProgramList::Read;
    listed && signed_in(net, cx) && starting(net, cx) != Some(Opening::Waiting)
}

fn starting(net: &Net, cx: &App) -> Option<Opening> {
    let here = &net.session.read(cx).get().chain;
    net.rail.read(cx).starting(here, cx)
}

fn taking(layout: &Layout, program: &'static str, seat: layout::Seat<'_>) -> Option<u64> {
    let mut panes = layout.panes.iter();
    let pane = panes.find(|pane| seat.takes(pane, program.into()));
    pane.map(|pane| pane.instance)
}

fn told_above(handle: AnyWindowHandle, on: bool, cx: &mut App) -> bool {
    match handle.update(cx, |_, window, _| windows::keep_above(window, on)) {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            tracing::error!(target: "ducktape::app", reason = "keep_on_top_failed", %error, on, "the window could not be kept on top");
            false
        }
        Err(_window_closed) => false,
    }
}

fn stands_aside(handle: AnyWindowHandle, aside: bool, is_spotlight: bool, cx: &mut App) {
    let frame = framed(is_spotlight | aside).unwrap_or(WindowDecorations::Server);
    let _ = handle.update(cx, |_, window, _| windows::step_aside(window, aside, frame));
}

fn framed(by_itself: bool) -> Option<WindowDecorations> {
    let itself = by_itself && cfg!(target_os = "linux");
    itself.then_some(WindowDecorations::Client)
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
    pub(crate) fn new(
        common: Common,
        launch: &Net,
        nets: Entity<Nets>,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.entity();
        nets.update(cx, |nets, cx| nets.follow(&this, cx));
        let center = launch.notifications.read(cx).center().clone();
        let appearance = common.prefs.read(cx).get().appearance;
        let layout = common.prefs.read(cx).get().layout_or_default();
        cx.set_quit_mode(gpui_kit::QuitMode::Explicit);
        ducktape_host::session::windows_are_zoomed(cx);
        let subscriptions = vec![
            cx.observe_global::<ducktape_host::locale::Languages>(|this, cx| {
                this.sync_menu(cx);
                tell_own_pages(cx);
            }),
            cx.observe_global::<crate::shell::shortcuts::Held>(|this, cx| {
                crate::shell::keys::menus(this.menu_on_top, cx)
            }),
            cx.observe(&common.prefs, |this, prefs, cx| {
                let appearance = prefs.read(cx).get().appearance;
                if appearance != this.appearance {
                    this.appearance = appearance;
                    this.sync_appearance(None, cx);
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
            cx.subscribe(&nets, |this, _, event: &NetsEvent, cx| {
                this.nets_said(event, cx)
            }),
        ];
        let spotlight_view = {
            let (nets, known) = (nets.read(cx).slice(), common.known.clone());
            let prefs = common.prefs.clone();
            cx.new(|cx| super::SpotlightView::new(nets, known, prefs, cx))
        };
        let mut this = Self {
            common,
            consoles: Consoles::new(Console::of(launch, Form::of(launch, layout, cx))),
            nets: nets.clone(),
            heard: BTreeMap::new(),
            center,
            handles: BTreeMap::new(),
            known_as_the_console: None,
            by_window: BTreeMap::new(),
            followed: BTreeMap::new(),
            covered: Vec::new(),
            front: None,
            shown_in_front: None,
            last_window_in_front: None,
            spotlight: cx.new(|_| Spotlight::default()),
            spotlight_view,
            spotlight_hands_back_to: None,
            #[cfg(test)]
            handed_back: 0,
            on_top: BTreeSet::new(),
            give_way: BTreeSet::new(),
            question_in_front: None,
            questions: cx.new(|_| Slice::new(Questions::default())),
            pending_on_top: BTreeMap::new(),
            pending_swap: BTreeSet::new(),
            moved_out: BTreeSet::new(),
            opening: BTreeMap::new(),
            leaving: BTreeSet::new(),
            kept_pictures: Vec::new(),
            floats: BTreeMap::new(),
            left: BTreeMap::new(),
            slot_feed: None,
            menu_on_top: false,
            opens_with_the_mark: None,
            menu_tongue: None,
            popped: cx.new(|_| Slice::new(Popped::default())),
            front_console_window: cx.new(|_| Slice::new(None)),
            #[cfg(not(target_arch = "wasm32"))]
            sessions: cx.new(|_| super::Sessions::new()),
            appearance,
            layout,
            subscriptions,
            desk_seats: None,
            link_that_waits: None,
            opened_ahead: Vec::new(),
            origins: BTreeMap::new(),
            held: Vec::new(),
            held_addresses: Vec::new(),
            behind: None,
            welcomes: Vec::new(),
            starting: None,
            kept: ducktape_host::kept::Keeper::load("windows.json"),
            launch_front: None,
            keeping: Vec::new(),
            placed: BTreeMap::new(),
            watched: BTreeMap::new(),
            hidden: BTreeSet::new(),
            compositor_sizes: windows::compositor_sizes(cx),
            settings: cx.new(|_| Overlays::of_the_app()),
            waits_to_be_opened: false,
        };
        let held = nets.read(cx).held();
        for net in held {
            this.hear(&net, cx);
        }
        this.says_whether_one_is_in_sight(cx);
        this.says_which_network_is_in_front(cx);
        this.subscriptions.push(cx.observe_self(|this, cx| {
            let console = this.console();
            this.front_console_window
                .update(cx, |slice, cx| _ = slice.set(console, cx));
            this.says_whether_one_is_in_sight(cx);
            this.says_which_network_is_in_front(cx);
            this.keep_questions_in_sight(cx);
        }));
        tell_own_pages(cx);
        let settings = this.settings.clone();
        this.subscriptions
            .push(cx.observe(&settings, |this, settings, cx| {
                if settings.read(cx).get().is_none() {
                    this.close_settings(cx);
                }
                this.keep_questions_in_sight(cx);
            }));
        let spotlight = this.spotlight.clone();
        (this.subscriptions)
            .push(cx.observe(&spotlight, |this, _, cx| this.tell_what_is_looked_for(cx)));
        let asked = nets.read(cx).asked();
        (this.subscriptions).push(cx.observe(&asked, |this, asked, cx| {
            if asked.read(cx).get().is_empty() {
                (this.spotlight).update(cx, |spotlight, cx| {
                    spotlight.set_mode(SpotlightMode::Search, cx)
                });
            }
        }));
        this
    }

    /// Whether a window that draws notices is up and not covered, which their time waits for.
    fn says_whether_one_is_in_sight(&self, cx: &mut App) {
        let draws_notices = |key: &WindowKey| !self.is_spotlight(*key);
        let mut in_sight = (self.handles.keys()).filter(|key| !self.hidden.contains(key));
        let in_sight = in_sight.any(draws_notices);
        self.common
            .toast
            .update(cx, |toast, cx| toast.in_sight(in_sight, cx));
    }

    fn says_which_network_is_in_front(&self, cx: &mut App) {
        let session = self.net_in_front().session.read(cx).get();
        let network = self.common.known.read(cx).get().network_of(session);
        self.common
            .known
            .update(cx, |known, cx| known.stands_in_front(network, cx));
    }

    fn hear(&mut self, net: &Net, cx: &mut Context<Self>) {
        let id = net.session.entity_id();
        if self.heard.contains_key(&id) {
            return;
        }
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
                    if !this.front_console_of(id, cx) {
                        return;
                    }
                    let net = this.reach_identified(event, cx);
                    founding.update(cx, |source, cx| source.open_on(&net.founding, cx));
                    this.landed(cx);
                },
            ),
            cx.subscribe(&net.session, move |this, _, there: &Elsewhere, cx| {
                this.answered_elsewhere(id, there, cx)
            }),
            cx.subscribe(&net.account, move |this, _, event: &AccountEvent, cx| {
                this.account_said(id, event, cx)
            }),
            cx.observe(&net.session, |this, _, cx| {
                this.says_which_network_is_in_front(cx)
            }),
            cx.observe(&net.screen, move |this, _, cx| this.screen_moved(id, cx)),
            cx.observe(&net.rail, |this, _, cx| {
                this.welcome(cx);
                this.open_held(cx)
            }),
        ];
        self.heard.insert(id, heard);
    }

    fn nets_said(&mut self, event: &NetsEvent, cx: &mut Context<Self>) {
        match event {
            NetsEvent::Held(net) => self.hear(net, cx),
            NetsEvent::Dropped(net) => {
                self.heard.remove(&net.session.entity_id());
                self.let_go(net);
                self.covered.retain(|covered| covered.seating.net != *net);
                self.held.retain(|held| held.on.as_ref() != Some(net));
                self.nothing_behind(net);
                self.welcomes.retain(|welcomed| welcomed != net);
                self.link_that_waits.take_if(|(link, _)| link.on == *net);
                self.opened_ahead.retain(|ahead| ahead.link.on != *net);
                cx.notify();
            }
            NetsEvent::Left(net) => {
                if net == self.home() {
                    self.leave(cx);
                }
            }
            NetsEvent::Reopened(net, chain) => self.reopened(net, chain, cx),
        }
    }

    fn heard_net(&self, id: EntityId, cx: &App) -> Option<Net> {
        self.nets.read(cx).held_of(id)
    }

    fn session_said(&mut self, id: EntityId, event: &SessionEvent, cx: &mut Context<Self>) {
        if let SessionEvent::LeftNetwork = event {
            return self.left_network(id, cx);
        }
        let Some(net) = self.heard_net(id, cx) else {
            return;
        };
        let home = net == *self.home();
        match event {
            SessionEvent::Connected { .. } if self.consoles.is_trying(&net) => self.landed(cx),
            SessionEvent::Connected { .. } => {
                if home {
                    self.console_connected(&net, cx);
                }
                self.open_held(cx);
            }
            SessionEvent::NotReached { said, .. } => {
                let tried = self.consoles.is_trying(&net);
                if tried {
                    self.try_nothing(cx);
                }
                let a_person_waits = tried || net.session.read(cx).get().connected;
                if a_person_waits {
                    self.unreached(said.clone(), cx);
                }
            }
            SessionEvent::LeftNetwork | SessionEvent::Reaching | SessionEvent::Failed(_) => {}
        }
    }

    fn console_connected(&mut self, home: &Net, cx: &mut Context<Self>) {
        self.take_up_in_place(home, cx);
        self.console_comes_up(cx);
    }

    fn take_up_in_place(&mut self, home: &Net, cx: &mut Context<Self>) {
        let console_placed = signed_in(home, cx) && self.take_up(cx);
        if console_placed {
            self.swap_console(home, self.form_of(home, cx), cx);
        }
    }

    fn answered_elsewhere(&mut self, id: EntityId, there: &Elsewhere, cx: &mut Context<Self>) {
        let tried = (self.consoles.reaching()).is_some_and(|net| net.session.entity_id() == id);
        if tried {
            self.try_nothing(cx);
        }
        let origin = self.common.known.read(cx).get().named(&there.origin);
        let chain = &there.chain;
        let elsewhere = phrase!(origin_is_node_of_chain, origin, chain);
        self.unreached(elsewhere, cx);
    }

    fn try_nothing(&mut self, cx: &mut Context<Self>) {
        if self.consoles.trying.take().is_some() {
            cx.notify();
        }
    }

    fn account_said(&mut self, id: EntityId, event: &AccountEvent, cx: &mut Context<Self>) {
        let Some(net) = self.heard_net(id, cx) else {
            return;
        };
        match event {
            AccountEvent::Welcome => {
                self.welcomes.push(net);
                self.welcome(cx);
                cx.notify();
            }
            AccountEvent::Done(_)
            | AccountEvent::Failed(_)
            | AccountEvent::Deleted
            | AccountEvent::Pictured { .. }
            | AccountEvent::OnlyKeyMayGo(_) => {}
        }
    }

    /// Greets who came with a new account, once it is known where the network takes them: by what its
    /// sidebar opens, or else by the app's own help.
    pub(super) fn welcome(&mut self, cx: &mut Context<Self>) {
        let welcomed = std::mem::take(&mut self.welcomes).into_iter();
        let (now, later): (Vec<_>, Vec<_>) =
            welcomed.partition(|net| welcomes_now(net, cx) && self.its_sidebar_has_come(net, cx));
        self.welcomes = later;
        for net in now {
            self.welcome_on(&net, cx);
            cx.notify();
        }
    }

    pub(crate) fn greets(&self, net: &Net, cx: &App) -> bool {
        self.welcomes.contains(net) && self.shows_nothing_yet(net, cx)
    }

    /// Something opened, or is on its way: the sidebar hears that its network greets nobody any more.
    fn moved_while_greeting(&self, cx: &mut Context<Self>) {
        if !self.welcomes.is_empty() {
            cx.notify();
        }
    }

    /// Whether the sidebar in `net`'s console opened what it opens by itself: it says so before it has
    /// come. One whose manifest names where a window starts has said it already.
    fn its_sidebar_has_come(&self, net: &Net, cx: &App) -> bool {
        let console = self.console_showing(net);
        let Some(own) = console.and_then(|key| self.by_window.get(&key)) else {
            return true;
        };
        let is_drawn = *own.layout.read(cx).get() != DrawnLayout::Bar;
        let may_open_something =
            is_drawn && net.rail.read(cx).slotted().is_some() && starting(net, cx).is_none();
        let hosted = own.sidebar.read(cx).hosted();
        let seat = hosted.and_then(|hosted| net.seats.read(cx).seat(hosted.instance));
        !may_open_something || seat.is_some_and(|seat| seat.read(cx).has_come())
    }

    fn shows_nothing_yet(&self, net: &Net, cx: &App) -> bool {
        let is_on_its_way = (self.link_that_waits.iter()).any(|(link, _)| link.on == *net)
            || (self.held.iter()).any(|held| held.on.as_ref().unwrap_or(self.home()) == net);
        let its_own = self.by_window.values().filter(|own| own.net == *net);
        let mut panes = its_own.flat_map(|own| &own.desk.read(cx).get().panes);
        !is_on_its_way && panes.all(Pane::is_empty)
    }

    fn hold(&mut self, link: HeldLink, cx: &mut Context<Self>) {
        self.held.push(link);
        self.moved_while_greeting(cx);
    }

    fn welcome_on(&mut self, net: &Net, cx: &mut Context<Self>) {
        if !self.shows_nothing_yet(net, cx) {
            return;
        }
        let start = match starting(net, cx) {
            Some(Opening::Seat { program, route, .. }) => Some((program, route)),
            _ => None,
        };
        if net == self.home() {
            if let Some((program, route)) = start {
                self.seat_opens(net, program, route, Opens::Desk(None), cx);
            }
            return self.open_help(cx);
        }
        let Some(desk) = self.desk_of(net) else {
            if let Some((program, route)) = start {
                self.own_window_seat(net, program.into(), route, false, None, cx);
            }
            return self.own_window_seat(net, Content::Help, None, false, None, cx);
        };
        desk.update(cx, |desk, cx| {
            if let Some((program, route)) = start {
                desk.open(program, layout::Seat::Any, cx);
                let instance = taking(desk.get(), program, layout::Seat::Any);
                if let Some((instance, route)) = instance.zip(route) {
                    crate::runtime::route_to(&net.network, program, instance, route);
                }
            }
            desk.open(Content::Help, layout::Seat::Any, cx);
        });
    }

    fn screen_moved(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let Some(net) = self.heard_net(id, cx) else {
            return;
        };
        let Some(from) = self.crossed(&net, cx) else {
            return;
        };
        let (home, signed_in) = (net == *self.home(), signed_in(&net, cx));
        match (home, signed_in) {
            (true, true) => {
                crate::perf::mark("desk");
                self.take_up(cx);
            }
            (false, true) => self.place_console(&net, cx),
            (_, false) => {}
        }
        self.swap_console(&net, from, cx);
        let locked_in_front = home && !signed_in;
        if locked_in_front {
            self.console_comes_up(cx);
        }
        self.welcome(cx);
        self.open_held(cx);
        self.settle_console(&net, cx);
        cx.notify();
    }

    fn crossed(&mut self, net: &Net, cx: &App) -> Option<Form> {
        let form = self.form_of(net, cx);
        let console = self.consoles.of_mut(net)?;
        let from = std::mem::replace(&mut console.form, form);
        (from != form).then_some(from)
    }

    fn place_console(&mut self, net: &Net, cx: &App) {
        let form = self.form_of(net, cx);
        let kept = self.kept_place(net, form, cx);
        if let Some(console) = self.consoles.of_mut(net) {
            console.set_place(form, console.place(form).or(kept));
        }
    }

    fn layout_moved(&mut self, cx: &mut Context<Self>) {
        let home = self.home().clone();
        let shown: Vec<Net> = (self.consoles.all())
            .map(|console| console.net.clone())
            .collect();
        for net in shown {
            let crossed = self.crossed(&net, cx);
            self.settle_console(&net, cx);
            if let Some(from) = crossed {
                self.place_console(&net, cx);
                self.swap_console(&net, from, cx);
            }
        }
        let consoleless = signed_in(&home, cx) && self.console().is_none();
        if consoleless {
            self.raise_console(cx);
        }
        if self.headless() {
            self.covered.clear();
        }
        cx.notify();
    }

    pub(crate) fn headless(&self) -> bool {
        self.layout == crate::backend::Layout::Headless
    }

    fn form_of(&self, net: &Net, cx: &App) -> Form {
        Form::of(net, self.layout, cx)
    }

    fn has_a_control_center(&self, net: &Net, cx: &App) -> bool {
        self.form_of(net, cx) == Form::ControlCenter
    }

    fn dialog_on(&mut self, net: &Net, overlay: Overlay, cx: &mut Context<Self>) -> WindowKey {
        let kind = WindowKind::Dialog(overlay.sort());
        let open = (self.by_window.iter())
            .find_map(|(key, own)| (own.kind == kind && own.net == *net).then_some(*key));
        match open {
            Some(key) => {
                self.raise(key, cx);
                key
            }
            None => self.open_at(net, kind, None, None, cx),
        }
    }

    fn in_dialog_on(&mut self, net: &Net, overlay: Overlay, cx: &mut Context<Self>) -> WindowKey {
        let key = self.dialog_on(net, overlay, cx);
        self.by_window[&key]
            .overlays
            .update(cx, |overlays, cx| overlays.open(overlay, cx));
        key
    }

    /// Where the card of `ask` stands: in the window that seats its view. An ask no window seats (one
    /// from outside the app) stays where its card is, and comes up in the console in front. A console
    /// that is a control center has its cards in a dialog's window, and so has a floating window,
    /// which is too small to hold a card whole. That dialog is kept above where the float is, or it
    /// would open under the float.
    fn consent_window(
        &mut self,
        ask: u64,
        seated: Option<WindowKey>,
        cx: &mut Context<Self>,
    ) -> Option<WindowKey> {
        let asking = |own: &WindowEntities| own.overlays.read(cx).asking() == Some(ask);
        let shown = (self.by_window.iter()).find_map(|(key, own)| asking(own).then_some(*key));
        let key = seated.or(shown).or(self.console());
        let key = key.filter(|key| self.by_window.contains_key(key));
        let own = key.and_then(|key| self.by_window.get(&key));
        let is_a_console = own.is_none_or(|own| own.kind == WindowKind::Console);
        let float = key.filter(|key| self.floats.contains_key(key));
        let net = own.map_or_else(|| self.home(), |own| &own.net).clone();
        if float.is_none() && !(is_a_console && self.has_a_control_center(&net, cx)) {
            return key;
        }
        let dialog = self.consent_dialog(&net, ask, cx);
        if let Some(float) = float {
            self.above_float(float, dialog, cx);
        }
        Some(dialog)
    }

    fn above_float(&mut self, from: WindowKey, dialog: WindowKey, cx: &mut Context<Self>) {
        let above = self.floats.contains_key(&from) && self.stands_above(from);
        if above & !self.stands_above(dialog) {
            self.set_on_top(dialog, true, cx);
        }
    }

    fn consent_dialog(&mut self, net: &Net, ask: u64, cx: &mut Context<Self>) -> WindowKey {
        let kind = WindowKind::Dialog(Overlay::Consent(0));
        let open = (self.by_window.iter())
            .find_map(|(key, own)| (own.kind == kind && own.net == *net).then_some(*key));
        open.unwrap_or_else(|| self.in_dialog_on(net, Overlay::Consent(ask), cx))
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

    fn settle_console(&mut self, net: &Net, cx: &mut Context<Self>) {
        if !self.has_a_control_center(net, cx) {
            return;
        }
        let Some(console) = self.console_showing(net) else {
            return;
        };
        let own = self.by_window.get(&console);
        let Some(own) = own.filter(|own| own.kind == WindowKind::Console) else {
            return;
        };
        let (desk, open) = (own.desk.clone(), *own.overlays.read(cx).get());
        let empty: Vec<bool> = (desk.read(cx).get().panes.iter())
            .map(Pane::is_empty)
            .collect();
        for (index, is_empty) in empty.into_iter().enumerate().rev() {
            match is_empty {
                true => desk.update(cx, |desk, cx| drop(desk.close(index, cx))),
                false => drop(self.move_out(console, index, None, None, cx)),
            }
        }
        if let Some(open) = open {
            self.overlay_moves_out(console, net, open, cx);
        }
        self.leave_one_control_center(cx);
    }

    fn leave_one_control_center(&mut self, cx: &mut Context<Self>) {
        let open: Vec<WindowKey> = (self.consoles.nearest_first())
            .filter(|console| console.form == Form::ControlCenter)
            .filter_map(|console| console.key)
            .collect();
        for key in open.into_iter().skip(1) {
            self.remove(key, cx);
        }
    }

    fn holds_a_card(&self, key: WindowKey, on: &Net, cx: &App) -> bool {
        match self.by_window[&key].kind {
            WindowKind::Console => !self.has_a_control_center(on, cx),
            WindowKind::View(_) => !self.floats.contains_key(&key),
            WindowKind::Dialog(overlay) => matches!(overlay, Overlay::Card(_)),
        }
    }

    fn overlay_moves_out(
        &mut self,
        key: WindowKey,
        on: &Net,
        open: Overlay,
        cx: &mut Context<Self>,
    ) {
        let Some(own) = self.by_window.get(&key) else {
            return;
        };
        let (kind, overlays) = (own.kind, own.overlays.clone());
        let dialog = matches!(kind, WindowKind::Dialog(_));
        let is_of_a_view = matches!(kind, WindowKind::View(_));
        let the_live_program = is_of_a_view && self.is_console(key);
        if let Some(card) = overlays.read(cx).card() {
            if !self.holds_a_card(key, on, cx) {
                let kind = WindowKind::Dialog(Overlay::Card(0));
                let to = self.open_at(on, kind, None, None, cx);
                self.above_float(key, to, cx);
                self.moved_out.insert(key);
                overlays.update(cx, |it, cx| it.leave_card(cx));
                self.by_window[&to]
                    .overlays
                    .update(cx, |it, cx| it.host_card(card, cx));
                self.sync_consent(cx);
            }
            return;
        }
        let stays = match (dialog, open) {
            (true, _) => WindowKind::Dialog(open.sort()) == kind,
            (false, Overlay::Menu(_)) => true,
            (false, Overlay::Consent(_)) if is_of_a_view => true,
            (false, _) => the_live_program || !self.has_a_control_center(on, cx),
        };
        if stays {
            return;
        }
        match open {
            Overlay::Settings(page) => {
                if !self.move_settings_from(key, page, cx) {
                    return;
                }
            }
            open => drop(self.in_dialog_on(on, open, cx)),
        }
        match dialog {
            true => self.remove(key, cx),
            false => {
                self.moved_out.insert(key);
                overlays.update(cx, |overlays, cx| overlays.close(open, cx))
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn compositor_sizes_for_test(&mut self) {
        self.compositor_sizes = true;
    }

    /// A network open on screen as the app started connected: its console
    /// comes back with its kept windows, and its windows are kept from here.
    fn reopened(&mut self, net: &Net, chain: &str, cx: &mut Context<Self>) {
        let net = net.clone();
        self.keeping.retain(|(held, _)| *held != net);
        self.keeping.push((net.clone(), chain.to_owned()));
        let comes_back = (net != *self.home()) & self.console_showing(&net).is_none();
        if !comes_back {
            return;
        }
        let kept_in_front = self.launch_front.as_deref() == Some(chain);
        match kept_in_front {
            true => self.front_console(&net, cx),
            false => self.console_behind(&net, cx),
        }
    }

    fn console_behind(&mut self, net: &Net, cx: &mut Context<Self>) {
        let in_front = self.home().clone();
        if self.has_a_control_center(net, cx) {
            self.front_without_console(net, cx);
            return self.front_without_console(&in_front, cx);
        }
        let stays_in_front = self.console().is_some() || self.has_a_control_center(&in_front, cx);
        self.front_console(net, cx);
        if stays_in_front {
            self.front_console(&in_front, cx);
        }
    }

    /// The Net bound to `chain`, if one is held.
    fn net_of_chain(&self, chain: &str, cx: &App) -> Option<Net> {
        self.nets.read(cx).of_chain(chain, cx)
    }

    fn front_console(&mut self, net: &Net, cx: &mut Context<Self>) {
        match self.takes_the_control_center(net, cx) {
            true => self.move_control_center(net, cx),
            false => self.bring_in_front(net, cx),
        }
        self.raise_console(cx);
        self.take_up_in_place(net, cx);
        cx.notify();
    }

    fn bring_in_front(&mut self, net: &Net, cx: &mut Context<Self>) {
        if net == self.home() {
            return;
        }
        let stays = self.console().is_some() || self.has_a_control_center(self.home(), cx);
        self.consoles.bring(net, self.form_of(net, cx), stays);
        self.fronted(net, cx);
    }

    fn front_without_console(&mut self, net: &Net, cx: &mut Context<Self>) {
        self.bring_in_front(net, cx);
        self.opened_up(cx);
        self.take_up_in_place(net, cx);
        cx.notify();
    }

    fn takes_the_control_center(&self, net: &Net, cx: &App) -> bool {
        let another = net != self.home() && !self.consoles.has_open_behind(net);
        let from_one_to_the_other =
            self.has_a_control_center(self.home(), cx) && self.has_a_control_center(net, cx);
        another && from_one_to_the_other && self.console().is_some()
    }

    fn move_control_center(&mut self, net: &Net, cx: &mut Context<Self>) {
        self.consoles.forget_behind(net);
        self.move_console(net.clone(), cx);
    }

    fn front_console_of(&mut self, id: EntityId, cx: &mut Context<Self>) -> bool {
        let shown = (self.consoles.all())
            .find(|console| console.net.session.entity_id() == id)
            .map(|console| console.net.clone());
        let Some(net) = shown else {
            return false;
        };
        if net != *self.home() {
            self.front_console(&net, cx);
        }
        true
    }

    fn fronted(&mut self, net: &Net, cx: &mut Context<Self>) {
        net.account.update(cx, |account, cx| account.attend(cx));
        self.settings_follow_the_console(net, cx);
    }

    fn open_in(
        &mut self,
        chain: Option<String>,
        link: &str,
        opens_in: Option<OpensIn>,
        cx: &mut Context<Self>,
    ) -> Option<WindowKey> {
        let home = self.home().clone();
        let here = home.session.read(cx).get().chain.clone();
        let Some(chain) = chain.filter(|chain| *chain != here) else {
            home.notifications
                .update(cx, |notifications, cx| _ = notifications.refresh(cx));
            let took = self.took_apart(&home, link, cx);
            self.open_link_into(&home, link, Opens::Desk(None), cx);
            return took;
        };
        let net = (self.nets).update(cx, |nets, cx| nets.known_by_chain(&chain, cx));
        let Some(net) = net else {
            self.refused(not_kept_here(&chain), cx);
            return None;
        };
        self.try_nothing(cx);
        let on_a_console = self.consoles.of(&net).is_some();
        let beside =
            (self.beside_its_console(&net, link, cx)).filter(|_| !on_a_console & !self.headless());
        if beside.is_some() {
            self.open_link_into(&net, link, Opens::Desk(None), cx);
            return beside;
        }
        self.show_for_a_notice(&net, opens_in, cx);
        let took = self.took_apart(&net, link, cx);
        let link = link.to_owned();
        self.hold(
            HeldLink {
                on: Some(net),
                link,
                opens: Opens::Desk(None),
            },
            cx,
        );
        self.open_held(cx);
        took
    }

    fn took_apart(&self, net: &Net, link: &str, cx: &App) -> Option<WindowKey> {
        let apart = self.has_a_control_center(net, cx);
        apart
            .then(|| self.beside_its_console(net, link, cx))
            .flatten()
    }

    fn show_for_a_notice(&mut self, net: &Net, opens_in: Option<OpensIn>, cx: &mut Context<Self>) {
        if self.has_a_control_center(net, cx) {
            return match self.takes_the_control_center(net, cx) {
                true => self.move_control_center(net, cx),
                false => self.front_without_console(net, cx),
            };
        }
        let nothing_to_switch = self.headless() | self.console().is_none();
        let opens_in = match nothing_to_switch {
            true => OpensIn::NewWindow,
            false => {
                opens_in.unwrap_or_else(|| self.common.prefs.read(cx).get().notify.other_network)
            }
        };
        self.switch_console_to(net, opens_in, cx);
    }

    /// The window beside `net`'s console that takes what `link` opens.
    fn beside_its_console(&self, net: &Net, link: &str, cx: &App) -> Option<WindowKey> {
        let here = net.session.read(cx).get().chain.clone();
        let Opening::Seat { program, route, .. } = net.rail.read(cx).opening(link, &here, cx)
        else {
            return None;
        };
        let showing = (route.as_deref())
            .and_then(|route| self.pane_showing(net, program, route, cx))
            .map(|(key, ..)| key);
        showing.or_else(|| {
            self.popped_taking(net, program, layout::Seat::Root, cx)
                .map(|(key, _)| key)
        })
    }

    /// Open in a new window: `node`'s network in its own console, beside
    /// the one in front.
    pub(crate) fn open_apart(&mut self, node: String, cx: &mut Context<Self>) {
        let Some(chain) = self.chain_of_node(&node, cx) else {
            return;
        };
        self.try_nothing(cx);
        let net = (self.nets).update(cx, |nets, cx| nets.kept(chain, node, cx));
        self.switch_console_to(&net, OpensIn::NewWindow, cx);
    }

    /// `node`'s chain, as Recent knows it or an open network names it.
    fn chain_of_node(&self, node: &str, cx: &App) -> Option<String> {
        let networks = &self.common.known.read(cx).get().networks;
        ducktape_host::session::chain_of_node(networks, node)
            .or_else(|| self.nets.read(cx).open_chain_of_node(node))
    }

    fn entities(&self, net: &Net, cx: &Context<Self>) -> Entities {
        Entities {
            shared: Shared::of(&self.common, net),
            nets: self.nets.clone(),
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
        &self.consoles.front.net
    }

    pub(super) fn shown_nets(&self) -> Vec<Net> {
        (self.consoles.all().map(|console| &console.net))
            .chain(self.consoles.reaching())
            .chain(self.by_window.values().map(|own| &own.net))
            .cloned()
            .collect()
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
        self.consoles.front.key
    }

    fn is_console(&self, key: WindowKey) -> bool {
        self.consoles.shown_in(key).is_some()
    }

    /// The console showing `net`, once its window is open.
    fn console_showing(&self, net: &Net) -> Option<WindowKey> {
        self.consoles.of(net).and_then(|console| console.key)
    }

    fn desk_of(&self, net: &Net) -> Option<Entity<Desk>> {
        let own = self.by_window.get(&self.console_showing(net)?)?;
        Some(own.desk.clone())
    }

    pub(crate) fn last_shown_in(&self, console: WindowKey) -> Option<&'static str> {
        self.consoles.shown_in(console)?.last_shown
    }

    #[cfg(test)]
    pub(crate) fn active(&self) -> Option<&'static str> {
        self.consoles.front.last_shown
    }

    /// The OS window in front, when it is one of ours: its panes are the
    /// ones the person is looking at (`Seats`).
    pub(crate) fn front(&self) -> Option<WindowKey> {
        self.front
    }

    fn net_in_front(&self) -> &Net {
        let in_front = (self.last_window_in_front).and_then(|key| self.by_window.get(&key));
        in_front.map_or(self.home(), |own| &own.net)
    }

    pub(crate) fn chain_in_front(&self, reads: &super::Reads) -> String {
        reads.read(&self.net_in_front().session).get().chain.clone()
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

    pub(crate) fn seatings(&self) -> Vec<Seating> {
        let shown = (self.by_window.iter()).map(|(key, own)| Seating::of(*key, own));
        let covered = self.covered.iter().map(|covered| covered.seating.clone());
        shown.chain(covered).collect()
    }

    pub(crate) fn handles(&self) -> &BTreeMap<WindowKey, AnyWindowHandle> {
        &self.handles
    }

    /// Whether the console in front holds the desk its network's windows were left with.
    pub(crate) fn has_taken_up(&self) -> bool {
        self.consoles.front.taken_up.is_some()
    }

    /// The console's own entities, once it is open.
    fn console_own(&self) -> Option<&WindowEntities> {
        self.console().and_then(|key| self.by_window.get(&key))
    }

    #[cfg(test)]
    pub(crate) fn settings_over(&self, key: WindowKey) -> Option<&Entity<Overlays>> {
        let own = self.by_window.get(&key)?;
        match own.kind {
            WindowKind::Console => Some(&own.overlays),
            WindowKind::View(Content::Settings) => Some(&self.settings),
            _ => None,
        }
    }

    /// The windows as the AX door names them, each name kept for the
    /// window's life: "console" the console that opened while no window had
    /// that name, any other "console<key>", never reused.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn served(&self) -> Vec<crate::ax::Served> {
        self.handles
            .iter()
            .map(|(key, handle)| {
                let name = match self.known_as_the_console == Some(*key) {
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
        let home = self.home().clone();
        self.open_at(&home, kind, at.map(Placement::windowed), min, cx)
    }

    pub(crate) fn open_with_the_mark(&mut self, cx: &mut Context<Self>) -> WindowKey {
        let key = self.open(WindowKind::Console, None, None, cx);
        self.opens_with_the_mark = Some(key);
        key
    }

    pub(crate) fn is_the_first(&mut self, key: WindowKey) -> bool {
        self.opens_with_the_mark
            .take_if(|first| *first == key)
            .is_some()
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
        let back = match kind {
            WindowKind::Console => {
                self.consoles.front.key = Some(key);
                self.consoles.front.form = self.form_of(net, cx);
                self.uncover(net)
            }
            _ => None,
        };
        self.make_own(key, kind, net, back, cx);
        self.open_window(key, kind, at, min, cx);
        cx.notify();
        key
    }

    /// `--live`: `program` in a window of its own, the only window, and so
    /// the one dialogs (a consent card) open in.
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    pub(crate) fn open_live(&mut self, program: &'static str, cx: &mut Context<Self>) {
        let key = self.open(WindowKind::View(program.into()), None, None, cx);
        self.consoles.front.key = Some(key);
        self.by_window[&key]
            .desk
            .update(cx, |desk, cx| desk.seed(program, cx));
    }

    /// Window `key`'s own entities, and what follows them here: the
    /// program in front and the notification centre follow its desk;
    /// anything opening over the desk lets go of the keyboard's hold, and
    /// "Add a device…" closing, however it did, forgets what it found.
    fn make_own(
        &mut self,
        key: WindowKey,
        kind: WindowKind,
        net: &Net,
        back: Option<Seating>,
        cx: &mut Context<Self>,
    ) {
        net.account.update(cx, |account, cx| account.attend(cx));
        let (desk, sidebar, bell, over_all) = match back {
            Some(seating) => (
                seating.desk,
                seating.sidebar,
                seating.bell,
                seating.over_all,
            ),
            None => {
                let network = net.network.clone();
                let desk = cx.new(|cx| {
                    let mut desk = Desk::new(Layout::default(), network);
                    desk.follow(&net.rail, cx);
                    desk
                });
                let slots = [(); 3].map(|()| cx.new(|_| SeatSlot::default()));
                let [sidebar, bell, over_all] = slots;
                (desk, sidebar, bell, over_all)
            }
        };
        let session = net.session.clone();
        let (front, overlays) = (
            Front::of_desk(&desk, cx),
            cx.new(|cx| Overlays::new(&session, cx)),
        );
        let is_settings = kind == WindowKind::View(Content::Settings);
        let window_width = cx.new(|_| Slice::new(f32::INFINITY));
        let layout = {
            let (prefs, window_width) = (self.common.prefs.clone(), window_width.clone());
            let (chain, rail) = (net.chain.clone(), net.rail.clone());
            cx.new(|cx| {
                super::Derived::new(
                    move |reads| {
                        let chosen = reads.read(&prefs).get().layout_or_default();
                        let width = match kind {
                            WindowKind::Console => *reads.read(&window_width).get(),
                            _ => f32::INFINITY,
                        };
                        let no_sidebar = has_no_sidebar(reads.read(&chain), reads.read(&rail));
                        layouts::drawn(chosen, width, no_sidebar)
                    },
                    cx,
                )
            })
        };
        let chrome = super::ChromeSources {
            kind,
            session: net.session.clone(),
            chain: net.chain.clone(),
            account: net.account.clone(),
            rail: net.rail.clone(),
            notifications: net.notifications.clone(),
            prefs: self.common.prefs.clone(),
            layout: layout.clone(),
            overlays: match is_settings {
                true => self.settings.clone(),
                false => overlays.clone(),
            },
            front: front.clone(),
            popped: self.popped.clone(),
            sidebar: sidebar.clone(),
            bell: bell.clone(),
            seats: net.seats.clone(),
            held_nets: self.nets.read(cx).slice(),
            known: self.common.known.clone(),
        };
        let overlay = self.overlay_drawn((key, kind), net, &desk, &overlays, &layout, cx);
        let panes = {
            let sources = super::PaneSources {
                windows: cx.weak_entity(),
                key,
                kind,
                desk: desk.clone(),
                rail: net.rail.clone(),
                notifications: net.notifications.clone(),
                trails: net.trails.clone(),
                prefs: self.common.prefs.clone(),
                layout: layout.clone(),
                overlays: overlays.clone(),
            };
            cx.new(|cx| super::Panes::new(sources, cx))
        };
        let root = super::RootSources {
            kind,
            screen: net.screen.clone(),
            desk: desk.clone(),
            rail: net.rail.clone(),
            overlays: overlays.clone(),
            prefs: self.common.prefs.clone(),
            layout: layout.clone(),
            account: net.account.clone(),
            session: net.session.clone(),
            known: self.common.known.clone(),
            local_nodes: self.common.local_nodes.clone(),
            teardown: net.teardown.clone(),
            asked_nets: self.nets.read(cx).asked(),
        }
        .derive(cx);
        let dot_drawn = super::DotSources {
            session: net.session.clone(),
            rail: net.rail.clone(),
            prefs: self.common.prefs.clone(),
        }
        .derive(cx);
        let own = WindowEntities {
            kind,
            net: net.clone(),
            overlays,
            root,
            dot_drawn,
            toast: super::ToastSources {
                key,
                kind,
                questions: self.questions.clone(),
                toast: self.common.toast.clone(),
                session: net.session.clone(),
                rail: net.rail.clone(),
                screen: net.screen.clone(),
                account: net.account.clone(),
                prefs: self.common.prefs.clone(),
                known: self.common.known.clone(),
            }
            .derive(cx),
            stands: super::Stands::default(),
            landing: Default::default(),
            programs: super::ProgramsSources {
                rail: net.rail.clone(),
                session: net.session.clone(),
                known: self.common.known.clone(),
                prefs: self.common.prefs.clone(),
            }
            .derive(cx),
            help: super::HelpSources {
                account: net.account.clone(),
                prefs: self.common.prefs.clone(),
                layout: layout.clone(),
                asked_nets: self.nets.read(cx).asked(),
                rail: net.rail.clone(),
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
            bell,
            over_all,
            window_width,
            text_size_hovered: cx.new(|_| Slice::new(false)),
            layout,
            networks: chrome.networks(cx),
            head: chrome.head(cx),
            frame: chrome.frame(cx),
            chrome: chrome.derive(cx),
            panes,
            overlay,
            desk,
        };
        let desk_moved = {
            let net = net.clone();
            cx.observe(&own.desk, move |this, desk, cx| {
                let shown = desk.read(cx).get().program_shown();
                if let Some(console) = this.consoles.of_mut(&net) {
                    let last_shown = shown.or(console.last_shown);
                    let moved = last_shown != console.last_shown;
                    console.last_shown = last_shown;
                    if moved {
                        cx.notify();
                    }
                }
                this.set_front(key, cx);
                match this.is_console(key) {
                    true => this.settle_console(&net, cx),
                    false => this.popped_moved(cx),
                }
                this.keep(key, cx);
                this.sync_consent(cx);
                this.moved_while_greeting(cx);
            })
        };
        let dialog = matches!(kind, WindowKind::Dialog(_));
        let (account, on) = (net.account.clone(), net.clone());
        let mut was = None;
        let overlays_moved = cx.observe(&own.overlays, move |this, overlays, cx| {
            this.tell_what_is_looked_for(cx);
            let open = *overlays.read(cx).get();
            let before = std::mem::replace(&mut was, open);
            let moved_out = this.moved_out.remove(&key);
            let closed = before.filter(|before| !moved_out && open != Some(*before));
            match closed {
                Some(Overlay::Approve) => {
                    account.update(cx, |account, cx| account.approve_closed(cx));
                }
                Some(Overlay::Consent(asked)) => {
                    crate::runtime::consent::answer(asked, false);
                }
                _ => {}
            }
            let cleared = open.is_none() && !dialog;
            let card_came = before != open && matches!(open, Some(Overlay::Card(_)));
            if cleared | card_came {
                this.sync_consent(cx);
            }
            if let Some(open) = open {
                this.overlay_moves_out(key, &on, open, cx);
            }
            let dialog_closed = open.is_none() && dialog;
            if dialog_closed {
                this.hand_back_from(key);
                this.remove(key, cx);
            }
            this.keep_questions_in_sight(cx);
        });
        let drawn_moved = cx.observe(&own.overlay, |this, _, cx| this.keep_questions_in_sight(cx));
        let layout_moved = cx.observe(&own.layout, |this, _, cx| this.welcome(cx));
        let ending_moved = cx.observe(&own.net.teardown, |this, _, cx| {
            this.keep_questions_in_sight(cx)
        });
        self.followed.insert(
            key,
            [
                desk_moved,
                overlays_moved,
                drawn_moved,
                ending_moved,
                layout_moved,
            ],
        );
        self.by_window.insert(key, own);
        self.set_front(key, cx);
    }

    /// Opens the OS window for `key` (deferred: the caller is mid-update),
    /// which the platform makes a step later: [`Self::opened`] or
    /// [`Self::did_not_open`] follows, or neither when it is removed first.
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
            .map_or_else(|| self.home().clone(), |own| own.net.clone());
        let t = ducktape_host::locale::Tongue::of(cx);
        let title = match kind {
            WindowKind::Console => ducktape_host::locale::Words::as_is("Ducktape"),
            WindowKind::Dialog(overlay) => overlay.title(t),
            WindowKind::View(content) => {
                crate::shell::panes::label(net.rail.read(cx).rows(), content).said(t)
            }
        };
        // the launcher is a small window of a fixed size; the desk grows
        let form = (kind == WindowKind::Console).then(|| self.form_of(&net, cx));
        let screen = (cx.primary_display())
            .or_else(|| cx.displays().into_iter().next())
            .map(|display| display.visible_bounds());
        let whole = |(wide, tall)| windows::drawn_whole(size(px(wide), px(tall)), screen, cx);
        let extent = match kind {
            WindowKind::Console if form == Some(Form::Launcher) => whole(layers::LAUNCHER_SIZE),
            WindowKind::Console => whole(windows::WINDOW_SIZE),
            WindowKind::View(content) => match self.last_size(&net, content, cx) {
                Some(last) => last.max(&windows::min_size(&net.network, kind)),
                None => {
                    let laid_out = windows::popout_extent(&net.network, content.program());
                    windows::drawn_whole(laid_out, screen, cx)
                }
            },
            WindowKind::Dialog(overlay) => whole(layers::dialog_size(overlay)),
        };
        let spotlight = kind == WindowKind::Dialog(Overlay::Spotlight);
        let dialog = matches!(kind, WindowKind::Dialog(_));
        let draws_the_title_bar =
            ducktape_host::contract::os().facts().draws_the_title_bar && !dialog;
        let console_place = form.and_then(|form| {
            let primary = || Some(cx.primary_display()?.visible_bounds());
            let first = || first_place(form, primary()?, cx).map(WindowBounds::Windowed);
            self.consoles.front.place(form).or_else(first)
        });
        let least = match kind {
            WindowKind::Console => Form::signed_in_to(self.layout).least(&net, screen, cx),
            _ => windows::min_size(&net.network, kind),
        };
        let options = WindowOptions {
            window_bounds: Some(
                at.map(|at| at.bounds)
                    .or(console_place)
                    .unwrap_or_else(|| WindowBounds::Windowed(Bounds::centered(None, extent, cx))),
            ),
            display_id: at.and_then(|at| at.display),
            titlebar: (!spotlight).then(|| TitlebarOptions {
                title: Some(title.into()),
                appears_transparent: draws_the_title_bar,
                traffic_light_position: Some(windows::traffic_lights(kind, cx)),
            }),
            app_owns_titlebar_drag: draws_the_title_bar,
            is_resizable: !dialog,
            // a pop-out goes down to its view's minimum, as it stands when
            // the window opens (there is no setting it later), a float to
            // its own
            window_min_size: Some(min.unwrap_or(least)),
            app_id: Some("dev.ducktape.app".into()),
            kind: match (spotlight, cfg!(target_os = "macos")) {
                (true, true) => gpui_kit::WindowKind::PopUp,
                _ => gpui_kit::WindowKind::Normal,
            },
            window_decorations: framed(spotlight),
            icon: image::RgbaImage::from_raw(
                128,
                128,
                include_bytes!("../../../assets/icon.rgba").to_vec(),
            )
            .map(std::sync::Arc::new),
            ..Default::default()
        };
        if kind == WindowKind::Console {
            self.consoles.front.asked = options
                .window_bounds
                .as_ref()
                .map(|at| at.get_bounds().size);
        }
        let entities = self.entities(&net, cx);
        self.opening.insert(key, None);
        let this = cx.entity();
        cx.defer(move |cx| {
            if !this.read(cx).opening.contains_key(&key) {
                return;
            }
            let requested = this.read(cx).pending_address(key, cx);
            let handled = requested.is_some_and(|address| {
                ducktape_host::contract::os().open_window(&address.to_string()) == NewWindow::Shown
            });
            if handled {
                return this.update(cx, |this, cx| this.closed(key, cx));
            }
            let session = entities.session.clone();
            let windows = this.clone();
            let closing = this.downgrade();
            this.update(cx, |this, cx| this.take_the_systems_look(cx));
            let dark = this.read(cx).common.prefs.read(cx).get().dark();
            let ground = Ink::of(ducktape_host::theme::chosen(cx), dark).bg;
            let made = cx.open_window(options, move |window, cx| {
                let stood = (!spotlight).then(|| windows::stands_on(window, ground));
                if let Some(Err(error)) = stood {
                    tracing::warn!(target: "ducktape::app", reason = "stands_on_failed", %error, "what was behind a window shows until it is first drawn");
                }
                let view = cx.new(|cx| WindowRoot::new(entities, key, kind, None, window, cx));
                windows.update(cx, |this, cx| {
                    let watched = [
                        this.watch_activation(key, window, cx),
                        this.watch_visibility(key, window, cx),
                        this.watch_bounds(key, window, cx),
                        this.watch_appearance(window, cx),
                    ];
                    this.watched.insert(key, watched);
                });
                window.on_window_should_close(cx, move |window, cx| {
                    lets_close(&closing, key, window, cx)
                });
                window.on_next_frame(|_, _| crate::shell::boot::came_up());
                let fixed = (form == Some(Form::Launcher)).then(|| {
                    windows::set_resizable(window, false, Some(windows::traffic_lights(kind, cx)))
                });
                if let Some(Err(error)) = fixed {
                    tracing::warn!(target: "ducktape::app", reason = "set_resizable_failed", %error, "the launcher's size was not fixed");
                }
                let handle = window.window_handle();
                cx.defer(move |cx| {
                    windows.update(cx, |this, cx| this.opened(key, handle, form, cx));
                });
                cx.new(|cx| gpui_kit::component::Root::new(view, window, cx))
            });
            this.update(cx, |this, cx| {
                this.opening.insert(key, Some(made));
                cx.spawn(async move |this, cx| {
                    let refused = std::future::poll_fn(|polled| {
                        this.update(cx, |this, _| match this.opening.get_mut(&key) {
                            Some(Some(making)) => making.poll_unpin(polled).map(Result::err),
                            _ => Poll::Ready(None),
                        })
                        .unwrap_or(Poll::Ready(None))
                    })
                    .await;
                    if let Some(error) = refused {
                        let _ = this.update(cx, |this, cx| {
                            this.did_not_open(key, &session, &error, cx);
                        });
                    }
                })
                .detach();
            });
        });
    }

    /// Window `key` stands: its handle is kept, it takes the Keep on Top
    /// asked of it meanwhile, a question's own window joins every Space on
    /// macOS, and so does a float's, its close sending its pane back
    /// (`floated_closes`).
    fn opened(
        &mut self,
        key: WindowKey,
        handle: AnyWindowHandle,
        opened_as: Option<Form>,
        cx: &mut Context<Self>,
    ) {
        if self.opening.remove(&key).is_none() {
            return remove(handle, cx);
        }
        crate::perf::mark("window");
        self.handles.insert(key, handle);
        let the_name_is_free =
            (self.known_as_the_console).is_none_or(|named| self.leaving.contains(&named));
        if the_name_is_free & (self.console() == Some(key)) {
            self.known_as_the_console = Some(key);
        }
        let swapped = self
            .pending_swap
            .remove(&key)
            .then(|| self.net_of(key))
            .flatten();
        if let Some((net, from)) = swapped.zip(opened_as) {
            let console = self.consoles.of(&net);
            let ends_as_the_launcher =
                console.is_some_and(|console| console.form == Form::Launcher);
            let never_left_it = from == Form::Launcher && ends_as_the_launcher;
            if !never_left_it {
                self.swap_console(&net, from, cx);
            }
        }
        if let Some(on) = self.pending_on_top.remove(&key) {
            self.set_on_top(key, on, cx);
        }
        let asks = |own: &WindowEntities| {
            matches!(
                own.kind,
                WindowKind::Dialog(Overlay::Consent(_) | Overlay::Card(_))
            )
        };
        if self.by_window.get(&key).is_some_and(asks) {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| windows::join_all_spaces(window));
            });
        }
        self.activate_starting(cx);
        self.shown_in_front = None;
        if self.floats.contains_key(&key) {
            self.watch_float(key, handle, cx);
        }
        // `Seats` hears the list move: a popped-out pane's seat moves into
        // its window now
        cx.notify();
        self.keep(key, cx);
        self.let_leaving_go(cx);
    }

    pub(super) fn did_not_open(
        &mut self,
        key: WindowKey,
        session: &Entity<Session>,
        error: &impl std::fmt::Display,
        cx: &mut Context<Self>,
    ) {
        tracing::error!(target: "ducktape::app", reason = "native_window_open_failed", %error, "window could not be opened");
        self.opening.remove(&key);
        let said = phrase!(window_could_not_be_opened, error);
        session.update(cx, |session, cx| session.note_error(said, cx));
        self.goes_back(key, Lands::InFront, cx);
        self.closed(key, cx);
    }

    fn pending_address(&self, key: WindowKey, cx: &App) -> Option<Address> {
        let begun = self.opening.values().any(Option::is_some);
        if self.handles.is_empty() && !begun {
            return None;
        }
        let own = self.by_window.get(&key)?;
        let chain =
            Some(own.net.session.read(cx).get().chain.clone()).filter(|chain| !chain.is_empty());
        let address = match own.kind {
            WindowKind::Console => match self.nets.read(cx).chain_of_net(&own.net, cx) {
                Some(chain) => Address::Desk(Some(chain)),
                None => Address::Connect,
            },
            WindowKind::Dialog(asked) => {
                let open = (*own.overlays.read(cx).get()).unwrap_or(asked);
                Address::of_overlay(open, chain)
            }
            WindowKind::View(Content::Settings) => return None,
            WindowKind::View(Content::Help) => Address::Help,
            WindowKind::View(Content::Memory) => Address::Memory,
            WindowKind::View(Content::HaloLog) => Address::HaloLog,
            WindowKind::View(content) => {
                let desk = own.desk.read(cx).get();
                let pane = desk.panes.iter().find(|pane| pane.content == content);
                let link = pane.and_then(|pane| pane.link(chain.as_deref().unwrap_or_default()));
                link.map_or(Address::Desk(chain), Address::Link)
            }
        };
        Some(address)
    }

    /// Window `key` gains or loses the front: the front moves, the keys
    /// leaving a window end a hold on one of its panes, and the
    /// notification centre hears which window is in front.
    fn watch_activation(
        &mut self,
        key: WindowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        self.front_moved(key, window, cx);
        cx.observe_window_activation(window, move |this, window, cx| {
            this.front_moved(key, window, cx)
        })
    }

    fn front_moved(&mut self, key: WindowKey, window: &mut Window, cx: &mut Context<Self>) {
        let active = window.is_window_active();
        self.activation(key, active, cx);
        if active {
            self.looks_whether_in_sight(key, window, cx);
        }
    }

    pub(crate) fn bring_in_sight(&self, key: WindowKey, cx: &mut Context<Self>) {
        let Some(handle) = self.handles.get(&key).copied() else {
            return;
        };
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.activate_window();
                let _ = this.update(cx, |this, cx| this.looks_whether_in_sight(key, window, cx));
            });
        });
    }

    pub(crate) fn looks_whether_in_sight(
        &self,
        key: WindowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.on_next_frame(window, move |this, window, cx| {
            let is_new = this.front == Some(key) && this.shown_in_front != Some(key);
            let comes = is_new && !this.lies_under_another(key, window, cx);
            if comes {
                this.shown_in_front = Some(key);
                cx.notify();
            }
        });
    }

    fn lies_under_another(&self, key: WindowKey, window: &Window, cx: &mut App) -> bool {
        let Some(order) = windows::front_to_back(cx) else {
            return false;
        };
        let place = |handle| order.iter().position(|it| *it == handle);
        let (own, lies) = (place(window.window_handle()), window.bounds());
        let is_ahead = |handle: &AnyWindowHandle| {
            own.is_none_or(|own| place(*handle).is_some_and(|place| place < own))
        };
        let others = (self.handles.iter())
            .filter(|(other, _)| **other != key && !self.hidden.contains(other))
            .map(|(_, handle)| *handle);
        let ahead: Vec<AnyWindowHandle> = others.filter(is_ahead).collect();
        ahead.into_iter().any(|other| {
            let over_it = other.update(cx, |_, window, _| window.bounds().intersects(&lies));
            over_it.unwrap_or(false)
        })
    }

    pub(crate) fn another_may_cover(&self, key: WindowKey, cx: &App) -> bool {
        self.questions
            .read(cx)
            .get()
            .another_may_cover
            .contains(&key)
    }

    fn watch_visibility(
        &mut self,
        key: WindowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        self.visibility(key, window.is_visible(), cx);
        cx.observe_window_visibility(window, move |this, visibility, _, cx| {
            this.visibility(key, visibility.is_visible(), cx)
        })
    }

    fn watch_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Subscription {
        cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_appearance(Some(window), cx)
        })
    }

    fn visibility(&mut self, key: WindowKey, visible: bool, cx: &mut Context<Self>) {
        let moved = match visible {
            true => self.hidden.remove(&key),
            false => self.hidden.insert(key),
        };
        if moved {
            self.moved_beside_a_question(key, cx);
            cx.notify();
        }
    }

    fn watch_bounds(
        &mut self,
        key: WindowKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        self.placed.insert(key, Seen::of(window, cx));
        cx.observe_window_bounds(window, move |this, window, cx| {
            this.placed.insert(key, Seen::of(window, cx));
            this.keep(key, cx);
            this.moved_beside_a_question(key, cx);
        })
    }

    fn moved_beside_a_question(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let tells_order = !self.compositor_sizes;
        let asks = (self.question_in_front).filter(|asks| tells_order & (*asks != key));
        if let Some(asks) = asks {
            self.shown_in_front = None;
            self.bring_in_sight(asks, cx);
            cx.notify();
        }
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
        let comes_forward = active && !self.is_spotlight(key);
        if comes_forward {
            self.last_window_in_front = Some(key);
        }
        if front != self.front {
            self.front = front;
            self.shown_in_front = None;
            self.popped_moved(cx);
            self.sync_menu(cx);
            cx.notify();
        }
        let behind = (self.consoles.shown_in(key))
            .map(|console| console.net.clone())
            .filter(|net| net != self.home());
        if let Some(net) = behind.filter(|_| active) {
            self.front_console(&net, cx);
        }
        self.set_front(key, cx);
        if active {
            self.came_back(key, cx);
        }
    }

    /// The person is back at the app, in window `key`. Settings stands in windows of its own, whichever of the app's
    /// windows they came back to, or over this one: both are told.
    fn came_back(&self, key: WindowKey, cx: &mut Context<Self>) {
        crate::backend::guard::look_again();
        let over_this_one = self.own(key).map(|own| own.overlays.clone());
        for overlays in over_this_one.into_iter().chain([self.settings.clone()]) {
            overlays.update(cx, |overlays, cx| overlays.came_back(cx));
        }
    }

    /// Tells the notification centre whether window `key` is in front and
    /// which view is focused in it: that view's banners stay away (unless
    /// asked for).
    fn set_front(&self, key: WindowKey, cx: &mut App) {
        let Some(own) = self.by_window.get(&key) else {
            return;
        };
        let layout = own.desk.read(cx).get();
        let pane = layout.front_pane();
        let focused = pane.and_then(Pane::program).unwrap_or_default();
        let item = pane.and_then(Pane::item_here).map(str::to_owned);
        let chain = own.net.session.read(cx).get().chain.clone();
        let front = self.front == Some(key);
        let read = (self.center.lock()).set_front(key, front, &chain, focused, item);
        if read {
            (own.net.notifications).update(cx, |notifications, cx| _ = notifications.refresh(cx));
        }
    }

    /// `Popped` again: every desk's windows but the console's, and the one
    /// in front while a pop-out is.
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
                .extend(panes.filter_map(|pane| Listed::of(pane, Some(*key))));
            if self.front == Some(*key) {
                popped.front = layout.front_pane().map(|pane| pane.instance);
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
        let lay_behind = self.lies_behind(key, cx);
        let window = key;
        cx.emit(Raised { window, lay_behind });
        if let Some(handle) = self.handles.get(&key) {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
    }

    fn lies_behind(&self, key: WindowKey, cx: &App) -> bool {
        let over_it = (self.by_window.get(&key)).and_then(|own| *own.overlays.read(cx).get());
        let beneath_settings = matches!(over_it, Some(Overlay::Settings(_)));
        beneath_settings | self.last_window_in_front.is_some_and(|last| last != key)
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

    /// Whether window `key` is kept above, or is to be once it has opened.
    fn stands_above(&self, key: WindowKey) -> bool {
        (self.pending_on_top.get(&key).copied()).unwrap_or_else(|| self.on_top(key))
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
        let is_let_down = on && self.give_way.contains(&key);
        if is_let_down {
            return;
        }
        let this = cx.entity().downgrade();
        cx.defer(move |cx| {
            if told_above(handle, on, cx) {
                let _ = this.update(cx, |this, cx| this.kept_on_top(key, on, cx));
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

    fn waits_on_a_yes(&self, key: WindowKey, cx: &App) -> bool {
        let Some(own) = self.by_window.get(&key) else {
            return false;
        };
        let ends_a_network = own.net.teardown.read(cx).get().waits_on_a_yes();
        let founds = *own.net.screen.read(cx).get() == Screen::Founding;
        let gives_up_founding = ends_a_network & founds & (own.kind == WindowKind::Console);
        let asks_at_login = own.overlay.read(cx).get().login_ask;
        let asks = |overlays: &Entity<Overlays>| {
            let overlays = overlays.read(cx);
            let networks = Some(Overlay::Settings(SettingsPage::Networks));
            overlays.waits_on_a_yes() | (ends_a_network & (*overlays.get() == networks))
        };
        let holds_settings = own.kind == WindowKind::View(Content::Settings);
        let in_settings = holds_settings && asks(&self.settings);
        gives_up_founding | asks_at_login | in_settings | asks(&own.overlays)
    }

    fn keep_questions_in_sight(&mut self, cx: &mut Context<Self>) {
        let asked_in: BTreeSet<WindowKey> = (self.by_window.keys().copied())
            .filter(|key| self.waits_on_a_yes(*key, cx))
            .collect();
        let in_front = self.front.filter(|front| asked_in.contains(front));
        let stand_aside = self.compositor_sizes;
        let on_top = self.on_top.clone();
        let lies_over = |key: &WindowKey| stand_aside | on_top.contains(key);
        let give_way: BTreeSet<WindowKey> = (self.handles.keys().copied())
            .filter(|key| in_front.is_some_and(|front| front != *key))
            .filter(lies_over)
            .collect();
        let gave_way = std::mem::replace(&mut self.give_way, give_way.clone());
        for key in gave_way.symmetric_difference(&give_way) {
            let told = self.handles.get(key).filter(|_| lies_over(key));
            if let Some(handle) = told.copied() {
                let (is_to, is_spotlight) = (give_way.contains(key), self.is_spotlight(*key));
                cx.defer(move |cx| match stand_aside {
                    true => stands_aside(handle, is_to, is_spotlight, cx),
                    false => _ = told_above(handle, !is_to, cx),
                });
            }
        }
        let has_others = self.by_window.len() > 1;
        let asked = std::mem::replace(&mut self.question_in_front, in_front);
        let moved = in_front != asked || !give_way.is_subset(&gave_way);
        let comes = in_front.filter(|_| has_others & moved);
        if comes.is_some() {
            self.shown_in_front = None;
        }
        let another_may_cover = (asked_in.iter().copied())
            .filter(|key| has_others & (self.shown_in_front != Some(*key)))
            .collect();
        let questions = Questions {
            asked_in,
            another_may_cover,
        };
        self.questions
            .update(cx, |slice, cx| _ = slice.set(questions, cx));
        if let Some(key) = comes {
            self.bring_in_sight(key, cx);
        }
    }

    /// The macOS Window menu's Keep on Top shows the front window's state:
    /// the menu bar is made again when that moved (gpui sets a whole menu
    /// bar, not one item).
    fn sync_menu(&mut self, cx: &mut App) {
        let on = self.front.is_some_and(|front| self.on_top.contains(&front));
        let tongue = Some(ducktape_host::locale::Tongue::of(cx));
        let menu_moved = (on, tongue) != (self.menu_on_top, self.menu_tongue);
        if menu_moved {
            self.menu_on_top = on;
            self.menu_tongue = tongue;
            crate::shell::keys::menus(on, cx);
        }
    }

    pub(crate) fn open_settings(&mut self, page: Option<SettingsPage>, cx: &mut Context<Self>) {
        let home = self.home().clone();
        self.settings_seat(&home, page, None, false, None, cx);
    }

    pub(crate) fn ask_to_forget(&mut self, network: NetworkPlace, cx: &mut Context<Self>) {
        let home = self.home().clone();
        let page = Some(SettingsPage::Networks);
        let asked_in = match self.settings_seat(&home, page, None, false, None, cx) {
            NewWindow::OverCurrent => self.console().and_then(|key| self.own(key)),
            NewWindow::Os | NewWindow::Shown => None,
        };
        let asked_in = asked_in.map_or(&self.settings, |own| &own.overlays).clone();
        let forgets = Forgets::of(&network, self, cx);
        Overlays::ask_to_forget(&asked_in, network, forgets, cx);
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
            .or(self.console())
            .or(self.front)
            .or_else(|| self.handles.keys().next().copied());
        if let Some(own) = current.and_then(|key| self.own(key)) {
            let address = Address::Settings(page).to_string();
            match ducktape_host::contract::os().open_window(&address) {
                NewWindow::OverCurrent => {
                    if showing.is_none() {
                        let any_device_allowed = self.any_device_allowed(&own.net, cx);
                        Overlays::show_settings(&own.overlays, page, any_device_allowed, cx);
                    }
                    return NewWindow::OverCurrent;
                }
                NewWindow::Shown => return NewWindow::Shown,
                NewWindow::Os => {}
            }
        }
        let any_device_allowed = self.any_device_allowed(on, cx);
        Overlays::show_settings(&self.settings, page, any_device_allowed, cx);
        self.own_window_seat(on, Content::Settings, None, another, at, cx);
        NewWindow::Os
    }

    fn any_device_allowed(&self, on: &Net, cx: &App) -> bool {
        let chain = &on.session.read(cx).get().chain;
        !allowed_on(self.common.allowed.read(cx).get(), chain).is_empty()
    }

    fn settings_windows(&self) -> Vec<WindowKey> {
        let settings = WindowKind::View(Content::Settings);
        (self.by_window.iter())
            .filter(|(_, own)| own.kind == settings)
            .map(|(key, _)| *key)
            .collect()
    }

    fn move_settings_from(
        &mut self,
        key: WindowKey,
        page: SettingsPage,
        cx: &mut Context<Self>,
    ) -> bool {
        let on = self.net_of(key).unwrap_or_else(|| self.home().clone());
        let placed = self.settings_seat(&on, Some(page), Some(key), false, None, cx);
        placed != NewWindow::OverCurrent
    }

    fn open_address(&mut self, address: Address, cx: &mut Context<Self>) {
        match address {
            Address::Link(link) => {
                let home = self.home().clone();
                self.open_link(&home, &link, None, cx)
            }
            Address::Desk(chain) => {
                let kept = chain.and_then(|chain| self.net_of_chain(&chain, cx));
                match kept {
                    Some(net) => self.front_console(&net, cx),
                    None => self.raise_console(cx),
                }
            }
            Address::Connect => self.add(cx),
            Address::Help => self.open_help(cx),
            Address::Memory => self.open_memory(cx),
            Address::HaloLog => self.open_halo_log(cx),
            Address::Settings(page) => self.open_settings(page, cx),
            Address::Spotlight => self.show_spotlight(self.front, cx),
            Address::AddDevice => {
                let home = self.home().clone();
                self.show_add_device(&home, cx)
            }
            Address::Consent => self.sync_consent(cx),
            Address::Account => {
                let home = self.home().clone();
                self.show_account_of(&home, cx);
            }
            Address::Notifications => self.show_notifications(cx),
        }
    }

    pub(crate) fn settings_entities(
        &self,
        key: WindowKey,
        cx: &mut Context<Self>,
    ) -> Option<WindowEntities> {
        let own = self.own(key)?.clone();
        let window = (key, own.kind);
        let (net, desk, layout) = (&own.net, &own.desk, &own.layout);
        let overlay = self.overlay_drawn(window, net, desk, &self.settings, layout, cx);
        Some(WindowEntities {
            overlays: self.settings.clone(),
            overlay,
            ..own
        })
    }

    fn overlay_drawn(
        &self,
        (key, kind): (WindowKey, WindowKind),
        net: &Net,
        desk: &Entity<Desk>,
        overlays: &Entity<Overlays>,
        layout: &Entity<super::Derived<DrawnLayout>>,
        cx: &mut Context<Self>,
    ) -> Entity<super::Derived<super::OverlayDrawn>> {
        let card_names = {
            let (rail, session) = (net.rail.clone(), net.session.clone());
            let (known, overlays) = (self.common.known.clone(), overlays.clone());
            cx.new(|cx| {
                super::Derived::new(
                    move |reads| {
                        let card = reads.read(&overlays).card()?;
                        let names = reads.read(&rail).card_names(
                            card.program,
                            reads.read(&session).get(),
                            reads.read(&known).get(),
                            ducktape_host::locale::read(reads),
                        );
                        Some((card.instance, names))
                    },
                    cx,
                )
            })
        };
        super::OverlaySources {
            card_names,
            seats: net.seats.clone(),
            windows: cx.weak_entity(),
            front_console: self.front_console_window.clone(),
            questions: self.questions.clone(),
            held_nets: self.nets.read(cx).slice(),
            asked_nets: self.nets.read(cx).asked(),
            spotlight: self.spotlight.clone(),
            spotlight_view: self.spotlight_view.clone(),
            overlays: overlays.clone(),
            desk: desk.clone(),
            session: net.session.clone(),
            account: net.account.clone(),
            prefs: self.common.prefs.clone(),
            layout: layout.clone(),
            screen: net.screen.clone(),
            teardown: net.teardown.clone(),
            halo: net.halo.clone(),
            nodes: self.common.local_nodes.clone(),
            rail: net.rail.clone(),
            notifications: net.notifications.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            sessions: self.sessions(),
            known: self.common.known.clone(),
            allowed: self.common.allowed.clone(),
            keeps_above: crate::shell::windows::can_keep_above(cx),
            key,
            kind,
        }
        .derive(cx)
    }

    fn close_settings(&mut self, cx: &mut Context<Self>) {
        for key in self.settings_windows() {
            self.remove(key, cx);
        }
    }

    /// The reader's account (`host.show`): the console bar's account menu,
    /// over the console, raised.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn show_account(&mut self, cx: &mut Context<Self>) {
        let home = self.home().clone();
        self.show_account_of(&home, cx);
    }

    pub(crate) fn net_asking(&self, seats: &Entity<super::Seats>, cx: &App) -> Option<Net> {
        (self.nets.read(cx).held().into_iter()).find(|net| net.seats == *seats)
    }

    fn bring_forward(&mut self, net: &Net, cx: &mut Context<Self>) {
        match net == self.home() {
            true => self.raise_console(cx),
            false => self.front_console(net, cx),
        }
    }

    pub(crate) fn show_account_of(&mut self, net: &Net, cx: &mut Context<Self>) {
        let account = net.account.clone();
        let no_key_signs = account.read(cx).signer().is_empty();
        if no_key_signs {
            return self.sign_in(net, cx);
        }
        let standing = account.read(cx).get().standing();
        self.bring_forward(net, cx);
        match standing {
            Standing::Account(..) => {
                let Some(own) = self.console_own() else {
                    return;
                };
                own.overlays.update(cx, |overlays, cx| {
                    overlays.open(Overlay::Menu(super::Popover::Account), cx)
                });
            }
            Standing::NoAccount => {
                account.update(cx, |account, cx| account.create_account(cx));
            }
            Standing::Checking | Standing::SignedOut | Standing::ReadsOnly => {}
        }
    }

    pub(crate) fn sign_in(&mut self, net: &Net, cx: &mut Context<Self>) {
        let visits_from = (net.account.read(cx).visits_from())
            .map(|seat| (seat.chain().to_owned(), seat.network().to_owned()));
        let signs = match &visits_from {
            Some((chain, _)) => self.net_of_chain(chain, cx),
            None => Some(net.clone()),
        };
        let Some(signs) = signs else {
            let home = visits_from.map_or_else(String::new, |(_, network)| network);
            return self.refused(sign_in_first(&home), cx);
        };
        self.bring_forward(&signs, cx);
        (signs.account).update(cx, |account, cx| account.sign_in(cx));
    }

    pub(crate) fn show_add_device(&mut self, on: &Net, cx: &mut Context<Self>) {
        if self.has_a_control_center(on, cx) {
            self.in_dialog_on(on, Overlay::Approve, cx);
        } else {
            self.bring_forward(on, cx);
            let Some(own) = self.console_own() else {
                return;
            };
            (own.overlays).update(cx, |overlays, cx| overlays.open(Overlay::Approve, cx));
        }
        on.account
            .update(cx, |account, cx| account.approve_open(cx));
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
    pub(crate) fn titled(&self, cx: &App) -> Vec<(u64, ducktape_host::locale::Words)> {
        let t = ducktape_host::locale::Tongue::of(cx);
        self.by_window
            .iter()
            .filter(|(key, _)| !self.is_console(**key))
            .filter_map(|(key, own)| {
                let content = own.desk.read(cx).get().panes.first()?.content;
                let rail = own.net.rail.read(cx).rows();
                Some((key.0, crate::shell::panes::label(rail, content).said(t)))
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
                    .filter_map(Pane::program)
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub(crate) fn spotlight(&self) -> &Entity<Spotlight> {
        &self.spotlight
    }

    pub(crate) fn spotlight_view(&self) -> &Entity<super::SpotlightView> {
        &self.spotlight_view
    }

    pub(crate) fn show_spotlight(&mut self, over: Option<WindowKey>, cx: &mut Context<Self>) {
        self.show_spotlight_in(over, SpotlightMode::Search, cx);
    }

    /// Spotlight with `text` in it, as if it had been typed there.
    pub(crate) fn search_for(&mut self, over: WindowKey, text: String, cx: &mut Context<Self>) {
        self.show_spotlight(Some(over), cx);
        self.spotlight
            .update(cx, |spotlight, cx| spotlight.set_query(text, cx));
    }

    /// ⌘E: a call for the view over every screen, where the network has one that hears it, else
    /// Spotlight in Ask. Spotlight open already goes to Ask, with what was typed in it.
    pub(crate) fn asks(&mut self, over: Option<WindowKey>, cx: &mut Context<Self>) {
        let spotlight = self.spotlight.clone();
        if self.shown_spotlight_for(over, cx).is_some() {
            return spotlight.update(cx, |spotlight, cx| {
                spotlight.set_mode(SpotlightMode::Ask, cx)
            });
        }
        match self.hears_calls_over(over, cx) {
            Some((key, slot)) => {
                if over != Some(key) {
                    self.raise(key, cx);
                }
                slot.update(cx, |slot, cx| slot.called(cx));
            }
            None => self.show_spotlight_in(over, SpotlightMode::Ask, cx),
        }
    }

    /// The console that has a view over every screen which hears the person call: the one asked from,
    /// else the one of the same network.
    fn hears_calls_over(
        &self,
        over: Option<WindowKey>,
        cx: &App,
    ) -> Option<(WindowKey, Entity<SeatSlot>)> {
        let asked_from = over.and_then(|key| self.by_window.get(&key));
        let net = asked_from.map_or_else(|| self.home(), |own| &own.net);
        let key = self.console_showing(net)?;
        let own = self.by_window.get(&key)?;
        let seat = self.seat_over_all(own, cx)?;
        let is_shown = own.root.read(cx).get().on_desk & own.overlays.read(cx).get().is_none();
        (is_shown && seat.read(cx).hears_calls()).then(|| (key, own.over_all.clone()))
    }

    fn seat_over_all(&self, own: &WindowEntities, cx: &App) -> Option<Entity<Seat>> {
        let hosted = own.over_all.read(cx).hosted()?;
        own.net.seats.read(cx).seat(hosted.instance)
    }

    fn show_spotlight_in(
        &mut self,
        over: Option<WindowKey>,
        mode: SpotlightMode,
        cx: &mut Context<Self>,
    ) {
        let host = self.spotlight_host(over);
        let shown_elsewhere = self.shown_spotlight(cx) != host;
        if shown_elsewhere & host.is_some() {
            self.close_spotlight(cx);
        }
        let spotlight = self.spotlight.clone();
        spotlight.update(cx, |spotlight, cx| spotlight.opened(mode, cx));
        match host {
            Some(host) => {
                if over != Some(host) {
                    self.raise(host, cx);
                }
                self.by_window[&host]
                    .overlays
                    .update(cx, |overlays, cx| overlays.open(Overlay::Spotlight, cx));
            }
            None => self.show_spotlight_alone(cx),
        }
    }

    fn show_spotlight_alone(&mut self, cx: &mut Context<Self>) {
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
                let host = self.home().clone();
                self.open_at(&host, kind, None, None, cx)
            }
        };
        self.by_window[&key]
            .overlays
            .update(cx, |overlays, cx| overlays.open(Overlay::Spotlight, cx));
    }

    pub(crate) fn toggle_spotlight(&mut self, over: WindowKey, cx: &mut Context<Self>) {
        match self.shown_spotlight_for(Some(over), cx) {
            Some(_) => _ = self.close_spotlight(cx),
            None => self.show_spotlight(Some(over), cx),
        }
    }

    pub(super) fn spotlight_host(&self, over: Option<WindowKey>) -> Option<WindowKey> {
        if self.headless() {
            return None;
        }
        let a_dialog_alone = |key: &WindowKey| {
            (self.own(*key)).is_none_or(|own| matches!(own.kind, WindowKind::Dialog(_)))
        };
        over.filter(|key| !a_dialog_alone(key)).or(self.console())
    }

    fn shown_spotlight(&self, cx: &App) -> Option<WindowKey> {
        self.by_window.iter().find_map(|(key, own)| {
            let shown = *own.overlays.read(cx).get() == Some(Overlay::Spotlight);
            shown.then_some(*key)
        })
    }

    fn shown_spotlight_for(&self, over: Option<WindowKey>, cx: &App) -> Option<WindowKey> {
        let host = self.spotlight_host(over);
        (self.shown_spotlight(cx)).filter(|shown| host.is_none_or(|host| host == *shown))
    }

    fn close_spotlight(&mut self, cx: &mut Context<Self>) -> Option<WindowKey> {
        let shown = self.shown_spotlight(cx)?;
        self.by_window[&shown]
            .overlays
            .update(cx, |overlays, cx| overlays.close(Overlay::Spotlight, cx));
        Some(shown)
    }

    pub(crate) fn lands_on_the_console(&mut self, picked_over: WindowKey, cx: &mut Context<Self>) {
        let open = self.console().filter(|_| !self.headless());
        if let Some(console) = open.filter(|console| *console != picked_over) {
            self.raise(console, cx);
        }
    }

    /// Hands Ask's text to `chain`'s notifier as a question to `agent`, and opens what the question
    /// became; a refusal or a lost answer stays in Spotlight beside the text.
    pub(crate) fn ask(&mut self, chain: String, agent: u64, text: String, cx: &mut Context<Self>) {
        let Some(net) = self.net_of_chain(&chain, cx) else {
            return;
        };
        let spotlight = self.spotlight.clone();
        let kept = spotlight.read(cx).get().key();
        let key = kept.unwrap_or_else(|| format!("{:032x}", rand::random::<u128>()));
        spotlight.update(cx, |spotlight, cx| spotlight.sending(key.clone(), cx));
        let question = SlotQuestion {
            key: key.clone(),
            account: agent,
            text,
        };
        let asked = slot::errands::ask(&chain, question);
        spawn_on_runtime(cx, asked.ended(), move |windows, end, cx| {
            (windows.spotlight.clone())
                .update(cx, |spotlight, cx| spotlight.landed(&key, &end, cx));
            let SlotEnd::Done { link, .. } = end else {
                return;
            };
            (windows.common.prefs.clone())
                .update(cx, |prefs, cx| prefs.note_spotlight(Some(&chain), ASK, cx));
            if let Some(asked_over) = windows.close_spotlight(cx) {
                windows.lands_on_the_console(asked_over, cx);
            }
            windows.open_link(&net, &link, None, cx);
        })
        .detach();
    }

    fn tell_what_is_looked_for(&self, cx: &App) {
        slot::publish_typed(self.looks_for(cx));
    }

    pub(crate) fn looks_for<'a>(&'a self, cx: &'a App) -> &'a str {
        match self.shown_spotlight(cx) {
            Some(_) => self.spotlight.read(cx).get().looks_for(),
            None => "",
        }
    }

    pub(crate) fn bring(&mut self, net: &Net, cx: &mut Context<Self>) {
        if !self.headless() {
            self.switch_console_to(net, OpensIn::ThisWindow, cx);
        }
    }

    pub(crate) fn show_notifications(&mut self, cx: &mut Context<Self>) {
        self.raise_console(cx);
        if let Some(own) = self.console_own() {
            own.overlays.update(cx, |overlays, cx| {
                overlays.open(Overlay::Menu(super::Popover::Notifications), cx)
            });
        }
    }

    pub(crate) fn raise_console(&mut self, cx: &mut Context<Self>) {
        match self.console() {
            Some(key) => self.raise(key, cx),
            None => self.open_console(cx),
        }
        self.leave_one_control_center(cx);
    }

    /// The console where no person asked for it: not while the app waits to be opened.
    fn console_comes_up(&mut self, cx: &mut Context<Self>) {
        if !self.waits_to_be_opened {
            self.raise_console(cx);
        }
    }

    pub(crate) fn waits_to_be_opened(&self) -> bool {
        self.waits_to_be_opened
    }

    /// A person opened the app: what a start brings back by itself comes back now. A front network
    /// that is not at its desk is its caller's to show.
    fn opened_up(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.waits_to_be_opened) {
            return;
        }
        self.launch_front = None;
        cx.emit(OpenedUp);
    }

    /// A person asked for a window of its own: where every program has one, that opens the app.
    fn own_window_asked(&mut self, cx: &mut Context<Self>) {
        if self.headless() & self.waits_to_be_opened {
            self.raise_console(cx);
        }
    }

    fn open_console(&mut self, cx: &mut Context<Self>) {
        self.opened_up(cx);
        let home = self.home().clone();
        let signed_in = signed_in(&home, cx);
        if signed_in {
            self.place_console(&home, cx);
        }
        self.open(WindowKind::Console, None, None, cx);
        if signed_in {
            self.take_up(cx);
        }
    }

    fn bring_console_of(&mut self, net: &Net, cx: &mut Context<Self>) {
        let open_in_front = net == self.home() && self.console().is_some();
        if !open_in_front {
            self.front_console(net, cx);
        }
    }

    fn console_desk(&mut self, net: &Net, cx: &mut Context<Self>) -> Option<Entity<Desk>> {
        self.bring_console_of(net, cx);
        self.desk_of(net)
    }

    /// The cards follow the consent queue (`runtime::consent`): a view's op waits on the person, and
    /// its card stands where the person pressed for it, in the window that seats the view
    /// ([`Self::consent_window`]), whichever is in front, and waits while that window shows another
    /// network. Each window shows the oldest ask of those that stand in it; one withdrawn (its
    /// request gone), its card closes and the next opens as a new card (`Overlays::follow_consent`), and one whose view moved to another
    /// window goes there unanswered. An ask with nowhere to stand is refused at once. It opens over
    /// the desk or a link card, which keeps its seat and comes back when the question goes. Other
    /// dialogs, in particular Add a device with Approve in the same spot, must close first. The ask
    /// raises no window: a view takes no keys from another by asking.
    pub(crate) fn sync_consent(&mut self, cx: &mut Context<Self>) {
        use crate::runtime::consent;
        let askers = consent::askers();
        let seatings = self.seatings();
        let mut cards = BTreeMap::new();
        for asker in &askers {
            let seats_it = |seating: &&Seating| {
                (asker.view).is_some_and(|view| seating.seats_the_view(view, cx))
            };
            let seated = seatings.iter().find(seats_it);
            if seated.is_some_and(|seating| seating.covered) {
                continue;
            }
            match self.consent_window(asker.ask, seated.map(|seating| seating.key), cx) {
                Some(key) => _ = cards.entry(key).or_insert(asker.ask),
                None => _ = consent::answer(asker.ask, false),
            }
        }
        let windows: Vec<(WindowKey, Entity<Overlays>)> = (self.by_window.iter())
            .map(|(key, own)| (*key, own.overlays.clone()))
            .collect();
        for (key, overlays) in windows {
            let card = cards.get(&key).copied();
            let leaves = overlays.read(cx).asking().filter(|ask| card != Some(*ask));
            let still_waits = leaves.is_some_and(|ask| askers.iter().any(|it| it.ask == ask));
            if still_waits {
                self.moved_out.insert(key);
            }
            overlays.update(cx, |overlays, cx| overlays.follow_consent(card, cx));
        }
    }

    /// The OS window `key` off the screen: `closed` follows, from the
    /// platform's word that it went, or a step later for one still opening,
    /// which then never shows.
    fn remove(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        if self.opening.remove(&key).is_some() {
            let this = cx.entity();
            cx.defer(move |cx| this.update(cx, |this, cx| this.closed(key, cx)));
            return;
        }
        self.leaving.insert(key);
        self.keeps_its_picture(key, cx);
        self.let_leaving_go(cx);
    }

    fn keeps_its_picture(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let handle = self.handles.get(&key).copied();
        let Some(handle) = handle.filter(|_| !self.opening.is_empty()) else {
            return;
        };
        let windows = cx.weak_entity();
        cx.defer(move |cx| {
            let picture = handle.update(cx, |_, window, _| window.hold_picture());
            let _ = windows.update(cx, |windows, _| {
                let still_opens = !windows.opening.is_empty();
                let picture = picture.ok().filter(|_| still_opens);
                let kept = picture.map(|picture| (handle, picture));
                windows.kept_pictures.extend(kept);
            });
        });
    }

    /// The windows on their way out go, unless one is still opening.
    fn let_leaving_go(&mut self, cx: &mut Context<Self>) {
        if !self.opening.is_empty() {
            return;
        }
        for (handle, picture) in std::mem::take(&mut self.kept_pictures) {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    drop(picture);
                    window.bounds_changed(cx);
                });
            });
        }
        for key in std::mem::take(&mut self.leaving) {
            if let Some(handle) = self.handles.get(&key) {
                remove(*handle, cx);
            }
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
            let over_card = matches!(
                (own.kind, open),
                (WindowKind::Dialog(Overlay::Card(_)), Overlay::Consent(_))
            );
            (over_card || own.kind == WindowKind::Dialog(open.sort())).then_some(open)
        });
        match left {
            Some(Overlay::Consent(asked)) => {
                crate::runtime::consent::answer(asked, false);
            }
            Some(Overlay::Approve) => {
                if let Some(net) = &net {
                    (net.account).update(cx, |account, cx| account.approve_closed(cx));
                }
            }
            _ => {}
        }
        self.opening.remove(&key);
        self.leaving.remove(&key);
        self.handles.remove(&key);
        self.known_as_the_console.take_if(|named| *named == key);
        let the_last_of_settings = self.settings_windows() == [key];
        self.by_window.remove(&key);
        self.tell_what_is_looked_for(cx);
        if the_last_of_settings {
            self.settings.update(cx, |overlays, cx| {
                overlays.close(Overlay::Settings(SettingsPage::default()), cx)
            });
        }
        self.followed.remove(&key);
        self.covered.retain(|covered| covered.seating.key != key);
        self.on_top.remove(&key);
        self.pending_on_top.remove(&key);
        self.pending_swap.remove(&key);
        self.floats.remove(&key);
        self.placed.remove(&key);
        self.moved_out.remove(&key);
        self.watched.remove(&key);
        self.hidden.remove(&key);
        let stays = net
            .as_ref()
            .is_some_and(|net| self.has_a_control_center(net, cx));
        self.consoles.closed(key, stays);
        let front_is_gone = self.console().is_none() && !self.has_a_control_center(self.home(), cx);
        let next = self.consoles.next_behind().cloned();
        if let Some(next) = next.filter(|_| front_is_gone) {
            self.consoles.bring(&next, self.form_of(&next, cx), false);
            self.fronted(&next, cx);
        }
        if self.front == Some(key) {
            self.front = None;
            self.shown_in_front = None;
        }
        self.popped_moved(cx);
        self.sync_menu(cx);
        self.sync_consent(cx);
        if let Some(net) = net {
            self.keep_of(&net, cx);
        }
        self.let_leaving_go(cx);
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
                let shown = panes.filter(|(_, pane)| pane.holds(program, item));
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
            .is_some_and(|pane| pane.is_view())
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
        let crossing = own.desk.update(cx, |desk, cx| desk.take_out(index, cx))?;
        let content = crossing.pane.content;
        let min = min.or_else(|| Some(windows::popout_size(&net.network, content.program())));
        let kind = WindowKind::View(content);
        let key = self.open_at(&net, kind, at.map(Placement::windowed), min, cx);
        self.by_window[&key]
            .desk
            .update(cx, |desk, cx| desk.take_in(crossing, Lands::InFront, cx));
        self.keeps_its_picture(from, cx);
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
            Some((*key, index, layout.panes[index].program()?))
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
    /// in this run, else halfway down that display's right edge
    /// (`windows::down_the_right`). Floating already, Keep on Top alone follows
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
        let zoom = ducktape_host::session::window_zoom(cx);
        let room = display.size.map(|side| side / zoom);
        let room = size(room.width, room.height - px(layers::TITLE));
        let body = size(body.width.min(room.width), body.height.min(room.height));
        let min = size(min.width.min(body.width), min.height.min(body.height));
        let window = |body: Size<Pixels>| {
            let whole = size(body.width, body.height + px(layers::TITLE));
            whole.map(|side| side * zoom)
        };
        let at = self.left.get(program).copied();
        let at = at.or_else(|| Some(windows::down_the_right(window(body), display)));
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
    /// its float's pane back on the desk (`goes_back`). Nothing while it does
    /// not float.
    pub(crate) fn unfloat(&mut self, instance: u64, cx: &mut Context<Self>) {
        let Some((key, _, _)) = self.pane_of(instance, cx) else {
            return;
        };
        self.unfloat_window(key, Lands::InFront, cx);
    }

    pub(crate) fn done(&mut self, instance: u64, cx: &mut Context<Self>) {
        let Some((key, index, _)) = self.pane_of(instance, cx) else {
            return;
        };
        let layout = self.by_window[&key].desk.read(cx).get();
        if layout.panes[index].window_link.is_some() {
            self.close_pane(key, index, cx);
        } else {
            self.unfloat_window(key, Lands::Behind, cx);
        }
    }

    fn unfloat_window(&mut self, key: WindowKey, lands: Lands, cx: &mut Context<Self>) {
        match (self.floats.contains_key(&key), self.across(key, cx)) {
            (true, true) => self.stays_out(key, cx),
            (true, false) => _ = self.goes_back(key, lands, cx),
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
        if self.across(key, cx) {
            self.stays_out(key, cx);
            return false;
        }
        self.send_home(key, Lands::InFront, cx);
        true
    }

    fn across(&self, key: WindowKey, cx: &App) -> bool {
        let net = self.net_of(key);
        let goes_to_no_desk = (net.as_ref()).is_some_and(|net| self.has_a_control_center(net, cx));
        let its_console = net.and_then(|net| self.console_showing(&net));
        !goes_to_no_desk && its_console.is_none() && self.console().is_some()
    }

    fn stays_out(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let floated = self
            .floats
            .remove(&key)
            .map(|floated| (floated.program, floated.instance));
        let net = self.net_of(key).unwrap_or_else(|| self.home().clone());
        let extent = windows::popout_extent(&net.network, floated.map(|(program, _)| program));
        if self.on_top.contains(&key) {
            self.set_on_top(key, false, cx);
        }
        if let Some(handle) = self.handles.get(&key).copied() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    let display = window.display(cx).map(|display| display.visible_bounds());
                    let extent = windows::drawn_whole(extent, display, cx);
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

    fn popped_taking(
        &self,
        net: &Net,
        program: &'static str,
        seat: layout::Seat<'_>,
        cx: &App,
    ) -> Option<(WindowKey, u64)> {
        (self.by_window.iter())
            .filter(|(key, own)| !self.is_console(**key) && own.net == *net)
            .find_map(|(key, own)| {
                let pane = taking(own.desk.read(cx).get(), program, seat)?;
                Some((*key, pane))
            })
    }

    fn take_pop_out(
        &mut self,
        key: WindowKey,
        program: &'static str,
        seat: layout::Seat<'_>,
        cx: &mut Context<Self>,
    ) {
        if let layout::Seat::Item(_) = seat {
            self.by_window[&key]
                .desk
                .update(cx, |desk, cx| desk.open_for_link(program, seat, cx));
        }
        self.raise(key, cx);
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
        seat: layout::Seat<'_>,
        arrival: Arrival,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let _timed = timed();
        let (desk, net) = self
            .by_window
            .get(&key)
            .map(|own| (own.desk.clone(), own.net.clone()))?;
        let layout = desk.read(cx).get();
        let here = layout.front_pane().is_some_and(|pane| pane.is_empty())
            || taking(layout, program, seat).is_some();
        let away = self.popped_taking(&net, program, seat, cx);
        match away.filter(|(away, _)| !here && *away != key) {
            Some((away, instance)) => {
                self.take_pop_out(away, program, seat, cx);
                Some(instance)
            }
            None => {
                desk.update(cx, |desk, cx| match arrival {
                    Arrival::Front => desk.open(program, seat, cx),
                    Arrival::Link | Arrival::Followed => desk.open_for_link(program, seat, cx),
                });
                // `Layout::open` leaves the pane it opened or found focused
                let layout = desk.read(cx).get();
                let pane = layout.panes.get(layout.focused())?;
                (pane.program() == Some(program)).then_some(pane.instance)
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

    /// A person puts pop-out `key`'s pane back onto the console's desk ([`Self::goes_back`]) and sees it
    /// there: the console comes to the front, whatever window was next.
    pub(crate) fn pop_in(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let _timed = timed();
        if let Some(console) = self.goes_back(key, Lands::InFront, cx) {
            self.raise(console, cx);
        }
    }

    /// Window `key` goes, its pane back onto the desk of the console answered.
    fn goes_back(
        &mut self,
        key: WindowKey,
        lands: Lands,
        cx: &mut Context<Self>,
    ) -> Option<WindowKey> {
        if self.across(key, cx) {
            let network = self
                .by_window
                .get(&key)
                .map(|own| own.net.session.read(cx).get().network.clone())
                .unwrap_or_default();
            let said = phrase!(this_window_is_on_network, network);
            self.refused(said, cx);
            return None;
        }
        let console = self.send_home(key, lands, cx)?;
        self.remove(key, cx);
        Some(console)
    }

    /// Pop-out `key`'s pane onto the desk of the console answered; none where there is
    /// no console to go back to (or `key` is it), or its pane stands in a window of its own alone.
    fn send_home(
        &mut self,
        key: WindowKey,
        lands: Lands,
        cx: &mut Context<Self>,
    ) -> Option<WindowKey> {
        let net = self.by_window.get(&key).map(|own| own.net.clone());
        let console = net
            .filter(|net| !self.has_a_control_center(net, cx))
            .and_then(|net| self.console_showing(&net));
        let home = console.filter(|console| *console != key)?;
        let (own, console) = (self.by_window.get(&key)?, self.by_window.get(&home)?);
        let stays_out = |pane: &Pane| !pane.pops_in();
        if (own.desk.read(cx).get().panes.first()).is_some_and(stays_out) {
            return None;
        }
        if let Some(crossing) = own.desk.update(cx, |desk, cx| desk.take_out(0, cx)) {
            (console.desk).update(cx, |desk, cx| desk.take_in(crossing, lands, cx));
        }
        Some(home)
    }

    // ---------- the console's desk ----------

    /// Show a program on the desk (Spotlight, a menu), as the bar's click
    /// does: into an empty focused window, else the window it is in, else
    /// one of its own.
    pub(crate) fn select_view(&mut self, program: &'static str, on: &Net, cx: &mut Context<Self>) {
        let _timed = timed();
        self.open_seat(program, (None, None), None, on, cx);
    }

    /// What a person opens from Settings, seen as Settings goes from over it.
    pub(crate) fn open_place(
        &mut self,
        program: &'static str,
        route: Option<&str>,
        on: &Net,
        cx: &mut Context<Self>,
    ) {
        let shows_it = !self.headless() & (on == self.home());
        if let Some(console) = self.console().filter(|_| shows_it) {
            self.raise(console, cx);
            self.close_settings_lying_over(console, cx);
        }
        self.seat_page(on, program, route.map(str::to_owned), cx);
    }

    fn close_settings_lying_over(&self, console: WindowKey, cx: &mut Context<Self>) {
        if let Some(own) = self.by_window.get(&console) {
            own.overlays.update(cx, |overlays, cx| {
                overlays.close(Overlay::Settings(SettingsPage::default()), cx)
            });
        }
    }

    pub(crate) fn open_another(
        &mut self,
        content: impl Into<Content>,
        on: &Net,
        at: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        match content.into() {
            Content::Settings => _ = self.settings_seat(on, None, None, true, at, cx),
            content => self.own_window_seat(on, content, None, true, at, cx),
        }
    }

    fn own_window_seat(
        &mut self,
        on: &Net,
        content: Content,
        route: Option<String>,
        another: bool,
        at: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) {
        self.own_window_asked(cx);
        let held = self
            .by_window
            .iter()
            .filter(|(key, own)| !self.is_console(**key) && own.net == *on)
            .find_map(|(key, own)| {
                let layout = own.desk.read(cx).get();
                let pane = layout.panes.iter().find(|pane| pane.content == content)?;
                Some((*key, pane.instance))
            })
            .filter(|_| !another);
        let instance = match held {
            Some((key, instance)) => {
                self.raise(key, cx);
                instance
            }
            None => {
                let arrival = Arrival::handed(route.is_some());
                self.window_for_pane(on, Pane::new(content), arrival, at, cx)
            }
        };
        if let Some((program, route)) = content.program().zip(route) {
            self.send_pane_to(on, (program, instance), route, cx);
        }
    }

    fn window_for_pane(
        &mut self,
        on: &Net,
        pane: Pane,
        arrival: Arrival,
        at: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let kind = WindowKind::View(pane.content);
        let key = self.open_at(on, kind, at.map(Placement::windowed), None, cx);
        let instance = pane.instance;
        self.by_window[&key]
            .desk
            .update(cx, |desk, cx| desk.popin(pane, arrival, cx));
        instance
    }

    /// Help on the desk: into the focused window if it is empty, else
    /// where it already is, else a window of its own. (Whether it greets a
    /// new account is `Account.welcome`.)
    pub(crate) fn open_help(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.has_a_control_center(self.home(), cx) {
            let net = self.net_showing(Content::Help, cx);
            return self.own_window_seat(&net, Content::Help, None, false, None, cx);
        }
        let home = self.home().clone();
        if let Some(desk) = self.console_desk(&home, cx) {
            desk.update(cx, |desk, cx| {
                desk.open(Content::Help, layout::Seat::Any, cx)
            });
        }
    }

    pub(crate) fn open_menu_card(
        &mut self,
        key: WindowKey,
        on: &Net,
        program: &'static str,
        route: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        if !on.rail.read(cx).placed().opens_as_card(program, route) {
            return false;
        }
        let live = self.pane_in_a_live_room(on, program, cx);
        match live.zip(route) {
            Some((pane, route)) => self.raise_pane(on, program, pane, route.to_owned(), cx),
            None => self.open_card(key, on, program, route.map(str::to_owned), cx),
        }
        true
    }

    fn open_card(
        &mut self,
        key: WindowKey,
        on: &Net,
        program: &'static str,
        route: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(own) = self.by_window.get(&key).filter(|own| own.net == *on) else {
            return;
        };
        if own.overlays.read(cx).waits_on_a_yes() {
            return;
        }
        let target = match self.holds_a_card(key, on, cx) {
            true => key,
            false => self.dialog_on(on, Overlay::Card(0), cx),
        };
        self.above_float(key, target, cx);
        let instance = self.by_window[&target]
            .overlays
            .update(cx, |it, cx| it.open_card(program, cx));
        if let Some((instance, route)) = instance.zip(route) {
            self.send_pane_to(on, (program, instance), route, cx);
        }
    }

    pub(crate) fn close_card(&self, instance: u64, cx: &mut App) -> bool {
        let card = Overlay::Card(instance);
        let owner = self
            .by_window
            .values()
            .find(|own| *own.overlays.read(cx).get() == Some(card));
        let Some(owner) = owner else {
            return false;
        };
        owner.overlays.update(cx, |it, cx| it.close(card, cx));
        true
    }

    fn card_source(&self, on: &Net, instance: u64, cx: &App) -> Option<WindowKey> {
        self.seatings()
            .into_iter()
            .find(|s| s.net == *on && !s.covered && s.seats_the_view(instance, cx))
            .map(|s| s.key)
    }

    pub(crate) fn open_link_card(
        &mut self,
        on: &Net,
        instance: u64,
        link: &str,
        cx: &mut Context<Self>,
    ) {
        self.open_link_into(on, link, Opens::Card(instance), cx);
    }

    pub(crate) fn open_view(
        &mut self,
        on: &Net,
        program: &'static str,
        route: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        self.seat_page(on, program, route.map(str::to_owned), cx);
    }

    pub(crate) fn open_memory(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.form_of(self.home(), cx) != Form::Desk {
            let net = self.net_showing(Content::Memory, cx);
            return self.own_window_seat(&net, Content::Memory, None, false, None, cx);
        }
        self.raise_console(cx);
        let home = self.home().clone();
        if let Some(desk) = self.console_desk(&home, cx) {
            desk.update(cx, |desk, cx| {
                desk.open(Content::Memory, layout::Seat::Any, cx)
            });
        }
        if let Some(console) = self.console() {
            self.close_settings_lying_over(console, cx);
        }
    }

    /// The halo log in a window of its own, the one it already has if any.
    pub(crate) fn open_halo_log(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        let net = self.net_showing(Content::HaloLog, cx);
        self.own_window_seat(&net, Content::HaloLog, None, false, None, cx);
    }

    /// Help asked for (⌘/, a menu): it greets a new account only until
    /// then (`Account.welcome`).
    pub(crate) fn help_asked(&mut self, cx: &mut Context<Self>) {
        self.home()
            .account
            .update(cx, |account, cx| account.help_asked(cx));
        self.open_help(cx);
    }

    pub(crate) fn open_link(
        &mut self,
        on: &Net,
        link: &str,
        from: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        self.open_link_into(on, link, Opens::Desk(from), cx);
    }

    pub(crate) fn open_link_from(
        &mut self,
        on: &Net,
        link: &str,
        from: Option<(&'static str, u64)>,
        origin: u64,
        cx: &mut Context<Self>,
    ) {
        self.open_link_into(on, link, Opens::Tagged(from, origin), cx);
    }

    /// `link` where it was let go over the desk of the window `key`.
    pub(crate) fn open_link_at(
        &mut self,
        on: &Net,
        link: &str,
        landing: layout::Landing,
        key: WindowKey,
        cx: &mut Context<Self>,
    ) {
        self.open_link_into(on, link, Opens::At(landing, key), cx);
    }

    /// How narrow the pane may be that `link` opens in, let go over the desk of the window `key`; none where
    /// it opens in no pane, so a person cannot carry it.
    pub(crate) fn opens_in_a_pane(&self, key: WindowKey, link: &str, cx: &App) -> Option<f32> {
        let on = &self.by_window.get(&key).filter(|_| !self.headless())?.net;
        let here = &on.session.read(cx).get().chain;
        match on.rail.read(cx).opening(link, here, cx) {
            Opening::Seat { program, .. } => Some(layout::least_width(&on.network, program)),
            Opening::Waiting => Some(layout::MIN_WIDTH),
            _ => None,
        }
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
        on: &Net,
        link: &str,
        from: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        let web = matches!(on.rail.read(cx).parse_link(link), Link::Web(_));
        let opens = match web {
            true => Opens::Desk(from),
            false => Opens::Window(from.map(|(_, instance)| instance)),
        };
        self.open_link_into(on, link, opens, cx);
    }

    pub(crate) fn open_link_pane(
        &mut self,
        on: &Net,
        link: &str,
        from: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        self.open_link_into(on, link, Opens::Pane(from), cx);
    }

    /// `link` to the right of what the person reads in the window `from` is seen in, or in a window of its
    /// own where that one has no desk to split.
    pub(crate) fn open_link_aside(
        &mut self,
        on: &Net,
        link: &str,
        from: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        let seen_in = from.and_then(|(_, instance)| self.window_of(instance, cx));
        let has_a_desk = !self.headless() & seen_in.is_none_or(|key| self.is_console(key));
        let opens = match has_a_desk {
            true => Opens::Aside(from),
            false => Opens::Window(from.map(|(_, instance)| instance)),
        };
        self.open_link_into(on, link, opens, cx);
    }

    /// The window the view `instance` is seen in: in a pane, as its sidebar or under its bell.
    fn window_of(&self, instance: u64, cx: &App) -> Option<WindowKey> {
        self.by_window.iter().find_map(|(key, own)| {
            let is_in_a_pane = own.desk.read(cx).get().index_of(instance).is_some();
            let mut hosted = [&own.sidebar, &own.bell]
                .into_iter()
                .filter_map(|slot| slot.read(cx).hosted());
            let is_seen = is_in_a_pane || hosted.any(|hosted| hosted.instance == instance);
            is_seen.then_some(*key)
        })
    }

    pub(crate) fn started(
        &mut self,
        connect: Option<String>,
        launch: crate::shell::Launch,
        cx: &mut Context<Self>,
    ) {
        let in_front = self.nets.read(cx).in_front();
        let in_front = in_front.filter(|_| !asks_for_a_network(&launch.args));
        let named = connect.is_some();
        let front = match &connect {
            Some(node) => self.chain_of_node(node, cx),
            None => in_front.as_ref().map(|(chain, _)| chain.clone()),
        };
        let connect = connect.or_else(|| in_front.map(|(_, node)| node));
        self.launch_front = front.clone().filter(|_| !named);
        self.waits_to_be_opened = launch.at_login();
        let home = self.home().clone();
        (self.nets).update(cx, |nets, cx| nets.start(&home, connect, front, cx));
        self.starting = launch.activation;
        self.activate_starting(cx);
        self.open_node_of(&launch.args, cx);
        self.hold_links(launch.args, cx);
    }

    /// A launch's `--node <url>`: that node's network in its own console.
    fn open_node_of(&mut self, args: &[String], cx: &mut Context<Self>) {
        let at = args.iter().position(|arg| arg == "--node");
        if let Some(node) = at.and_then(|at| args.get(at + 1)) {
            self.open_apart(node.clone(), cx);
        }
    }

    fn activate_starting(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self
            .console()
            .and_then(|key| self.handles.get(&key).copied())
        else {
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
        let (now, held): (Vec<_>, Vec<_>) =
            addresses.partition(|address| *address == Address::Connect);
        self.held_addresses.extend(held);
        let links = args.into_iter().filter(|arg| a_link(arg));
        let (invites, links): (Vec<_>, Vec<_>) =
            links.partition(|link| ducktape_host::backend::opens_a_network(link));
        for address in now {
            self.open_address(address, cx);
        }
        for invite in invites {
            self.join_by(invite, cx);
        }
        let home = self.home().clone();
        for link in links {
            let here = home.session.read(cx).get().chain.clone();
            let opens_its_network = match home.rail.read(cx).opening(&link, &here, cx) {
                Opening::Elsewhere { chain, .. } => self.opens_first(&chain, &link, cx),
                _ => false,
            };
            if !opens_its_network {
                self.hold(
                    HeldLink {
                        on: None,
                        link,
                        opens: Opens::Desk(None),
                    },
                    cx,
                );
            }
        }
        let nothing_asked = self.held.is_empty() & self.held_addresses.is_empty();
        if self.waits_to_be_opened & !nothing_asked {
            self.raise_console(cx);
        }
        self.open_held(cx);
    }

    fn join_by(&mut self, access: String, cx: &mut Context<Self>) {
        (self.common.prefs).update(cx, |prefs, cx| prefs.pass_intro(cx));
        self.add(cx);
        let session = self.home().session.clone();
        session.update(cx, |session, cx| session.set_endpoint(access, cx));
        self.connect_typed(&session, cx);
    }

    /// Whether the network `chain`, of which this computer keeps no node, is being opened by its own link, `link` once
    /// the person is in.
    fn opens_first(
        &mut self,
        chain: &ducklink::ChainId,
        link: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_held = self.net_of_chain(&chain.to_string(), cx).is_some();
        let first = self.common.known.read(cx).get().opens_first(chain);
        let Some(first) = first.filter(|_| !is_held) else {
            return false;
        };
        self.join_by(first.link, cx);
        self.behind = Some(Behind {
            on: self.home().clone(),
            chain: chain.clone(),
            link: link.to_owned(),
        });
        true
    }

    fn open_behind(&mut self, cx: &mut Context<Self>) {
        let Some(behind) = self.behind.take_if(|behind| ready(&behind.on, cx)) else {
            return;
        };
        let landed = behind.on.session.read(cx).get().chain.clone();
        if landed == behind.chain.to_string() {
            self.open_link_into(&behind.on, &behind.link, Opens::Desk(None), cx);
        }
    }

    fn nothing_behind(&mut self, net: &Net) {
        self.behind.take_if(|behind| behind.on == *net);
    }

    fn open_held(&mut self, cx: &mut Context<Self>) {
        self.open_behind(cx);
        let nothing_held = self.held.is_empty() & self.held_addresses.is_empty();
        if nothing_held {
            return;
        }
        let home = self.home().clone();
        let (now, later): (Vec<_>, Vec<_>) = (std::mem::take(&mut self.held).into_iter())
            .partition(|held| ready(held.on.as_ref().unwrap_or(&home), cx));
        self.held = later;
        for held in now {
            let on = held.on.as_ref().unwrap_or(&home);
            let left = match held.opens {
                Opens::Card(from) => self.card_source(on, from, cx).is_none(),
                _ => false,
            };
            if left {
                continue;
            }
            self.open_link_into(on, &held.link, held.opens, cx);
        }
        if !ready(&home, cx) {
            return;
        }
        for address in std::mem::take(&mut self.held_addresses) {
            self.open_address(address, cx);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn launched(&mut self, launch: crate::shell::Launch, cx: &mut Context<Self>) {
        let open_before = self.programs_windows();
        let linked = launch
            .args
            .iter()
            .any(|arg| a_link(arg) | (arg == "--node"));
        let opens_nothing = !linked && launch.notice.is_none();
        match opens_nothing {
            true => self.console_forward(launch.activation.clone(), cx),
            false => self.come_forward(None, launch.activation.clone(), cx),
        }
        let brought_windows_back = self.programs_windows() > open_before;
        let shows_spotlight =
            self.has_a_control_center(self.home(), cx) && opens_nothing && !brought_windows_back;
        if shows_spotlight {
            self.show_spotlight(None, cx);
        }
        if let Some(notice) = launch.notice {
            let took = self.open_notice_row(notice, cx);
            if let Some(key) = took {
                self.activate(key, launch.activation, cx);
            }
        }
        self.open_node_of(&launch.args, cx);
        self.hold_links(launch.args, cx);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn programs_windows(&self) -> usize {
        let open = self.by_window.keys();
        open.filter(|key| !self.is_console(**key)).count()
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn open_notice_row(
        &mut self,
        notice: crate::shell::NoticeRow,
        cx: &mut Context<Self>,
    ) -> Option<WindowKey> {
        let Some(net) = self.net_of_chain(&notice.chain, cx) else {
            tracing::info!(target: "ducktape::app", chain = notice.chain, "a launch's notice is of no network held here");
            return None;
        };
        let entry = net
            .notifications
            .update(cx, |notifications, cx| notifications.open(notice.row, cx));
        let opened =
            entry.and_then(|entry| crate::runtime::notify::row_opens(notice.chain, entry, None));
        self.open_opened(opened?, cx)
    }

    fn come_forward(
        &mut self,
        beside: Option<WindowKey>,
        token: Option<String>,
        cx: &mut Context<Self>,
    ) {
        match beside {
            Some(key) => {
                app_in_front(cx);
                self.activate(key, token, cx);
            }
            None if self.has_a_control_center(self.home(), cx) => {
                app_in_front(cx);
                self.own_window_asked(cx);
            }
            None => self.console_forward(token, cx),
        }
    }

    fn console_forward(&mut self, token: Option<String>, cx: &mut Context<Self>) {
        app_in_front(cx);
        self.raise_console(cx);
        if let Some(key) = self.console() {
            self.activate(key, token, cx);
        }
    }

    fn activate(&self, key: WindowKey, token: Option<String>, cx: &mut Context<Self>) {
        let Some(handle) = self.handles.get(&key).copied() else {
            return;
        };
        cx.defer(move |cx| {
            let told = handle.update(cx, |_, window, _| windows::activate(window, token.as_deref()));
            if let Ok(Err(error)) = told {
                tracing::warn!(target: "ducktape::app", reason = "activate_failed", %error, "the window was not brought to the front");
            }
        });
    }

    fn open_link_into(&mut self, on: &Net, link: &str, opens: Opens, cx: &mut Context<Self>) {
        let _timed = timed();
        let here = on.session.read(cx).get().chain.clone();
        match on.rail.read(cx).opening(link, &here, cx) {
            Opening::Seat {
                program,
                route,
                notice,
            } => {
                self.seat_opens(on, program, route, opens, cx);
                if let Some(said) = notice {
                    self.refused(said, cx);
                }
            }
            Opening::Elsewhere { program, chain } => {
                if !self.open_elsewhere(on, &program, &chain, link, opens, cx) {
                    return;
                }
            }
            Opening::Invite => self.join_by(link.to_owned(), cx),
            Opening::Browser(url) => ducktape_host::contract::open_web_page(&url, cx),
            Opening::Nothing(said) => return self.refused(said, cx),
            Opening::Waiting => {
                return self.hold(
                    HeldLink {
                        on: Some(on.clone()),
                        link: link.to_owned(),
                        opens,
                    },
                    cx,
                );
            }
        }
        if let Some(instance) = opens.source() {
            self.close_card(instance, cx);
        }
    }

    fn open_elsewhere(
        &mut self,
        on: &Net,
        program: &str,
        chain: &ducklink::ChainId,
        link: &str,
        opens: Opens,
        cx: &mut Context<Self>,
    ) -> bool {
        let there = chain.to_string();
        if self.net_of_chain(&there, cx).is_some() {
            self.open_in(Some(there), link, Some(OpensIn::NewWindow), cx);
            return true;
        }
        if self.visit_as_guest(on, link, &there, cx) {
            return true;
        }
        if self.opens_first(chain, link, cx) {
            return true;
        }
        let label = &chain.label;
        if !on.rail.read(cx).lists(program) {
            self.refused(phrase!(that_link_is_to_label, label), cx);
            return false;
        }
        let name = crate::shell::screens::program_name(on.rail.read(cx).rows(), program);
        self.seat_opens(on, crate::runtime::intern(program), None, opens, cx);
        self.refused(phrase!(that_link_is_to_label_not, label, name), cx);
        true
    }

    fn visit_as_guest(
        &mut self,
        by: &Net,
        link: &str,
        there: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let networks = &self.common.known.read(cx).get().networks;
        let known = ducktape_host::session::known_networks(networks)
            .into_iter()
            .find(|network| network.chain().as_deref() == Some(there))
            .and_then(|network| Some((network.node().to_owned(), network.genesis?)));
        let account = by.account.read(cx).get().account.clone().flatten();
        let home = by.network.reached_client();
        let seen = (known.is_some(), account.is_some(), home.is_some());
        let (Some((node, to)), Some((account, name)), Some(home)) = (known, account, home) else {
            tracing::info!(target: "ducktape::app", there, ?seen, "not visited as a guest (its node known, an account in hand, home reached)");
            return false;
        };
        tracing::info!(target: "ducktape::app", there, %node, "visiting as a guest");
        let (by, link) = (by.clone(), link.to_owned());
        let work = crate::runtime::visit(home, to, account);
        let asked: Task<()> = spawn_on_runtime(cx, work, move |this, visited, cx| match visited {
            Ok(guest) => this.enter_as_guest(guest, &by, node, name, link, cx),
            Err(said) => {
                this.try_nothing(cx);
                this.refused(said, cx)
            }
        });
        self.consoles.trying = Some(Trying::Asking { _asked: asked });
        cx.notify();
        true
    }

    pub(super) fn enter_as_guest(
        &mut self,
        guest: crate::runtime::Guest,
        by: &Net,
        node: String,
        name: String,
        link: String,
        cx: &mut Context<Self>,
    ) {
        let home = guest.home_seat.network().to_owned();
        let ducktape_host::backend::KeySeat::Open(signer) = guest.home_seat.key_seat() else {
            self.try_nothing(cx);
            return self.refused(sign_in_first(&home), cx);
        };
        let visit = ducktape_host::session::Visit {
            link: guest.peer,
            account: guest.account,
            label: format!("{name}@{home}"),
            signer,
            home_seat: guest.home_seat.clone(),
        };
        let net = (self.nets).update(cx, |nets, cx| nets.visit(guest, visit, cx));
        self.hear(&net, cx);
        self.consoles.trying = Some(Trying::Reaching {
            net: Box::new(net.clone()),
            by: Box::new(by.clone()),
            link: Some(link),
        });
        cx.notify();
        net.session.update(cx, |session, cx| {
            session.switch(node, cx);
            session.waits_for_its_way(false, cx);
        });
    }

    fn asking_card(&self, instance: u64, cx: &App) -> Option<(&'static str, u64)> {
        self.by_window.values().find_map(|own| {
            let card = own.overlays.read(cx).card()?;
            (card.instance == instance).then_some((card.program, instance))
        })
    }

    /// A notice picked in a list of them, read by now, opened where the press asked.
    pub(crate) fn open_listed(
        &mut self,
        on: &Net,
        instance: u64,
        notice: &Entry,
        place: LinkPlace,
        cx: &mut Context<Self>,
    ) {
        let from = self.asking_card(instance, cx);
        match place {
            LinkPlace::Card if !notice.link.is_empty() => {
                self.open_link_card(on, instance, &notice.link, cx)
            }
            LinkPlace::Beside if !notice.link.is_empty() => {
                self.open_link_pane(on, &notice.link, from, cx)
            }
            _ => {
                let apart = (place == LinkPlace::Window).then_some(OpensIn::NewWindow);
                self.open_notice(on, notice, apart, from, cx);
            }
        }
    }

    /// Something opens from the view `instance`: the bell it is seated under closes. In the control
    /// center, which opens everything in windows of their own, it stays, but for a place of the
    /// app's own (`shows_a_place`).
    pub(crate) fn leave_the_bell(
        &mut self,
        instance: u64,
        shows_a_place: bool,
        cx: &mut Context<Self>,
    ) {
        let under = self.by_window.values().find(|own| {
            let hosted = own.bell.read(cx).hosted();
            hosted.is_some_and(|hosted| hosted.instance == instance)
        });
        let Some(own) = under else {
            return;
        };
        let is_headless = *own.layout.read(cx).get() == layouts::DrawnLayout::Headless;
        let is_the_control_center = is_headless & (own.kind == WindowKind::Console);
        if shows_a_place | !is_the_control_center {
            let bell = Overlay::Menu(super::Popover::Notifications);
            (own.overlays.clone()).update(cx, |overlays, cx| overlays.close(bell, cx));
        }
    }

    /// A notification centre row picked: its link opened, else its view's
    /// seat brought forward, in this window or one of its own; one of the
    /// host's own, what that opens (its update notice, Settings › Updates
    /// or, in a page, the newer page). `opens_in` as a banner's click has it.
    pub(crate) fn open_notice(
        &mut self,
        on: &Net,
        entry: &Entry,
        opens_in: Option<OpensIn>,
        from: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        if entry.host() {
            let opened = crate::runtime::notify::row_opens(String::new(), entry.clone(), opens_in);
            if let Some(opened) = opened {
                self.open_opened(opened, cx);
                if let Some((_, instance)) = from {
                    self.close_card(instance, cx);
                }
            }
            return;
        }
        let listed = on.rail.read(cx).lists(&entry.program);
        let apart = opens_in == Some(OpensIn::NewWindow);
        match (apart, entry.link.is_empty()) {
            (false, false) => return self.open_link(on, &entry.link, from, cx),
            (true, false) => return self.open_link_window(on, &entry.link, from, cx),
            (_, true) if !listed => return,
            (false, true) => self.open_seat(
                crate::runtime::intern(&entry.program),
                (None, None),
                None,
                on,
                cx,
            ),
            (true, true) => {
                self.open_window_seat(on, crate::runtime::intern(&entry.program), None, cx)
            }
        }
        if let Some((_, instance)) = from {
            self.close_card(instance, cx);
        }
    }

    fn make_recovery_key(
        &mut self,
        chain: &str,
        opens_in: Option<OpensIn>,
        cx: &mut Context<Self>,
    ) {
        let home = self.home().clone();
        let net = match home.session.read(cx).get().chain == chain {
            true => Some(home),
            false => (self.nets).update(cx, |nets, cx| nets.known_by_chain(chain, cx)),
        };
        let Some(net) = net else {
            return self.refused(not_kept_here(chain), cx);
        };
        self.show_for_a_notice(&net, opens_in, cx);
        self.front_console(&net, cx);
        let wanted = ducktape_host::session::Account::back_up_once_the_account_is_known;
        net.account.update(cx, wanted);
    }

    pub(crate) fn show_own_page(&mut self, on: &Net, key: &str, cx: &mut Context<Self>) {
        match SettingsPage::of_slug(key) {
            Some(page) => self.open_settings(Some(page), cx),
            None if key == pages::RECOVERY_WORDS.key => self.show_recovery_words(on, cx),
            None if key == pages::APPROVE_HERE => {
                self.front_console(on, cx);
                let shows = ducktape_host::session::Account::approve_here_show;
                on.account.update(cx, shows)
            }
            None => {}
        }
    }

    pub(crate) fn show_recovery_words(&mut self, on: &Net, cx: &mut Context<Self>) {
        let has_no_account = matches!(on.account.read(cx).get().account, Some(None));
        if has_no_account {
            return self.show_account_of(on, cx);
        }
        let chain = on.session.read(cx).get().chain.clone();
        self.make_recovery_key(&chain, None, cx);
    }

    fn copy_node_key(&mut self, network: &str, key: std::path::PathBuf, cx: &mut Context<Self>) {
        let nodes = self.common.local_nodes.clone();
        let copying = nodes.update(cx, |nodes, cx| nodes.copy_key(network, key, cx));
        cx.spawn(async move |this, cx| {
            let copied = copying.await;
            let _ = this.update(cx, |this, cx| match copied {
                Ok(true) => {
                    let saved = phrase!(copy_of_nodes_key_is);
                    let toast = &this.common.toast;
                    toast.update(cx, |toast, cx| toast.done(saved, cx));
                }
                Ok(false) => {}
                Err(why) => this.refused(why, cx),
            });
        })
        .detach();
    }

    /// `route` as a page of `program` the app itself leads to, as a menu's row does. No link named an
    /// item, so it takes the program's pane and its view is asked nothing.
    fn seat_page(
        &mut self,
        on: &Net,
        program: &'static str,
        route: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.open_the_link_that_waits(cx);
        let live = self.pane_in_a_live_room(on, program, cx);
        if let Some((pane, route)) = live.zip(route.clone()) {
            return self.raise_pane(on, program, pane, route, cx);
        }
        let pressed = Pressed {
            opens: Opens::Desk(None),
            row: None,
        };
        _ = self.seat_opens_at(on, program, LinkItem::None, route, pressed, cx);
    }

    fn seat_opens(
        &mut self,
        on: &Net,
        program: &'static str,
        route: Option<String>,
        opens: Opens,
        cx: &mut Context<Self>,
    ) {
        self.open_the_link_that_waits(cx);
        let pane = |&(_, instance): &(&'static str, u64)| self.asking_card(instance, cx).is_none();
        let opens = match opens {
            Opens::Desk(from) => Opens::Desk(from.filter(pane)),
            Opens::Tagged(from, origin) => Opens::Tagged(from.filter(pane), origin),
            Opens::Pane(from) => Opens::Pane(from.filter(pane)),
            Opens::Aside(from) => Opens::Aside(from.filter(pane)),
            other => other,
        };
        let row = self.row_window(&opens, cx);
        let pressed = Pressed { opens, row };
        let live = self.pane_in_a_live_room(on, program, cx);
        if let Some((pane, route)) = live.zip(route.clone()) {
            return self.raise_pane(on, program, pane, route, cx);
        }
        let by_item = match opens {
            Opens::Desk(from) | Opens::Tagged(from, _) => {
                from.is_none_or(|(from, _)| from != program)
            }
            Opens::Window(_) | Opens::Aside(_) | Opens::At(..) | Opens::Pane(_) => true,
            Opens::Card(_) => false,
        };
        let route = match route {
            Some(route) if by_item => route,
            route => {
                _ = self.seat_opens_at(on, program, LinkItem::None, route, pressed, cx);
                return;
            }
        };
        if self.raise_item(on, program, &route, &route, opens, cx) {
            return;
        }
        let asked = self.ask_item_of(on, program, &route, cx);
        let ItemAsk::Asked {
            ask,
            is_answered_next,
        } = asked
        else {
            let takes_its_program = matches!(asked, ItemAsk::NoItems)
                && matches!(opens, Opens::Desk(_) | Opens::Tagged(..))
                && row.is_none();
            let item = match takes_its_program {
                true => LinkItem::None,
                false => LinkItem::Named(route.clone()),
            };
            _ = self.seat_opens_at(on, program, item, Some(route), pressed, cx);
            return;
        };
        let link = LinkAsking {
            ask,
            on: on.clone(),
            program,
            route,
        };
        self.link_that_waits = Some((link, pressed));
        self.moved_while_greeting(cx);
        let waits_for_a_busy_view = row.is_some() && !is_answered_next;
        if waits_for_a_busy_view {
            self.open_the_link_that_waits(cx);
        }
    }

    fn open_the_link_that_waits(&mut self, cx: &mut Context<Self>) {
        let Some((link, pressed)) = self.link_that_waits.take() else {
            return;
        };
        let to = Some(link.route.clone());
        let opened = self.seat_opens_at(&link.on, link.program, LinkItem::Pending, to, pressed, cx);
        let ahead = opened.map(|pane| OpenedAhead { link, pane });
        self.opened_ahead.extend(ahead);
    }

    pub(crate) fn item_named(&mut self, ask: u64, item: String, cx: &mut Context<Self>) {
        let waited = self.link_that_waits.take_if(|(link, _)| link.ask == ask);
        if let Some((link, pressed)) = waited {
            let (item, route) = (LinkItem::Named(item), Some(link.route));
            _ = self.seat_opens_at(&link.on, link.program, item, route, pressed, cx);
            return;
        }
        let mut opened_ahead = self.opened_ahead.iter();
        if let Some(nth) = opened_ahead.position(|ahead| ahead.link.ask == ask) {
            let ahead = self.opened_ahead.remove(nth);
            self.gives_way_to_the_pane_of(item, ahead, cx);
        }
    }

    fn gives_way_to_the_pane_of(
        &mut self,
        item: String,
        ahead: OpenedAhead,
        cx: &mut Context<Self>,
    ) {
        let OpenedAhead { link, pane: opened } = ahead;
        let LinkAsking {
            on, program, route, ..
        } = link;
        let Some((key, index, _)) = self.pane_of_net(&on, cx, |pane| pane.instance == opened)
        else {
            return;
        };
        let desk = self.by_window[&key].desk.clone();
        let layout = desk.read(cx).get();
        let has_the_keys = layout.focused() == index;
        let is_seen_beside_the_keys = !has_the_keys && !layout.covered(index);
        let has_come =
            (on.seats.read(cx).seat(opened)).is_some_and(|seat| seat.read(cx).has_come());
        let stays = has_come || is_seen_beside_the_keys;
        let shows_it = |pane: &Pane| pane.instance != opened && pane.holds(program, &item);
        let shown = self.pane_of_net(&on, cx, shows_it).filter(|_| !stays);
        let Some((shown_in, at, shows)) = shown else {
            if let Some((opened_for, _)) = self.origins.get_mut(&opened) {
                *opened_for = (!item.is_empty()).then(|| item.clone());
            }
            return desk.update(cx, |desk, cx| desk.names_what_it_opened(opened, item, cx));
        };
        let is_in_front = has_the_keys && self.front == Some(key);
        let comes_up = has_the_keys && (is_in_front || shown_in == key);
        if comes_up {
            let desk = &self.by_window[&shown_in].desk;
            desk.update(cx, |desk, cx| desk.focus_for_link(at, cx));
        }
        let takes_the_front = is_in_front && shown_in != key;
        if takes_the_front {
            self.raise(shown_in, cx);
        }
        self.send_pane_to(&on, (program, shows), route, cx);
        self.close_pane(key, index, cx);
    }

    fn ask_item_of(
        &mut self,
        on: &Net,
        program: &'static str,
        route: &str,
        cx: &mut Context<Self>,
    ) -> ItemAsk {
        let seats = (self.by_window.values())
            .filter(|own| own.net == *on)
            .flat_map(|own| {
                let layout = own.desk.read(cx).get();
                let seats = own.net.seats.read(cx);
                (layout.panes.iter())
                    .filter(|pane| pane.program() == Some(program))
                    .filter_map(|pane| seats.seat(pane.instance))
                    .collect::<Vec<_>>()
            });
        let (busy, free): (Vec<_>, Vec<_>) = seats.partition(|seat| seat.read(cx).in_flight());
        let free = free.into_iter().map(|seat| (seat, true));
        let busy = busy.into_iter().map(|seat| (seat, false));
        let mut answer = ItemAsk::Loading;
        for (seat, is_answered_next) in free.chain(busy) {
            match seat.update(cx, |seat, cx| seat.ask_item(route.to_owned(), cx)) {
                ItemAsked::Asked(ask) => {
                    return ItemAsk::Asked {
                        ask,
                        is_answered_next,
                    };
                }
                ItemAsked::NoAsker => answer = ItemAsk::NoItems,
                ItemAsked::NotReady => {}
            }
        }
        answer
    }

    fn seat_opens_at(
        &mut self,
        on: &Net,
        program: &'static str,
        item: LinkItem,
        route: Option<String>,
        Pressed { opens, row }: Pressed,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let pending = matches!(item, LinkItem::Pending);
        let item = match item {
            LinkItem::Pending => route.clone(),
            LinkItem::Named(item) => (!item.is_empty()).then_some(item),
            LinkItem::None => None,
        };
        let open = item.as_deref().zip(route.as_deref());
        let raised =
            open.is_some_and(|(item, route)| self.raise_item(on, program, item, route, opens, cx));
        let origin = match opens {
            Opens::Tagged(_, origin) => Some(origin),
            _ => None,
        };
        let its_window_is_here = |key: &WindowKey| {
            let own = self.by_window.get(key);
            own.is_some_and(|own| own.net == *on)
        };
        let row = row.filter(|key| route.is_some() && its_window_is_here(key));
        let asks_for_no_place = matches!(opens, Opens::Desk(_) | Opens::Tagged(..));
        let shown = raised || (asks_for_no_place && self.opens_over_all(on, program, &route, cx));
        match (shown, row) {
            (true, _) => None,
            (false, Some(key)) => self.open_row_pane(key, program, item, route, origin, cx),
            (false, None) if pending && asks_for_no_place => {
                self.open_pane_seat(on, (program, item, route), None, cx)
            }
            (false, None) => self.open_as_asked(on, program, (item, route), opens, cx),
        }
    }

    fn row_window(&self, opens: &Opens, cx: &App) -> Option<WindowKey> {
        match opens {
            Opens::Desk(Some((_, instance))) | Opens::Tagged(Some((_, instance)), _) => {
                self.slot_window(*instance, cx)
            }
            _ => None,
        }
    }

    /// `route` opened in the view of `program` that stays over every screen of `on`'s console, brought
    /// forward: false where another view, or none, or one that stopped, stays there.
    fn opens_over_all(
        &mut self,
        on: &Net,
        program: &'static str,
        route: &Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let stays_over_all = on.rail.read(cx).over_all(None) == Some(program);
        let has_screens = !self.headless();
        let Some(route) = route.clone().filter(|_| stays_over_all & has_screens) else {
            return false;
        };
        self.bring_console_of(on, cx);
        let shown = self.console_showing(on);
        let Some((key, own)) = shown.and_then(|key| Some((key, self.by_window.get(&key)?))) else {
            return false;
        };
        let stopped = self.seat_over_all(own, cx).is_some_and(|seat| {
            let standin = seat.read(cx).standin();
            standin.is_some_and(|standin| !standin.loads())
        });
        if stopped {
            return false;
        }
        let slot = own.over_all.clone();
        slot.update(cx, |slot, cx| slot.seat(Some(program), cx));
        let Some(hosted) = slot.read(cx).hosted() else {
            return false;
        };
        self.send_pane_to(on, (program, hosted.instance), route, cx);
        self.raise(key, cx);
        true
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
    ) -> Option<u64> {
        let own = self.by_window.get(&key)?;
        let (desk, net) = (own.desk.clone(), own.net.clone());
        let arrival = Arrival::handed(route.is_some());
        let instance = desk.update(cx, |desk, cx| {
            desk.open_new(program, item.clone(), None, arrival, cx)
        });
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
            self.send_pane_to(&net, (program, instance), route, cx);
        }
        self.raise(key, cx);
        Some(instance)
    }

    fn open_where_let_go(
        &mut self,
        on: &Net,
        key: WindowKey,
        landing: layout::Landing,
        (program, item, route): (&'static str, Option<String>, Option<String>),
        cx: &mut Context<Self>,
    ) {
        let Some(own) = (self.by_window.get(&key)).filter(|own| own.net == *on) else {
            return;
        };
        let desk = own.desk.clone();
        let arrival = Arrival::handed(route.is_some());
        let instance = desk.update(cx, |desk, cx| {
            desk.open_at(program, item, landing, arrival, cx)
        });
        if let Some(route) = route {
            self.send_pane_to(on, (program, instance), route, cx);
        }
        self.raise(key, cx);
    }

    fn raise_item(
        &mut self,
        on: &Net,
        program: &'static str,
        item: &str,
        route: &str,
        opens: Opens,
        cx: &mut Context<Self>,
    ) -> bool {
        if !opens.turns_to_what_is_open() {
            return false;
        }
        let Some(pane) = self.pane_showing(on, program, item, cx) else {
            return false;
        };
        self.raise_pane(on, program, pane, route.to_owned(), cx);
        true
    }

    fn raise_pane(
        &mut self,
        on: &Net,
        program: &'static str,
        (key, index, instance): (WindowKey, usize, u64),
        route: String,
        cx: &mut Context<Self>,
    ) {
        self.by_window[&key]
            .desk
            .update(cx, |desk, cx| desk.focus_for_link(index, cx));
        self.raise(key, cx);
        self.send_pane_to(on, (program, instance), route, cx);
    }

    fn send_pane_to(
        &mut self,
        on: &Net,
        (program, instance): (&'static str, u64),
        route: String,
        cx: &mut Context<Self>,
    ) {
        self.opened_ahead
            .retain(|ahead| ahead.pane != instance || ahead.link.route == route);
        crate::runtime::route_to(&on.network, program, instance, route);
        let seat = on.seats.read(cx).seat(instance);
        let left_at_another_place = seat.filter(|seat| seat.read(cx).is_hidden());
        if let Some(seat) = left_at_another_place {
            seat.update(cx, |seat, cx| seat.goes_elsewhere(Until::ItStandsThere, cx));
        }
    }

    fn pane_in_a_live_room(
        &self,
        on: &Net,
        program: &'static str,
        cx: &App,
    ) -> Option<(WindowKey, usize, u64)> {
        let seats = on.seats.read(cx);
        self.pane_of_net(on, cx, |pane| {
            let seat = seats.seat(pane.instance);
            pane.program() == Some(program)
                && seat.is_some_and(|seat| seat.read(cx).is_itself_in_a_live_room(cx))
        })
    }

    fn pane_of_net(
        &self,
        on: &Net,
        cx: &App,
        is_it: impl Fn(&Pane) -> bool,
    ) -> Option<(WindowKey, usize, u64)> {
        let mut here = self.by_window.iter().filter(|(_, own)| own.net == *on);
        here.find_map(|(key, own)| {
            let layout = own.desk.read(cx).get();
            let index = layout.panes.iter().position(&is_it)?;
            Some((*key, index, layout.panes[index].instance))
        })
    }

    /// The window, place and instance of the pane showing `item` of `on`'s `program`.
    fn pane_showing(
        &self,
        on: &Net,
        program: &'static str,
        item: &str,
        cx: &App,
    ) -> Option<(WindowKey, usize, u64)> {
        self.pane_of_net(on, cx, |pane| pane.holds(program, item))
    }

    fn open_as_asked(
        &mut self,
        on: &Net,
        program: &'static str,
        (item, route): (Option<String>, Option<String>),
        opens: Opens,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        match opens {
            Opens::Desk(from) | Opens::Tagged(from, _) => {
                self.open_seat(program, (item, route), from, on, cx)
            }
            Opens::Card(instance) => {
                if let Some(key) = self.card_source(on, instance, cx) {
                    self.open_card(key, on, program, route, cx);
                }
            }
            Opens::Window(_) => self.open_window_seat(on, program, route, cx),
            Opens::At(landing, key) => {
                self.open_where_let_go(on, key, landing, (program, item, route), cx)
            }
            Opens::Pane(from) => {
                let beside = from.map(|(_, instance)| instance);
                return self.open_pane_seat(on, (program, item, route), beside, cx);
            }
            Opens::Aside(from) => self.open_aside(on, (program, item, route), from, cx),
        }
        None
    }

    fn open_pane_seat(
        &mut self,
        on: &Net,
        (program, item, route): (&'static str, Option<String>, Option<String>),
        beside: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let arrival = Arrival::handed(route.is_some());
        let instance = if self.headless() {
            self.own_window_asked(cx);
            let mut pane = Pane::new(program);
            pane.opened_for = item;
            self.window_for_pane(on, pane, arrival, None, cx)
        } else {
            let desk = self.desk_asked_of(on, beside, cx)?;
            desk.update(cx, |desk, cx| {
                desk.open_new(program, item, beside, arrival, cx)
            })
        };
        if let Some(route) = route {
            self.send_pane_to(on, (program, instance), route, cx);
        }
        Some(instance)
    }

    fn open_aside(
        &mut self,
        on: &Net,
        (program, item, route): (&'static str, Option<String>, Option<String>),
        from: Option<(&'static str, u64)>,
        cx: &mut Context<Self>,
    ) {
        let asking = from.map(|(_, instance)| instance);
        let Some(desk) = self.desk_asked_of(on, asking, cx) else {
            return;
        };
        let arrival = Arrival::handed(route.is_some());
        let instance = desk.update(cx, |desk, cx| {
            desk.open_aside(program, item, asking, arrival, cx)
        });
        if let Some(route) = route {
            self.send_pane_to(on, (program, instance), route, cx);
        }
    }

    /// The desk of the window the view `asking` is seen in, else of the console, brought forward for it.
    fn desk_asked_of(
        &mut self,
        on: &Net,
        asking: Option<u64>,
        cx: &mut Context<Self>,
    ) -> Option<Entity<Desk>> {
        let seen_in = asking.and_then(|instance| self.window_of(instance, cx));
        seen_in
            .and_then(|key| self.by_window.get(&key))
            .filter(|own| own.net == *on)
            .map(|own| own.desk.clone())
            .or_else(|| self.console_desk(on, cx))
    }

    fn open_window_seat(
        &mut self,
        on: &Net,
        program: &'static str,
        route: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.own_window_asked(cx);
        let open = self
            .by_window
            .iter()
            .filter(|(key, own)| !self.is_console(**key) && own.net == *on)
            .find_map(|(key, own)| {
                let layout = own.desk.read(cx).get();
                let pane = layout.panes.iter().find(|pane| {
                    pane.program() == Some(program)
                        && pane
                            .window_link
                            .as_ref()
                            .is_some_and(|link| link.route == route)
                })?;
                Some((*key, pane.instance))
            });
        let instance = match open {
            Some((key, instance)) => {
                self.raise(key, cx);
                instance
            }
            None => {
                let mut pane = Pane::new(program);
                pane.window_link = Some(layout::WindowLink {
                    route: route.clone(),
                });
                let arrival = Arrival::handed(route.is_some());
                self.window_for_pane(on, pane, arrival, None, cx)
            }
        };
        if let Some(route) = route {
            self.send_pane_to(on, (program, instance), route, cx);
        }
    }

    /// `program` beside the view in front on the console's desk, not in
    /// place of it, or its pop-out forward (`open_program`), and that one
    /// seat handed `route`. A view's link into its own program (`from`)
    /// goes to its own seat, and nothing comes forward or moves.
    fn open_seat(
        &mut self,
        program: &'static str,
        (item, route): (Option<String>, Option<String>),
        from: Option<(&'static str, u64)>,
        on: &Net,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, instance)) = from.filter(|(from, _)| *from == program) {
            if let Some(route) = route {
                self.send_pane_to(on, (program, instance), route, cx);
            }
            return;
        }
        let plain_window = self.headless() && item.is_none();
        if plain_window {
            self.own_window_seat(on, program.into(), route, false, None, cx);
            return;
        }
        let taken = match (item.as_deref(), route.is_some()) {
            (Some(item), _) => layout::Seat::Item(item),
            (None, true) => layout::Seat::Any,
            (None, false) => layout::Seat::Root,
        };
        let console_in_front = on == self.home() && self.console().is_some();
        let popped_alone = (self.popped_taking(on, program, taken, cx)).filter(|_| {
            self.headless() || (!console_in_front && !self.console_holds(on, program, cx))
        });
        let seat = match popped_alone {
            Some((key, instance)) => {
                self.own_window_asked(cx);
                self.take_pop_out(key, program, taken, cx);
                Some(instance)
            }
            None if self.headless() => {
                _ = self.open_pane_seat(on, (program, item, route), None, cx);
                return;
            }
            None => {
                self.bring_console_of(on, cx);
                let arrival = Arrival::handed(route.is_some());
                self.console()
                    .and_then(|console| self.open_program(console, program, taken, arrival, cx))
            }
        };
        if let Some((route, instance)) = route.zip(seat) {
            self.send_pane_to(on, (program, instance), route, cx);
        }
    }

    fn console_holds(&self, net: &Net, program: &'static str, cx: &App) -> bool {
        self.desk_of(net)
            .is_some_and(|desk| desk.read(cx).holds(program))
    }

    fn unreached(&self, said: Phrase, cx: &mut App) {
        self.common
            .toast
            .update(cx, |toast, cx| toast.unreached(said, cx));
    }

    fn refused(&self, said: Phrase, cx: &mut App) {
        self.common
            .toast
            .update(cx, |toast, cx| toast.failed(said, cx));
    }

    fn left_network(&mut self, id: EntityId, cx: &mut Context<Self>) {
        let _timed = timed();
        (self.welcomes).retain(|net| net.session.entity_id() != id);
        let covered =
            (self.covered.iter()).position(|covered| covered.seating.net.session.entity_id() == id);
        if let Some(at) = covered {
            self.covered.remove(at);
            cx.notify();
        }
        let left: Vec<Net> = (self.keeping.iter())
            .filter(|(net, _)| net.session.entity_id() == id)
            .map(|(net, _)| net.clone())
            .collect();
        for net in left {
            self.let_go(&net);
        }
        let console =
            (self.consoles.all_mut()).find(|console| console.net.session.entity_id() == id);
        if let Some(console) = console {
            console.taken_up = None;
            console.last_shown = None;
            cx.notify();
        }
        let left: Vec<WindowKey> = (self.by_window.iter())
            .filter(|(_, own)| own.net.session.entity_id() == id)
            .map(|(key, _)| *key)
            .collect();
        for key in left {
            self.left_in(key, cx);
        }
    }

    fn left_in(&mut self, key: WindowKey, cx: &mut Context<Self>) {
        let own = &self.by_window[&key];
        own.overlays.update(cx, |overlays, cx| {
            if let Some(open) = *overlays.get() {
                overlays.close(open, cx);
            }
        });
        match own.kind {
            WindowKind::Console => own.desk.update(cx, |desk, cx| desk.clear(cx)),
            WindowKind::View(_) if own.desk.read(cx).get().needs_programs() => self.remove(key, cx),
            WindowKind::View(_) | WindowKind::Dialog(_) => {}
        }
    }

    /// A link or a page asked for off the window thread (a banner's click,
    /// the passkey page), and the window beside the consoles that took it.
    fn open_opened(
        &mut self,
        opened: crate::runtime::notify::Opened,
        cx: &mut Context<Self>,
    ) -> Option<WindowKey> {
        use crate::runtime::notify::Opened;
        match opened {
            Opened::Link {
                chain,
                link,
                opens_in,
            } => self.open_in(chain, &link, opens_in, cx),
            Opened::RecoveryKey { chain, opens_in } => {
                self.make_recovery_key(&chain, opens_in, cx);
                None
            }
            Opened::NodeKey { network, key } => {
                self.copy_node_key(&network, key, cx);
                None
            }
            Opened::Updates => {
                if !ducktape_host::contract::os().starts_over() {
                    self.open_settings(Some(SettingsPage::Updates), cx)
                }
                None
            }
            Opened::WhetherNoticesShow => {
                if let Some(registrar) = push::Registered::of(cx) {
                    registrar.update(cx, |registrar, cx| registrar.allow(cx));
                }
                None
            }
        }
    }

    pub(crate) fn posted(&mut self, posted: Posted, cx: &mut Context<Self>) {
        match posted {
            Posted::Banner(opened, activation) => {
                let beside = self.open_opened(opened, cx);
                self.come_forward(beside, activation, cx);
            }
            #[cfg(not(target_arch = "wasm32"))]
            Posted::Url(url) => cx.open_url(&url),
            #[cfg(not(target_arch = "wasm32"))]
            Posted::UpdatesMoved => {
                let held = self.nets.read(cx).held();
                for net in held {
                    (net.notifications).update(cx, |notifications, cx| notifications.refresh(cx));
                }
                cx.set_global(super::UpdaterMoved)
            }
        }
    }

    pub(crate) fn switch(&mut self, node: String, cx: &mut Context<Self>) {
        let source = (self.common.reach.status)(&node);
        self.switch_by(node, source, cx);
    }

    pub(crate) fn connect_typed(&mut self, typed: &Entity<Session>, cx: &mut Context<Self>) {
        if let Some(typed) = typed.update(cx, |session, cx| session.typed(cx)) {
            let (node, source) = typed.asked(&self.common.reach);
            self.switch_by(node, source, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn connect_typed_through(
        &mut self,
        typed: &Entity<Session>,
        source: StatusSource,
        cx: &mut Context<Self>,
    ) {
        if let Some(typed) = typed.update(cx, |session, cx| session.typed(cx)) {
            let (node, _) = typed.asked(&self.common.reach);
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
        self.try_nothing(cx);
        let Some(chain) = self.chain_of_node(&node, cx) else {
            let home = self.home().clone();
            self.bring_console_of(&home, cx);
            return (home.session).update(cx, |session, cx| session.identify(node, source, cx));
        };
        self.reach(chain, node, source, None, cx);
    }

    fn identified(&mut self, id: EntityId, event: &Identified, cx: &mut Context<Self>) {
        if !self.front_console_of(id, cx) {
            return;
        }
        self.reach_identified(event, cx);
    }

    fn reach_identified(&mut self, event: &Identified, cx: &mut Context<Self>) -> Net {
        let Identified {
            origin,
            source,
            chain,
            answered,
        } = event.clone();
        self.reach(chain, origin, source, answered, cx)
    }

    fn reach(
        &mut self,
        chain: String,
        node: String,
        source: StatusSource,
        answered: Option<crate::backend::NodeStatus>,
        cx: &mut Context<Self>,
    ) -> Net {
        self.try_nothing(cx);
        let Some(net) = self.net_of_chain(&chain, cx) else {
            return self.reach_new(chain, node, source, answered, cx);
        };
        self.switch_console_to(&net, OpensIn::ThisWindow, cx);
        self.bring_console_of(&net, cx);
        let here = net.session.read(cx).get().answers_at(&node);
        if !here {
            Nets::connect_at(&net, node, source, answered, cx);
        }
        (net.account).update(cx, |account, cx| account.come_to(here, cx));
        net
    }

    /// `net` in front, whoever asked: a network with a console of its own, or one a launch is still
    /// bringing back, has that one brought forward, and any other is shown where `opens_in` names.
    /// An app that waits to be opened brings them all back. A browser's tab is its one window.
    fn switch_console_to(&mut self, net: &Net, opens_in: OpensIn, cx: &mut Context<Self>) {
        let opens_in = match cfg!(target_arch = "wasm32") {
            true => OpensIn::ThisWindow,
            false => opens_in,
        };
        let comes_back = self.waits_to_be_opened | self.nets.read(cx).reopens(net, cx);
        match opens_in {
            OpensIn::NewWindow => self.front_console(net, cx),
            OpensIn::ThisWindow if net == self.home() => {}
            OpensIn::ThisWindow if self.consoles.has_open_behind(net) => {
                let unbound = super::nets::chain_bound_to(self.home(), cx).is_none();
                let at_the_launcher = !signed_in(self.home(), cx);
                let spent = self.console().filter(|_| at_the_launcher && unbound);
                self.front_console(net, cx);
                if let Some((key, front)) = spent.zip(self.console()) {
                    for covered in &mut self.covered {
                        if covered.seating.key == key {
                            covered.seating.key = front;
                        }
                    }
                    self.remove(key, cx);
                }
            }
            OpensIn::ThisWindow if comes_back => self.front_console(net, cx),
            OpensIn::ThisWindow => {
                self.consoles.forget_behind(net);
                self.move_console(net.clone(), cx)
            }
        }
    }

    fn reach_new(
        &mut self,
        chain: String,
        node: String,
        source: StatusSource,
        answered: Option<crate::backend::NodeStatus>,
        cx: &mut Context<Self>,
    ) -> Net {
        let home = self.home().clone();
        let unbound = home.network.chain().is_none() & !self.shows(&home);
        self.bring_console_of(&home, cx);
        let net = match unbound {
            true => home,
            false => {
                let net = self.ask_net(Some(chain), cx);
                self.consoles.trying = Some(Trying::Reaching {
                    net: Box::new(net.clone()),
                    by: Box::new(home),
                    link: None,
                });
                cx.notify();
                net
            }
        };
        Nets::connect_at(&net, node, source, answered, cx);
        if self.consoles.is_trying(&net) {
            (net.session).update(cx, |session, cx| session.waits_for_its_way(false, cx));
        }
        net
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
            NetworkAction::Add => self.add(cx),
            NetworkAction::Manage => self.open_settings(Some(SettingsPage::Networks), cx),
            NetworkAction::Apart(node) => self.open_apart(node, cx),
            NetworkAction::Move(node, before) => (self.common.known.clone())
                .update(cx, |known, cx| known.move_network(&node, before, cx)),
            NetworkAction::Forget(node) => from.update(cx, |session, cx| session.forget(&node, cx)),
            NetworkAction::Leave(node) => {
                (self.nets.clone()).update(cx, |nets, cx| nets.forget_network_of(&node, cx))
            }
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

    fn ask_net(&mut self, asked_for: Option<String>, cx: &mut Context<Self>) -> Net {
        let net = (self.nets).update(cx, |nets, cx| nets.make(asked_for, cx));
        self.hear(&net, cx);
        net
    }

    pub(crate) fn leave(&mut self, cx: &mut Context<Self>) {
        self.try_nothing(cx);
        let left = self.home().clone();
        let net = self.ask_net(None, cx);
        self.move_console(net, cx);
        self.covered.retain(|covered| covered.seating.net != left);
        self.raise_console(cx);
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        self.try_nothing(cx);
        let waiting = {
            let app: &App = cx;
            let waits = |net: &&Net| {
                let unbound = super::nets::chain_bound_to(net, app).is_none();
                unbound && !signed_in(net, app)
            };
            let shown = self.consoles.all().map(|console| &console.net);
            shown.into_iter().find(waits).cloned()
        };
        let net = waiting.unwrap_or_else(|| {
            let net = self.ask_net(None, cx);
            (net.session).update(cx, |session, cx| session.set_endpoint(String::new(), cx));
            net
        });
        self.front_console(&net, cx);
    }

    fn landed(&mut self, cx: &mut Context<Self>) {
        let Some(Trying::Reaching { net, by, link }) = self.consoles.trying.take() else {
            return;
        };
        self.held.extend(link.map(|link| HeldLink {
            on: Some((*net).clone()),
            link,
            opens: Opens::Desk(None),
        }));
        match *by == *self.home() {
            true => self.move_console(*net, cx),
            false => {
                self.front_console(&net, cx);
                self.open_held(cx);
            }
        }
    }

    fn move_console(&mut self, net: Net, cx: &mut Context<Self>) {
        let _timed = timed();
        self.cover_console(&net, cx);
        let form = self.form_of(&net, cx);
        let front = &mut self.consoles.front;
        let left = std::mem::replace(&mut front.net, net.clone());
        front.taken_up = None;
        front.last_shown = None;
        let from = std::mem::replace(&mut front.form, form);
        self.moved_on_from(&left, cx);
        self.fronted(&net, cx);
        if let Some(console) = self.console() {
            let back = self.uncover(&net);
            let kind = self
                .by_window
                .get(&console)
                .map_or(WindowKind::Console, |own| own.kind);
            self.make_own(console, kind, &net, back, cx);
        }
        let console_placed = signed_in(&net, cx) && self.take_up(cx);
        let console_moves = from != form || console_placed;
        if console_moves {
            self.swap_console(&net, from, cx);
        }
        self.sync_consent(cx);
        self.open_held(cx);
        cx.notify();
    }

    /// The console shows another network than `left` now: what was still to open on `left`'s desk is
    /// let go, so `left` connecting later opens no window by itself.
    fn moved_on_from(&mut self, left: &Net, cx: &mut Context<Self>) {
        let beside = self.shows(left);
        let stays = |on: &Net, opens: &Opens| match opens {
            Opens::Window(_) => true,
            Opens::Desk(None) => on != left,
            Opens::Desk(Some(_))
            | Opens::Tagged(..)
            | Opens::Pane(_)
            | Opens::Card(_)
            | Opens::Aside(_)
            | Opens::At(..) => beside | (on != left),
        };
        (self.held).retain(|held| (held.on.as_ref()).is_none_or(|on| stays(on, &held.opens)));
        self.nothing_behind(left);
        (self.link_that_waits).take_if(|(link, pressed)| !stays(&link.on, &pressed.opens));
        self.welcomes.retain(|net| beside | (net != left));
        (self.nets).update(cx, |nets, cx| nets.passed_over(left, cx));
    }

    fn cover_console(&mut self, next: &Net, cx: &mut Context<Self>) {
        let front = &self.consoles.front;
        let own = front
            .key
            .and_then(|key| Some((key, self.by_window.get(&key)?)));
        let Some((key, own)) = own.filter(|(_, own)| own.net != *next) else {
            return;
        };
        let is_bare = own.desk.read(cx).get().panes.is_empty();
        let nothing_open = is_bare & own.sidebar.read(cx).hosted().is_none();
        if nothing_open {
            return;
        }
        let covered = Covered {
            seating: Seating {
                covered: true,
                ..Seating::of(key, own)
            },
            taken_up: front.taken_up.clone(),
            last_shown: front.last_shown,
        };
        self.covered.push(covered);
    }

    fn uncover(&mut self, net: &Net) -> Option<Seating> {
        let at = (self.covered.iter()).position(|covered| covered.seating.net == *net)?;
        let covered = self.covered.remove(at);
        self.consoles.front.taken_up = covered.taken_up;
        self.consoles.front.last_shown = covered.last_shown;
        Some(covered.seating)
    }

    fn settings_follow_the_console(&mut self, net: &Net, cx: &mut Context<Self>) {
        let settings = WindowKind::View(Content::Settings);
        let elsewhere: Vec<WindowKey> = (self.by_window.iter())
            .filter(|(_, own)| own.kind == settings)
            .filter(|(_, own)| own.net != *net)
            .map(|(key, _)| *key)
            .collect();
        for key in elsewhere {
            self.make_own(key, settings, net, None, cx);
            let pane = Pane::new(Content::Settings);
            self.by_window[&key]
                .desk
                .update(cx, |desk, cx| desk.popin(pane, Arrival::Front, cx));
        }
    }

    /// Whether a window here is on `network`, which forgetting it leaves.
    pub(crate) fn is_on(&self, network: &NetworkPlace, cx: &App) -> bool {
        let on_it = |net: &Net| net.session.read(cx).get().is_on(network);
        self.shown_nets().iter().any(on_it)
    }

    fn shows(&self, net: &Net) -> bool {
        self.by_window
            .iter()
            .any(|(key, own)| !self.is_console(*key) && own.net == *net)
    }

    fn shows_apart(&self, kept: &Pane, cx: &App) -> bool {
        let same = |pane: &Pane| pane.content == kept.content;
        self.by_window.iter().any(|(key, own)| {
            let apart = !self.is_console(*key) && own.net == *self.home();
            apart && own.desk.read(cx).get().panes.iter().any(same)
        })
    }

    fn net_showing(&self, content: Content, cx: &App) -> Net {
        (self.by_window.iter())
            .filter(|(key, _)| !self.is_console(**key))
            .find(|(_, own)| own.desk.read(cx).holds(content))
            .map_or_else(|| self.home().clone(), |(_, own)| own.net.clone())
    }

    pub(crate) fn net_of(&self, key: WindowKey) -> Option<Net> {
        self.by_window.get(&key).map(|own| own.net.clone())
    }

    // ---------- the console's shape ----------

    /// The appearance chosen, onto the app's theme; the OS's word back
    /// into `Prefs`.
    pub(crate) fn sync_appearance(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let _timed = timed();
        let appearance = self.common.prefs.read(cx).get().appearance;
        ducktape_host::theme::appear(appearance, window, cx);
        let dark = gpui_kit::component::Theme::global(cx).is_dark();
        self.common
            .prefs
            .update(cx, |prefs, cx| prefs.set_system_dark(dark, cx));
        theme::configure_native_theme(cx);
    }

    fn take_the_systems_look(&mut self, cx: &mut Context<Self>) {
        use ducktape_host::backend::Appearance;
        use gpui_kit::component::{Theme, ThemeMode};
        let follows = self.common.prefs.read(cx).get().appearance == Appearance::System;
        let turned = Theme::global(cx).mode != ThemeMode::from(cx.window_appearance());
        if follows & turned {
            self.sync_appearance(None, cx);
        }
    }

    fn swap_console(&mut self, net: &Net, from: Form, cx: &mut Context<Self>) {
        let Some(console) = self.consoles.of(net) else {
            return;
        };
        let Some(key) = console.key else {
            return;
        };
        let (form, place) = (console.form, console.place(console.form));
        let (asked, compositor_sizes) = (console.asked, self.compositor_sizes);
        let Some(handle) = self.handles.get(&key).copied() else {
            if self.opening.contains_key(&key) {
                self.pending_swap.insert(key);
            }
            return;
        };
        let swap = Swap {
            windows: cx.weak_entity(),
            key,
            handle,
            net: net.clone(),
            from,
            form,
            place,
            asked,
            compositor_sizes,
        };
        // deferred: the crossing is often heard from inside this very
        // window's update (a click on Lock), where it can't be updated again
        cx.defer(move |cx| swap.begins(cx));
    }

    fn kept_place(&self, net: &Net, form: Form, cx: &App) -> Option<WindowBounds> {
        let kept = self.kept.of(&net.session.read(cx).get().chain)?;
        let console = match form {
            Form::ControlCenter => kept.control_center.as_ref()?,
            Form::Desk | Form::Launcher => kept.windows.iter().find(|window| window.console)?,
        };
        let displays: Vec<arrangement::Display> = (cx.displays().iter())
            .map(|display| arrangement::Display::of(display.as_ref()))
            .collect();
        let primary = cx.primary_display();
        let screen = primary.as_ref().map(|display| display.visible_bounds());
        let primary = primary.map(|display| arrangement::Display::of(display.as_ref()));
        let placement = console.placement(&displays, primary.as_ref());
        let least = form.least(net, screen, cx);
        Some(arrangement::at_least(placement.bounds, least))
    }

    fn without_open_floats(&self, net: &Net, mut layout: Layout) -> Layout {
        let floating = (self.floats.iter())
            .filter(|(key, _)| self.net_of(**key).as_ref() == Some(net))
            .map(|(_, floated)| floated.program);
        for program in floating {
            let mut panes = layout.panes.iter();
            let folded_back = panes.rposition(|pane| pane.program() == Some(program));
            if let Some(index) = folded_back {
                layout.close(index);
            }
        }
        layout
    }

    fn take_up_window(
        &mut self,
        key: WindowKey,
        (layout, visits): (Layout, Option<Kept>),
        on_top: bool,
        cx: &mut Context<Self>,
    ) {
        let goes_on_top = on_top && windows::can_keep_above(cx);
        if goes_on_top {
            self.set_on_top(key, true, cx);
        }
        let Some(own) = self.by_window.get(&key) else {
            return;
        };
        let net = own.net.clone();
        let routes: Vec<(&'static str, u64, String)> = layout
            .panes
            .iter()
            .filter_map(|pane| Some((pane.program()?, pane.instance, pane.showing.clone()?)))
            .collect();
        own.desk
            .update(cx, |desk, cx| desk.take_up(layout, visits.as_ref(), cx));
        for (program, instance, route) in routes {
            self.send_pane_to(&net, (program, instance), route, cx);
        }
    }

    fn take_up(&mut self, cx: &mut Context<Self>) -> bool {
        let home = self.home().clone();
        let chain = home.session.read(cx).get().chain.clone();
        let taken_up = self.consoles.front.taken_up.as_ref();
        let unknown_or_taken_up = chain.is_empty() || taken_up == Some(&chain);
        let live = (self.console_own()).is_some_and(|own| own.kind != WindowKind::Console);
        let no_console_to_fill = self.console().is_none() && !self.headless();
        let stays_closed = no_console_to_fill || self.waits_to_be_opened;
        let nothing_to_take_up = unknown_or_taken_up || live || stays_closed;
        if nothing_to_take_up {
            return false;
        }
        self.consoles.front.taken_up = Some(chain.clone());
        cx.notify();
        let elsewhere = (self.keeping.iter()).any(|(net, kept)| *net == home && *kept != chain);
        if elsewhere {
            self.let_go(&home);
        }
        self.keeping.retain(|(net, _)| *net != home);
        self.keeping.push((home.clone(), chain.clone()));
        let Some(arrangement) = self.kept.of(&chain).cloned() else {
            return false;
        };
        let displays: Vec<arrangement::Display> = (cx.displays().iter())
            .map(|display| arrangement::Display::of(display.as_ref()))
            .collect();
        let primary =
            (cx.primary_display()).map(|display| arrangement::Display::of(display.as_ref()));
        let form = self.form_of(&home, cx);
        let place = self.kept_place(&home, form, cx);
        let front = &mut self.consoles.front;
        let console_placed = place.is_some() && front.place(form).is_none() && front.key.is_some();
        front.set_place(form, front.place(form).or(place));
        let control_center = (arrangement.control_center.as_ref())
            .filter(|_| form == Form::ControlCenter)
            .and_then(|kept| Some((self.console()?, kept.on_top && windows::can_keep_above(cx))));
        if let Some((key, true)) = control_center {
            self.set_on_top(key, true, cx);
        }
        let mut programs_of_the_desk = Vec::new();
        let tab = ducktape_host::contract::os().tab_history();
        let is_loaded_again = tab.is_some_and(|tab| tab.is_loaded_again());
        for window in arrangement.windows {
            let placement = window.placement(&displays, primary.as_ref());
            let (mut layout, visits) = window.desk.opened(&chain);
            let visits = visits.filter(|_| is_loaded_again);
            let key = match window.console {
                true if form == Form::ControlCenter => {
                    programs_of_the_desk = self.without_open_floats(&home, layout).panes;
                    continue;
                }
                true => {
                    layout = self.without_open_floats(&home, layout);
                    self.console()
                }
                false => {
                    let alone = layout.panes.first().filter(|_| layout.panes.len() == 1);
                    let Some(content) = alone
                        .filter(|pane| pane.is_view() && !self.shows_apart(pane, cx))
                        .map(|pane| pane.content)
                    else {
                        continue;
                    };
                    let kind = WindowKind::View(content);
                    let min = windows::min_size(&self.home().network, kind);
                    let placement = Placement {
                        bounds: arrangement::at_least(placement.bounds, min),
                        ..placement
                    };
                    Some(self.open_at(&home, kind, Some(placement), None, cx))
                }
            };
            if let Some(key) = key {
                self.take_up_window(key, (layout, visits), window.on_top, cx);
            }
        }
        for pane in programs_of_the_desk {
            let stands = pane.is_empty() || self.shows_apart(&pane, cx);
            if stands {
                continue;
            }
            let kind = WindowKind::View(pane.content);
            let key = self.open_at(&home, kind, None, None, cx);
            let alone = Layout::restored(vec![pane], layout::Split::default(), 0, false, None);
            self.take_up_window(key, (alone, None), false, cx);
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
        let console = self.consoles.of(net);
        let launcher = console.is_some_and(|console| console.form == Form::Launcher);
        let kept = self.keeping.iter().find(|(held, _)| held == net);
        kept.map(|(_, chain)| chain.clone()).filter(|_| !launcher)
    }

    fn keep_net(&mut self, net: &Net, chain: &str, cx: &mut Context<Self>) {
        let shown: Vec<(WindowKey, &WindowEntities)> = (self.by_window.iter())
            .filter(|(_, own)| (own.net == *net) & !matches!(own.kind, WindowKind::Dialog(_)))
            .map(|(key, own)| (*key, own))
            .collect();
        let control_center = self.has_a_control_center(net, cx);
        let console_shown = shown.iter().any(|(key, _)| self.is_console(*key));
        let desk_unseen = !shown.is_empty() & (control_center | !console_shown);
        let carried = (self.kept.of(chain).filter(|_| desk_unseen))
            .and_then(|before| before.windows.iter().find(|window| window.console))
            .map(|window| {
                let seen = Seen {
                    display: window.display.clone(),
                    bounds: window.bounds(),
                };
                let layout = match control_center {
                    true => Layout::default(),
                    false => self.without_open_floats(net, window.desk.layout(chain)),
                };
                (seen, layout, window.on_top)
            });
        let carried = carried
            .as_ref()
            .map(|(seen, layout, on_top)| arrangement::Open {
                console: true,
                control_center: false,
                floated: false,
                on_top: *on_top,
                seen,
                layout,
                visits: None,
            });
        let in_a_tab = ducktape_host::contract::os().tab_history().is_some();
        let open = shown.iter().filter_map(|(key, own)| {
            let console = self.is_console(*key);
            Some(arrangement::Open {
                console,
                control_center: console & control_center,
                floated: self.floats.contains_key(key),
                on_top: self.on_top.contains(key),
                seen: self.placed.get(key)?,
                layout: own.desk.read(cx).get(),
                visits: in_a_tab.then(|| own.desk.read(cx).visits()),
            })
        });
        let mut arrangement = Arrangement::of(carried.into_iter().chain(open));
        let nothing_shown = arrangement.windows.is_empty() && arrangement.control_center.is_none();
        if nothing_shown {
            return;
        }
        arrangement.keep_lasting_of(self.kept.of(chain));
        self.kept.keep(chain, arrangement);
    }

    fn last_size(&self, net: &Net, content: Content, cx: &App) -> Option<Size<Pixels>> {
        let chain = &net.session.read(cx).get().chain;
        self.kept.of(chain)?.last_size(content.word())
    }

    /// `net` keeps its chain's windows no more: it left the network, went to another chain, or
    /// was dropped. Its windows stay kept for when it opens again.
    fn let_go(&mut self, net: &Net) {
        self.keeping.retain(|(held, _)| held != net);
    }

    fn stop_keeping(&mut self, cx: &mut Context<Self>) {
        let keeping: Vec<Net> = self.keeping.iter().map(|(net, _)| net.clone()).collect();
        for net in keeping {
            self.keep_of(&net, cx);
        }
        self.keeping.clear();
        (self.nets).update(cx, |nets, _| nets.quit());
    }

    // ---------- tests' seams ----------

    #[cfg(test)]
    pub(in crate::shell) fn kept(&self, chain: &str) -> Option<Arrangement> {
        self.kept.of(chain).cloned()
    }

    #[cfg(test)]
    pub(in crate::shell) fn forget_every_network(&self, cx: &mut App) {
        (self.common.known.clone()).update(cx, |known, cx| known.seed(Default::default(), cx));
    }

    /// The program in front, as a test seeds it.
    #[cfg(test)]
    pub(in crate::shell) fn set_active(&mut self, program: Option<&'static str>) {
        self.consoles.front.last_shown = program;
    }

    #[cfg(test)]
    pub(in crate::shell) fn root(&self, key: WindowKey, cx: &App) -> Entity<WindowRoot> {
        use gpui_kit::component::Root;
        let view = (self.handles[&key]
            .read(cx, |root: Entity<Root>, cx| root.read(cx).view().clone()))
        .expect("an open window");
        view.downcast().expect("its root")
    }

    /// The macOS Window menu's Keep on Top check, as last set.
    #[cfg(test)]
    pub(in crate::shell) fn menu_on_top(&self) -> bool {
        self.menu_on_top
    }
}

fn app_in_front(cx: &App) {
    if cfg!(target_os = "macos") {
        cx.activate(true);
    }
}

fn first_place(form: Form, display: Bounds<Pixels>, cx: &App) -> Option<Bounds<Pixels>> {
    match form {
        Form::Launcher => None,
        Form::Desk => Some(display),
        Form::ControlCenter => {
            let extent = windows::drawn_whole(windows::CONTROL_CENTER, Some(display), cx);
            Some(windows::down_the_left(extent, display))
        }
    }
}

/// The console's window on its way from the form it had to the one it has now.
struct Swap {
    windows: WeakEntity<Windows>,
    key: WindowKey,
    handle: AnyWindowHandle,
    net: Net,
    from: Form,
    form: Form,
    place: Option<WindowBounds>,
    asked: Option<Size<Pixels>>,
    compositor_sizes: bool,
}

/// Each frame a window reports, `None` while it still fills the screen.
type Frames = UnboundedReceiver<Option<Bounds<Pixels>>>;

impl Swap {
    fn begins(self, cx: &mut App) {
        let left = (self.handle).update(cx, |_, window, cx| self.leaves_full_size(window, cx));
        match left {
            Ok((left, None)) => self.ends(left, cx),
            Ok((left, Some((observing, frames)))) => cx
                .spawn(async move |cx| {
                    let restored = self.restored(frames, cx).await;
                    drop(observing);
                    let left = match (left, restored) {
                        (WindowBounds::Fullscreen(_), Some(at)) => WindowBounds::Fullscreen(at),
                        (_, Some(at)) => WindowBounds::Maximized(at),
                        (left, None) => left,
                    };
                    cx.update(|cx| self.ends(left, cx));
                })
                .detach(),
            Err(_) => {}
        }
    }

    fn leaves_full_size(
        &self,
        window: &mut Window,
        cx: &mut App,
    ) -> (WindowBounds, Option<(Subscription, Frames)>) {
        let bounds = window.window_bounds().get_bounds();
        let left = match (window.is_fullscreen(), window.is_maximized()) {
            (true, _) => WindowBounds::Fullscreen(bounds),
            (false, true) => WindowBounds::Maximized(bounds),
            (false, false) => return (WindowBounds::Windowed(bounds), None),
        };
        let is_a_size_on_the_mac = cfg!(target_os = "macos");
        match left {
            WindowBounds::Fullscreen(_) => window.toggle_fullscreen(),
            _ if is_a_size_on_the_mac => return (left, None),
            _ => window.zoom_window(),
        }
        let (heard, frames) = mpsc::unbounded();
        let observing = self.windows.update(cx, |_, cx| {
            cx.observe_window_bounds(window, move |_, window, _| {
                let _ = heard.unbounded_send(windowed(window));
            })
        });
        let reports = observing.ok().map(|observing| (observing, frames));
        (left, reports)
    }

    async fn restored(&self, frames: Frames, cx: &mut AsyncApp) -> Option<Bounds<Pixels>> {
        if let Some(restored) = left_full_size(frames, cx).await {
            return Some(restored);
        }
        let stands = (self.handle).update(cx, |_, window, _| windowed(window));
        stands.ok().flatten()
    }

    fn ends(self, left: WindowBounds, cx: &mut App) {
        let resized = (self.handle).update(cx, |_, window, cx| self.takes_its_place(window, cx));
        let _ = self.windows.update(cx, |windows, _| {
            let mut consoles = windows.consoles.all_mut();
            let Some(console) = consoles.find(|console| console.key == Some(self.key)) else {
                return;
            };
            if let Ok(Some(size)) = resized {
                console.asked = Some(size);
            }
            if self.from != self.form {
                console.set_place(self.from, Some(left));
            }
        });
    }

    fn takes_its_place(&self, window: &mut Window, cx: &mut App) -> Option<Size<Pixels>> {
        let (form, launcher) = (self.form, self.form == Form::Launcher);
        let stands = window.window_bounds().get_bounds().size;
        let given = self.compositor_sizes && self.asked.is_some_and(|asked| asked != stands);
        let display = window.display(cx).map(|display| display.visible_bounds());
        let centred = |extent: gpui_kit::Size<Pixels>| match display {
            Some(display) => windows::centered(extent, display),
            None => Bounds::new(window.bounds().origin, extent),
        };
        let first = || display.and_then(|display| first_place(form, display, cx));
        let to = (self.place.map(|place| place.get_bounds())).or_else(first);
        let to = to.unwrap_or_else(|| {
            let laid_out = match form {
                Form::Launcher => size(px(layers::LAUNCHER_SIZE.0), px(layers::LAUNCHER_SIZE.1)),
                Form::Desk => size(px(windows::WINDOW_SIZE.0), px(windows::WINDOW_SIZE.1)),
                Form::ControlCenter => windows::CONTROL_CENTER,
            };
            centred(windows::drawn_whole(laid_out, display, cx))
        });
        let least = form.least(&self.net, display, cx);
        let lights = Some(windows::traffic_lights(WindowKind::Console, cx));
        let is_resizable_before_it_fills_its_display =
            windows::set_resizable(window, !launcher, lights);
        if let Err(error) = is_resizable_before_it_fills_its_display {
            tracing::warn!(target: "ducktape::app", reason = "set_resizable_failed", %error, launcher, "the console's resizing was not switched");
        }
        if let Err(error) = windows::set_least(window, least) {
            tracing::warn!(target: "ducktape::app", reason = "set_least_failed", %error, "the console kept the least size it had");
        }
        let sized = match given {
            true => Ok(()),
            false => windows::set_bounds(window, to, cx),
        };
        if let Err(error) = sized {
            tracing::warn!(target: "ducktape::app", reason = "set_bounds_failed", %error, launcher, "the console was not moved");
        }
        match self.place {
            Some(WindowBounds::Fullscreen(_)) => window.toggle_fullscreen(),
            Some(WindowBounds::Maximized(_)) if !cfg!(target_os = "macos") => window.zoom_window(),
            _ => {}
        }
        (!given).then_some(to.size)
    }
}

fn windowed(window: &Window) -> Option<Bounds<Pixels>> {
    let fills_its_display = window.is_fullscreen() || window.is_maximized();
    (!fills_its_display).then(|| window.bounds())
}

/// How long a window leaving full size has to report its frame.
const LEAVE_FULL_SIZE: std::time::Duration = std::time::Duration::from_secs(3);
/// How long a frame has to stand before it is the one: a window manager
/// can send the state and the frame as separate events, in either order.
const FRAME_SETTLES: std::time::Duration = std::time::Duration::from_millis(100);

/// The frame a window leaving full size went back to, from the frames it
/// reports (`None` while still full size): the last one once no other
/// follows for a moment, or whatever it last said when time runs out.
async fn left_full_size(mut frames: Frames, cx: &AsyncApp) -> Option<Bounds<Pixels>> {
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
    crate::backend::auth_page::on_open_url(open_page);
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

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn open_page(url: String) {
    post(Posted::Url(url));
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
