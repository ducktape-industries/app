//! What one window's chrome draws, derived at the top from the entities it reads: the bar, the
//! sidebar slot's seat, the network rail's tiles, and the states the open menu shows while one of
//! the chrome's menus is open.
use super::{
    Account, Chain, Front, Known, Listed, Net, Notifications, Overlay, Overlays, Popped, Prefs,
    Rail, Seats, Session, SidebarSlot, Slice,
};
use crate::runtime::{RailRow, Seat};
use ducktape_host::backend::AnsweringAgent;
use ducktape_host::session::{
    AccountState, Derived, KnownNetwork, KnownState, Link, Reads, SessionState, Standing,
    networks_of,
};
use gpui_kit::{App, AppContext as _, Entity};
use std::collections::BTreeMap;

#[derive(Clone, PartialEq)]
pub(crate) struct NetworkTile {
    pub(crate) network: KnownNetwork,
    pub(crate) unread: usize,
    pub(crate) connecting: bool,
}

/// The bar's buttons and rows, and the prefs the chrome lays itself out and breathes by.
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
    pub(crate) focused: Option<&'static str>,
    pub(crate) listed: Vec<Listed>,
    pub(crate) rows: Vec<RailRow>,
    pub(crate) badges: BTreeMap<&'static str, i64>,
    pub(crate) networks: Vec<NetworkTile>,
}

impl Bar {
    pub(crate) fn badge(&self, program: &str) -> i64 {
        self.badges.get(program).copied().unwrap_or(0)
    }
}

/// The agent new quickchats on this network open with, and the agents that answer the account
/// here: none while they are read, or why they could not be.
#[derive(Clone, PartialEq)]
pub(crate) struct QuickchatChoice {
    pub(crate) chosen: Option<u64>,
    pub(crate) answering: Option<Result<Vec<AnsweringAgent>, String>>,
}

/// What an open menu of the chrome shows: the states it reads, held only while one is open.
#[derive(Clone, PartialEq)]
pub(crate) struct MenuStates {
    pub(crate) session: SessionState,
    pub(crate) known: KnownState,
    pub(crate) chain: Chain,
    pub(crate) account: AccountState,
    pub(crate) quickchat: QuickchatChoice,
    pub(crate) notices: usize,
    pub(crate) notices_rev: u64,
}

/// Everything one window's chrome draws.
#[derive(Clone, PartialEq)]
pub(crate) struct ChromeDrawn {
    pub(crate) bar: Bar,
    pub(crate) hosted: Option<(u64, Option<Entity<Seat>>)>,
    pub(crate) menu: Option<MenuStates>,
}

/// The entities a window's chrome is derived from.
#[derive(Clone)]
pub(crate) struct ChromeSources {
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
        let (session, account, prefs, known) = (
            reads.read(&self.session).get(),
            reads.read(&self.account).get(),
            reads.read(&self.prefs).get(),
            reads.read(&self.known).get(),
        );
        let (rail, notifications) = (reads.read(&self.rail), reads.read(&self.notifications));
        let (front, popped) = (
            reads.read(&self.front).get(),
            reads.read(&self.popped).get(),
        );
        let open = *reads.read(&self.overlays).get();
        let bar = Bar {
            layout: prefs.layout_or_default(),
            dark: prefs.dark(),
            motion: prefs.motion,
            debug: prefs.debug,
            sidebar_width: prefs.sidebar_width,
            network: session.network.clone(),
            connecting: session.connecting,
            link: session.link.clone(),
            unread: notifications.unread(),
            standing: account.standing(),
            open,
            focused: front.focused,
            listed: [&front.open[..], &popped.open[..]].concat(),
            rows: rail.rows().to_vec(),
            badges: rail.badges().clone(),
            networks: self.network_tiles(known, session, prefs.layout_or_default(), reads),
        };
        let a_menu_is_open = matches!(open, Some(Overlay::Menu(_) | Overlay::Network));
        let menu = a_menu_is_open.then(|| {
            let account_network = reads.read(&self.account).network().to_owned();
            let answering = (account.answering_agents.clone())
                .filter(|answering| answering.network == account_network)
                .map(|answering| answering.read);
            MenuStates {
                session: session.clone(),
                known: known.clone(),
                chain: reads.read(&self.chain).clone(),
                account: account.clone(),
                quickchat: QuickchatChoice {
                    chosen: prefs.quickchat_agents.of(&session.chain),
                    answering,
                },
                notices: notifications.row_count(),
                notices_rev: notifications.entries_rev(),
            }
        });
        ChromeDrawn {
            bar,
            hosted: reads.read(&self.sidebar).hosted().map(|hosted| {
                let seat = reads.read(&self.seats).seat(hosted.instance);
                (hosted.instance, seat)
            }),
            menu,
        }
    }

    fn network_tiles(
        &self,
        known: &KnownState,
        session: &SessionState,
        layout: crate::backend::Layout,
        reads: &Reads,
    ) -> Vec<NetworkTile> {
        if layout == crate::backend::Layout::Headless {
            return Vec::new();
        }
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

    pub(crate) fn derive(self, cx: &mut App) -> Entity<Derived<ChromeDrawn>> {
        cx.new(|cx| {
            let read = self.clone();
            Derived::new(move |reads| read.drawn(reads), cx)
        })
    }
}
