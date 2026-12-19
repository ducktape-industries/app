//! This phone enrolled for pushes with each listed network's own sender (the program at role `push`): its provider
//! token sealed to the route's relay inside an enrollment sealed afresh to that sender and signed by its key there, checked against the row the chain keeps once
//! a run and again when its tokens, its account or its list move. What becomes a notice is the network's.

use base64::Engine as _;
use ducktape_host::contract::KeyRefusal;
use ducktape_host::runtime::Backgrounded;
use ducktape_host::session::{Shared, on_runtime};
use futures::future::Either;
use gpui_kit::{App, AppContext as _, Context, Entity, Subscription, Task};
use noded_client::hex::{hex_decode, hex_encode};
use noded_client::identity;
use noded_client::wire::{Frame, Layer, Status, salt};
use noded_client::{Asked, Client, Signer};
use push::devices::{Address, Contact, Enrollment, Registration, Token};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

const REACH_WITHIN: Duration = Duration::from_secs(15);

const PREF: &str = "push_registrar";

const READER: &str = "notices on this device";

const NO_KEY: &str = "this phone keeps no key for that network";

const KEY_MOVED: &str = "another key is kept for that network now";

const NO_SENDER: &str = "that network selected no push sender";

const NO_NODE: &str = "no listed node serves that network";

const UNREAD: &str = "the push program answered something this app does not read";

/// A network this phone is on, as the registrar knows it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    /// The chain as the session names it.
    pub chain: String,
    /// The account this phone's key acts as there; `None` while it acts as
    /// none, or that is not known yet.
    pub account: Option<u64>,
    /// This phone's key there, hex.
    pub key: String,
    /// The keyring it is kept under.
    pub keyring: String,
}

/// The listed nodes as networks, one per chain (the node in hand ahead of
/// the rest): what each said ([`reach`]), else only the chain it served when
/// last heard, else nothing yet. A chain's first node with a known account
/// stands for it: one only remembered hides no other that answered.
pub fn networks(
    listed: &[String],
    reached: &BTreeMap<String, Network>,
    nodes: &BTreeMap<String, String>,
) -> Vec<Network> {
    let mut networks: Vec<Network> = Vec::new();
    for url in listed {
        let network = match (reached.get(url), nodes.get(url)) {
            (Some(network), _) => network.clone(),
            (None, Some(chain)) => Network {
                chain: chain.clone(),
                ..Network::default()
            },
            (None, None) => continue,
        };
        match networks
            .iter_mut()
            .find(|known| known.chain == network.chain)
        {
            Some(known) if known.account.is_none() && network.account.is_some() => *known = network,
            Some(_) => {}
            None => networks.push(network),
        }
    }
    networks
}

fn address_of(tokens: &BTreeMap<String, String>, env: &str) -> Option<Address> {
    let held = |kind: &str| tokens.get(kind).filter(|token| !token.is_empty()).cloned();
    if let Some(token) = held("apns") {
        return Some(Address::Apple {
            token,
            sandbox: env == "sandbox",
            voip: held("voip"),
        });
    }
    if let Some(token) = held("fcm") {
        return Some(Address::Android { token });
    }
    subscribed(&held("web")?)
}

fn subscribed(subscription: &str) -> Option<Address> {
    let said: serde_json::Value = serde_json::from_str(subscription).ok()?;
    let key = |name: &str| {
        let text = said["keys"][name].as_str()?.trim_end_matches('=');
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(text)
            .ok()
    };
    Some(Address::Web {
        endpoint: said["endpoint"].as_str()?.to_owned(),
        p256dh: key("p256dh")?,
        auth: key("auth")?,
    })
}

/// What the chain should keep for this phone on one network: its enrollment at `address`, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Want {
    chain: String,
    account: u64,
    key: String,
    keyring: String,
    address: Option<Address>,
}

/// The enrollment this phone sealed last on one network, and the node it went through.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    url: String,
    network: String,
    account: u64,
    key: String,
    keyring: String,
    generation: u64,
    digest: String,
    address: Address,
    relay: String,
}

fn plan(
    networks: &[Network],
    address: Option<&Address>,
    kept: &BTreeMap<String, Kept>,
    settled: &BTreeMap<String, Want>,
) -> Vec<Want> {
    let mut due = Vec::new();
    for network in networks {
        let Some(account) = network.account else {
            continue;
        };
        let nameless = network.chain.is_empty() | network.key.is_empty();
        let nothing = address.is_none() & !kept.contains_key(&network.chain);
        if nameless | nothing {
            continue;
        }
        due.push(Want {
            chain: network.chain.clone(),
            account,
            key: network.key.clone(),
            keyring: network.keyring.clone(),
            address: address.cloned(),
        });
    }
    due.extend(
        kept.iter()
            .filter(|(chain, _)| networks.iter().all(|network| &network.chain != *chain))
            .map(|(chain, was)| Want {
                chain: chain.clone(),
                account: was.account,
                key: was.key.clone(),
                keyring: was.keyring.clone(),
                address: None,
            }),
    );
    due.retain(|want| settled.get(&want.chain) != Some(want));
    due
}

fn digest(sealed: &[u8]) -> String {
    hex_encode(ring::digest::digest(&ring::digest::SHA256, sealed).as_ref())
}

fn stands(
    row: Option<&Registration>,
    sender: &push::Key,
    generation: u64,
    relay: &str,
    kept: Option<&Kept>,
    address: &Address,
) -> bool {
    match (row, kept) {
        (Some(row), Some(kept)) => {
            (kept.digest == digest(&row.sealed))
                & (&kept.address == address)
                & (kept.relay == relay)
                & (&row.sender == sender)
                & (row.generation == generation)
        }
        _ => false,
    }
}

fn unheard(
    listed: &[String],
    reached: &BTreeMap<String, Network>,
    missed: &BTreeSet<String>,
    nodes: &BTreeMap<String, String>,
) -> Option<String> {
    listed
        .iter()
        .filter(|url| !reached.contains_key(*url) && !missed.contains(*url))
        .find(|url| {
            nodes
                .get(*url)
                .is_none_or(|chain| reached.values().all(|network| &network.chain != chain))
        })
        .cloned()
}

/// Why an enrollment did not settle.
#[derive(Debug, PartialEq, Eq)]
enum Failed {
    /// Refused for good: not tried again until one of its inputs moves.
    Stopped(String),
    /// Not reached or not signed for now: tried again once the app is back in front.
    Missed(String),
}

type Settled<T> = Result<T, Failed>;

type Inputs = (Vec<String>, Option<u64>, Option<Address>);

/// The registrar: watches the session, the account and the tokens, and settles each network's
/// enrollment with its chain, one at a time, reaching each listed node it has not heard from
/// between.
pub struct Registrar {
    shared: Shared,
    tokens: BTreeMap<String, String>,
    kept: BTreeMap<String, Kept>,
    settled: BTreeMap<String, Want>,
    stopped: BTreeMap<String, Want>,
    waiting: BTreeMap<String, Want>,
    nodes: BTreeMap<String, String>,
    reached: BTreeMap<String, Network>,
    missed: BTreeSet<String>,
    inputs: Option<Inputs>,
    busy: Option<Task<()>>,
    _observing: Vec<Subscription>,
}

impl Registrar {
    /// Started over `shared` with what the prefs kept, synced on every move
    /// of the session, the account or the tokens.
    pub fn start(shared: Shared, cx: &mut App) -> Entity<Self> {
        let loaded = load();
        let registrar = cx.new(|cx| {
            let observing = vec![
                cx.observe(&shared.session, |this: &mut Self, _, cx| this.sync(cx)),
                cx.observe(&shared.known, |this: &mut Self, _, cx| this.sync(cx)),
                cx.observe(&shared.account, |this: &mut Self, _, cx| this.sync(cx)),
                cx.observe_global::<Backgrounded>(|this: &mut Self, cx| {
                    if !cx.global::<Backgrounded>().0 {
                        this.missed.clear();
                        this.waiting.clear();
                        this.sync(cx);
                    }
                }),
            ];
            Self {
                shared,
                tokens: loaded.tokens,
                kept: loaded.kept,
                settled: BTreeMap::new(),
                stopped: BTreeMap::new(),
                waiting: BTreeMap::new(),
                nodes: loaded.nodes,
                reached: BTreeMap::new(),
                missed: BTreeSet::new(),
                inputs: None,
                busy: None,
                _observing: observing,
            }
        });
        let moved = crate::os::push_tokens_moved();
        let woken = registrar.downgrade();
        cx.spawn(async move |cx| {
            while moved.recv().await.is_ok() {
                let Some(registrar) = woken.upgrade() else {
                    return;
                };
                cx.update(|cx| registrar.update(cx, |this, cx| this.sync(cx)));
            }
        })
        .detach();
        registrar.update(cx, |this, cx| this.sync(cx));
        registrar
    }

    /// The listed node on `chain` where a tapped notice of another
    /// network's switches to: one that answered this run first, then one
    /// not tried yet, then one that missed; the most recent first among
    /// each.
    pub fn node_of(&self, chain: &str, cx: &App) -> Option<String> {
        (self.shared.known.read(cx).get().recent_endpoints.iter())
            .map(|node| &node.url)
            .filter(|url| self.nodes.get(*url).is_some_and(|known| known == chain))
            .min_by_key(|url| (!self.reached.contains_key(*url), self.missed.contains(*url)))
            .cloned()
    }

    #[cfg(test)]
    pub(crate) fn heard(&mut self, url: &str, chain: &str) {
        self.nodes.insert(url.into(), chain.into());
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let mut tokens = self.tokens.clone();
        for (kind, token) in crate::os::push_tokens() {
            match token.is_empty() {
                true => tokens.remove(&kind),
                false => tokens.insert(kind, token),
            };
        }
        if tokens != self.tokens {
            self.tokens = tokens;
            self.save();
        }
        let address = address_of(&self.tokens, crate::os::push_environment());
        let session = self.shared.session.read(cx).get().clone();
        let account = self.shared.account.read(cx);
        let here = account
            .get()
            .account
            .as_ref()
            .and_then(|found| found.as_ref().map(|(number, _)| *number));
        let known = self.shared.known.read(cx).get().clone();
        let mut listed: Vec<String> = ducktape_host::session::networks_of(&known, &session)
            .iter()
            .map(|network| network.node_in_use().url.clone())
            .collect();
        if !session.chain.is_empty() {
            if !listed.contains(&session.connected_rpc) {
                listed.insert(0, session.connected_rpc.clone());
            }
            let network = Network {
                chain: session.chain.clone(),
                account: here,
                key: account.get().signer_key().to_owned(),
                keyring: account.keyring().to_owned(),
            };
            self.reached.insert(session.connected_rpc.clone(), network);
        }
        let inputs = (listed.clone(), here, address.clone());
        if self.inputs.as_ref() != Some(&inputs) {
            self.missed.clear();
            self.stopped.clear();
            self.waiting.clear();
            self.inputs = Some(inputs);
        }
        self.remember(&listed);
        let networks = networks(&listed, &self.reached, &self.nodes);
        let due = plan(&networks, address.as_ref(), &self.kept, &self.settled);
        if let Some(want) = self.next(due) {
            return self.settle(want, cx);
        }
        if let Some(url) = unheard(&listed, &self.reached, &self.missed, &self.nodes) {
            self.reach(url, cx);
        }
    }

    fn next(&self, due: Vec<Want>) -> Option<Want> {
        due.into_iter().find(|want| {
            let held = |by: &BTreeMap<String, Want>| by.get(&want.chain) == Some(want);
            !held(&self.stopped) & !held(&self.waiting)
        })
    }

    fn remember(&mut self, listed: &[String]) {
        let mut nodes = self.nodes.clone();
        for (url, network) in &self.reached {
            nodes.insert(url.clone(), network.chain.clone());
        }
        nodes.retain(|url, _| listed.contains(url));
        if nodes != self.nodes {
            self.nodes = nodes;
            self.save();
        }
    }

    fn settle(&mut self, want: Want, cx: &mut Context<Self>) {
        let kept = self.kept.get(&want.chain).cloned();
        let node = self
            .reached
            .iter()
            .find(|(_, network)| {
                (network.chain == want.chain) & (network.account == Some(want.account))
            })
            .map(|(url, _)| url.clone())
            .or_else(|| kept.as_ref().map(|kept| kept.url.clone()));
        let Some(url) = node else {
            return self.landed(want, Err(Failed::Stopped(NO_NODE.into())), cx);
        };
        let work = async move {
            let settled = settle(&want, &url, kept.as_ref()).await;
            (want, settled)
        };
        self.busy = Some(cx.spawn(async move |this, cx| {
            let (want, settled) = on_runtime(work).await;
            this.update(cx, |this, cx| this.landed(want, settled, cx))
                .ok();
        }));
    }

    fn reach(&mut self, url: String, cx: &mut Context<Self>) {
        let work = reach(url.clone());
        self.busy = Some(cx.spawn(async move |this, cx| {
            let within = cx.background_executor().timer(REACH_WITHIN);
            let heard = match futures::future::select(std::pin::pin!(on_runtime(work)), within).await
            {
                Either::Left((heard, _)) => heard,
                Either::Right(_) => Err("the node did not answer in time".to_owned()),
            };
            this.update(cx, |this, cx| {
                this.busy = None;
                match heard {
                    Ok(network) => {
                        this.reached.insert(url, network);
                    }
                    Err(error) => {
                        tracing::debug!(target: "ducktape::phone", url, %error, "a listed node not reached");
                        this.missed.insert(url);
                    }
                }
                this.sync(cx);
            })
            .ok();
        }));
    }

    fn landed(&mut self, want: Want, settled: Settled<Option<Kept>>, cx: &mut Context<Self>) {
        self.busy = None;
        let chain = want.chain.clone();
        match settled {
            Ok(Some(kept)) => {
                if self.kept.get(&chain) != Some(&kept) {
                    self.kept.insert(chain.clone(), kept);
                    self.save();
                }
                self.settled.insert(chain, want);
            }
            Ok(None) => {
                self.forget(&chain);
                self.settled.insert(chain, want);
            }
            Err(Failed::Stopped(error)) => {
                tracing::warn!(target: "ducktape::phone", chain, %error,
                    "no push enrollment: not tried again until it moves");
                if want.address.is_none() {
                    self.forget(&chain);
                }
                self.stopped.insert(chain, want);
            }
            Err(Failed::Missed(error)) => {
                tracing::info!(target: "ducktape::phone", chain, %error,
                    "a push enrollment not settled: tried again back in front");
                self.waiting.insert(chain, want);
            }
        }
        self.sync(cx);
    }

    fn forget(&mut self, chain: &str) {
        if self.kept.remove(chain).is_some() {
            self.save();
        }
    }

    fn save(&self) {
        let enrolled: serde_json::Map<String, serde_json::Value> = self
            .kept
            .iter()
            .map(|(chain, kept)| (chain.clone(), json_of(kept)))
            .collect();
        let kept = serde_json::json!({
            "tokens": self.tokens,
            "nodes": self.nodes,
            "enrolled": enrolled,
        });
        if !ducktape_host::backend::edit_prefs(|prefs| prefs[PREF] = kept) {
            tracing::warn!(target: "ducktape::phone", "push enrollments not kept");
        }
    }
}

struct Loaded {
    tokens: BTreeMap<String, String>,
    kept: BTreeMap<String, Kept>,
    nodes: BTreeMap<String, String>,
}

fn load() -> Loaded {
    let prefs = ducktape_host::backend::read_prefs().unwrap_or_default();
    let kept = &prefs[PREF];
    let texts = |field: &str| {
        kept[field]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(name, text)| Some((name.clone(), text.as_str()?.to_owned())))
            .collect()
    };
    Loaded {
        tokens: texts("tokens"),
        nodes: texts("nodes"),
        kept: kept["enrolled"]
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(chain, kept)| Some((chain.clone(), kept_of(kept)?)))
            .collect(),
    }
}

fn json_of(kept: &Kept) -> serde_json::Value {
    serde_json::json!({
        "url": kept.url,
        "network": kept.network,
        "account": kept.account,
        "key": kept.key,
        "keyring": kept.keyring,
        "generation": kept.generation,
        "digest": kept.digest,
        "address": hex_encode(&abi::encode(&kept.address)),
        "relay": kept.relay,
    })
}

fn kept_of(value: &serde_json::Value) -> Option<Kept> {
    let text = |field: &str| value.get(field)?.as_str().map(str::to_owned);
    Some(Kept {
        url: text("url")?,
        network: text("network")?,
        account: value.get("account")?.as_u64()?,
        key: text("key")?,
        keyring: text("keyring")?,
        generation: value.get("generation")?.as_u64()?,
        digest: text("digest")?,
        address: abi::decode(&hex_decode(&text("address")?).ok()?).ok()?,
        relay: text("relay")?,
    })
}

async fn reach(url: String) -> Result<Network, String> {
    let os = ducktape_host::contract::os();
    let client = ducktape_host::backend::rpc_client(url);
    let status = client.status().await.map_err(|error| error.to_string())?;
    let chain = ducklink::ChainId::of(&status.network, &status.genesis)
        .map_or_else(|| status.network.clone(), |chain| chain.to_string());
    let keyring =
        noded_client::keyring::bind(os.disk(), &os.dirs().remotes, &status.network, status.time)?
            .dir;
    let reader = os.reader();
    let keys = ducktape_host::backend::upgrade::network_keys(&keyring).await?;
    let public = match ducktape_host::backend::upgrade::account_key(
        &client,
        &status.network,
        &keyring,
        &keys,
        &*reader,
    )
    .await?
    {
        Some(key) => key.public_key(),
        None => return Err(NO_KEY.to_owned()),
    };
    let account = noded_client::identity::account_of_key(
        &client,
        &status.network,
        public.to_vec(),
        &*os.reader(),
    )
    .await?;
    Ok(Network {
        chain,
        account: account.map(|(number, _)| number),
        key: noded_client::hex::hex_encode(&public),
        keyring,
    })
}

async fn signer_for(
    keyring: &str,
    key: &str,
) -> Result<Option<std::sync::Arc<dyn noded_client::Signer>>, ducktape_host::contract::KeyRefusal> {
    use ducktape_host::contract::KeyKind;
    let os = ducktape_host::contract::os();
    let kept = os.network_keys(keyring).await?;
    let registered = kept
        .moved
        .filter(|moved| noded_client::hex::hex_encode(&moved.public_key()) == key);
    match (registered, kept.classical) {
        (Some(moved), _) => Ok(Some(moved)),
        (None, Some(classical)) => Ok(Some(classical)),
        (None, None) => os.make_device_key(keyring, KeyKind::Ed25519).await,
    }
}

async fn opened(want: &Want) -> Settled<Arc<dyn Signer>> {
    let signer = signer_for(&want.keyring, &want.key)
        .await
        .map_err(|refused| Failed::Missed(refused.sentence()))?
        .ok_or_else(|| Failed::Missed(NO_KEY.into()))?;
    match hex_encode(&signer.public_key()) == want.key {
        true => Ok(signer),
        false => Err(Failed::Stopped(KEY_MOVED.into())),
    }
}

fn unreached(error: noded_client::Error) -> Failed {
    match error.refused_by_the_node() {
        true => Failed::Stopped(error.to_string()),
        false => Failed::Missed(error.to_string()),
    }
}

fn unasked(asked: Asked) -> Failed {
    match asked {
        Asked::Unsigned(refused) => Failed::Missed(refused.0),
        Asked::Node(error) => unreached(error),
    }
}

async fn asked(
    client: &Client,
    signer: &dyn Signer,
    network: &str,
    query: push::Query,
) -> Settled<push::Reply> {
    let answer = client
        .role_query(
            Layer::Preconfirmed,
            signer,
            network.as_bytes(),
            push::ROLE,
            abi::encode(&query),
        )
        .await
        .map_err(unasked)?;
    abi::decode(&answer).map_err(|_| Failed::Stopped(UNREAD.into()))
}

async fn submit(
    client: &Client,
    signer: &dyn Signer,
    status: &Status,
    program: &str,
    op: Vec<u8>,
) -> Settled<()> {
    let frame = Frame::sign(
        signer,
        status.network.as_bytes(),
        status.anchor(),
        Some(salt()),
        program,
        op,
    )
    .await
    .map_err(|refused| Failed::Missed(refused.0))?;
    let receipt = client.preconfirm(frame.encode()).await.map_err(unreached)?;
    match receipt.outcome {
        abi::Outcome::Applied { .. } => Ok(()),
        abi::Outcome::Rejected(refusal) => Err(Failed::Stopped(refusal.sentence)),
    }
}

async fn received(client: &Client, status: &Status, want: &Want, through: u64) -> Settled<()> {
    let program = client
        .bound(notifications_contract::ROLE)
        .await
        .map_err(unreached)?;
    let signer = opened(want).await?;
    let op = abi::encode(&notifications_contract::Op::Received { through });
    submit(client, &*signer, status, &program, op).await
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn read_item(name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    crate::key::wake_item(name).map_err(KeyRefusal::Denied)
}

#[cfg(any(target_os = "ios", target_os = "android"))]
fn write_item(name: &str, bytes: &[u8]) -> Result<(), KeyRefusal> {
    crate::key::keep_wake_item(name, bytes).map_err(KeyRefusal::Denied)
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn read_item(name: &str) -> Result<Option<Vec<u8>>, KeyRefusal> {
    ducktape_host::secrets::read(name)
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn write_item(name: &str, bytes: &[u8]) -> Result<(), KeyRefusal> {
    ducktape_host::secrets::keep(name, Some(bytes))
}

#[cfg(target_os = "android")]
struct Items;

#[cfg(target_os = "android")]
impl wake::Items for Items {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        read_item(name).map_err(|refused| refused.sentence())
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), String> {
        write_item(name, value).map_err(|refused| refused.sentence())
    }
}

#[cfg(target_os = "android")]
pub fn woken(wake: &str) -> Option<String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let shown = runtime.block_on(wake::woken(&Items, wake))?;
    Some(notice_payload(shown).to_string())
}

#[cfg(any(target_os = "android", test))]
fn notice_payload(shown: wake::Shown) -> serde_json::Value {
    let mut payload = serde_json::Map::new();
    payload.insert("kind".into(), "notice".into());
    payload.insert("title".into(), shown.title.into());
    payload.insert("body".into(), shown.body.into());
    let named = [
        ("id", shown.tag),
        ("tag", shown.thread),
        ("link", shown.link),
    ];
    for (name, value) in named {
        if let Some(value) = value {
            payload.insert(name.into(), value.into());
        }
    }
    serde_json::Value::Object(payload)
}

fn stored<T, E: std::fmt::Display>(done: Result<Result<T, KeyRefusal>, E>) -> Settled<T> {
    match done {
        Ok(Ok(done)) => Ok(done),
        Ok(Err(KeyRefusal::NoStore(said))) => Err(Failed::Stopped(said)),
        Ok(Err(refused)) => Err(Failed::Missed(refused.sentence())),
        Err(lost) => Err(Failed::Missed(lost.to_string())),
    }
}

async fn wakes() -> Settled<Vec<wake::Record>> {
    let kept = stored(rt::task::blocking(|| read_item(wake::RECORDS)).await)?;
    Ok(wake::records(kept.as_deref()).unwrap_or_default())
}

async fn keep_wakes(records: Vec<wake::Record>) -> Settled<()> {
    let bytes = wake::bytes(&records).map_err(|error| Failed::Stopped(error.to_string()))?;
    stored(rt::task::blocking(move || write_item(wake::RECORDS, &bytes)).await)
}

async fn shown_through(chain: &str) -> Settled<u64> {
    let item = wake::shown_item(chain);
    let kept = stored(rt::task::blocking(move || read_item(&item)).await)?;
    Ok(wake::through(kept.as_deref()))
}

async fn recorded(
    want: &Want,
    url: &str,
    network: &str,
    key: &[u8],
    generation: u64,
) -> Settled<wake::Record> {
    let records = wakes().await?;
    let same = records.iter().find(|record| {
        record.chain == want.chain && record.network == network && record.key == key
    });
    let (locator, reader) = same.map_or_else(
        || (rand::random(), rand::random()),
        |record| (record.locator, record.reader),
    );
    let record = wake::Record {
        url: url.to_owned(),
        network: network.to_owned(),
        chain: want.chain.clone(),
        account: want.account,
        key: key.to_vec(),
        generation,
        locator,
        reader,
    };
    if !records.contains(&record) {
        keep_wakes(wake::kept(records, record.clone())).await?;
    }
    Ok(record)
}

async fn reads(client: &Client, network: &str, want: &Want, seed: &[u8; 32]) -> Settled<()> {
    use ring::signature::KeyPair as _;
    let pair = ring::signature::Ed25519KeyPair::from_seed_unchecked(seed)
        .map_err(|_| Failed::Stopped("a reader key's seed is not an Ed25519 seed".into()))?;
    let public = pair.public_key().as_ref().to_vec();
    let reader = ducktape_host::contract::os().reader();
    let reads = identity::reads_as(client, network, public.clone(), &*reader)
        .await
        .map_err(Failed::Missed)?;
    if reads == Some(want.account) {
        return Ok(());
    }
    let signer = opened(want).await?;
    identity::add_reader_key(client, network, want.account, public, READER, &*signer)
        .await
        .map_err(Failed::Missed)
}

async fn settle(want: &Want, url: &str, kept: Option<&Kept>) -> Settled<Option<Kept>> {
    let client = ducktape_host::backend::rpc_client(url.to_owned());
    let status = client.status().await.map_err(unreached)?;
    let program = client.bound(push::ROLE).await.map_err(unreached)?;
    let network = status.network.as_str();
    let key = hex_decode(&want.key).map_err(Failed::Stopped)?;
    let reader = ducktape_host::contract::os().reader();
    let registration = push::Query::Registration {
        account: want.account,
        key: key.clone(),
    };
    let row = match asked(&client, &*reader, network, registration).await? {
        push::Reply::Registration(row) => row,
        _ => return Err(Failed::Stopped(UNREAD.into())),
    };
    let Some(address) = &want.address else {
        if row.is_some() {
            let signer = opened(want).await?;
            let op = abi::encode(&push::Op::Unregister);
            submit(&client, &*signer, &status, &program, op).await?;
        }
        keep_wakes(wake::without(wakes().await?, &want.chain)).await?;
        return Ok(None);
    };
    let route = match asked(&client, &*reader, network, push::Query::Route).await? {
        push::Reply::Route(Some(route)) => route,
        push::Reply::Route(None) => return Err(Failed::Stopped(NO_SENDER.into())),
        _ => return Err(Failed::Stopped(UNREAD.into())),
    };
    let outbound = match asked(&client, &*reader, network, push::Query::Outbound).await? {
        push::Reply::Authority(Some(outbound)) => outbound,
        push::Reply::Authority(None) => return Err(Failed::Stopped(NO_SENDER.into())),
        _ => return Err(Failed::Stopped(UNREAD.into())),
    };
    let token = Token {
        network: outbound.path.sending_network().to_vec(),
        address: address.clone(),
    };
    let relay = hex_encode(&abi::encode(&(token.network.clone(), route.relay.key)));
    let generation = identity::generation(&client, network, &key, &*reader)
        .await
        .map_err(Failed::Missed)?;
    let record = recorded(want, url, network, &key, generation).await?;
    if let Err(error) = reads(&client, network, want, &record.reader).await {
        tracing::info!(target: "ducktape::phone", chain = want.chain, ?error,
            "this phone's notices are read as no one");
    }
    let through = shown_through(&want.chain).await.unwrap_or_default();
    if through > 0
        && let Err(error) = received(&client, &status, want, through).await
    {
        tracing::info!(target: "ducktape::phone", chain = want.chain, ?error,
            "this phone did not say how far it received its notices");
    }
    if stands(row.as_ref(), &route.key, generation, &relay, kept, address) {
        return Ok(kept.map(|kept| Kept {
            url: url.to_owned(),
            ..kept.clone()
        }));
    }
    let enrollment = Enrollment {
        network: network.as_bytes().to_vec(),
        account: want.account,
        key,
        generation,
        sender: route.key,
        contact: Contact {
            recipient: delivery::Pending::from_seed(record.locator).recipient(),
            token: token
                .seal(&route.relay.key, &fresh())
                .map_err(|refused| Failed::Stopped(refused.to_string()))?,
            same_address: token.same_address(),
        },
    };
    let sealed = enrollment
        .seal(&program, &fresh())
        .map_err(|refused| Failed::Stopped(refused.to_string()))?;
    let sealed_as = digest(&sealed);
    let register = push::Op::Register {
        sender: route.key,
        sealed,
    };
    let signer = opened(want).await?;
    submit(&client, &*signer, &status, &program, abi::encode(&register)).await?;
    Ok(Some(Kept {
        url: url.to_owned(),
        network: network.to_owned(),
        account: want.account,
        key: want.key.clone(),
        keyring: want.keyring.clone(),
        generation,
        digest: sealed_as,
        address: address.clone(),
        relay,
    }))
}

fn fresh() -> delivery::Seeds {
    delivery::Seeds {
        ephemeral: rand::random(),
        file_key: rand::random(),
        nonce: rand::random(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_worded_wake_is_ring_kts_notice_under_its_change_in_its_places_group() {
        let shown = wake::Shown {
            title: "general".into(),
            body: "ada: hi".into(),
            link: Some("duck://n/x".into()),
            tag: Some("n/7".into()),
            thread: None,
        };
        let payload = notice_payload(shown);
        assert_eq!(payload["kind"], "notice");
        assert_eq!(payload["id"], "n/7");
        assert_eq!(payload["title"], "general");
        assert!(payload.get("tag").is_none());
    }

    fn tokens(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(kind, token)| ((*kind).to_owned(), (*token).to_owned()))
            .collect()
    }

    fn on(chain: &str, account: Option<u64>, key: &str) -> Network {
        Network {
            chain: chain.into(),
            account,
            key: key.into(),
            keyring: format!("{key}-ring"),
        }
    }

    fn apple(token: &str, voip: Option<&str>) -> Address {
        Address::Apple {
            token: token.into(),
            sandbox: false,
            voip: voip.map(str::to_owned),
        }
    }

    fn enrolled(network: &Network, address: &Address) -> Kept {
        Kept {
            url: "http://127.0.0.1:1".into(),
            network: network.chain.clone(),
            account: network.account.unwrap_or_default(),
            key: network.key.clone(),
            keyring: network.keyring.clone(),
            generation: 2,
            digest: digest(b"sealed"),
            address: address.clone(),
            relay: "r1".into(),
        }
    }

    fn settled_as(due: &[Want]) -> BTreeMap<String, Want> {
        due.iter()
            .map(|want| (want.chain.clone(), want.clone()))
            .collect()
    }

    fn want(chain: &str, address: Option<Address>) -> Want {
        Want {
            chain: chain.into(),
            account: 3,
            key: "bb".into(),
            keyring: "bb-ring".into(),
            address,
        }
    }

    #[test]
    fn the_alert_token_is_the_address_and_carries_its_call_token() {
        let have = tokens(&[("voip", "v1"), ("apns", "a1"), ("fcm", "f1")]);
        let address = address_of(&have, "production");
        assert_eq!(address, Some(apple("a1", Some("v1"))));
        let sandbox = Address::Apple {
            token: "a1".into(),
            sandbox: true,
            voip: Some("v1".into()),
        };
        assert_eq!(address_of(&have, "sandbox"), Some(sandbox));
        let alone = tokens(&[("apns", "a1"), ("voip", "")]);
        assert_eq!(address_of(&alone, "production"), Some(apple("a1", None)));
        let android = tokens(&[("apns", ""), ("voip", "v1"), ("fcm", "f1")]);
        let address = address_of(&android, "production");
        assert_eq!(address, Some(Address::Android { token: "f1".into() }));
        let calls = tokens(&[("voip", "v1")]);
        assert_eq!(address_of(&calls, "production"), None);
    }

    #[test]
    fn a_page_s_subscription_is_its_address() {
        let page = serde_json::json!({
            "endpoint": "https://push.example/s1",
            "expirationTime": null,
            "keys": { "p256dh": "AQID", "auth": "BAU=" },
        });
        let have = tokens(&[("web", &page.to_string())]);
        let web = Address::Web {
            endpoint: "https://push.example/s1".into(),
            p256dh: vec![1, 2, 3],
            auth: vec![4, 5],
        };
        assert_eq!(address_of(&have, "production"), Some(web));
        let torn = tokens(&[("web", "{\"endpoint\":\"https://push.example/s1\"}")]);
        assert_eq!(address_of(&torn, "production"), None);
    }

    #[test]
    fn every_listed_network_with_an_account_is_due_until_it_settles() {
        let address = apple("a1", Some("v1"));
        let reached = BTreeMap::from([
            ("http://a".to_owned(), on("home#0a0a0a0a", Some(15), "aa")),
            ("http://b".to_owned(), on("away#0b0b0b0b", Some(3), "bb")),
            ("http://b2".to_owned(), on("away#0b0b0b0b", Some(4), "b2")),
        ]);
        let nodes = BTreeMap::from([("http://c".to_owned(), "far#0c0c0c0c".to_owned())]);
        let listed =
            ["http://a", "http://b", "http://b2", "http://c", "http://d"].map(String::from);
        let networks = networks(&listed, &reached, &nodes);
        assert_eq!(
            networks
                .iter()
                .map(|network| network.chain.as_str())
                .collect::<Vec<_>>(),
            ["home#0a0a0a0a", "away#0b0b0b0b", "far#0c0c0c0c"]
        );
        let none = BTreeMap::new();
        let due = plan(&networks, Some(&address), &none, &BTreeMap::new());
        let chains: Vec<&str> = due.iter().map(|want| want.chain.as_str()).collect();
        assert_eq!(chains, ["home#0a0a0a0a", "away#0b0b0b0b"]);
        let accounts: Vec<u64> = due.iter().map(|want| want.account).collect();
        assert_eq!(accounts, [15, 3]);
        assert!(
            due.iter()
                .all(|want| want.keyring == format!("{}-ring", want.key))
        );
        assert!(
            due.iter()
                .all(|want| want.address.as_ref() == Some(&address))
        );
        let again = plan(&networks, Some(&address), &none, &settled_as(&due));
        assert!(again.is_empty(), "a settled enrollment was due again");
        let moved = apple("a2", Some("v1"));
        let again = plan(&networks, Some(&moved), &none, &settled_as(&due));
        assert_eq!(
            again.len(),
            2,
            "a moved token left its enrollments standing"
        );
        for idle in [
            on("", Some(15), "ab"),
            on("home#0a0a0a0a", Some(15), ""),
            on("home#0a0a0a0a", None, "ab"),
        ] {
            assert!(plan(&[idle], Some(&address), &none, &BTreeMap::new()).is_empty());
        }
    }

    #[test]
    fn a_phone_with_no_token_leaves_only_what_it_enrolled() {
        let home = on("home#0a0a0a0a", Some(15), "aa");
        let away = on("away#0b0b0b0b", Some(3), "bb");
        let here = [home.clone(), away];
        let address = apple("a1", None);
        let kept = BTreeMap::from([(home.chain.clone(), enrolled(&home, &address))]);
        let due = plan(&here, None, &kept, &BTreeMap::new());
        assert_eq!(due.len(), 1);
        assert_eq!(
            (due[0].chain.as_str(), &due[0].address),
            ("home#0a0a0a0a", &None)
        );
    }

    #[test]
    fn a_forgotten_network_leaves_and_a_listed_one_stays() {
        let address = apple("a1", None);
        let home = on("home#0a0a0a0a", Some(15), "aa");
        let away = on("away#0b0b0b0b", Some(3), "bb");
        let kept = BTreeMap::from([
            (home.chain.clone(), enrolled(&home, &address)),
            (away.chain.clone(), enrolled(&away, &address)),
        ]);
        let stored: Vec<_> = kept.values().map(json_of).collect();
        let relaunched: Vec<Kept> = stored.iter().filter_map(kept_of).collect();
        let before: Vec<Kept> = kept.values().cloned().collect();
        assert_eq!(
            relaunched, before,
            "an enrollment did not survive a relaunch"
        );

        let nodes = BTreeMap::from([("http://a".to_owned(), "home#0a0a0a0a".to_owned())]);
        let reached = BTreeMap::from([("http://a".to_owned(), home.clone())]);
        let after = networks(&["http://a".to_owned()], &reached, &nodes);
        let due = plan(&after, Some(&address), &kept, &BTreeMap::new());
        let leaves: Vec<&Want> = due.iter().filter(|want| want.address.is_none()).collect();
        assert_eq!(leaves, [&want("away#0b0b0b0b", None)]);
        let again = plan(&after, Some(&address), &kept, &settled_as(&due));
        assert!(again.is_empty(), "a leave that settled was due again");

        let nodes = BTreeMap::from([
            ("http://a".to_owned(), "home#0a0a0a0a".to_owned()),
            ("http://b2".to_owned(), "away#0b0b0b0b".to_owned()),
        ]);
        let listed = ["http://a", "http://b2"].map(String::from);
        let still = networks(&listed, &reached, &nodes);
        let due = plan(&still, Some(&address), &kept, &BTreeMap::new());
        assert!(
            due.iter().all(|want| want.address.is_some()),
            "a listed network left"
        );
    }

    #[test]
    fn a_row_stands_only_as_this_phone_sealed_it_for_the_sender_and_generation() {
        let address = apple("a1", Some("v1"));
        let kept = enrolled(&on("home#0a0a0a0a", Some(15), "aa"), &address);
        let sender = [7; 32];
        let row = Registration {
            generation: 2,
            sender,
            order: 9,
            sealed: b"sealed".to_vec(),
        };
        assert!(stands(Some(&row), &sender, 2, "r1", Some(&kept), &address));
        assert!(
            !stands(Some(&row), &sender, 2, "r2", Some(&kept), &address),
            "a row whose token was sealed for another relay or network stood"
        );
        assert!(
            !stands(None, &sender, 2, "r1", Some(&kept), &address),
            "a retired row stood"
        );
        assert!(
            !stands(Some(&row), &sender, 2, "r1", None, &address),
            "a row this phone did not seal stood"
        );
        assert!(
            !stands(Some(&row), &[8; 32], 2, "r1", Some(&kept), &address),
            "another sender's row stood"
        );
        assert!(
            !stands(Some(&row), &sender, 3, "r1", Some(&kept), &address),
            "an older generation's row stood"
        );
        let moved = apple("a2", Some("v1"));
        assert!(
            !stands(Some(&row), &sender, 2, "r1", Some(&kept), &moved),
            "a moved token's row stood"
        );
        let replaced = Registration {
            sealed: b"another".to_vec(),
            ..row
        };
        assert!(
            !stands(Some(&replaced), &sender, 2, "r1", Some(&kept), &address),
            "another seal stood"
        );
    }

    #[test]
    fn a_remembered_node_hides_no_reached_one_of_its_chain() {
        let reached =
            BTreeMap::from([("http://b2".to_owned(), on("away#0b0b0b0b", Some(4), "b2"))]);
        let nodes = BTreeMap::from([("http://b1".to_owned(), "away#0b0b0b0b".to_owned())]);
        let listed = ["http://b1", "http://b2"].map(String::from);
        let networks = networks(&listed, &reached, &nodes);
        assert_eq!(networks, [on("away#0b0b0b0b", Some(4), "b2")]);
        let address = apple("a1", None);
        let due = plan(
            &networks,
            Some(&address),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(
            due.len(),
            1,
            "nothing due on a chain one of whose nodes answered"
        );
    }

    #[test]
    fn a_registration_signs_with_the_kept_key_it_names() {
        use ducktape_host::contract::KeyKind;
        use futures::executor::block_on;
        let os = ducktape_host::contract::os();
        let named = |key: &std::sync::Arc<dyn noded_client::Signer>| hex_encode(&key.public_key());
        let classical = block_on(os.make_device_key("signer-for", KeyKind::Ed25519))
            .unwrap()
            .unwrap();
        let alone = block_on(signer_for("signer-for", &named(&classical)))
            .unwrap()
            .unwrap();
        assert_eq!(named(&alone), named(&classical));
        let moved = block_on(os.make_device_key("signer-for", KeyKind::MlDsa65))
            .unwrap()
            .unwrap();
        let chosen = block_on(signer_for("signer-for", &named(&moved)))
            .unwrap()
            .unwrap();
        assert_eq!(named(&chosen), named(&moved));
        let chosen = block_on(signer_for("signer-for", &named(&classical)))
            .unwrap()
            .unwrap();
        assert_eq!(named(&chosen), named(&classical));
    }

    #[test]
    fn a_key_that_is_not_the_one_enrolled_stops() {
        use ducktape_host::contract::KeyKind;
        use futures::executor::block_on;
        let os = ducktape_host::contract::os();
        let key = block_on(os.make_device_key("opened", KeyKind::Ed25519))
            .unwrap()
            .unwrap();
        let mut ours = want("opened", None);
        ours.keyring = "opened".into();
        ours.key = hex_encode(&key.public_key());
        let signer = block_on(opened(&ours)).ok().unwrap();
        assert_eq!(signer.public_key(), key.public_key());
        ours.key = "ab".into();
        let refused = block_on(opened(&ours)).err();
        assert_eq!(refused, Some(Failed::Stopped(KEY_MOVED.into())));
    }

    #[test]
    fn a_node_s_refusal_stops_and_a_node_not_reached_is_missed() {
        let refused = noded_client::Error::Failed {
            status: 404,
            sentence: "no".into(),
        };
        assert!(matches!(unreached(refused), Failed::Stopped(_)));
        let down = noded_client::Error::Failed {
            status: 503,
            sentence: "later".into(),
        };
        assert!(matches!(unreached(down), Failed::Missed(_)));
        let away = noded_client::Error::Unreachable("no route".into());
        assert_eq!(unreached(away), Failed::Missed("no route".into()));
        let locked = Asked::Unsigned(noded_client::SignError("the phone is locked".into()));
        assert_eq!(
            unasked(locked),
            Failed::Missed("the phone is locked".into())
        );
    }

    #[test]
    fn a_second_node_of_a_reached_chain_is_not_reached() {
        let reached = BTreeMap::from([("http://a".to_owned(), on("away#0b0b0b0b", Some(3), "bb"))]);
        let nodes = BTreeMap::from([
            ("http://a2".to_owned(), "away#0b0b0b0b".to_owned()),
            ("http://c".to_owned(), "far#0c0c0c0c".to_owned()),
        ]);
        let listed = ["http://a", "http://a2", "http://c", "http://d"].map(String::from);
        let none = BTreeSet::new();
        assert_eq!(
            unheard(&listed, &reached, &none, &nodes).as_deref(),
            Some("http://c")
        );
        let missed = BTreeSet::from(["http://c".to_owned()]);
        assert_eq!(
            unheard(&listed, &reached, &missed, &nodes).as_deref(),
            Some("http://d")
        );
    }

    fn registrar(cx: &mut gpui_kit::TestAppContext) -> (Shared, Entity<Registrar>) {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
        let registrar = cx.update(|cx| Registrar::start(shared.clone(), cx));
        (shared, registrar)
    }

    #[gpui_kit::test]
    fn a_refused_enrollment_waits_on_its_inputs(cx: &mut gpui_kit::TestAppContext) {
        use ducktape_host::session::KnownState;
        let (shared, registrar) = registrar(cx);
        let refused = want("away#0b0b0b0b", Some(apple("a1", None)));
        registrar.update(cx, |this, cx| {
            this.landed(refused.clone(), Err(Failed::Stopped("404".into())), cx);
            assert_eq!(this.next(vec![refused.clone()]), None);
        });
        shared.known.update(cx, |known, cx| {
            let moved = KnownState {
                recent_endpoints: vec![ducktape_host::backend::RecentEndpoint {
                    url: "http://127.0.0.1:1".into(),
                    network: "testkit".into(),
                    ..Default::default()
                }],
                ..KnownState::default()
            };
            known.seed(moved, cx)
        });
        registrar.update(cx, |this, _| {
            assert_eq!(
                this.next(vec![refused.clone()]),
                Some(refused),
                "the list moved and the refusal stood"
            );
        });
    }

    #[gpui_kit::test]
    fn an_enrollment_not_settled_lets_the_rest_go_and_is_tried_again_back_in_front(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        let (_, registrar) = registrar(cx);
        let first = want("away#0b0b0b0b", Some(apple("a1", None)));
        let then = want("far#0c0c0c0c", None);
        registrar.update(cx, |this, cx| {
            this.landed(first.clone(), Err(Failed::Missed("503".into())), cx);
            assert!(
                this.busy.is_none(),
                "an enrollment waiting to be tried again held the registrar"
            );
            assert_eq!(
                this.next(vec![first.clone(), then.clone()]),
                Some(then.clone())
            );
        });
        cx.update(|cx| cx.set_global(Backgrounded(false)));
        registrar.update(cx, |this, _| {
            assert_eq!(
                this.next(vec![first.clone(), then]),
                Some(first),
                "back in front and it stood aside"
            );
        });
    }

    #[gpui_kit::test]
    fn what_the_chain_holds_is_kept_and_a_leave_forgets_it(cx: &mut gpui_kit::TestAppContext) {
        let (_, registrar) = registrar(cx);
        let address = apple("a1", None);
        let held = want("away#0b0b0b0b", Some(address.clone()));
        let row = enrolled(&on("away#0b0b0b0b", Some(3), "bb"), &address);
        registrar.update(cx, |this, cx| {
            this.landed(held.clone(), Ok(Some(row.clone())), cx);
            assert_eq!(this.settled.get("away#0b0b0b0b"), Some(&held));
            assert_eq!(this.kept.get("away#0b0b0b0b"), Some(&row));
        });
        let leave = want("away#0b0b0b0b", None);
        registrar.update(cx, |this, cx| {
            this.kept.insert("far#0c0c0c0c".into(), row.clone());
            this.landed(leave.clone(), Ok(None), cx);
            this.landed(
                want("far#0c0c0c0c", None),
                Err(Failed::Stopped("404".into())),
                cx,
            );
            assert!(this.kept.is_empty(), "a leave left its enrollment kept");
        });
        assert!(
            load().kept.is_empty(),
            "the prefs still hold a left enrollment"
        );
    }

    #[gpui_kit::test]
    fn a_tap_switches_to_a_node_that_answered(cx: &mut gpui_kit::TestAppContext) {
        use ducktape_host::backend::RecentEndpoint;
        use ducktape_host::session::KnownState;
        let (shared, registrar) = registrar(cx);
        let [b1, b2, b3] = [
            "http://127.0.0.1:1",
            "http://127.0.0.1:2",
            "http://127.0.0.1:3",
        ];
        let listed = KnownState {
            recent_endpoints: [b1, b2, b3]
                .map(|url| RecentEndpoint {
                    url: url.into(),
                    network: "away".into(),
                    ..Default::default()
                })
                .into(),
            ..KnownState::default()
        };
        shared.known.update(cx, |known, cx| known.seed(listed, cx));
        let away = "away#0b0b0b0b";
        registrar.update(cx, |this, cx| {
            this.nodes = [b1, b2, b3].map(|url| (url.into(), away.into())).into();
            this.reached = BTreeMap::from([(b3.into(), on(away, Some(4), "b3"))]);
            this.missed = BTreeSet::from([b1.into()]);
            assert_eq!(this.node_of(away, cx).as_deref(), Some(b3));
            this.reached.clear();
            assert_eq!(this.node_of(away, cx).as_deref(), Some(b2));
        });
    }

    #[gpui_kit::test]
    fn a_missed_node_is_tried_again_back_in_front(cx: &mut gpui_kit::TestAppContext) {
        use ducktape_host::backend::RecentEndpoint;
        use ducktape_host::session::KnownState;
        let (shared, registrar) = registrar(cx);
        let node = "http://127.0.0.1:1".to_owned();
        let listed = KnownState {
            recent_endpoints: vec![RecentEndpoint {
                url: node.clone(),
                network: "away".into(),
                ..Default::default()
            }],
            ..KnownState::default()
        };
        shared.known.update(cx, |known, cx| known.seed(listed, cx));
        let missed = |cx: &mut gpui_kit::TestAppContext| {
            registrar.update(cx, |this, _| {
                this.busy = None;
                this.missed.insert(node.clone());
            })
        };
        let reaching = |cx: &mut gpui_kit::TestAppContext| {
            registrar.read_with(cx, |this, _| {
                this.busy.is_some() && !this.missed.contains(&node)
            })
        };
        missed(cx);
        cx.update(|cx| cx.set_global(Backgrounded(false)));
        assert!(reaching(cx), "not tried again at the first front");
        missed(cx);
        cx.update(|cx| cx.set_global(Backgrounded(true)));
        assert!(!reaching(cx), "tried again behind");
        cx.update(|cx| cx.set_global(Backgrounded(false)));
        missed(cx);
        cx.update(|cx| cx.set_global(Backgrounded(false)));
        assert!(reaching(cx), "not tried again back in front");
    }
}
