//! What one window's chrome draws, derived at the top from the entities it reads, one slice per
//! part that draws alone: the tools (`ChromeDrawn`: the buttons, the tabs where the layout has
//! them, and what the open menu shows), the network rail, the sidebar's head, and the frame that
//! lays them out around its slot's seat.
use super::{
    Account, Chain, Front, Known, Listed, Net, Notifications, Overlay, Overlays, Popover, Popped,
    Prefs, Rail, Seats, Session, SidebarSlot, Slice,
};
use crate::backend::Retype;
use crate::runtime::notify::EntriesRev;
use crate::runtime::{Door, RailRow, Seat, Ships};
use crate::shell::WindowKind;
use ducktape_host::session::{
    Derived, KnownNetwork, KnownState, Link, Reads, SessionState, Standing, networks_of,
};
use gpui_kit::{App, AppContext as _, Entity};
use std::collections::BTreeMap;

#[derive(Clone, PartialEq)]
pub(crate) struct NetworkTile {
    pub(crate) network: KnownNetwork,
    pub(crate) unread: usize,
    pub(crate) connecting: bool,
}

/// The programs as the bar's tabs draw them: empty where no tab is drawn.
#[derive(Clone, Default, PartialEq)]
pub(crate) struct Tabs {
    pub(crate) focused: Option<&'static str>,
    pub(crate) listed: Vec<Listed>,
    pub(crate) rows: Vec<RailRow>,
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
    pub(crate) layout: crate::backend::Layout,
    pub(crate) dark: bool,
    pub(crate) motion: bool,
    pub(crate) debug: bool,
    pub(crate) sidebar_width: Option<f32>,
    pub(crate) network: String,
    pub(crate) connecting: bool,
    pub(crate) link: Link,
    pub(crate) unread: usize,
    pub(crate) standing: Standing,
    pub(crate) open: Option<Overlay>,
    pub(crate) tabs: Tabs,
}

/// What the node's menu shows.
#[derive(Clone, PartialEq)]
pub(crate) struct NodeStates {
    pub(crate) link: Link,
    pub(crate) network: String,
    pub(crate) connected_rpc: String,
    pub(crate) networks: Vec<KnownNetwork>,
    pub(crate) chain: Chain,
    pub(crate) view: Option<&'static str>,
}

/// What the open menu of the chrome shows, held only while it is open.
#[derive(Clone, PartialEq)]
pub(crate) enum MenuStates {
    Node(Box<NodeStates>),
    Account {
        retype: Option<Retype>,
        view: Option<&'static str>,
        others: Vec<(&'static str, String)>,
    },
    Notifications {
        rev: EntriesRev,
        rows: Vec<RailRow>,
    },
    Networks(Vec<KnownNetwork>),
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
    pub(crate) open: Option<usize>,
    pub(crate) tiles: Vec<NetworkTile>,
}

/// The sidebar's head.
#[derive(Clone, PartialEq)]
pub(crate) struct HeadDrawn {
    pub(crate) dark: bool,
    pub(crate) network: String,
}

/// What lays the parts out, and the view in the sidebar's slot, once it has one, with its seat,
/// once it is seated.
#[derive(Clone, PartialEq)]
pub(crate) struct ChromeFrame {
    pub(crate) layout: crate::backend::Layout,
    pub(crate) dark: bool,
    pub(crate) hosted: Option<(u64, Option<Entity<Seat>>)>,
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
    pub(crate) overlays: Entity<Overlays>,
    pub(crate) front: Entity<Slice<Front>>,
    pub(crate) popped: Entity<Slice<Popped>>,
    pub(crate) sidebar: Entity<SidebarSlot>,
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
        let layout = prefs.layout_or_default();
        let open = *reads.read(&self.overlays).get();
        let tabbed = match (self.kind, layout) {
            (_, crate::backend::Layout::Sidebar) => false,
            (kind, _) => kind == WindowKind::Console,
        };
        ChromeDrawn {
            bar: Bar {
                layout,
                dark: prefs.dark(),
                motion: prefs.motion,
                debug: prefs.debug,
                sidebar_width: prefs.sidebar_width,
                network: session.network.clone(),
                connecting: session.connecting,
                link: session.link.clone(),
                unread: reads.read(&self.notifications).unread(),
                standing: reads.read(&self.account).get().standing(),
                open,
                tabs: match tabbed {
                    true => self.tabs(reads),
                    false => Tabs::default(),
                },
            },
            menu: self.menu(open, reads),
        }
    }

    fn tabs(&self, reads: &Reads) -> Tabs {
        let (rail, front) = (reads.read(&self.rail), reads.read(&self.front).get());
        let popped = reads.read(&self.popped).get();
        Tabs {
            focused: front.focused,
            listed: [&front.open[..], &popped.open[..]].concat(),
            rows: rail.rows().to_vec(),
            badges: rail.badges().clone(),
        }
    }

    fn menu(&self, open: Option<Overlay>, reads: &Reads) -> Option<MenuStates> {
        Some(match open? {
            Overlay::Menu(Popover::Node) => {
                let session = reads.read(&self.session).get();
                MenuStates::Node(Box::new(NodeStates {
                    link: session.link.clone(),
                    network: session.network.clone(),
                    connected_rpc: session.connected_rpc.clone(),
                    networks: networks_of(reads.read(&self.known).get(), session),
                    chain: reads.read(&self.chain).clone(),
                    view: self.role_view(abi::role::VALIDATORS, reads),
                }))
            }
            Overlay::Menu(Popover::Account) => {
                let view = self.role_view(abi::role::PROGRAMS, reads);
                let others = (reads.read(&self.rail).rows().iter()).filter(|row| {
                    let ships_a_view = row.ships == Ships::View;
                    let in_settings = row.door == Door::Settings;
                    in_settings & ships_a_view & (Some(row.program) != view)
                });
                MenuStates::Account {
                    retype: reads.read(&self.account).get().retypes_words(),
                    view,
                    others: others.map(|row| (row.program, row.label.clone())).collect(),
                }
            }
            Overlay::Menu(Popover::Notifications) => {
                let notifications = reads.read(&self.notifications);
                MenuStates::Notifications {
                    rev: notifications.entries_rev().clone(),
                    rows: reads.read(&self.rail).rows().to_vec(),
                }
            }
            Overlay::Network => MenuStates::Networks(networks_of(
                reads.read(&self.known).get(),
                reads.read(&self.session).get(),
            )),
            _ => return None,
        })
    }

    fn role_view(&self, role: &str, reads: &Reads) -> Option<&'static str> {
        let node = reads.read(&self.chain).node.as_ref()?;
        let program = crate::runtime::intern(node.roles.bound(role).ok()?);
        let ships_a_view = |row: &&RailRow| (row.program == program) & (row.ships == Ships::View);
        (reads.read(&self.rail).rows().iter())
            .find(ships_a_view)
            .map(|row| row.program)
    }

    fn networks_drawn(&self, reads: &Reads) -> NetworksDrawn {
        let prefs = reads.read(&self.prefs).get();
        let railed = match (self.kind, prefs.layout_or_default()) {
            (_, crate::backend::Layout::Headless) => false,
            (kind, _) => kind == WindowKind::Console,
        };
        NetworksDrawn {
            dark: prefs.dark(),
            open: match *reads.read(&self.overlays).get() {
                Some(Overlay::Menu(Popover::NetworkTile(at))) => Some(at),
                _ => None,
            },
            tiles: match railed {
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
        }
    }

    fn frame_drawn(&self, reads: &Reads) -> ChromeFrame {
        let prefs = reads.read(&self.prefs).get();
        ChromeFrame {
            layout: prefs.layout_or_default(),
            dark: prefs.dark(),
            hosted: reads.read(&self.sidebar).hosted().map(|hosted| {
                let seat = reads.read(&self.seats).seat(hosted.instance);
                (hosted.instance, seat)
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
