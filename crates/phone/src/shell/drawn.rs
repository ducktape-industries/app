//! What Root's render draws from the owners, derived at the top: one compare-first slice per
//! part, read in render only while its part is on screen, so an owner that moves redraws the
//! window only when what is on screen changes.
use super::{Root, join};
use ducktape_host::locale::Phrase;
use ducktape_host::runtime::devices::{Allowed, allowed_on};
use ducktape_host::runtime::menus::Placed;
use ducktape_host::runtime::{ProgramList, RailRow};
use ducktape_host::session::{
    Adding, CardNames, Derived, End, KnownState, Link, Over, Reads, SessionState, Shared, Standing,
};
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription};
use std::collections::BTreeMap;

/// A tab's header: the network, who reads, and how its node answers.
#[derive(Clone, Default, PartialEq)]
pub(super) struct Heading {
    pub(super) network: String,
    pub(super) mark: ducktape_host::render::Worn,
    pub(super) chain: String,
    pub(super) me: Option<(u64, String)>,
    pub(super) face: ducktape_host::render::Worn,
    pub(super) connected: bool,
    pub(super) connecting: bool,
    pub(super) link: Link,
    pub(super) reaching: Phrase,
    pub(super) error: Phrase,
    pub(super) ended: Option<End>,
}

impl Heading {
    /// Its node went away, and the app reaches for it again by itself.
    pub(super) fn reached_for(&self) -> bool {
        self.connected && self.ended.is_none() && self.link.silence().is_some()
    }

    /// Its node refused the app, and only a person asks it again.
    pub(super) fn refused(&self) -> bool {
        let is_asked = self.connected && !self.connecting && self.ended.is_none();
        is_asked && self.link.given_up()
    }
}

/// What the Settings tab and a network's page draw beyond the heading and the rail's rows.
#[derive(Clone, Default, PartialEq)]
pub(super) struct AccountDrawn {
    pub(super) networks: SessionState,
    /// The device's known networks and their order.
    pub(super) known: KnownState,
    pub(super) signer_key: String,
    /// The node says this phone's key holds no account.
    pub(super) without_an_account: bool,
    pub(super) keyring: String,
    /// What the network's programs put in the app's own places.
    pub(super) placed: Placed,
    /// The network's views allowed the camera or microphone.
    pub(super) allowed: Vec<Allowed>,
}

/// The slices Root's render reads, each made once with the window.
pub(super) struct Drawn {
    heading: Entity<Derived<Heading>>,
    rows: Entity<Derived<Vec<RailRow>>>,
    badges: Entity<Derived<BTreeMap<&'static str, i64>>>,
    list: Entity<Derived<ProgramList>>,
    unread: Entity<Derived<usize>>,
    joining: Entity<Derived<bool>>,
    over: Entity<Derived<Option<Over>>>,
    debug: Entity<Derived<bool>>,
    account: Entity<Derived<AccountDrawn>>,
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
            list: derive(shared, |shared, reads| reads.read(&shared.rail).list(), cx),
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
            joining: derive(shared, joining, cx),
            over: derive(shared, over, cx),
            debug: derive(
                shared,
                |shared, reads| reads.read(&shared.prefs).get().debug,
                cx,
            ),
            account: derive(shared, account, cx),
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

    pub(super) fn list(&self, cx: &App) -> ProgramList {
        *self.list.read(cx).get()
    }

    pub(super) fn unread(&self, cx: &App) -> usize {
        *self.unread.read(cx).get()
    }

    pub(super) fn joining(&self, cx: &App) -> bool {
        *self.joining.read(cx).get()
    }

    pub(super) fn over<'a>(&self, cx: &'a App) -> Option<&'a Over> {
        self.over.read(cx).get().as_ref()
    }

    pub(super) fn debug(&self, cx: &App) -> bool {
        *self.debug.read(cx).get()
    }

    pub(super) fn as_networks_change(
        &self,
        told: fn(&mut Root, &mut Context<Root>),
        cx: &mut Context<Root>,
    ) -> Subscription {
        cx.observe(&self.account, move |root, _, cx| told(root, cx))
    }

    pub(super) fn account<'a>(&self, cx: &'a App) -> &'a AccountDrawn {
        self.account.read(cx).get()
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

pub(super) fn card_names(
    shared: &Shared,
    program: &'static str,
    cx: &mut App,
) -> Entity<Derived<CardNames>> {
    let shared = shared.clone();
    cx.new(|cx| {
        Derived::new(
            move |reads| {
                reads.read(&shared.rail).card_names(
                    program,
                    reads.read(&shared.session).get(),
                    reads.read(&shared.known).get(),
                    ducktape_host::locale::read(reads),
                )
            },
            cx,
        )
    })
}

/// What "Add a device" draws, for as long as its sheet is up.
pub(super) fn adding(shared: &Shared, cx: &mut App) -> Entity<Derived<Adding>> {
    let adding = |shared: &Shared, reads: &Reads| {
        reads.read(&shared.known);
        Adding::of(
            reads.read(&shared.session),
            reads.read(&shared.account),
            reads.read(&shared.rail).placed(),
        )
    };
    derive(shared, adding, cx)
}

fn heading(shared: &Shared, reads: &Reads) -> Heading {
    let session = reads.read(&shared.session).get();
    let known = reads.read(&shared.known).get();
    let me = reads.read(&shared.account).get().account.clone().flatten();
    let face = (me.as_ref()).map(|(number, _)| known.face_in(session, *number));
    Heading {
        network: session.network.clone(),
        mark: known.worn_in(session),
        chain: session.chain.clone(),
        me,
        face: face.unwrap_or_default(),
        connected: session.connected,
        connecting: session.connecting,
        link: session.link.clone(),
        reaching: known.named(&session.reaching),
        error: session.error.clone(),
        ended: known.end_in(session),
    }
}

fn over(shared: &Shared, reads: &Reads) -> Option<Over> {
    let known = reads.read(&shared.known).get();
    let session = reads.read(&shared.session).get();
    let nodes = reads.read(&shared.common.local_nodes).shown();
    let (screen, list) = (
        *reads.read(&shared.screen).get(),
        reads.read(&shared.rail).list(),
    );
    Over::of(screen, (known, session), list, &nodes)
}

fn joining(shared: &Shared, reads: &Reads) -> bool {
    join::step(*reads.read(&shared.screen).get()).is_some()
}

fn account(shared: &Shared, reads: &Reads) -> AccountDrawn {
    let SessionState {
        connected,
        connected_rpc,
        verify_everything,
        network,
        chain,
        link,
        reaching,
        unreached,
        direct,
        connecting: _,
        join_verify: _,
        founded: _,
        genesis: _,
        endpoint: _,
        endpoint_error: _,
        other_chain: _,
        error: _,
    } = reads.read(&shared.session).get();
    let account = reads.read(&shared.account);
    AccountDrawn {
        networks: SessionState {
            connected: *connected,
            connected_rpc: connected_rpc.clone(),
            verify_everything: *verify_everything,
            network: network.clone(),
            chain: chain.clone(),
            link: link.clone(),
            reaching: reaching.clone(),
            unreached: unreached.clone(),
            direct: direct.clone(),
            ..SessionState::default()
        },
        known: reads.read(&shared.known).get().clone(),
        signer_key: account.get().signer_key().to_owned(),
        without_an_account: account.get().standing() == Standing::NoAccount,
        keyring: account.keyring().to_owned(),
        placed: reads.read(&shared.rail).placed().clone(),
        allowed: allowed_on(reads.read(&shared.common.allowed).get(), chain),
    }
}
