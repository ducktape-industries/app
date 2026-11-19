//! The node in hand: reached, followed through its heads socket, switched, left. `Session`
//! holds what the shell draws of it and owns the work that moves it, each a task dropped with
//! the attempt it belongs to; it writes `Chain` from each head and each status answered.

use super::{Account, Chain, Screen, Slice, on_runtime, spawn_on_runtime};
use crate::backend;
use crate::runtime::{Roster, notify};
use futures::future::LocalBoxFuture;
use futures::stream::LocalBoxStream;
use futures::{FutureExt as _, StreamExt as _};
use gpui_kit::{Context, Entity, EventEmitter, Task};
use std::rc::Rc;

/// The session's compared value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionState {
    /// A node answered and is polled; true through a switch in flight.
    pub connected: bool,
    /// A connect attempt is out.
    pub connecting: bool,
    /// The node that attempt reaches for: the address it was started
    /// with, whatever is typed since. Empty when none is out.
    pub reaching: String,
    pub link: Link,
    /// The node the views are on.
    pub connected_rpc: String,
    pub verify_everything: bool,
    pub join_verify: bool,
    pub network: String,
    /// The chain id `duck://` links carry, `<network>#<salt>`
    /// ([`ducklink::ChainId`]); the network's name alone when its genesis
    /// yields none.
    pub chain: String,
    /// The node address being typed or tried.
    pub endpoint: String,
    /// The typed address refused before it was tried ([`noded_client::endpoint::ENDPOINT_REFUSAL`]).
    pub endpoint_error: String,
    pub recent_endpoints: Vec<backend::RecentEndpoint>,
    /// The network shares its name with another chain met first: its keys
    /// are its own, and the sign-in screen says so.
    pub other_chain: bool,
    /// The last connect attempt's failure, drawn under the address field;
    /// cleared by the next keystroke or try. shell/windows.rs also parks a
    /// pop-out that would not open here, so it is only seen on that screen.
    pub error: String,
}

/// How the node in hand answers, as the shell says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// It answers, or no node is in hand.
    #[default]
    Connected,
    /// It went away as a restart, a refused connection or its proxy's 5xx does: reached for again.
    Reconnecting,
    /// It refuses this app, this device is offline, or nothing reaches for it until Retry: why.
    Disconnected(String),
}

const OFFLINE: &str = "this device is offline";

const STOPPED: &str = "it stopped answering";

impl Link {
    pub fn after(error: &noded_client::Error) -> Self {
        match error {
            noded_client::Error::Offline(_) => Self::Disconnected(OFFLINE.into()),
            error if error.refused_by_the_node() => Self::Disconnected(error.to_string()),
            _ => Self::Reconnecting,
        }
    }
}

fn verification_at(recent: &[backend::RecentEndpoint], origin: &str) -> bool {
    recent
        .iter()
        .find(|entry| entry.url == origin)
        .and_then(|entry| {
            entry.genesis.map(|genesis| {
                let chain = crate::runtime::chain_named(&entry.network, &genesis);
                backend::load_verification(&chain, origin)
            })
        })
        .unwrap_or(false)
}

impl SessionState {
    /// The state at launch: the nodes reached before, the last of them in
    /// the address field (or the default node).
    pub fn booted() -> Self {
        let recent = backend::recent_endpoints();
        let endpoint = recent
            .first()
            .map(|entry| entry.url.clone())
            .unwrap_or_else(|| noded_client::endpoint::DEFAULT_ENDPOINT.to_owned());
        Self {
            join_verify: verification_at(&recent, &endpoint),
            endpoint,
            recent_endpoints: recent,
            ..Self::default()
        }
    }
}

/// What other entities do for the session (`Windows`, `Rail`, `Toast`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    /// The network in hand was left (disconnected, or another chain taken
    /// up): every desk's panes, the badges and the active program go.
    LeftNetwork,
    /// A failure said over the network in hand (a switch that did not land).
    Toast(String),
    /// A node answered: the console comes forward.
    Connected,
}

/// Where a status comes from: the node's `/v1/status`, or a test's answer.
/// A `Decode` error is a node that answered in a shape this app does not
/// read (its sentence names the contract the node speaks), not a node away.
pub type StatusSource =
    Rc<dyn Fn() -> LocalBoxFuture<'static, Result<backend::NodeStatus, noded_client::Error>>>;

/// Where heads come from: the node's heads socket, or a test's feed. An error is the node lost
/// while the source reaches for it again; its end, lost until an event starts it again.
pub type HeadsSource =
    Rc<dyn Fn() -> LocalBoxStream<'static, Result<noded_client::wire::Head, noded_client::Error>>>;

pub struct Session {
    state: SessionState,
    chain: Entity<Chain>,
    account: Entity<Account>,
    screen: Entity<Slice<Screen>>,
    center: notify::CenterHandle,
    network: std::sync::Arc<crate::runtime::Network>,
    roster: Roster,
    source: Option<StatusSource>,
    heads_of: Rc<dyn Fn(&str) -> HeadsSource>,
    connect: Option<Task<()>>,
    follow: Option<Task<()>>,
    asking: Option<Task<()>>,
    forgetting: Option<Task<()>>,
    watched: bool,
    heard: Vec<Task<()>>,
    client: Option<backend::RpcClient>,
    armed: Option<abi::Roles>,
    watch: fn(&backend::RpcClient, &str) -> crate::runtime::Writes,
    confirming: bool,
    hands_runtime: bool,
    hands_notifiers: bool,
    join_choice: Option<(String, bool)>,
    attempt_choice: Option<bool>,
}

impl EventEmitter<SessionEvent> for Session {}

fn same_origin(node: Option<&str>, url: &str) -> bool {
    let node = node.and_then(noded_client::endpoint::endpoint_origin);
    node.is_some() && node == noded_client::endpoint::endpoint_origin(url)
}

fn timed() -> Option<crate::perf::Timer> {
    crate::perf::time(crate::perf::Key::Shell, "reducer.connect")
}

impl Session {
    pub fn new(
        chain: Entity<Chain>,
        account: Entity<Account>,
        screen: Entity<Slice<Screen>>,
        center: notify::CenterHandle,
        network: std::sync::Arc<crate::runtime::Network>,
        roster: Roster,
    ) -> Self {
        Self {
            state: SessionState::booted(),
            chain,
            account,
            screen,
            center,
            network,
            roster,
            source: None,
            heads_of: Rc::new(Self::heads_source),
            connect: None,
            follow: None,
            asking: None,
            forgetting: None,
            watched: false,
            heard: Vec::new(),
            client: None,
            armed: None,
            watch: crate::runtime::writes,
            confirming: false,
            hands_runtime: true,
            hands_notifiers: true,
            join_choice: None,
            attempt_choice: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn watching_with(
        &mut self,
        client: backend::RpcClient,
        watch: fn(&backend::RpcClient, &str) -> crate::runtime::Writes,
    ) {
        self.client = Some(client);
        self.watch = watch;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn apart_from_runtime(&mut self) {
        self.hands_runtime = false;
    }

    pub fn hand_notifiers(&mut self, on: bool) {
        let taken = on && !self.hands_notifiers && self.hands_runtime;
        self.hands_notifiers = on;
        if taken {
            crate::runtime::take_up(&self.center, &self.state.chain);
            self.network.hand_notifiers();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn heads_through(&mut self, heads: HeadsSource) {
        self.heads_of = Rc::new(move |_: &str| heads.clone());
    }

    fn hand_runtime(
        &mut self,
        client: &backend::RpcClient,
        network: &str,
        chain: &str,
        cx: &mut Context<Self>,
    ) {
        if self.hands_runtime {
            if self.hands_notifiers {
                crate::runtime::take_up(&self.center, chain);
            }
            self.network.connected(client, network, chain);
            self.client = Some(client.clone());
            self.armed = None;
            self.heard.clear();
            let roles = self
                .chain
                .read(cx)
                .node
                .as_ref()
                .map(|node| node.roles.clone());
            if let Some(roles) = roles {
                self.follow_roles(&roles, cx);
            }
        }
    }

    fn follow_roles(&mut self, roles: &abi::Roles, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        client.heard_roles(roles);
        if self.armed.as_ref() == Some(roles) {
            return;
        }
        self.armed = Some(roles.clone());
        self.hear_writes(&client, roles, cx);
    }

    fn hear_writes(
        &mut self,
        client: &backend::RpcClient,
        roles: &abi::Roles,
        cx: &mut Context<Self>,
    ) {
        let watch = self.watch;
        let writes = |role| roles.bound(role).ok().map(|program| watch(client, program));
        let (programs, identity) = (writes(abi::role::PROGRAMS), writes(abi::role::IDENTITY));
        let programs = programs.map(|heard| {
            Self::hear(heard, cx, |this, cx| {
                this.network.deployments_checked();
                this.ask_status(cx);
            })
        });
        let identity = identity.map(|heard| {
            Self::hear(heard, cx, |this, cx| {
                this.account.update(cx, |account, cx| account.resolve(cx))
            })
        });
        self.heard = programs.into_iter().chain(identity).collect();
    }

    fn hear(
        mut writes: crate::runtime::Writes,
        cx: &mut Context<Self>,
        heard: fn(&mut Self, &mut Context<Self>),
    ) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while writes.next().await.is_some() {
                if this.update(cx, heard).is_err() {
                    return;
                }
            }
            tracing::warn!(
                target: "ducktape::app",
                reason = "writes_unheard",
                "the node refused a changes socket the session follows"
            );
        })
    }

    /// The node to reach at launch: `DUCKTAPE_RPC`, else the last one
    /// reached, else none.
    pub fn boot_target() -> Option<String> {
        std::env::var("DUCKTAPE_RPC").ok().or_else(|| {
            backend::recent_endpoints()
                .first()
                .map(|entry| entry.url.clone())
        })
    }

    pub fn get(&self) -> &SessionState {
        &self.state
    }

    fn edit(&mut self, edit: impl FnOnce(&mut SessionState), cx: &mut Context<Self>) -> bool {
        super::slice::edit_compared(&mut self.state, edit, cx)
    }

    /// The node's `/v1/status`, as the poll asks for it.
    pub fn status_source(origin: &str) -> StatusSource {
        let client = backend::rpc_client(origin);
        Rc::new(move || {
            let client = client.clone();
            async move { client.status().await }.boxed_local()
        })
    }

    fn heads_source(origin: &str) -> HeadsSource {
        let client = backend::rpc_client(origin);
        Rc::new(move || {
            let client = client.clone();
            let (mut tell, heard) = futures::channel::mpsc::channel(0);
            let pump = async move {
                use futures::SinkExt as _;
                let mut block_time_ms = None;
                loop {
                    if block_time_ms.is_none() {
                        block_time_ms = client
                            .status()
                            .await
                            .ok()
                            .map(|status| status.block_time_ms);
                    }
                    let lost = match client.heads_kept(block_time_ms).await {
                        Ok(mut heads) => {
                            if block_time_ms.is_none() {
                                block_time_ms = client
                                    .status()
                                    .await
                                    .ok()
                                    .map(|status| status.block_time_ms);
                            }
                            while let Some(Ok(head)) = heads.next().await {
                                if tell.send(Ok(head)).await.is_err() {
                                    return;
                                }
                            }
                            noded_client::Error::Transport("the heads socket closed".into())
                        }
                        Err(error) => error,
                    };
                    let refused = lost.refused_by_the_node();
                    let unheard = tell.send(Err(lost)).await.is_err();
                    let ends = unheard || refused;
                    if ends {
                        return;
                    }
                    let mut tries = std::pin::pin!(client.tries_until_answered(block_time_ms));
                    loop {
                        match tries.next().await {
                            Some(Ok(answered)) => {
                                block_time_ms = Some(answered);
                                break;
                            }
                            Some(Err(missed)) => {
                                let refused = missed.refused_by_the_node();
                                let unheard = tell.send(Err(missed)).await.is_err();
                                let ends = unheard || refused;
                                if ends {
                                    return;
                                }
                            }
                            None => return,
                        }
                    }
                }
            };
            let pumped = pump.into_stream().filter_map(|()| std::future::ready(None));
            futures::stream::select(heard, pumped).boxed_local()
        })
    }

    pub fn set_join_verification(&mut self, verified: bool, cx: &mut Context<Self>) {
        if let Some(origin) = noded_client::endpoint::endpoint_origin(&self.state.endpoint) {
            self.join_choice = Some((origin, verified));
            self.edit(|state| state.join_verify = verified, cx);
        }
    }

    pub fn set_verification(&mut self, verified: bool, cx: &mut Context<Self>) {
        if !self.state.connected {
            return;
        }
        if self.state.verify_everything == verified {
            return;
        }
        let chain = self.state.chain.clone();
        let origin = self.state.connected_rpc.clone();
        if !backend::save_verification(&chain, &origin, verified) {
            cx.emit(SessionEvent::Toast(
                "Could not save verification setting".into(),
            ));
            return;
        }
        match &mut self.join_choice {
            Some((node, choice)) if node == &origin => *choice = verified,
            _ => {}
        }
        self.edit(
            |state| {
                state.verify_everything = verified;
                if noded_client::endpoint::endpoint_origin(&state.endpoint).as_ref()
                    == Some(&origin)
                {
                    state.join_verify = verified;
                }
            },
            cx,
        );
        let client = backend::rpc_client(origin);
        let network = self.state.network.clone();
        self.hand_runtime(&client, &network, &chain, cx);
    }

    fn prepare_verification(&mut self, chain: &str, origin: &str, cx: &mut Context<Self>) -> bool {
        let saved = self
            .attempt_choice
            .is_none_or(|verified| backend::save_verification(chain, origin, verified));
        if !saved {
            self.edit(
                |state| {
                    state.connecting = false;
                    state.reaching.clear();
                },
                cx,
            );
            self.connect_failed(
                origin.to_owned(),
                "Could not save verification setting".into(),
                cx,
            );
            return false;
        }
        let verified = backend::load_verification(chain, origin);
        self.edit(
            |state| {
                state.verify_everything = verified;
                if noded_client::endpoint::endpoint_origin(&state.endpoint).as_deref()
                    == Some(origin)
                {
                    state.join_verify = verified;
                }
            },
            cx,
        );
        true
    }

    /// The address as typed. A new address makes the last failure's
    /// sentence stale: it named a node this attempt is not about.
    pub fn set_endpoint(&mut self, text: String, cx: &mut Context<Self>) {
        let _timed = timed();
        let origin = noded_client::endpoint::endpoint_origin(&text);
        let previous = noded_client::endpoint::endpoint_origin(&self.state.endpoint);
        let changed = match (&origin, &previous) {
            (Some(next), Some(previous)) => next != previous,
            _ => text != self.state.endpoint,
        };
        let verify = if changed {
            self.join_choice = None;
            origin
                .as_ref()
                .is_some_and(|origin| verification_at(&self.state.recent_endpoints, origin))
        } else {
            self.state.join_verify
        };
        self.edit(
            |state| {
                state.join_verify = verify;
                state.endpoint = text;
                state.endpoint_error.clear();
                state.error.clear();
            },
            cx,
        );
    }

    /// Connect, with the address typed: reached when it is an address.
    pub fn submit(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        match noded_client::endpoint::endpoint_origin(&self.state.endpoint) {
            Some(origin) => self.connect(origin, cx),
            None => {
                self.edit(
                    |state| {
                        state.error.clear();
                        state.endpoint_error = noded_client::endpoint::ENDPOINT_REFUSAL.into();
                    },
                    cx,
                );
            }
        }
    }

    /// Reaches the node at `origin`: its first status answers, and the
    /// network it serves becomes the one in hand.
    pub fn connect(&mut self, origin: String, cx: &mut Context<Self>) {
        let source = Self::status_source(&origin);
        self.connect_through(origin, source, cx);
    }

    /// As `connect`, with the status coming from `source` (the node's, or a
    /// test's).
    pub fn connect_through(
        &mut self,
        origin: String,
        source: StatusSource,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        if let Some(elapsed) = crate::perf::startup_elapsed() {
            tracing::info!(target: "ducktape::perf", since_start_ms = elapsed.as_secs_f64() * 1000.0, "join_start");
        }
        self.attempt_choice = self
            .join_choice
            .as_ref()
            .filter(|(node, _)| node == &origin)
            .map(|(_, verified)| *verified);
        self.edit(
            |state| {
                state.endpoint = origin.clone();
                state.endpoint_error.clear();
                state.error.clear();
                state.connecting = true;
                state.reaching = origin.clone();
            },
            cx,
        );
        if !self.state.connected
            && let Some(saved) = backend::recent_endpoints()
                .into_iter()
                .find(|entry| entry.url == origin)
        {
            self.presume(&origin, saved, cx);
        }
        if !self.state.connecting {
            return;
        }
        let work = source();
        self.connect = Some(spawn_on_runtime(cx, work, move |this, answer, cx| {
            this.connect_answered(origin, source, answer, cx)
        }));
    }

    fn presume(&mut self, origin: &str, saved: backend::RecentEndpoint, cx: &mut Context<Self>) {
        let Some(genesis) = saved.genesis else {
            return;
        };
        let remotes = &crate::contract::os().dirs().remotes;
        let Ok(keyring) = noded_client::keyring::bind(
            crate::contract::os().disk(),
            remotes,
            &saved.network,
            saved.founded,
        ) else {
            return;
        };
        let other_chain = keyring.other_chain;
        let chain = crate::runtime::chain_named(&saved.network, &genesis);
        let network = saved.network.clone();
        let client = backend::rpc_client(origin.to_owned());
        if !self.prepare_verification(&chain, client.endpoint(), cx) {
            return;
        }
        self.account.update(cx, |account, cx| {
            account.take_up(keyring, client.clone(), network.clone(), cx)
        });
        self.edit(
            |state| {
                state.connected_rpc = origin.to_owned();
                state.network = network.clone();
                state.chain = chain.clone();
                state.other_chain = other_chain;
                state.connected = true;
                state.link = Link::Connected;
            },
            cx,
        );
        self.hand_runtime(&client, &network, &chain, cx);
        cx.emit(SessionEvent::Connected);
        self.account.update(cx, |account, cx| {
            account.open_device_key(cx);
            if saved.signed_in {
                account.presume(cx);
            }
            account.resolve(cx);
        });
        self.confirming = true;
    }

    fn unconfirmed(
        &mut self,
        source: StatusSource,
        error: noded_client::Error,
        cx: &mut Context<Self>,
    ) {
        tracing::debug!(target: "ducktape::app", %error, "status not answered");
        self.edit(|state| state.link = Link::after(&error), cx);
        if self.follow.is_none() {
            self.source = Some(source);
            self.start_follow(false, cx);
        }
    }

    fn confirmed(
        &mut self,
        origin: String,
        source: StatusSource,
        status: &backend::NodeStatus,
        cx: &mut Context<Self>,
    ) {
        self.confirming = false;
        backend::note_endpoint(backend::RecentEndpoint {
            url: origin,
            network: status.network.clone(),
            founded: status.time,
            other_chain: self.state.other_chain,
            genesis: Some(status.genesis),
            signed_in: false,
        });
        self.edit(
            |state| {
                state.recent_endpoints = backend::recent_endpoints();
                state.link = Link::Connected;
            },
            cx,
        );
        self.apply_status(status, cx);
        self.follow_roles(&status.roles, cx);
        if self.follow.is_none() {
            self.source = Some(source);
            self.start_follow(false, cx);
        }
    }

    fn connect_answered(
        &mut self,
        origin: String,
        source: StatusSource,
        answer: Result<backend::NodeStatus, noded_client::Error>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        self.connect = None;
        self.edit(
            |state| {
                state.connecting = false;
                state.reaching.clear();
            },
            cx,
        );
        let status = match answer {
            Ok(status) => status,
            Err(noded_client::Error::Decode(refusal)) if self.confirming => {
                return self.unreadable(origin, refusal.sentence, cx);
            }
            Err(error) if self.confirming => {
                return self.unconfirmed(source, error, cx);
            }
            Err(error) => return self.connect_failed(origin, error.to_string(), cx),
        };
        crate::perf::mark("connected");
        let presumed = std::mem::take(&mut self.confirming);
        if presumed
            && crate::runtime::chain_of(&status) == self.state.chain
            && status.network == self.state.network
        {
            return self.confirmed(origin, source, &status, cx);
        }
        if presumed {
            self.disconnect(cx);
        }
        let remotes = &crate::contract::os().dirs().remotes;
        let keyring = match noded_client::keyring::bind(
            crate::contract::os().disk(),
            remotes,
            &status.network,
            status.time,
        ) {
            Ok(keyring) => keyring,
            Err(error) => return self.connect_failed(origin, error, cx),
        };
        let other_chain = keyring.other_chain;
        let chain = crate::runtime::chain_of(&status);
        let network = status.network.clone();
        let client = backend::rpc_client(origin.clone());
        if !self.prepare_verification(&chain, client.endpoint(), cx) {
            return;
        }
        self.attempt_choice = None;
        let signed_in = backend::recent_endpoints().iter().any(|known| {
            known.url == origin
                && known.network == network
                && known.genesis == Some(status.genesis)
                && known.signed_in
        });
        let left = self.account.update(cx, |account, cx| {
            account.take_up(keyring, client.clone(), network.clone(), cx)
        });
        backend::note_endpoint(backend::RecentEndpoint {
            url: origin.clone(),
            network: network.clone(),
            founded: status.time,
            other_chain,
            genesis: Some(status.genesis),
            signed_in: false,
        });
        self.edit(
            |state| {
                state.recent_endpoints = backend::recent_endpoints();
                state.connected_rpc = origin.clone();
                state.network = network.clone();
                state.chain = chain.clone();
                state.other_chain = other_chain;
                state.connected = true;
                state.link = Link::Connected;
            },
            cx,
        );
        self.apply_status(&status, cx);
        if left {
            self.left_network(cx);
        }
        self.hand_runtime(&client, &network, &chain, cx);
        cx.emit(SessionEvent::Connected);
        let lands_on_its_desk = signed_in && left;
        self.account.update(cx, |account, cx| {
            account.open_device_key(cx);
            if lands_on_its_desk {
                account.presume(cx);
            }
            account.resolve(cx);
        });
        self.source = Some(source);
        self.start_follow(false, cx);
    }

    fn unreadable(&mut self, origin: String, sentence: String, cx: &mut Context<Self>) {
        self.disconnect(cx);
        let who = self.who(&origin);
        self.connect_failed(origin, format!("{who}: {sentence}"), cx);
    }

    fn who(&self, origin: &str) -> String {
        let host = origin
            .strip_prefix("https://")
            .or_else(|| origin.strip_prefix("http://"))
            .unwrap_or(origin);
        self.state
            .recent_endpoints
            .iter()
            .find(|entry| entry.url == origin && !entry.network.is_empty())
            .map_or_else(
                || host.to_owned(),
                |entry| format!("{} ({host})", entry.network),
            )
    }

    fn connect_failed(&mut self, origin: String, error: String, cx: &mut Context<Self>) {
        let error = backend::connect_error(&self.who(&origin), error);
        if self.state.connected {
            self.edit(|state| state.endpoint = state.connected_rpc.clone(), cx);
            cx.emit(SessionEvent::Toast(error));
            return;
        }
        self.edit(|state| state.error = error, cx);
    }

    /// The poll's answer: a status, or none.
    pub fn status_answered(
        &mut self,
        answer: Result<backend::NodeStatus, noded_client::Error>,
        cx: &mut Context<Self>,
    ) {
        let _timed = timed();
        match answer {
            Ok(status) if self.confirming => {
                let origin = self.state.connected_rpc.clone();
                if let Some(source) = self.source.clone() {
                    self.connect_answered(origin, source, Ok(status), cx);
                }
            }
            Ok(status) => {
                self.edit(|state| state.link = Link::Connected, cx);
                let moved =
                    i64::try_from(status.height).unwrap_or(-1) != self.chain.read(cx).height;
                self.apply_status(&status, cx);
                self.follow_roles(&status.roles, cx);
                let due =
                    moved && self.hands_runtime && self.network.deployments_due(status.height);
                if due {
                    self.network.deployments_checked();
                }
                if moved {
                    self.account
                        .update(cx, |account, cx| account.resolve_unanswered(cx));
                }
            }
            Err(noded_client::Error::Decode(refusal)) => {
                let origin = self.state.connected_rpc.clone();
                self.unreadable(origin, refusal.sentence, cx);
            }
            Err(error) => {
                tracing::debug!(target: "ducktape::app", %error, "status not answered");
                self.lost(Link::after(&error), cx);
            }
        }
    }

    fn apply_status(&mut self, status: &backend::NodeStatus, cx: &mut Context<Self>) {
        let height = i64::try_from(status.height).unwrap_or(-1);
        let now = notify::wall();
        let status = status.clone();
        self.chain.update(cx, |chain, cx| {
            let block_seen = match height != chain.height {
                true => now,
                false => chain.block_seen,
            };
            chain.set(
                Chain {
                    height,
                    block_seen,
                    node: Some(status),
                    heard: now,
                },
                cx,
            );
        });
    }

    fn start_follow(&mut self, ask_first: bool, cx: &mut Context<Self>) {
        if self.source.is_none() {
            return;
        }
        if ask_first {
            self.ask_status(cx);
        }
        let heads = (self.heads_of)(&self.state.connected_rpc);
        self.follow = Some(cx.spawn(async move |this, cx| {
            on_runtime(async move {
                let mut heard = heads();
                while let Some(item) = heard.next().await {
                    let told = this.update(cx, |this, cx| match item {
                        Ok(head) => this.head_heard(head, cx),
                        Err(error) => this.heads_lost(error, cx),
                    });
                    if told.is_err() {
                        return;
                    }
                }
                let _ = this.update(cx, |this, cx| this.heads_ended(cx));
            })
            .await
        }));
    }

    fn head_heard(&mut self, head: noded_client::wire::Head, cx: &mut Context<Self>) {
        let was_lost = self.state.link != Link::Connected;
        self.edit(|state| state.link = Link::Connected, cx);
        let height = i64::try_from(head.height).unwrap_or(-1);
        let now = notify::wall();
        let moved = self.chain.update(cx, |chain, cx| {
            let moved = height != chain.height;
            let node = chain.node.clone().map(|node| backend::NodeStatus {
                height: head.height,
                tip: head.id,
                ..node
            });
            let block_seen = match moved {
                true => now,
                false => chain.block_seen,
            };
            let next = Chain {
                height,
                block_seen,
                node,
                heard: now,
            };
            chain.set(next, cx);
            moved
        });
        let due = moved && self.hands_runtime && self.network.deployments_due(head.height);
        if due {
            self.network.deployments_checked();
        }
        if moved {
            self.account
                .update(cx, |account, cx| account.resolve_unanswered(cx));
        }
        let asks = was_lost || self.confirming || self.watched;
        if asks {
            self.ask_status(cx);
        }
    }

    fn heads_lost(&mut self, error: noded_client::Error, cx: &mut Context<Self>) {
        tracing::debug!(target: "ducktape::app", %error, "heads not heard");
        self.lost(Link::after(&error), cx);
    }

    fn heads_ended(&mut self, cx: &mut Context<Self>) {
        let why = match &self.state.link {
            Link::Disconnected(why) => why.clone(),
            _ => STOPPED.to_owned(),
        };
        self.lost(Link::Disconnected(why), cx);
    }

    fn lost(&mut self, link: Link, cx: &mut Context<Self>) {
        let in_hand = self.state.connected;
        if in_hand {
            self.edit(|state| state.link = link, cx);
        }
    }

    pub fn node_watched(&mut self, open: bool, cx: &mut Context<Self>) {
        self.watched = open;
        if open {
            self.ask_status(cx);
        }
    }

    fn ask_status(&mut self, cx: &mut Context<Self>) {
        let Some(source) = self.source.clone() else {
            return;
        };
        if self.asking.is_some() {
            return;
        }
        self.asking = Some(spawn_on_runtime(cx, source(), |this, answer, cx| {
            this.asking = None;
            this.status_read(answer, cx);
        }));
    }

    fn newest(&self, status: backend::NodeStatus, cx: &mut Context<Self>) -> backend::NodeStatus {
        let chain = self.chain.read(cx);
        let headed = chain
            .node
            .as_ref()
            .filter(|node| node.height > status.height);
        match headed {
            Some(node) => backend::NodeStatus {
                height: node.height,
                tip: node.tip,
                ..status
            },
            None => status,
        }
    }

    fn status_read(
        &mut self,
        answer: Result<backend::NodeStatus, noded_client::Error>,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(status) if self.confirming => self.status_answered(Ok(status), cx),
            Ok(status) => {
                let status = self.newest(status, cx);
                self.apply_status(&status, cx);
                self.follow_roles(&status.roles, cx);
            }
            Err(noded_client::Error::Decode(refusal)) => {
                let origin = self.state.connected_rpc.clone();
                self.unreadable(origin, refusal.sentence, cx);
            }
            Err(error) => {
                tracing::debug!(target: "ducktape::app", %error, "status not answered");
            }
        }
    }

    /// The app's phase moved (`Signal::Lifecycle`): in the background the
    /// status poll stops (the node is not asked while nothing is shown);
    /// coming to the front asks at once and polls on.
    pub fn lifecycle(&mut self, phase: gpui_kit::AppLifecyclePhase, cx: &mut Context<Self>) {
        use gpui_kit::AppLifecyclePhase::{Background, Foreground};
        let resumes = self.state.connected && self.follow.is_none();
        match phase {
            Background => {
                self.follow = None;
                self.asking = None;
                self.heard.clear();
            }
            Foreground if resumes => {
                self.start_follow(true, cx);
                if let Some(roles) = self.armed.clone() {
                    let client = backend::rpc_client(self.state.connected_rpc.clone());
                    client.heard_roles(&roles);
                    self.hear_writes(&client, &roles, cx);
                }
                if self.hands_runtime {
                    self.network.deployments_checked();
                    self.account.update(cx, |account, cx| account.resolve(cx));
                }
            }
            _ => {}
        }
    }

    /// "Retry now": the status asked for at once, and the poll counted
    /// from it.
    pub fn poll_now(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        if self.state.connected {
            self.start_follow(true, cx);
        }
    }

    /// Off every network: the Connect screen, nothing of the last network
    /// kept.
    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        let _timed = timed();
        self.connect = None;
        self.follow = None;
        self.asking = None;
        self.source = None;
        self.confirming = false;
        self.edit(
            |state| {
                state.connected = false;
                state.connecting = false;
                state.reaching.clear();
                state.link = Link::Connected;
                state.connected_rpc.clear();
                state.network.clear();
                state.chain.clear();
                state.other_chain = false;
            },
            cx,
        );
        self.account
            .update(cx, |account, cx| account.leave_network(cx));
        self.chain.update(cx, |chain, cx| {
            let gone = Chain {
                node: None,
                ..chain.clone()
            };
            chain.set(gone, cx);
        });
        self.screen
            .update(cx, |screen, cx| screen.set(Screen::Connect, cx));
        let notifies = self.hands_runtime && self.hands_notifiers;
        if notifies {
            crate::runtime::take_up(&self.center, "");
        }
        self.left_network(cx);
    }

    fn left_network(&mut self, cx: &mut Context<Self>) {
        if self.hands_runtime {
            self.network.disconnected();
            if self.hands_notifiers {
                crate::runtime::notifier::disconnected();
            }
        }
        self.heard.clear();
        self.client = None;
        self.armed = None;
        self.roster.clear();
        cx.emit(SessionEvent::LeftNetwork);
    }

    /// Another node from the switcher: reached first, and only once it
    /// answers does the console leave the network in hand (`connect_failed`
    /// leaves everything as it was).
    pub fn switch(&mut self, origin: String, cx: &mut Context<Self>) {
        if origin == self.state.connected_rpc && !self.state.connecting {
            return;
        }
        self.connect(origin, cx);
    }

    /// A node taken off the Recent list.
    pub fn forget(&mut self, url: &str, cx: &mut Context<Self>) {
        let _timed = timed();
        let one_already_forgetting = self.forgetting.is_some();
        if one_already_forgetting {
            return;
        }
        let Some(local) = crate::contract::os().local_node() else {
            return self.forgotten(url.to_owned(), Ok(()), cx);
        };
        let url = url.to_owned();
        self.forgetting = Some(spawn_on_runtime(
            cx,
            local.address(),
            move |this, served, cx| this.addressed(local, url, served, cx),
        ));
    }

    fn addressed(
        &mut self,
        local: &'static dyn crate::contract::LocalNode,
        url: String,
        served: Result<Option<String>, String>,
        cx: &mut Context<Self>,
    ) {
        let served = match served {
            Ok(served) => served,
            Err(error) => return self.forgotten(url, Err(error), cx),
        };
        if !same_origin(served.as_deref(), &url) {
            return self.forgotten(url, Ok(()), cx);
        }
        let connected = same_origin(Some(self.state.connected_rpc.as_str()), &url);
        let reaching = same_origin(Some(self.state.reaching.as_str()), &url);
        let in_hand = connected || reaching;
        if in_hand {
            self.disconnect(cx);
        }
        let leaving = async move { local.set_aside().await.map(drop) };
        self.forgetting = Some(spawn_on_runtime(cx, leaving, move |this, left, cx| {
            this.forgotten(url, left, cx)
        }));
    }

    fn forgotten(&mut self, url: String, left: Result<(), String>, cx: &mut Context<Self>) {
        self.forgetting = None;
        if let Err(error) = left {
            return self.note_error(error, cx);
        }
        backend::forget_endpoint(&url);
        self.edit(
            |state| state.recent_endpoints = backend::recent_endpoints(),
            cx,
        );
    }

    /// A failure said under the address field (a window that would not
    /// open, `shell/windows.rs`).
    pub fn note_error(&mut self, error: String, cx: &mut Context<Self>) {
        self.edit(|state| state.error = error, cx);
    }

    /// The chain, account and screen the session writes, for a test to read.
    #[cfg(any(test, feature = "test-support"))]
    pub fn parts(&self) -> (Entity<Chain>, Entity<Account>, Entity<Slice<Screen>>) {
        (
            self.chain.clone(),
            self.account.clone(),
            self.screen.clone(),
        )
    }

    /// `--live`: a node already reached at `origin`, whose `status` is in
    /// hand: what `connect_answered` leaves, less the network taken up on
    /// this device (no keyring, no recent-nodes entry; the runtime's
    /// roster is the caller's), and the poll started.
    #[cfg(debug_assertions)]
    pub fn live(
        &mut self,
        origin: String,
        status: &backend::NodeStatus,
        chain: String,
        cx: &mut Context<Self>,
    ) {
        crate::runtime::take_up(&self.center, &chain);
        let verified = backend::load_verification(&chain, &origin);
        self.edit(
            |state| {
                state.endpoint = origin.clone();
                state.verify_everything = verified;
                state.join_verify = verified;
                state.connected_rpc = origin.clone();
                state.network = status.network.clone();
                state.chain = chain.clone();
                state.connected = true;
            },
            cx,
        );
        self.apply_status(status, cx);
        self.source = Some(Self::status_source(&origin));
        self.start_follow(false, cx);
    }

    /// The state a test starts from.
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, state: SessionState, cx: &mut Context<Self>) {
        self.edit(|current| *current = state, cx);
    }

    /// A test's session on a node already reached, polling `source`: what
    /// `connect_answered` leaves, without the network taken up on this
    /// device (its keyring, its recent-nodes entry, the runtime's roster).
    #[cfg(any(test, feature = "test-support"))]
    pub fn seed_connected(
        &mut self,
        state: SessionState,
        source: StatusSource,
        cx: &mut Context<Self>,
    ) {
        self.seed(state, cx);
        self.source = Some(source);
        self.start_follow(false, cx);
    }
}

#[cfg(test)]
mod verification_tests {
    use super::*;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn join_verification_stays_with_its_attempt_and_only_changes_its_saved_node(
        cx: &mut TestAppContext,
    ) {
        let session = cx.update(super::super::tests::session);
        let chain = "verification-attempt-test#one";
        let origin = "http://127.0.0.1:1";
        let other = "http://127.0.0.1:2";
        let (source, _) = super::super::tests::source(|_| {
            Err(noded_client::Error::Unreachable("test status".into()))
        });
        session.update(cx, |session, cx| {
            session.set_endpoint(origin.into(), cx);
            assert!(!session.get().join_verify);
            session.set_join_verification(true, cx);
            session.set_endpoint(format!("{origin}/"), cx);
            assert!(session.get().join_verify);
            session.connect_through(origin.into(), source, cx);
            session.set_endpoint(other.into(), cx);
            session.set_join_verification(false, cx);
            assert_eq!(session.attempt_choice, Some(true));
            assert!(session.prepare_verification(chain, origin, cx));
            session.connect = None;
            assert!(session.get().verify_everything);
            assert!(!session.get().join_verify);
            assert!(backend::load_verification(chain, origin));
            assert!(!backend::load_verification(chain, other));
            session.edit(
                |state| {
                    state.connecting = false;
                    state.reaching.clear();
                    state.connected = true;
                    state.connected_rpc = origin.into();
                    state.chain = chain.into();
                },
                cx,
            );
            session.set_verification(false, cx);
            assert!(!backend::load_verification(chain, origin));
            assert!(!session.get().verify_everything);
        });
    }
}

#[cfg(test)]
mod forget_tests {
    use super::same_origin;

    #[test]
    fn a_row_is_a_node_only_at_the_origin_that_node_answers_at() {
        let local = Some("http://127.0.0.1:8545");
        assert!(same_origin(local, "http://127.0.0.1:8545"));
        assert!(!same_origin(local, "http://127.0.0.1:9000"));
        assert!(!same_origin(local, "https://duckpond.ducktape.industries"));
        assert!(!same_origin(None, "http://127.0.0.1:8545"));
        assert!(!same_origin(Some(""), "http://127.0.0.1:8545"));
        assert!(!same_origin(Some("not an address"), "not an address"));
    }
}
