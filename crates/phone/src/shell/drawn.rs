//! What Root's render draws from the owners, derived at the top: one compare-first slice per
//! part, read in render only while its part is on screen, so an owner that moves redraws the
//! window only when what is on screen changes.
use super::join;
use ducktape_host::runtime::RailRow;
#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::session::SyncShown;
use ducktape_host::session::{
    AnsweringAgents, Derived, KnownState, Link, Reads, SessionState, Shared,
};
use gpui_kit::{App, AppContext as _, Entity};
use std::collections::BTreeMap;

/// A tab's header: the network, who reads, and how its node answers.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Heading {
    pub(super) network: String,
    pub(super) chain: String,
    pub(super) me: Option<(u64, String)>,
    pub(super) connected: bool,
    pub(super) connecting: bool,
    pub(super) link: Link,
    pub(super) reaching: String,
    pub(super) error: String,
}

/// What the Account tab draws beyond its heading and the rail's rows.
#[derive(Clone, Default, PartialEq)]
pub(super) struct AccountDrawn {
    /// The session as the Networks rows read it: the one in hand.
    pub(super) networks: SessionState,
    /// The device's known networks and their order.
    pub(super) known: KnownState,
    pub(super) signer_key: String,
    pub(super) keyring: String,
    /// The agents that answer this account, once read on the network in hand.
    pub(super) answering: Option<AnsweringAgents>,
    pub(super) roles: Option<abi::Roles>,
    pub(super) founded: Option<u64>,
}

/// The slices Root's render reads, each made once with the window.
pub(super) struct Drawn {
    heading: Entity<Derived<Heading>>,
    rows: Entity<Derived<Vec<RailRow>>>,
    badges: Entity<Derived<BTreeMap<&'static str, i64>>>,
    unread: Entity<Derived<usize>>,
    joining: Entity<Derived<bool>>,
    debug: Entity<Derived<bool>>,
    account: Entity<Derived<AccountDrawn>>,
    #[cfg(not(target_arch = "wasm32"))]
    sync: Entity<Derived<SyncShown>>,
}

impl Drawn {
    pub(super) fn new(shared: &Shared, cx: &mut App) -> Self {
        Self {
            heading: derive(shared, heading, cx),
            rows: derive(
                shared,
                |shared, reads| reads.read(&shared.rail).rows().to_vec(),
                cx,
            ),
            badges: derive(
                shared,
                |shared, reads| reads.read(&shared.rail).badges().clone(),
                cx,
            ),
            unread: derive(
                shared,
                |shared, reads| reads.read(&shared.notifications).unread(),
                cx,
            ),
            joining: derive(
                shared,
                |shared, reads| join::step(*reads.read(&shared.screen).get()).is_some(),
                cx,
            ),
            debug: derive(
                shared,
                |shared, reads| reads.read(&shared.prefs).get().debug,
                cx,
            ),
            account: derive(shared, account, cx),
            #[cfg(not(target_arch = "wasm32"))]
            sync: derive(
                shared,
                |shared, reads| reads.read(&shared.common.device_sync).get().clone(),
                cx,
            ),
        }
    }

    pub(super) fn heading<'a>(&self, cx: &'a App) -> &'a Heading {
        self.heading.read(cx).get()
    }

    pub(super) fn rows<'a>(&self, cx: &'a App) -> &'a [RailRow] {
        self.rows.read(cx).get()
    }

    pub(super) fn badges<'a>(&self, cx: &'a App) -> &'a BTreeMap<&'static str, i64> {
        self.badges.read(cx).get()
    }

    pub(super) fn unread(&self, cx: &App) -> usize {
        *self.unread.read(cx).get()
    }

    pub(super) fn joining(&self, cx: &App) -> bool {
        *self.joining.read(cx).get()
    }

    pub(super) fn debug(&self, cx: &App) -> bool {
        *self.debug.read(cx).get()
    }

    pub(super) fn account<'a>(&self, cx: &'a App) -> &'a AccountDrawn {
        self.account.read(cx).get()
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn sync<'a>(&self, cx: &'a App) -> &'a SyncShown {
        self.sync.read(cx).get()
    }
}

fn derive<T: PartialEq + 'static>(
    shared: &Shared,
    drawn: fn(&Shared, &Reads) -> T,
    cx: &mut App,
) -> Entity<Derived<T>> {
    let shared = shared.clone();
    cx.new(|cx| Derived::new(move |reads| drawn(&shared, reads), cx))
}

fn heading(shared: &Shared, reads: &Reads) -> Heading {
    let session = reads.read(&shared.session).get();
    let me = reads.read(&shared.account).get().account.clone().flatten();
    Heading {
        network: session.network.clone(),
        chain: session.chain.clone(),
        me,
        connected: session.connected,
        connecting: session.connecting,
        link: session.link.clone(),
        reaching: session.reaching.clone(),
        error: session.error.clone(),
    }
}

fn account(shared: &Shared, reads: &Reads) -> AccountDrawn {
    let session = reads.read(&shared.session).get();
    let account = reads.read(&shared.account);
    let node = reads.read(&shared.chain).node.as_ref();
    let answering = (account.get().answering_agents.clone())
        .filter(|answering| answering.network == account.network());
    AccountDrawn {
        networks: SessionState {
            connected: session.connected,
            connected_rpc: session.connected_rpc.clone(),
            verify_everything: session.verify_everything,
            network: session.network.clone(),
            chain: session.chain.clone(),
            ..SessionState::default()
        },
        known: reads.read(&shared.known).get().clone(),
        signer_key: account.get().signer_key().to_owned(),
        keyring: account.keyring().to_owned(),
        answering,
        roles: node.map(|node| node.roles.clone()),
        founded: node.map(|node| node.time),
    }
}
