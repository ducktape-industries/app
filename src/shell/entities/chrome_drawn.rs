//! What one window's chrome draws, derived at the top from the entities it reads, one slice per
//! part that draws alone: the tools (`ChromeDrawn`: the buttons, the tabs where the layout has
//! them, and what the open menu shows), the network rail, the sidebar's head, and the frame that
//! lays them out around its slot's seat.
use super::{
    Account, Chain, Front, Hosted, Known, Listed, Net, Notifications, Overlay, Overlays, Popover,
    Popped, Prefs, Rail, SeatSlot, Seats, Session, Slice,
};
use crate::backend::Retype;
use crate::runtime::menus::ProgramRow;
use crate::runtime::{RailRow, Seat, Shown};
use crate::shell::WindowKind;
use crate::shell::layouts::DrawnLayout;
use ducktape_host::session::{
    Derived, Down, KnownNetwork, KnownState, LeadsIn, Link, Reads, SessionState, Silence, Standing,
    networks_of,
};
use gpui_kit::{App, AppContext as _, Entity};
use std::collections::BTreeMap;
use view_wire::menus::Menu;

#[derive(Clone, PartialEq)]
pub(crate) struct NetworkTile {
    pub(crate) network: KnownNetwork,
    pub(crate) awaits_the_mark: bool,
    /// The app reaches for it again: its mark breathes.
    pub(crate) reached_for: bool,
    pub(crate) unread: usize,
    pub(crate) connecting: bool,
}

/// How the node in use is away, where the desk does not say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Away {
    /// The app reaches for it again by itself.
    ReachedFor,
    /// It refused the app or is not running, and only a person's press brings it back.
    Refused,
}

/// The network in use once only a person's press brings its node back, and its tile, where the rail has one for it.
#[derive(Clone, PartialEq)]
pub(crate) struct Refused {
    pub(crate) tile: Option<(usize, KnownNetwork)>,
    pub(crate) network: String,
    pub(crate) link: Link,
}

/// The programs as the bar's tabs draw them: empty where no tab is drawn.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Tabs {
    pub(crate) focused: Option<&'static str>,
    pub(crate) listed: Vec<Listed>,
    pub(crate) rows: Vec<RailRow>,
    /// The programs could not be read, and the desk says why.
    pub(crate) unread: bool,
    pub(crate) badges: BTreeMap<&'static str, i64>,
}

impl Tabs {
    pub(crate) fn badge(&self, program: &str) -> i64 {
        self.badges.get(program).copied().unwrap_or(0)
    }
}

/// The bar's buttons and tabs, and the prefs the chrome lays itself out and breathes by.
#[derive(Clone, PartialEq)]
pub(crate) struct Bar {
    pub(crate) layout: DrawnLayout,
    pub(crate) dark: bool,
    pub(crate) motion: bool,
    pub(crate) debug: bool,
    pub(crate) sidebar_width: Option<f32>,
    pub(crate) network: String,
    /// Another node than the one in use is reached for.
    pub(crate) switching: bool,
    pub(crate) link: Link,
    pub(crate) unread: usize,
    pub(crate) standing: Standing,
    pub(crate) open: Option<Overlay>,
    pub(crate) away: Option<Away>,
    pub(crate) tabs: Tabs,
}

/// What the node's menu shows.
#[derive(Clone, PartialEq)]
pub(crate) struct NodeStates {
    pub(crate) link: Link,
    pub(crate) own_node: Option<Down>,
    pub(crate) network: String,
    pub(crate) connected_rpc: String,
    pub(crate) networks: Vec<KnownNetwork>,
    /// The wall second the node last answered, while it does not.
    pub(crate) heard: Option<i64>,
    pub(crate) rows: Vec<ProgramRow>,
}

/// What the open menu of the chrome shows, held only while it is open.
#[derive(Clone, PartialEq)]
pub(crate) enum MenuStates {
    Node(Box<NodeStates>),
    Account {
        retype: Option<Retype>,
        rows: Vec<ProgramRow>,
    },
    /// The view that lists them, none until it is seated.
    Notifications(Option<Box<SeatDrawn>>),
    Networks(Vec<KnownNetwork>, LeadsIn),
}

/// A seat in the open menu, and all that is drawn of it: the menu is drawn anew as any of it moves.
#[derive(Clone, PartialEq)]
pub(crate) struct SeatDrawn {
    pub(crate) seat: Entity<Seat>,
    shown: Shown,
}

impl SeatDrawn {
    fn of(seat: Entity<Seat>, reads: &Reads) -> Self {
        let shown = reads.read(&seat).shown();
        Self { seat, shown }
    }
}

/// Everything one window's tools draw.
#[derive(Clone, PartialEq)]
pub(crate) struct ChromeDrawn {
    pub(crate) bar: Bar,
    pub(crate) menu: Option<MenuStates>,
}

/// The network rail: its tiles, and the one whose menu is open.
#[derive(Clone, PartialEq)]
pub(crate) struct NetworksDrawn {
    pub(crate) dark: bool,
    pub(crate) motion: bool,
    pub(crate) open: Option<usize>,
    /// What stands beside the tile of the network in use while it is open, where a bar leaves the name out.
    pub(crate) leads_in: Option<LeadsIn>,
    pub(crate) tiles: Vec<NetworkTile>,
}

/// The sidebar's head.
#[derive(Clone, PartialEq)]
pub(crate) struct HeadDrawn {
    pub(crate) dark: bool,
    pub(crate) network: String,
    /// How its node is away, while the app reaches for it again.
    pub(crate) away: Option<Link>,
    /// What stands under the network's name, while it is open.
    pub(crate) open: Option<LeadsIn>,
}

/// What lays the parts out: the view in the sidebar's slot, with its seat once the network's programs could be read, and
/// how the node in use is away, with the refusal or the silence the sidebar says over its rows.
#[derive(Clone, PartialEq)]
pub(crate) struct ChromeFrame {
    pub(crate) layout: DrawnLayout,
    pub(crate) dark: bool,
    pub(crate) hosted: Option<(u64, Option<Entity<Seat>>)>,
    pub(crate) away: Option<Away>,
    pub(crate) refused: Option<Refused>,
    pub(crate) silence: Option<(String, Silence)>,
}

/// The entities a window's chrome is derived from.
#[derive(Clone)]
pub(crate) struct ChromeSources {
    pub(crate) kind: WindowKind,
    pub(crate) session: Entity<Session>,
    pub(crate) chain: Entity<Chain>,
    pub(crate) account: Entity<Account>,
    pub(crate) rail: Entity<Rail>,
    pub(crate) notifications: Entity<Notifications>,
    pub(crate) prefs: Entity<Slice<Prefs>>,
    pub(crate) layout: Entity<Derived<DrawnLayout>>,
    pub(crate) overlays: Entity<Overlays>,
    pub(crate) front: Entity<Slice<Front>>,
    pub(crate) popped: Entity<Slice<Popped>>,
    pub(crate) sidebar: Entity<SeatSlot>,
    pub(crate) bell: Entity<SeatSlot>,
    pub(crate) seats: Entity<Seats>,
    pub(crate) held_nets: Entity<Slice<Vec<Net>>>,
    pub(crate) known: Entity<Known>,
}

impl ChromeSources {
    fn drawn(&self, reads: &Reads) -> ChromeDrawn {
        let (session, prefs) = (
            reads.read(&self.session).get(),
            reads.read(&self.prefs).get(),
        );
        let layout = *reads.read(&self.layout).get();
        let open = *reads.read(&self.overlays).get();
        let tabbed = self.kind == WindowKind::Console && layout == DrawnLayout::Bar;
        ChromeDrawn {
            bar: Bar {
                layout,
                dark: prefs.dark(),
                motion: prefs.motion,
                debug: prefs.debug,
                sidebar_width: prefs.sidebar_width,
                network: session.network.clone(),
                switching: session.reaches_elsewhere(),
                link: reads.read(&self.rail).link_shown(&session.link),
                unread: reads.read(&self.notifications).unread(),
                standing: reads.read(&self.account).get().standing(),
                open,
                away: self.away(reads),
                tabs: match tabbed {
                    true => self.tabs(reads),
                    false => Tabs::default(),
                },
            },
            menu: self.menu(open, reads),
        }
    }

    fn away(&self, reads: &Reads) -> Option<Away> {
        let (session, rail) = (reads.read(&self.session).get(), reads.read(&self.rail));
        if session.reaches_elsewhere() || rail.says_away(&session.link) {
            return None;
        }
        match rail.link_shown(&session.link) {
            Link::Away(_) => Some(Away::ReachedFor),
            Link::Disconnected(_) | Link::Unled(_) => Some(Away::Refused),
            Link::Down(down) => Some(match down.waits_for_a_press() {
                true => Away::Refused,
                false => Away::ReachedFor,
            }),
            Link::Connected | Link::Unheard => None,
        }
    }

    /// How the node in use is away, while the app reaches for it again.
    fn reached_for(&self, reads: &Reads) -> Option<Link> {
        let link = (reads.read(&self.rail)).link_shown(&reads.read(&self.session).get().link);
        (self.away(reads) == Some(Away::ReachedFor)).then_some(link)
    }

    fn refused(&self, reads: &Reads) -> Option<Refused> {
        let layout = *reads.read(&self.layout).get();
        let column = self.kind == WindowKind::Console && layout != DrawnLayout::Bar;
        let refused = column && self.away(reads) == Some(Away::Refused);
        refused.then(|| {
            let session = reads.read(&self.session).get();
            let networks = networks_of(reads.read(&self.known).get(), session);
            Refused {
                tile: (networks.into_iter().enumerate()).find(|(_, network)| network.current()),
                network: session.network.clone(),
                link: session.link.clone(),
            }
        })
    }

    fn tabs(&self, reads: &Reads) -> Tabs {
        let (rail, front) = (reads.read(&self.rail), reads.read(&self.front).get());
        let popped = reads.read(&self.popped).get();
        Tabs {
            focused: front.focused,
            listed: [&front.open[..], &popped.open[..]].concat(),
            rows: rail.rows().to_vec(),
            unread: rail.unread(),
            badges: rail.badges().clone(),
        }
    }

    fn menu(&self, open: Option<Overlay>, reads: &Reads) -> Option<MenuStates> {
        Some(match open? {
            Overlay::Menu(Popover::Node) => {
                let session = reads.read(&self.session).get();
                let link = reads.read(&self.rail).link_shown(&session.link);
                let chain = reads.read(&self.chain);
                let has_answered = chain.node.is_some();
                let is_silent = link.is_away();
                MenuStates::Node(Box::new(NodeStates {
                    heard: (has_answered & is_silent).then_some(chain.heard),
                    link,
                    own_node: match &session.link {
                        Link::Down(down) => Some(down.clone()),
                        _ => None,
                    },
                    network: session.network.clone(),
                    connected_rpc: session.connected_rpc.clone(),
                    networks: networks_of(reads.read(&self.known).get(), session),
                    rows: reads.read(&self.rail).placed().menu(Menu::Node),
                }))
            }
            Overlay::Menu(Popover::Account) => MenuStates::Account {
                retype: reads.read(&self.account).get().retypes_words(),
                rows: reads.read(&self.rail).placed().menu(Menu::Account),
            },
            Overlay::Menu(Popover::Notifications) => {
                let listed = reads.read(&self.bell).hosted();
                let seat = |hosted: Hosted| reads.read(&self.seats).seat(hosted.instance);
                let listed = listed.and_then(seat);
                MenuStates::Notifications(listed.map(|seat| Box::new(SeatDrawn::of(seat, reads))))
            }
            Overlay::Network => MenuStates::Networks(
                networks_of(
                    reads.read(&self.known).get(),
                    reads.read(&self.session).get(),
                ),
                self.leads_in(reads),
            ),
            _ => return None,
        })
    }

    fn leads_in(&self, reads: &Reads) -> LeadsIn {
        LeadsIn::of(
            reads.read(&self.session).get(),
            reads.read(&self.known).get(),
            reads.read(&self.account).get(),
            reads.read(&self.rail).placed(),
        )
    }

    /// What leads in, while it is open where the chrome is drawn so.
    fn leads_in_open(&self, under_a_bar: bool, reads: &Reads) -> Option<LeadsIn> {
        let has_a_bar = *reads.read(&self.layout).get() == DrawnLayout::Bar;
        let open = *reads.read(&self.overlays).get();
        let is_open = open == Some(Overlay::Menu(Popover::LeadsIn));
        (is_open & (has_a_bar == under_a_bar)).then(|| self.leads_in(reads))
    }

    fn networks_drawn(&self, reads: &Reads) -> NetworksDrawn {
        let prefs = reads.read(&self.prefs).get();
        NetworksDrawn {
            dark: prefs.dark(),
            motion: prefs.motion,
            open: match *reads.read(&self.overlays).get() {
                Some(Overlay::Menu(Popover::NetworkTile(at))) => Some(at),
                _ => None,
            },
            leads_in: self.leads_in_open(true, reads),
            tiles: match self.kind == WindowKind::Console {
                true => self.network_tiles(
                    reads.read(&self.known).get(),
                    reads.read(&self.session).get(),
                    reads,
                ),
                false => Vec::new(),
            },
        }
    }

    fn network_tiles(
        &self,
        known: &KnownState,
        session: &SessionState,
        reads: &Reads,
    ) -> Vec<NetworkTile> {
        let nets = reads.read(&self.held_nets).get();
        let unlisted = reads.read(&self.rail).unread();
        let reached_for = self.away(reads) == Some(Away::ReachedFor);
        networks_of(known, session)
            .into_iter()
            .map(|network| {
                let chain = network.chain();
                let held = nets.iter().find(|net| {
                    let state = reads.read(&net.session).get();
                    let same_chain = chain.as_deref() == Some(state.chain.as_str());
                    let its_node = (network.nodes.iter())
                        .any(|node| node.url == state.connected_rpc || node.url == state.reaching);
                    same_chain || its_node
                });
                NetworkTile {
                    awaits_the_mark: unlisted && network.current(),
                    reached_for: reached_for && network.current(),
                    unread: held.map_or(0, |net| reads.read(&net.notifications).unread()),
                    connecting: held.is_some_and(|net| reads.read(&net.session).get().connecting),
                    network,
                }
            })
            .collect()
    }

    fn head_drawn(&self, reads: &Reads) -> HeadDrawn {
        HeadDrawn {
            dark: reads.read(&self.prefs).get().dark(),
            network: reads.read(&self.session).get().network.clone(),
            away: self.reached_for(reads),
            open: self.leads_in_open(false, reads),
        }
    }

    fn frame_drawn(&self, reads: &Reads) -> ChromeFrame {
        let prefs = reads.read(&self.prefs).get();
        let unread = reads.read(&self.rail).unread();
        ChromeFrame {
            layout: *reads.read(&self.layout).get(),
            dark: prefs.dark(),
            hosted: reads.read(&self.sidebar).hosted().map(|hosted| {
                let seat = reads.read(&self.seats).seat(hosted.instance);
                (hosted.instance, seat.filter(|_| !unread))
            }),
            away: self.away(reads),
            refused: self.refused(reads),
            silence: self.reached_for(reads).and_then(|link| {
                let network = reads.read(&self.session).get().network.clone();
                Some((network, link.silence()?.clone()))
            }),
        }
    }

    fn slice<T: PartialEq + 'static>(
        &self,
        drawn: fn(&Self, &Reads) -> T,
        cx: &mut App,
    ) -> Entity<Derived<T>> {
        let read = self.clone();
        cx.new(|cx| Derived::new(move |reads| drawn(&read, reads), cx))
    }

    pub(crate) fn derive(&self, cx: &mut App) -> Entity<Derived<ChromeDrawn>> {
        self.slice(Self::drawn, cx)
    }

    pub(crate) fn networks(&self, cx: &mut App) -> Entity<Derived<NetworksDrawn>> {
        self.slice(Self::networks_drawn, cx)
    }

    pub(crate) fn head(&self, cx: &mut App) -> Entity<Derived<HeadDrawn>> {
        self.slice(Self::head_drawn, cx)
    }

    pub(crate) fn frame(&self, cx: &mut App) -> Entity<Derived<ChromeFrame>> {
        self.slice(Self::frame_drawn, cx)
    }
}
