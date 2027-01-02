//! Program-owned views. Every screen the app draws inside its chrome is a
//! wasm view a PROGRAM on the connected network ships (`backend::views`:
//! the roster's code blob, its `ducktape.view` section) — nothing wasm
//! ships beside the binary, and with no node there is no view. A view
//! developer's override directory (`Dirs::views_override`, the desktop's
//! `DUCKTAPE_VIEWS_DIR`) is the one exception, and says so in app.log for
//! every view it supplies. A view is
//! ticked until its call returns, and presented through native gpui-kit
//! controls in its seat.
//!
//! The app knows no program by name. The roster's order is the rail's, a
//! view's manifest names its tab, and what a view asks of the app is the
//! kernel contract (`kernel`) alone; its props are the session basics every
//! view gets.
//!
//! This file is also the submodules' PRELUDE: `view`, `roster`, `seat`,
//! `input` and `display_diagnostics` open with `use super::*;`,
//! so every private `use` below (`View`, `Connection`, `Mounted`, `Slot`,
//! `Instant`, `wire`, the wasmtime types...) and every constant is theirs
//! too. A name a child uses without importing it comes from here. `kernel`,
//! `clipboard`, `picker`, `notify` and `store` import what they need by
//! name. Each program's notifier (`notifier`), and what of it answers other
//! programs (`answers`), is a view with no tree, run off the window thread.

mod answers;
mod by_hand;
mod clipboard;
pub mod code;
pub mod consent;
pub mod devices;
mod faces;
mod held_twice;
mod kernel;
mod keys;
pub(crate) mod left;
pub mod menus;
mod names;
pub(crate) mod notifier;
pub mod notify;
mod owners;
mod picker;
pub(crate) mod revised;
mod roster;
mod seat;
mod secret;
mod store;
mod unseal;
#[cfg(feature = "ui")]
pub(crate) use by_hand::{Gives, addresses};
#[cfg(feature = "web")]
pub(crate) use store::carried;
pub(crate) use store::escaped;
pub mod opens;
mod view;

#[cfg(feature = "call")]
pub(crate) use kernel::live::Subscribed;
pub use kernel::live::{HostLive, HostPublication, HostSubscription, TrackHeard};
#[cfg(feature = "ui")]
pub(crate) use kernel::openable;
pub use kernel::{
    Sent, artifact, civil, day, local_offset, minute, send_landed, set_debug, set_in_front,
    time_of_day,
};
pub use kernel::{StandingAnswer, Writes, standing_answer, writes};
// the web view cleans a page's title as a window's (render/web.rs), the
// av pieces a device's name (render/av.rs)
pub use kernel::acts;
pub use kernel::create;
pub use kernel::pages;
#[cfg(any(feature = "web", feature = "av"))]
pub use kernel::shown_title;
pub use kernel::slot;
#[cfg(feature = "av")]
pub use kernel::wire_line;
pub use names::Names;
pub use roster::{
    Door, Link, Note, Prep, Props, RailRow, Ships, group_said, key_props, link_to, props,
    valid_route,
};
pub use roster::{
    EmptyTab, Guest, Network, OpenNetwork, OtherChain, ProgramList, Roster, SaysAway, SidebarSays,
    SidebarSeats, SpotlightOffer, chain_named, chain_of, changes_channel, forget_writes,
    name_as_read, named, open_network, slug, visit,
};
#[cfg(feature = "ui")]
pub(crate) use seat::Stop;
pub use seat::{Back, Failure};
#[cfg(feature = "ui")]
pub use seat::{
    Backgrounded, Framed, MOST_NESTED, MayEnd, Opener, Placed, Seat, Settled, Shown, Standin,
    Until, serve_starts,
};

pub(crate) use owners::owners as memory_owners;
use roster::{Connection, code_digest, networks, rail_moved};
use seat::{
    Load, LoadTiming, Loaded, Mounted, Registry, Slot, Unloaded, ViewCode, log_source,
    view_override,
};
pub use view::Holding;
pub(crate) use view::ScreenStop;
pub use view::spotlight::{
    SpotlightFeed, SpotlightLists, carried_spotlight_says_of_itself, may_lay_out,
};
#[cfg(feature = "ui")]
pub(crate) use view::{DrawingReason, DrawingRefusal, Press};
use view::{Redraw, Topic, View};

#[cfg(test)]
use kernel::handle;

/// The app's quit hook (`shell::launch`, the one every quit path reaches):
/// every chain's notification log handed over, `kept` dropped, and what this
/// instance asked of the disk so far waited for on this thread
/// (`fs::settled`: a setting changed as the app quits is kept). The returned
/// future waits on every in-order queue (store files, the logs, banners), on
/// the live session's close (`kernel::live::close`) and on each view's
/// farewell (`kernel::farewells`), one of a network left before among them;
/// gpui gives it `SHUTDOWN_TIMEOUT` (200 ms).
pub fn quitting(
    center: &notify::CenterHandle,
    mut left: Vec<futures::future::LocalBoxFuture<'static, ()>>,
    kept: impl Sized,
) -> impl Future<Output = ()> {
    let networks = networks();
    left.push(Box::pin(kernel::farewells_under_way()));
    quitting_among(networks, center, left, kept)
}

fn quitting_among<K>(
    networks: Vec<Arc<Network>>,
    center: &notify::CenterHandle,
    left: Vec<futures::future::LocalBoxFuture<'static, ()>>,
    kept: K,
) -> impl Future<Output = ()> + use<K> {
    center.lock().flush();
    let drained = kernel::drain();
    let live = kernel::live::close(&networks);
    let farewells = kernel::farewells(&networks);
    drop(networks);
    drop(kept);
    noded_client::fs::settled();
    async move {
        let left = async {
            futures::future::join_all(left).await;
            kernel::drain().await;
        };
        futures::future::join4(drained, live, farewells, left).await;
    }
}

/// A lock the window thread and the loaders share, taken even after a
/// thread panicked holding it: a panic on a loader never takes the window
/// thread, and every window with it, down on its next turn.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

use rt::time::Instant;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use ducktape_locale::{InPack, Phrase};

use crate::contract::{
    Code, CodeSource, Fault, Landed, Landing, Prepared, SeatId, ViewInstance, ViewRunner,
};
#[cfg(feature = "ui")]
use gpui_kit::AppContext as _;
use pictures::Pictures;
use view_wire as wire;
use wire::manifest::Tint;
use wire::methods::{Capability, refusal};

/// One desktop window, as the shell and the notification policy (which
/// window is in front) name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowKey(pub u64);

impl WindowKey {
    pub fn unique() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// What a view asked the app itself to do: `host.badge`, `host.haptic`, `host.title`,
/// `link.visit`, `host.float`, `host.unfloat`, or a `notify.post` that
/// changed the centre. An `op.submit`
/// waiting on the person's yes wakes the shell itself (`consent`).
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    /// `host.badge`: its unread count beside its name; 0 or less clears it.
    Badge(i64),
    /// `host.haptic`: what the reader feels now, asked by a view they see.
    Haptic(view_wire::methods::Haptic),
    NetworkMark {
        connection: u64,
        picture: Option<[u8; 32]>,
    },
    /// `host.network_words`: what its network has now for the app's own sentences.
    NetworkWords {
        connection: u64,
        words: view_wire::methods::NetworkWords,
    },
    /// `host.title`: the name of its window, cleaned (`kernel`); empty
    /// clears it.
    Title(String),
    /// `link.visit`: a link it pressed.
    OpenLink(String),
    OpenWindow(String),
    OpenPane(String),
    OpenCard(String),
    /// To the right of what the person reads, which stays in front and keeps the keys.
    OpenAside(String),
    /// `host.show`: one of the host's own places, asked for by a press in
    /// the view; how it looks is each shell's (the desktop's account menu,
    /// the phone's account sheet).
    Show(view_wire::methods::Place),
    /// A notice was posted: the bell and the permission bar redraw.
    Notified,
    /// `notify.open`: a held notice, read by now, whose link or page the shell opens there.
    OpenHeld(Arc<notify::Entry>, view_wire::methods::LinkPlace),
    /// What the person did in the view came to nothing, where the view hears
    /// nothing of it: said where every failure is.
    Failed(ducktape_locale::Phrase),
    /// A view was seated in its tab, first or after a new deployment: its
    /// minimum width and the width it asks are known, and the desk widens
    /// a window under them.
    Seated,
    /// What a view was opened for stands whole ([`Seat::has_come`]): it has said all it had to say of it.
    Came,
    /// `host.float`: its pane in a window of its own, at a press or key.
    Float(wire::methods::Float),
    /// `host.unfloat`: its pane back on the desk it left.
    Unfloat,
    Navigate(wire::methods::Navigation),
    Left(crate::history::Stood),
    Showing(String),
    /// `host.item`: the item the view names for one of the host's item asks, or the asked route
    /// itself when its seat went before it answered.
    Item(u64, String),
    /// `slot.close`: the slot's view closes every pane of its network showing this item.
    CloseItem(view_wire::methods::SlotItem),
    /// `slot.trails`: what the items the panes of the slot's network show, or may turn to, sit within,
    /// for their title strips.
    Trails(Vec<view_wire::methods::Trail>),
    Chosen(Vec<view_wire::methods::Choice>),
    FrameAsk(Option<u64>, String, Vec<u8>),
    FrameAnswer(u64, Vec<u8>),
    /// The tree a view that lays out Spotlight now holds answers the thing found of this number.
    LaidOut(u64),
    /// `slot.create`: a pane of this program to open for the numbered ask, handed back with `create::hand`.
    Create(u64, String),
    OpenLinkFrom(String, u64),
    MeasureText(u64, Vec<view_wire::methods::TextRun>),
    Stopped(String),
    Reveal(Reveal),
    /// What goes on in it, seen or not, is no longer what it was ([`Seat::goes_on`]).
    GoesOn,
}

/// What a flowing frame asks of the scroller its embedder holds it in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reveal {
    /// The least move that shows the row between these, in the frame's coordinates.
    Row { top: f32, bottom: f32 },
    Field {
        top: f32,
        bottom: f32,
        line_top: f32,
        line_bottom: f32,
    },
    /// The scroller's end, which it then follows.
    End,
    /// The person opened something in place, after its control or over it, by a press at `y` in the
    /// frame's coordinates, as the control's top was at `top`.
    Opens {
        y: Option<f32>,
        top: Option<f32>,
        is_over: bool,
    },
    /// From the control of what they opened last to the foot of that, where each rests, as each frame
    /// of it is drawn, and where the control's top is on its way there.
    Opened {
        top: f32,
        bottom: f32,
        drawn_top: f32,
    },
}

impl Reveal {
    /// The same ask for what stands `by` higher.
    pub(crate) fn raised(self, by: f32) -> Self {
        match self {
            Self::Row { top, bottom } => Self::Row {
                top: top - by,
                bottom: bottom - by,
            },
            Self::Field {
                top,
                bottom,
                line_top,
                line_bottom,
            } => Self::Field {
                top: top - by,
                bottom: bottom - by,
                line_top: line_top - by,
                line_bottom: line_bottom - by,
            },
            Self::Opened {
                top,
                bottom,
                drawn_top,
            } => Self::Opened {
                top: top - by,
                bottom: bottom - by,
                drawn_top,
            },
            Self::End | Self::Opens { .. } => self,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Turn(pub Vec<Intent>);

/// Whether the view can name the item of a route. Until it starts, nothing is known about its items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemAsked {
    /// Asked under this number.
    Asked(u64),
    /// The view follows no `host.items`.
    NoAsker,
    /// No view yet to say whether it follows `host.items`.
    NotReady,
}

fn loaders() -> usize {
    crate::contract::os().limits().loaders
}

#[derive(Clone, Debug)]
pub enum Destination {
    Route(String),
    Return(Vec<u8>, crate::history::Stood),
}

/// A pane's place belongs to the seat, not the instance that draws it. A link
/// can also name a seat before it is made.
#[derive(Default)]
struct SeatPlace {
    /// Only the view can say what page it shows. A route can also be an act.
    named: Option<String>,
    /// The delivery awaiting the answer to the tick that heard it.
    handed: Option<Destination>,
    pending: Option<Delivery>,
}

struct Delivery {
    destination: Destination,
    how: DeliveryKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeliveryKind {
    Requested,
    Reopened,
    Resent,
}

#[derive(Clone, Copy)]
enum Restart {
    Fresh,
    Rekey,
}

impl SeatPlace {
    fn route(&self) -> Option<&String> {
        match &self.pending.as_ref()?.destination {
            Destination::Route(route) => Some(route),
            Destination::Return(..) => None,
        }
    }
}

type SeatPlaces = Mutex<std::collections::BTreeMap<(&'static str, u64), SeatPlace>>;

/// Hold `route` for seat `instance` of `program` until its view asks, and
/// wake that seat if it is open: its view reads the route in its next
/// turn, and no other seat of the program hears of it.
pub fn route_to(network: &Network, program: &'static str, instance: u64, route: String) {
    tracing::info!(target: "ducktape::app", program, instance, %route, "a link's route waits for its seat");
    hold_for_seat(network, program, instance, Destination::Route(route));
}

fn seat_opened(network: &Network, program: &'static str, instance: u64) {
    network.roster.with_current(program, |program| {
        lock(&network.places)
            .entry((intern(program), instance))
            .or_default();
    });
}

/// The empty route means the view's own first page, which needs no instruction to open it.
fn seat_shows(network: &Network, program: &'static str, instance: u64, route: &str) {
    of_place(network, program, instance, |place| {
        place.named = (!route.is_empty()).then(|| route.to_owned());
    });
}

fn seat_heard(network: &Network, program: &'static str, instance: u64) {
    of_place(network, program, instance, |place| place.handed = None);
}

/// An instance is starting over without its old state. Only a new, unread
/// request crosses a key change beside the named page. The caller already
/// owns the seat and wakes it, so this takes no registry or seat lock.
fn reopen_place(network: &Network, program: &'static str, instance: u64, restart: Restart) {
    of_place(network, program, instance, |place| {
        let handed = place.handed.take();
        let unfinished = match restart {
            Restart::Fresh => handed,
            Restart::Rekey => {
                place.pending = place
                    .pending
                    .take()
                    .filter(|delivery| delivery.how == DeliveryKind::Requested);
                None
            }
        };
        if place.pending.is_none() {
            place.pending = unfinished
                .or_else(|| place.named.clone().map(Destination::Route))
                .map(|destination| Delivery {
                    destination,
                    how: DeliveryKind::Reopened,
                });
        }
    });
}

/// The dead runner's delivery ends here. Only its kept state can owe a
/// resend; a newer unread destination still wins over that resend.
fn take_up_place(
    network: &Network,
    program: &'static str,
    instance: u64,
    owed: Option<Destination>,
) {
    of_place(network, program, instance, |place| {
        place.handed = None;
        if let Some(destination) = owed {
            place.pending.get_or_insert(Delivery {
                destination,
                how: DeliveryKind::Resent,
            });
        }
    });
}

pub fn return_to(
    network: &Network,
    program: &'static str,
    instance: u64,
    place: Vec<u8>,
    stood: crate::history::Stood,
) {
    hold_for_seat(
        network,
        program,
        instance,
        Destination::Return(place, stood),
    );
}

fn hold_for_seat(
    network: &Network,
    program: &'static str,
    instance: u64,
    destination: Destination,
) {
    network.roster.with_current(program, |program| {
        lock(&network.places)
            .entry((intern(program), instance))
            .or_default()
            .pending = Some(Delivery {
            destination,
            how: DeliveryKind::Requested,
        });
    });
    // Resolve again with the registry held: the roster may have just renamed it.
    let registry = lock(&network.seats);
    let program = current_id(network, program);
    if let Some(seat) = registry.get(&(program, instance)) {
        lock(seat).wake.send_replace(());
    }
}

fn of_place<T>(
    network: &Network,
    program: &'static str,
    instance: u64,
    read: impl FnOnce(&mut SeatPlace) -> T,
) -> Option<T> {
    network.roster.with_current(program, |program| {
        lock(&network.places)
            .get_mut(&(intern(program), instance))
            .map(read)
    })
}

/// The route waiting for seat `instance` of `program`, handed out once.
pub fn take_route(network: &Network, program: &'static str, instance: u64) -> Option<String> {
    of_place(network, program, instance, |place| {
        let route = place.route().cloned()?;
        place.pending = None;
        Some(route)
    })
    .flatten()
}

/// Whether a place waits for the view of seat `instance` of `program` to go to it.
fn is_sent(network: &Network, program: &'static str, instance: u64) -> bool {
    of_place(network, program, instance, |place| place.pending.is_some()).unwrap_or(false)
}

fn route_waiting(network: &Network, program: &'static str, instance: u64) -> Option<String> {
    of_place(network, program, instance, |place| place.route().cloned()).flatten()
}

fn return_waits(network: &Network, program: &'static str, instance: u64) -> bool {
    of_place(network, program, instance, |place| {
        matches!(
            &place.pending,
            Some(Delivery {
                destination: Destination::Return(..),
                ..
            })
        )
    })
    .unwrap_or(false)
}

/// Hand the pending destination to its subscriber. It can be needed by a
/// fresh instance until the turn that heard it answers, but it is not a place.
fn take_destination(
    network: &Network,
    program: &'static str,
    instance: u64,
    subscribers: &view::Subscribers,
) -> Option<(u64, Destination, bool)> {
    of_place(network, program, instance, |place| {
        let topic = match &place.pending.as_ref()?.destination {
            Destination::Route(_) => Topic::Route,
            Destination::Return(..) => Topic::Return,
        };
        let id = subscribers.first(topic)?;
        let Delivery { destination, how } = place.pending.take()?;
        place.handed = Some(destination.clone());
        Some((id, destination, how == DeliveryKind::Resent))
    })
    .flatten()
}

/// Seat `instance` of `program` went: its place and anything waiting for it go with it.
fn seat_gone(network: &Network, program: &'static str, instance: u64) {
    network.roster.with_current(program, |program| {
        lock(&network.places).remove(&(intern(program), instance));
    });
}

/// The roster holds the name bindings while moving the seats' places and
/// publishing the new names. Links waiting before mount follow as well.
fn rename_places(places: &SeatPlaces, renames: &[(String, String)]) {
    let mut places = lock(places);
    for (from, to) in renames.iter().rev() {
        let (from, to) = (intern(from), intern(to));
        let keys: Vec<_> = places
            .range((from, 0)..=(from, u64::MAX))
            .map(|(&key, _)| key)
            .collect();
        for key in keys {
            let Some(mut old) = places.remove(&key) else {
                continue;
            };
            if let Some(new) = places.remove(&(to, key.1)) {
                old.pending = new.pending.or(old.pending);
            }
            places.insert((to, key.1), old);
        }
    }
}

/// The ids of a node and of its identified ancestors, root first: the key
/// every piece of retained native state is stored under. Only a node with an
/// id (`Node::identity`) adds a segment; one without shares its nearest
/// identified ancestor's path, so only identified nodes may write a map
/// keyed by it.
pub type AuthoredPath = Vec<wire::ElementIdWire>;

/// Pushes the id `node` is filed under onto `path` (`wire::identity`: its
/// own, else, as row `row` of a list, its index); the caller pops on the
/// way out when this answers `true`.
pub fn enter_scope(node: &wire::Node, row: Option<usize>, path: &mut AuthoredPath) -> bool {
    match wire::identity::segment(node.identity().cloned(), row) {
        Some(id) => {
            path.push(id);
            true
        }
        None => false,
    }
}

pub(crate) fn walk_authored_paths(
    node: &wire::Node,
    row: Option<usize>,
    path: &mut AuthoredPath,
    visit: &mut impl FnMut(&wire::Node, &AuthoredPath),
) {
    let entered_scope = enter_scope(node, row, path);
    visit(node, path);
    for (at, child) in node.children().iter().enumerate() {
        walk_authored_paths(child, wire::identity::row(node, at), path, visit);
    }
    if entered_scope {
        path.pop();
    }
}

pub(crate) fn current_id(network: &Network, program: &str) -> &'static str {
    intern(&network.roster.current(program))
}

/// Leaks one copy of each distinct program name, so a name can be the
/// `&'static str` key the registry, the rail and the routes use.
pub fn intern(id: &str) -> &'static str {
    static INTERNED: OnceLock<Mutex<std::collections::BTreeSet<&'static str>>> = OnceLock::new();
    let mut interned = INTERNED
        .get_or_init(Mutex::default)
        .lock()
        .expect("interned ids");
    if let Some(known) = interned.get(id) {
        return known;
    }
    let leaked: &'static str = Box::leak(id.to_owned().into_boxed_str());
    interned.insert(leaked);
    leaked
}

mod display_diagnostics;

pub mod pictures;

/// What a view's manifest says, read before any of its code runs: the
/// name, icon, tint and description the rail and Home list it by, the narrowest
/// it is laid out, the width a desk window opens it at, the capabilities it
/// declares, and the wire
/// it was built against (another than this app's runs all the same, and
/// whatever then fails says so: `View::failure`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listing {
    pub name: Phrase,
    pub icon: String,
    pub tint: Tint,
    pub group: Option<Phrase>,
    pub order: Option<u32>,
    pub doorless: bool,
    pub places: Vec<Place>,
    pub starts: Option<String>,
    pub notices: Option<String>,
    pub menus: Vec<menus::Row>,
    pub help: Vec<menus::Help>,
    pub over_all: Option<String>,
    pub new_tab: Option<String>,
    pub description: Phrase,
    /// What a network knows the pack these names are in by.
    pub pack: Option<String>,
    pub min_width: u32,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub capabilities: Vec<Capability>,
    pub shortcuts: Vec<view_wire::shortcuts::Declared>,
    pub shared_lanes: Vec<String>,
    pub wire: String,
}

/// A place a view's manifest names (`view_wire::manifest::Place`), its name as each reader reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub route: String,
    pub icon: String,
    pub name: Phrase,
}

/// `bytes`' manifest as the host reads it; empty and 0 for one whose
/// manifest cannot be read (`prepare` refuses those before a seat).
fn manifest_of(chain: &str, bytes: &[u8]) -> Listing {
    (manifest_text(bytes).map(|text| said_by(chain, text))).unwrap_or_default()
}

fn manifest_text(bytes: &[u8]) -> Option<&str> {
    let text = crate::backend::views::section(bytes, view_wire::manifest::MANIFEST_SECTION)?;
    std::str::from_utf8(text).ok()
}

fn said_by(chain: &str, text: &str) -> Listing {
    use view_wire::manifest;
    let says = manifest::says(text);
    let place = |place: manifest::Place| Place {
        name: shown(chain, &says, place.name),
        route: place.route,
        icon: place.icon,
    };
    let row = |row: wire::menus::MenuRow| menus::Row {
        menu: row.menu,
        card: row.card,
        route: row.route,
        icon: row.icon,
        name: shown(chain, &says, row.name),
        about: row.about.map(|about| shown(chain, &says, about)),
    };
    let section = |told: wire::menus::HelpSection| menus::Help {
        title: shown(chain, &says, told.title),
        says: (told.says.into_iter())
            .map(|text| shown(chain, &says, text))
            .collect(),
    };
    manifest::Manifest::parse(text)
        .map(|manifest| Listing {
            name: shown(chain, &says, manifest.name),
            icon: manifest.icon,
            tint: manifest.tint,
            description: shown(chain, &says, manifest.description),
            pack: Some(says.of.clone()).filter(|of| !of.is_empty()),
            min_width: manifest.min_width,
            width: manifest.width,
            height: manifest::height(text),
            capabilities: manifest.capabilities,
            group: manifest::group(text).map(|group| shown(chain, &says, group)),
            order: manifest::order(text),
            doorless: manifest::doorless(text),
            places: manifest::places(text).into_iter().map(place).collect(),
            starts: manifest::starts(text),
            notices: manifest::notices(text),
            menus: manifest::menus(text).into_iter().map(row).collect(),
            help: manifest::help(text).into_iter().map(section).collect(),
            over_all: manifest::over_all(text),
            new_tab: manifest::spot(text, manifest::Spot::NewTab),
            shortcuts: manifest::shortcuts(text),
            shared_lanes: manifest::shared_lanes(text),
            wire: manifest.wire_id,
        })
        .unwrap_or_default()
}

/// `english` of a manifest in the pack its view keeps it in, for whichever reader comes.
fn shown(chain: &str, says: &view_wire::manifest::Says, english: String) -> Phrase {
    let pack = says.text(&english).map(|text| InPack {
        chain: chain.to_owned(),
        of: says.of.clone(),
        name: text.name.clone(),
        lines: text.lines.clone(),
    });
    Phrase::shown(english, pack)
}

fn list_face(program: &'static str, chain: &str, text: &str) -> Listing {
    use view_wire::manifest;
    let listing = said_by(chain, text);
    opens::seen(chain, program, manifest::opens(text));
    opens::takes(
        chain,
        program,
        manifest::takes(text),
        view::level(&listing.wire),
    );
    let says = manifest::says(text);
    let creates = manifest::creates(text).into_iter();
    let creates = creates.map(|label| shown(chain, &says, label)).collect();
    create::seen(chain, program, creates);
    listing
}

fn preload_compiles() -> bool {
    crate::contract::os().limits().preload == crate::contract::Preload::Compile
}

pub fn listing(network: &Network, program: &str) -> Option<Listing> {
    network.view_says(program, Listing::clone)
}

static HOST_CLOCK_ORIGIN: std::sync::OnceLock<rt::time::Instant> = std::sync::OnceLock::new();

/// Microseconds on the host's one clock since its first reading: what an event's and an
/// object's `at_micros` are told on.
pub(crate) fn host_clock_micros(now: rt::time::Instant) -> u64 {
    let origin = *HOST_CLOCK_ORIGIN.get_or_init(|| now);
    u64::try_from(now.saturating_duration_since(origin).as_micros()).unwrap_or(u64::MAX)
}

/// Every seat of `program` holds a drawn view whose manifest says
/// `min_width`, or, with none yet, one is preloaded for its first pane: a
/// WAT view with the five exports whose every tick draws an empty tree.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_for_test(network: &Network, program: &'static str, min_width: u32) {
    seat_drawing_for_test(network, program, min_width, wire::Node::empty());
}

/// `program`'s seat preloaded as far as compiled, its view's manifest saying
/// `name` and `icon` (none when empty): a rail row no pane has opened. Its
/// code is the one [`Roster::listing`] lists, so the pane that claims it
/// starts it at once.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_compiled_for_test(network: &Network, program: &'static str, name: &str, icon: &str) {
    let code = ViewCode::listed_for_test(name, icon, 320);
    seat_slot_for_test(network, program, Slot::Compiled(code));
}

/// `program`'s seat on its way as a roster read's read ahead leaves it:
/// its bytes coming, or all here (`read`) and not shown yet.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_reading_for_test(network: &Network, program: &'static str, read: bool) {
    let total = read.then_some(1);
    seat_slot_for_test(
        network,
        program,
        Slot::Fetching {
            received: u64::from(read),
            total,
        },
    );
}

/// `program`'s seat with its bytes here and its manifest read (`name`):
/// waiting for a loader, or a loader compiling its code (`compiling`).
#[cfg(any(test, feature = "test-support"))]
pub fn seat_listed_for_test(network: &Network, program: &'static str, name: &str, compiling: bool) {
    let listing = Listing {
        name: Phrase::as_is(name.to_owned()),
        ..Default::default()
    };
    network.faces.wear_for_test(program, Some(listing));
    let slot = match compiling {
        true => Slot::Compiling,
        false => Slot::Listed,
    };
    seat_slot_for_test(network, program, slot);
}

/// `program`'s seat with its manifest read: named `name`, in `group`.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_grouped_for_test(network: &Network, program: &'static str, name: &str, group: &str) {
    let listing = Listing {
        name: Phrase::as_is(name.to_owned()),
        group: Some(Phrase::as_is(group.to_owned())),
        ..Default::default()
    };
    network.faces.wear_for_test(program, Some(listing));
    seat_slot_for_test(network, program, Slot::Listed);
}

/// `program`'s seat with its manifest read, which says `lines` ([`view::manifest_for_test`]).
#[cfg(any(test, feature = "test-support"))]
pub fn seat_saying_for_test(network: &Network, program: &'static str, lines: &[(&str, &str)]) {
    let listing = said_by("", &view::manifest_for_test(lines));
    network.faces.wear_for_test(program, Some(listing));
    seat_slot_for_test(network, program, Slot::Listed);
}

/// `program`'s seat with its manifest read: a new window opens `starts` first.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_starting_for_test(network: &Network, program: &'static str, starts: &str) {
    let listing = Listing {
        starts: Some(starts.into()),
        ..Default::default()
    };
    network.faces.wear_for_test(program, Some(listing));
    seat_slot_for_test(network, program, Slot::Listed);
}

/// `program`'s seat with its manifest read: `name`, which lays Spotlight out and asks for `more`
/// beside that.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_spotlight_for_test(
    network: &Network,
    program: &'static str,
    name: &str,
    more: &[wire::methods::Capability],
) {
    let asks = std::iter::once(&wire::methods::Capability::Spotlight).chain(more);
    let listing = Listing {
        name: Phrase::as_is(name.to_owned()),
        description: Phrase::as_is(format!("What {name} does.")),
        capabilities: asks.copied().collect(),
        ..Default::default()
    };
    network.faces.wear_for_test(program, Some(listing));
    seat_slot_for_test(network, program, Slot::Listed);
}

#[cfg(any(test, feature = "test-support"))]
pub fn seat_hearing_for_test(
    network: &Network,
    program: &'static str,
    name: &str,
    shortcuts: Vec<view_wire::shortcuts::Declared>,
) {
    let listing = Listing {
        name: Phrase::as_is(name.to_owned()),
        shortcuts,
        ..Default::default()
    };
    network.faces.wear_for_test(program, Some(listing));
    seat_slot_for_test(network, program, Slot::Listed);
}

#[cfg(any(test, feature = "test-support"))]
pub fn seat_sized_for_test(
    network: &Network,
    program: &'static str,
    width: Option<u32>,
    height: Option<u32>,
) {
    network.sized_for_test(program, width, height);
}

/// `program`'s seat holding a view started from its code, whose manifest says `lines`: what a host
/// that seats every view ahead (`Preload::Seat`, the phone) lists.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_started_for_test(network: &Network, program: &'static str, lines: &[(&str, &str)]) {
    let started = View::started_for_test(network, program, &view::declaring_for_test(lines));
    seat_slot_for_test(network, program, Slot::Ready(Box::new(started)));
}

/// `program`'s seat holding the network's word that it ships no view.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_empty_for_test(network: &Network, program: &'static str) {
    network.faces.wear_for_test(program, None);
    seat_slot_for_test(network, program, Slot::Empty);
}

#[cfg(any(test, feature = "test-support"))]
fn seat_slot_for_test(network: &Network, program: &'static str, slot: Slot) {
    if let Some(listing) = slot.listing() {
        let said = Some(listing.clone());
        network.faces.wear_for_test(program, said);
    }
    let seat = Mounted::seat();
    lock(&seat).slot = slot;
    lock(&network.seats).insert((program, 0), seat);
}

/// `frame` encoded as the string of a WAT `data` segment, and its length.
#[cfg(any(test, feature = "test-support"))]
pub fn wat_frame(frame: &wire::Frame) -> (String, u32) {
    let frame = wire::encode(&crate::render::sent(frame.clone()));
    let bytes = frame.iter().map(|byte| format!("\\{byte:02x}")).collect();
    (bytes, frame.len() as u32)
}

/// [`seat_for_test`], its view drawing `root` on every tick.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_drawing_for_test(
    network: &Network,
    program: &'static str,
    min_width: u32,
    root: wire::Node,
) {
    seat_frame_for_test(
        network,
        program,
        min_width,
        wire::Frame {
            root: Some(root),
            ..Default::default()
        },
    );
}

/// [`seat_for_test`], its view answering every tick with `frame`.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_frame_for_test(
    network: &Network,
    program: &'static str,
    min_width: u32,
    frame: wire::Frame,
) {
    let (bytes, len) = wat_frame(&frame);
    let tick = wire::abi::pack(65536, len);
    let code = view::prepared_for_test(format!(
        r#"(module
            (memory (export "memory") 2)
            (data (i32.const 65536) "{bytes}")
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64) i64.const {tick})
            (func (export "snapshot") (result i64) unreachable)
            (func (export "restore") (param i32 i32) (result i64) unreachable))"#
    ));
    seat_code_for_test(network, program, min_width, code);
}

#[cfg(any(test, feature = "test-support"))]
pub fn seat_drawn_once_for_test(
    network: &Network,
    program: &'static str,
    min_width: u32,
    root: wire::Node,
) {
    let drawn = wire::Frame {
        root: Some(root),
        ..Default::default()
    };
    let unchanged = wire::Frame {
        unchanged: true,
        ..Default::default()
    };
    let code = frames_code(&drawn, 1, &unchanged);
    seat_code_for_test(network, program, min_width, code);
}

/// [`seat_for_test`], its view saying `busy` (out of budget, tick again
/// soon) on its first `busy_ticks` ticks and quiet from then on.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_busy_for_test(
    network: &Network,
    program: &'static str,
    min_width: u32,
    busy_ticks: u32,
) {
    let frame = |busy| wire::Frame {
        root: Some(wire::Node::empty()),
        busy,
        ..Default::default()
    };
    let code = frames_code(&frame(true), busy_ticks, &frame(false));
    seat_code_for_test(network, program, min_width, code);
}

/// [`seat_for_test`], its view drawing `first` on its first tick, saying
/// `busy` (tick again soon), and `then` on every later tick: a view whose
/// first frame is not its settled one.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_frames_for_test(
    network: &Network,
    program: &'static str,
    min_width: u32,
    first: wire::Node,
    then: wire::Node,
) {
    let frame = |root, busy| wire::Frame {
        root: Some(root),
        busy,
        ..Default::default()
    };
    let code = frames_code(&frame(first, true), 1, &frame(then, false));
    seat_code_for_test(network, program, min_width, code);
}

/// A view's code answering its first `first_ticks` ticks with `first` and
/// every later tick with `then`.
#[cfg(any(test, feature = "test-support"))]
pub fn frames_code(first: &wire::Frame, first_ticks: u32, then: &wire::Frame) -> [u8; 32] {
    let (first, first_len) = wat_frame(first);
    let (then, then_len) = wat_frame(then);
    let then_at = 65536 + first_len;
    let pages = (then_at + then_len).div_ceil(65536);
    let first_tick = wire::abi::pack(65536, first_len);
    let then_tick = wire::abi::pack(then_at, then_len);
    view::prepared_for_test(format!(
        r#"(module
            (memory (export "memory") {pages})
            (global $n (mut i32) (i32.const 0))
            (data (i32.const 65536) "{first}")
            (data (i32.const {then_at}) "{then}")
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64)
                global.get $n i32.const 1 i32.add global.set $n
                global.get $n i32.const {first_ticks} i32.le_u
                if (result i64) i64.const {first_tick} else i64.const {then_tick} end)
            (func (export "snapshot") (result i64) unreachable)
            (func (export "restore") (param i32 i32) (result i64) unreachable))"#
    ))
}

/// [`seat_for_test`], its view answering `frames` in order, one per tick,
/// and the last one on every tick after: an `unchanged` frame after a full
/// one is a view with nothing new to show.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_ticking_for_test(
    network: &Network,
    program: &'static str,
    min_width: u32,
    frames: &[wire::Frame],
) {
    seat_ticking_on_for_test(
        crate::contract::runner(),
        network,
        program,
        min_width,
        frames,
    )
}

/// [`seat_ticking_for_test`], its code prepared on and seated by `runner`.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_ticking_on_for_test(
    runner: &Arc<dyn ViewRunner>,
    network: &Network,
    program: &'static str,
    min_width: u32,
    frames: &[wire::Frame],
) {
    let code = view::prepared_on_for_test(runner, ticking_wat("", frames));
    seat_code_on_for_test(runner, network, program, min_width, code);
}

/// [`seat_started_for_test`] on `runner`, its view answering `frames` as [`seat_ticking_for_test`]'s does.
/// Its code is the one [`Roster::listing`] lists, so every other pane of `program` starts of it.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_started_on_for_test(
    runner: &Arc<dyn ViewRunner>,
    network: &Network,
    program: &'static str,
    lines: &[(&str, &str)],
    frames: &[wire::Frame],
) {
    let code = ticking_wat(&view::manifest_section_for_test(lines), frames);
    let code = wat::parse_str(code).expect("the test's view parses");
    let listed = Some(roster::LISTED_FOR_TEST);
    let started = View::started_on_for_test(runner, listed, network, program, &code);
    seat_slot_for_test(network, program, Slot::Ready(Box::new(started)));
}

#[cfg(any(test, feature = "test-support"))]
fn ticking_wat(manifest: &str, frames: &[wire::Frame]) -> String {
    assert!(!frames.is_empty(), "a view answers at least one frame");
    let mut data = String::new();
    let mut arms = String::new();
    for (nth, frame) in frames.iter().enumerate() {
        let (bytes, len) = wat_frame(frame);
        assert!(len < 4096, "test frames fit their pages");
        let at = 65536 + 4096 * nth as u32;
        data += &format!("(data (i32.const {at}) \"{bytes}\")\n");
        let tick = wire::abi::pack(at, len);
        // the nth tick answers the nth frame; the last frame answers the rest
        if nth + 1 < frames.len() {
            arms += &format!(
                "global.get $n i32.const {} i32.le_u if (result i64) i64.const {tick} else ",
                nth + 1
            );
        } else {
            arms += &format!("i64.const {tick}{}", " end".repeat(nth));
        }
    }
    format!(
        r#"(module
            {manifest}
            (memory (export "memory") 2)
            (global $n (mut i32) (i32.const 0))
            {data}
            (func (export "alloc") (param i32) (result i32) i32.const 64)
            (func (export "init"))
            (func (export "tick") (param i32 i32) (result i64)
                global.get $n i32.const 1 i32.add global.set $n
                {arms})
            (func (export "snapshot") (result i64) unreachable)
            (func (export "restore") (param i32 i32) (result i64) unreachable))"#
    )
}

/// The places `program`'s seated views name, as their manifest would.
#[cfg(any(test, feature = "test-support"))]
pub fn name_places_for_test(network: &Network, program: &str, places: &[Place]) {
    let registry = lock(&network.seats);
    for (_, seat) in registry.iter().filter(|((name, _), _)| *name == program) {
        let mut seat = lock(seat);
        let Slot::Ready(view) = &mut seat.slot else {
            panic!("{program} is not seated");
        };
        view.listing.places = places.to_vec();
    }
}

/// The app's own list of notices, handed over as it is outside a test: `carried_notices` says why it
/// is not in one.
#[cfg(any(test, feature = "test-support"))]
pub fn carry_notices_for_test(network: &Network) {
    use crate::backend::notices_view;
    network.give(notices_view::NAME, notices_view::carried());
}

/// An intent `program`'s seat `instance` will hand over on its next update,
/// as a `host.badge` or `link.visit` request would leave it.
#[cfg(any(test, feature = "test-support"))]
pub fn intent_for_test(network: &Network, program: &str, instance: u64, intent: Intent) {
    let registry = network.seats.lock().unwrap();
    let seat = &registry[&(program, instance)];
    let Slot::Ready(view) = &mut seat.lock().unwrap().slot else {
        panic!("{program} is not seated");
    };
    view.intents.push(intent);
}

#[cfg(any(test, feature = "test-support"))]
pub fn answer_for_test(network: &Network, program: &str, instance: u64, request: wire::Request) {
    let registry = network.seats.lock().unwrap();
    let Slot::Ready(view) = &mut registry[&(program, instance)].lock().unwrap().slot else {
        panic!("{program} is not seated");
    };
    view.answer(request, &None);
}

/// `program`'s seat `instance` listens for routes, as its view's
/// `host.route` subscription (request 99) would.
#[cfg(any(test, feature = "test-support"))]
pub fn listen_for_routes_for_test(network: &Network, program: &str, instance: u64) {
    let registry = network.seats.lock().unwrap();
    let Slot::Ready(view) = &mut registry[&(program, instance)].lock().unwrap().slot else {
        panic!("{program} is not seated");
    };
    view.subscribers.add(Topic::Route, 99);
}

#[cfg(any(test, feature = "test-support"))]
pub fn listen_for_returns_for_test(network: &Network, program: &str, instance: u64) {
    let registry = network.seats.lock().unwrap();
    let Slot::Ready(view) = &mut registry[&(program, instance)].lock().unwrap().slot else {
        panic!("{program} is not seated");
    };
    view.subscribers.add(Topic::Return, 97);
}

#[cfg(any(test, feature = "test-support"))]
pub fn follow_items_for_test(network: &Network, program: &str, instance: u64) {
    let registry = network.seats.lock().unwrap();
    let Slot::Ready(view) = &mut registry[&(program, instance)].lock().unwrap().slot else {
        panic!("{program} is not seated");
    };
    view.subscribers.add(Topic::Items, 98);
}

#[cfg(any(test, feature = "test-support"))]
pub fn item_asks_for_test(network: &Network, program: &str, instance: u64) -> Vec<(u64, String)> {
    let registry = network.seats.lock().unwrap();
    let Slot::Ready(view) = &mut registry[&(program, instance)].lock().unwrap().slot else {
        panic!("{program} is not seated");
    };
    (view.asked_items.iter())
        .map(|(ask, route)| (*ask, route.clone()))
        .collect()
}

/// The routes `program`'s seat `instance` was handed, in order.
#[cfg(any(test, feature = "test-support"))]
pub fn routes_for_test(network: &Network, program: &str, instance: u64) -> Vec<String> {
    let registry = network.seats.lock().unwrap();
    let Slot::Ready(view) = &registry[&(program, instance)].lock().unwrap().slot else {
        panic!("{program} is not seated");
    };
    let routed = |event: &wire::Event| match event {
        wire::Event::Response {
            id,
            result: Ok(item),
            ..
        } if view.subscribers.of(Topic::Route).contains(id) => wire::decode(item).ok(),
        _ => None,
    };
    view.ticked_with
        .iter()
        .flatten()
        .filter_map(routed)
        .collect()
}

/// The `says` line of a manifest whose view has each of `texts` in English and in Korean.
#[cfg(any(test, feature = "test-support"))]
pub fn says_for_test(texts: &[(&str, &str)]) -> String {
    let texts = texts.iter().map(|(english, korean)| {
        let name = english.to_lowercase().replace(' ', "_");
        serde_json::json!({ "name": name, "lines": [["en", english], ["ko", korean]] })
    });
    let texts: Vec<_> = texts.collect();
    serde_json::json!({ "of": "tests-view/manifest", "texts": texts }).to_string()
}

/// `english` of a manifest whose view keeps it in a pack that has `korean` too.
#[cfg(any(test, feature = "test-support"))]
pub fn shown_for_test(english: &str, korean: &str) -> Phrase {
    let lines = [("en", english), ("ko", korean)];
    let pack = InPack {
        chain: String::new(),
        of: "tests-view/manifest".into(),
        name: english.to_lowercase().replace(' ', "_"),
        lines: lines.map(|(tag, line)| (tag.into(), line.into())).into(),
    };
    Phrase::shown(english.to_owned(), Some(pack))
}

/// Every drawn view of `program` gives itself `name`, as its manifest
/// would: the rail reads it on its next refresh.
#[cfg(any(test, feature = "test-support"))]
pub fn name_for_test(network: &Network, program: &str, name: &str) {
    for ((seated, _), seat) in lock(&network.seats).iter() {
        if *seated == program
            && let Slot::Ready(view) = &mut lock(seat).slot
        {
            view.listing.name = Phrase::as_is(name.to_owned());
            let said = Some(view.listing.clone());
            network.faces.wear_for_test(seated, said);
        }
    }
}

/// Every drawn view of `program` asks desk windows `width` px wide, as its
/// manifest would.
#[cfg(any(test, feature = "test-support"))]
pub fn width_for_test(network: &Network, program: &str, width: u32) {
    for ((seated, _), seat) in lock(&network.seats).iter() {
        if *seated == program
            && let Slot::Ready(view) = &mut lock(seat).slot
        {
            view.listing.width = Some(width);
        }
    }
}

/// Every seated view of `program` declares `capabilities`, as its
/// manifest would.
#[cfg(any(test, feature = "test-support"))]
pub fn declare_for_test(network: &Network, program: &str, capabilities: &[Capability]) {
    for ((name, _), seat) in network.seats.lock().unwrap().iter() {
        if *name == program
            && let Slot::Ready(view) = &mut lock(seat).slot
        {
            view.listing.capabilities = capabilities.to_vec();
        }
    }
}

/// `program`'s seat `instance` traps: its view keeps its tree but shows a
/// fault from now on, and the seat is woken as a trapping tick would.
#[cfg(any(test, feature = "test-support"))]
pub fn outdated_for_test(network: &Network, program: &str, instance: u64, reason: &str) {
    let registry = network.seats.lock().unwrap();
    let mut locked = registry[&(program, instance)].lock().unwrap();
    locked.outdated = Some(Failure::Refused(noded_client::words::own(reason)));
    locked.wake.send_replace(());
}

#[cfg(any(test, feature = "test-support"))]
pub fn fault_for_test(network: &Network, program: &str, instance: u64) {
    let registry = network.seats.lock().unwrap();
    let mut locked = registry[&(program, instance)].lock().unwrap();
    let Slot::Ready(view) = &mut locked.slot else {
        panic!("{program} is not seated");
    };
    view.fault = Some("trapped for the test".to_owned().into());
    locked.wake.send_replace(());
}

/// The events every tick of `program`'s seated view carried, in order:
/// what the view knew when it drew each frame.
#[cfg(any(test, feature = "test-support"))]
pub fn ticks_for_test(network: &Network, program: &str) -> Vec<Vec<wire::Event>> {
    seated_for_test(network, program, |view| view.ticked_with.clone())
}

/// Whether `program`'s seated view was last told it is on screen
/// (`host.visible`).
#[cfg(any(test, feature = "test-support"))]
pub fn visible_for_test(network: &Network, program: &str) -> bool {
    seated_for_test(network, program, |view| view.visible)
}

/// Where `program`'s seated view was last told its pane is
/// (`host.placement`).
#[cfg(any(test, feature = "test-support"))]
pub fn placement_for_test(network: &Network, program: &str) -> wire::methods::Placement {
    seated_for_test(network, program, |view| view.placement)
}

/// The body `program`'s seated view was last laid out in.
#[cfg(any(test, feature = "test-support"))]
pub fn viewport_for_test(network: &Network, program: &str) -> Option<(f32, f32)> {
    seated_for_test(network, program, |view| view.viewport_sent)
}

/// `read` off the view of `program`'s first seat; it panics unless seated.
#[cfg(any(test, feature = "test-support"))]
fn seated_for_test<T>(network: &Network, program: &str, read: impl FnOnce(&View) -> T) -> T {
    let registry = network.seats.lock().unwrap();
    let seat = registry
        .iter()
        .find(|((name, _), _)| *name == program)
        .map(|(_, seat)| seat.clone())
        .expect("a seat of the program");
    match &seat.lock().unwrap().slot {
        Slot::Ready(view) => read(view),
        _ => panic!("{program} is not seated"),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn seat_code_for_test(
    network: &Network,
    program: &'static str,
    min_width: u32,
    code: [u8; 32],
) {
    seat_code_on_for_test(crate::contract::runner(), network, program, min_width, code)
}

/// [`seat_code_for_test`], its view seated by `runner`, which instantiates
/// every view the seat takes from then on.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_code_on_for_test(
    runner: &Arc<dyn ViewRunner>,
    network: &Network,
    program: &'static str,
    min_width: u32,
    code: [u8; 32],
) {
    let ready = || {
        let mut view = View::instantiate(network, program, runner, code, program).unwrap();
        view.listing.min_width = min_width;
        Slot::Ready(Box::new(view))
    };
    let mut registry = network.seats.lock().unwrap();
    let mut seats: Vec<_> = registry
        .iter()
        .filter(|((name, _), _)| *name == program)
        .map(|(_, seat)| seat.clone())
        .collect();
    if seats.is_empty() {
        seats.push(Mounted::seat());
        registry.insert((program, 0), seats[0].clone());
    }
    for seat in seats {
        let mut locked = seat.lock().unwrap();
        locked.slot = ready();
        let said = locked.slot.listing().cloned();
        network.faces.wear_for_test(program, said);
        locked.wake.send_replace(());
    }
}

#[cfg(test)]
mod listing_tests {
    /// A seated view's manifest is what the product page reads; a program
    /// no seat holds has none.
    #[test]
    fn a_seated_views_listing_is_read_off_its_seat() {
        let network = super::Network::new();
        super::seat_for_test(&network, "listing-test", 640);
        let listing = super::listing(&network, "listing-test").map(|listing| listing.min_width);
        assert_eq!(listing, Some(640));
        assert_eq!(super::listing(&network, "listing-test-unseated"), None);
    }
}
