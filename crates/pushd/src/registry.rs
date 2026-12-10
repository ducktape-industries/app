//! The device registry: which devices an account's notices go to, and the
//! door they register through.
//!
//! A phone sends a [`Registration`] (`ducktape_host::push`: the shape, the
//! namespace, the preimage) to `POST /v1/devices`. It is taken when:
//! - its kind is `voip` or `apns` (each with an APNs `env`, its token hex),
//!   `fcm` (no env) or `web` (no env; its token a
//!   browser's push subscription, `web_push.rs`, an https endpoint on a
//!   named host);
//! - its `at` is within [`AT_WINDOW_MS`] of now AND newer than the `at`
//!   kept for that key and kind: an old message replayed (a stale token
//!   put back after a rotation, a leave undone) changes nothing, whatever
//!   the window;
//! - its signature verifies under the key it names;
//! - the chain is one pushd follows, and that chain's identity program says
//!   the key acts as the account (`Query::OfKey`, asked of the network's
//!   node with pushd's own key);
//! - a `reader`, when it carries one, is a 32-byte Ed25519 seed: the key the
//!   account's notifiers sign their queries with (`main.rs`).
//!
//! The door also takes a desk's `GET /v1/attend` and a device's
//! `POST /v1/seen` (`attend.rs`), checked by the same rules ([`signed_by`],
//! [`Door::acting`]) under their own namespaces.
//!
//! `GET /v1/health` asks each followed network's node for its status: 200
//! when every node speaks pushd's contract, else 503, a line a network
//! either way, so a node that moved on is seen rather than retried quietly.
//!
//! An empty token is the device leaving: its row stays as a tombstone (its
//! `at` is what refuses a replay of the token it withdrew), and nothing is
//! sent to it. A token registered under another key (the phone seated
//! another account) leaves the old key's row the same way. Every hour each
//! key is asked of identity again, and one that no longer acts as its
//! account is dropped: a phone taken off an account stops hearing the
//! account's notices then at the latest.
//!
//! The rows of each network live in `<data>/<network>/devices.json`,
//! written whole, readable by its owner alone (a row keeps its reader's
//! seed until the device leaves), and renamed into place. The process that
//! runs a network's
//! notifiers ([`Devices::follow`]) reads the file again when it moved, so
//! the door and the notifiers need not share a process: with several
//! networks the supervisor holds the door and each child its network. Both
//! write it (the door a registration, the child a token APNs or FCM calls
//! gone), so each write is one [`Devices::edit`] under the file's lock.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use commonware_codec::DecodeExt as _;
use commonware_cryptography::Verifier as _;
use commonware_cryptography::ed25519;
use ducktape_host::push::{
    AT_WINDOW_MS, ATTEND_ROUTE, KeyScheme, NAMESPACE, ROUTE, Registration, SEEN_ROUTE, Seen,
};
use http_body_util::{BodyExt as _, Full};
use hyper::body::Bytes;
use hyper::{Request, Response, StatusCode};

const BODY_LIMIT: usize = 4096;

const SIGNED_BODY_LIMIT: usize =
    BODY_LIMIT + 2 * (mldsa::PUBLIC_KEY_LEN - 32) + 2 * (mldsa::PROOF_LEN - 64);

const RECHECK_EVERY: Duration = Duration::from_secs(60 * 60);

const PER_CLIENT: u32 = 30;
const OVERALL: u32 = 300;

const REQUEST_HEAD_AND_BODY_DEADLINE: Duration = Duration::from_secs(10);

/// One device's token, as the file keeps it.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Row {
    pub account: u64,
    pub key: String,
    pub kind: String,
    /// Empty: the device left (a tombstone).
    pub token: String,
    pub env: String,
    pub at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reader: String,
}

/// A network's rows, shared between the door that writes them and the
/// channels that read them ([`Push`](crate::push::Push)).
#[derive(Default)]
pub struct Devices {
    rows: Mutex<Vec<Row>>,
    seen: Mutex<Option<SystemTime>>,
    file: Option<PathBuf>,
}

impl Devices {
    /// The rows `file` holds; none when it is not there yet.
    pub fn load(file: &Path) -> Result<Arc<Self>, String> {
        let rows = match std::fs::read(file) {
            Ok(bytes) => rows_of(&bytes).map_err(|error| format!("{}: {error}", file.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(format!("{}: {error}", file.display())),
        };
        let seen = std::fs::metadata(file)
            .and_then(|metadata| metadata.modified())
            .ok();
        Ok(Arc::new(Self {
            rows: Mutex::new(rows),
            seen: Mutex::new(seen),
            file: Some(file.to_owned()),
        }))
    }

    /// Reads `file` again when it moved since the last read, or was
    /// written here since ([`Devices::edit`]): whether it did.
    pub fn follow(&self, file: &Path) -> bool {
        let modified = std::fs::metadata(file)
            .and_then(|metadata| metadata.modified())
            .ok();
        let mut seen = lock(&self.seen);
        if modified.is_none() || modified == *seen {
            return false;
        }
        match std::fs::read(file).and_then(|bytes| rows_of(&bytes).map_err(std::io::Error::other)) {
            Ok(rows) => {
                *lock(&self.rows) = rows;
                *seen = modified;
                true
            }
            Err(error) => {
                tracing::warn!(target: "pushd", file = %file.display(), %error, "devices not read");
                false
            }
        }
    }

    /// `account`'s tokens of `kind`, each with its env.
    pub fn tokens(&self, account: u64, kind: &str) -> Vec<(String, String)> {
        lock(&self.rows)
            .iter()
            .filter(|row| row.account == account && row.kind == kind && !row.token.is_empty())
            .map(|row| (row.token.clone(), row.env.clone()))
            .collect()
    }

    /// Each account with a device, and its canonical signer: the smallest
    /// of its keys with a token. One notifier runs per account on that
    /// signer, never one per device (chat keys its store by signer: two
    /// would announce every mention twice).
    pub fn accounts(&self) -> Vec<(u64, String)> {
        let mut accounts: HashMap<u64, String> = HashMap::new();
        for row in lock(&self.rows).iter().filter(|row| !row.token.is_empty()) {
            let signer = accounts
                .entry(row.account)
                .or_insert_with(|| row.key.clone());
            if row.key < *signer {
                *signer = row.key.clone();
            }
        }
        let mut accounts: Vec<_> = accounts.into_iter().collect();
        accounts.sort();
        accounts
    }

    pub fn reader(&self, account: u64) -> Option<String> {
        lock(&self.rows)
            .iter()
            .filter(|row| row.account == account && !row.token.is_empty())
            .filter(|row| !row.reader.is_empty())
            .max_by_key(|row| row.at)
            .map(|row| row.reader.clone())
    }

    pub(crate) fn put(&self, row: Row) -> std::io::Result<bool> {
        self.edit(|rows| put(rows, row))
    }

    pub(crate) fn drop_token(&self, kind: &str, token: &str) -> std::io::Result<bool> {
        self.edit(|rows| {
            let mut dropped = false;
            for row in rows
                .iter_mut()
                .filter(|row| row.kind == kind && row.token == token && !token.is_empty())
            {
                row.token.clear();
                row.reader.clear();
                dropped = true;
            }
            dropped
        })
    }

    pub(crate) fn edit<T>(&self, change: impl FnOnce(&mut Vec<Row>) -> T) -> std::io::Result<T> {
        let mut rows = lock(&self.rows);
        let Some(file) = &self.file else {
            return Ok(change(&mut rows));
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let held = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(file.with_extension("json.lock"))?;
        held.lock()?;
        let mut fresh = match std::fs::read(file) {
            Ok(bytes) => rows_of(&bytes).map_err(std::io::Error::other)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let answer = change(&mut fresh);
        let tmp = file.with_extension("json.tmp");
        {
            use std::io::Write as _;
            use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
            let mut written = std::fs::OpenOptions::new()
                .create(true)
                .truncate(true)
                .write(true)
                .mode(0o600)
                .open(&tmp)?;
            written.set_permissions(std::fs::Permissions::from_mode(0o600))?;
            written.write_all(&serde_json::to_vec_pretty(&fresh)?)?;
        }
        std::fs::rename(&tmp, file)?;
        *rows = fresh;
        drop(rows);
        *lock(&self.seen) = None;
        Ok(answer)
    }
}

fn put(rows: &mut Vec<Row>, row: Row) -> bool {
    let at = rows
        .iter()
        .position(|kept| kept.key == row.key && kept.kind == row.kind);
    if at.is_some_and(|at| rows[at].at >= row.at) {
        return false;
    }
    if !row.token.is_empty() {
        rows.iter_mut()
            .filter(|kept| kept.kind == row.kind && kept.token == row.token)
            .for_each(|kept| {
                kept.token.clear();
                kept.reader.clear();
            });
    }
    match at {
        Some(at) => rows[at] = row,
        None => rows.push(row),
    }
    true
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Why a registration was not taken, and the status that says so.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused(pub u16, pub String);

fn bad(reason: impl Into<String>) -> Refused {
    Refused(400, reason.into())
}

pub fn reader_key(seed: &str) -> Result<ed25519::PrivateKey, Refused> {
    let seed: [u8; 32] = hex(seed)?
        .try_into()
        .map_err(|_| bad("a reader key's seed is 32 bytes"))?;
    ed25519::PrivateKey::decode(seed.as_slice())
        .map_err(|_| bad("the reader key is not an Ed25519 key"))
}

/// Whether a token of `kind` and `env` is one pushd takes.
fn taken(kind: &str, env: &str) -> Result<(), Refused> {
    match (kind, env) {
        ("voip" | "apns", "production" | "sandbox") | ("fcm" | "web", "") => Ok(()),
        ("voip" | "apns", _) => Err(bad("an APNs token's env is production or sandbox")),
        ("fcm" | "web", _) => Err(bad("an fcm or web token has no env")),
        _ => Err(bad("a token's kind is voip, apns, fcm or web")),
    }
}

/// The rows a devices file holds; one of a kind pushd doesn't take refuses the file.
fn rows_of(bytes: &[u8]) -> Result<Vec<Row>, String> {
    let rows: Vec<Row> = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
    match (rows.iter()).find(|row| taken(&row.kind, &row.env).is_err()) {
        Some(row) => Err(format!(
            "a row of kind {:?} (env {:?}), which pushd doesn't take",
            row.kind, row.env
        )),
        None => Ok(rows),
    }
}

/// `registration` checked for what needs no node: its fields, its time
/// against `now` (unix ms), its signature. The key it names, decoded.
pub fn checked(registration: &Registration, now: u64) -> Result<Vec<u8>, Refused> {
    taken(&registration.kind, &registration.env)?;
    let most = match registration.kind.as_str() {
        "web" => BODY_LIMIT,
        _ => 512,
    };
    if registration.token.len() > most || registration.chain.len() > 128 {
        return Err(bad("a token is at most 512 bytes, a chain 128"));
    }
    let token = &registration.token;
    match registration.kind.as_str() {
        "fcm" => {}
        "web" if token.is_empty() => {}
        "web" => {
            crate::web_push::Subscription::parse(token).map_err(bad)?;
        }
        _ if !token.bytes().all(|byte| byte.is_ascii_hexdigit()) => {
            return Err(bad("an APNs token is hex"));
        }
        _ => {}
    }
    if !registration.reader.is_empty() {
        reader_key(&registration.reader)?;
    }
    signed_by(
        &registration.key,
        registration.scheme,
        &registration.sig,
        (NAMESPACE, &registration.preimage()),
        registration.at,
        now,
    )
}

/// A message `key` (hex) signed as `sig` (hex) over `namespace` and
/// `preimage`, at `at` within [`AT_WINDOW_MS`] of `now` (unix ms): the key,
/// decoded.
pub fn signed_by(
    key: &str,
    scheme: KeyScheme,
    sig: &str,
    (namespace, preimage): (&[u8], &[u8]),
    at: u64,
    now: u64,
) -> Result<Vec<u8>, Refused> {
    if at.abs_diff(now) > AT_WINDOW_MS {
        return Err(bad("the registration's time is too far from now"));
    }
    let (key, sig) = (hex(key)?, hex(sig)?);
    let signed = match scheme {
        KeyScheme::Ed25519 => {
            let public = ed25519::PublicKey::decode(key.as_slice())
                .map_err(|_| bad("the key is not an Ed25519 public key"))?;
            let signature = ed25519::Signature::decode(sig.as_slice())
                .map_err(|_| bad("the signature does not decode"))?;
            public.verify(namespace, preimage, &signature)
        }
        KeyScheme::MlDsa65 => mldsa::verify(&key, namespace, preimage, &sig),
    };
    if !signed {
        return Err(bad("the signature is not the key's over this registration"));
    }
    Ok(key)
}

fn hex(text: &str) -> Result<Vec<u8>, Refused> {
    noded_client::hex::hex_decode(text).map_err(|_| bad("not hex"))
}

/// What the door knows of one network: its rows and the node that answers
/// which account a key acts as.
pub struct Followed {
    pub name: String,
    pub devices: Arc<Devices>,
    pub client: noded_client::Client,
    /// The chain id (`<network>#<salt>`) and the network's name as frames
    /// name it, once the node answered.
    pub chain: Mutex<Option<(String, String)>>,
    /// The socket the process running its notifiers takes desks and seens
    /// on ([`crate::attend`]).
    pub attend: PathBuf,
}

impl Followed {
    async fn chain(&self) -> Option<(String, String)> {
        if let Some(chain) = lock(&self.chain).clone() {
            return Some(chain);
        }
        let status = self.client.status().await.ok()?;
        let chain = ducklink::ChainId::of(&status.network, &status.genesis)
            .map_or_else(|| status.network.clone(), |chain| chain.to_string());
        let answer = (chain, status.network);
        *lock(&self.chain) = Some(answer.clone());
        Some(answer)
    }

    async fn health(&self) -> Result<String, String> {
        let contract = self.client.status().await.map(|status| status.contract);
        said(&self.name, contract.map_err(|error| error.to_string()))
    }
}

fn said(name: &str, contract: Result<u32, String>) -> Result<String, String> {
    let speaks = noded_client::wire::NODE_CONTRACT;
    match contract {
        Ok(contract) if contract == speaks => Ok(format!(
            "{name}: node speaks contract {contract}, pushd speaks {speaks}"
        )),
        Ok(contract) => Err(format!(
            "{name}: node speaks contract {contract}, pushd speaks {speaks}"
        )),
        Err(error) => Err(format!("{name}: the node did not answer: {error}")),
    }
}

fn health(said: Vec<Result<String, String>>) -> (u16, String) {
    if said.is_empty() {
        return (503, "pushd follows no network\n".into());
    }
    let status = match said.iter().all(Result::is_ok) {
        true => 200,
        false => 503,
    };
    let lines = said
        .into_iter()
        .map(|line| line.unwrap_or_else(|line| line) + "\n")
        .collect();
    (status, lines)
}

#[derive(Default)]
struct Counts {
    since: Option<Instant>,
    all: u32,
    per: HashMap<IpAddr, u32>,
}

impl Counts {
    fn take(&mut self, client: IpAddr) -> bool {
        if self
            .since
            .is_none_or(|since| since.elapsed() >= Duration::from_secs(60))
        {
            *self = Counts {
                since: Some(Instant::now()),
                ..Counts::default()
            };
        }
        if self.all >= OVERALL {
            return false;
        }
        let sent = self.per.entry(client).or_default();
        if *sent >= PER_CLIENT {
            return false;
        }
        *sent += 1;
        self.all += 1;
        true
    }
}

fn client_address_from_trusted_loopback_proxy(headers: &hyper::HeaderMap, peer: IpAddr) -> IpAddr {
    let named = headers
        .get("cf-connecting-ip")
        .and_then(|value| value.to_str().ok()?.parse().ok());
    match named.filter(|_| peer.is_loopback()).unwrap_or(peer) {
        IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) & !u128::from(u64::MAX)).into()),
        v4 => v4,
    }
}

/// The door: the networks it registers devices for and the key its
/// identity queries are signed with.
pub struct Door {
    pub networks: Vec<Arc<Followed>>,
    pub reader: Arc<dyn noded_client::Signer>,
    counts: Mutex<Counts>,
    deadline: Duration,
    attends: Mutex<HashMap<String, u64>>,
}

impl Door {
    pub fn new(networks: Vec<Arc<Followed>>, reader: Arc<dyn noded_client::Signer>) -> Self {
        Self {
            networks,
            reader,
            counts: Mutex::default(),
            deadline: REQUEST_HEAD_AND_BODY_DEADLINE,
            attends: Mutex::default(),
        }
    }

    /// Whether an attend `key` signed at `at` is newer than its last one
    /// taken, kept as the last if so: a replayed attend is refused.
    pub(crate) fn attended(&self, key: &str, at: u64) -> bool {
        let mut attends = lock(&self.attends);
        let last = attends.entry(key.to_owned()).or_default();
        if *last >= at {
            return false;
        }
        *last = at;
        true
    }

    /// `registration` taken, or why not.
    pub async fn register(&self, registration: Registration) -> Result<(), Refused> {
        let key = checked(&registration, crate::push::now_ms())?;
        let network = self
            .acting(&registration.chain, key, registration.account)
            .await?;
        let kept = network
            .devices
            .put(Row {
                account: registration.account,
                key: registration.key,
                kind: registration.kind,
                token: registration.token,
                env: registration.env,
                at: registration.at,
                reader: registration.reader,
            })
            .map_err(|error| {
                tracing::warn!(target: "pushd", network = network.name, %error, "devices not saved");
                Refused(500, "the registration was not kept".into())
            })?;
        if !kept {
            return Err(bad("an older registration of this key and kind"));
        }
        Ok(())
    }

    /// The network of `chain`, once its identity program says `key` acts
    /// as `account` there; or why not.
    pub async fn acting(
        &self,
        chain: &str,
        key: Vec<u8>,
        account: u64,
    ) -> Result<Arc<Followed>, Refused> {
        let (mut followed, mut unknown) = (None, false);
        for network in &self.networks {
            match network.chain().await {
                Some((followed_chain, name)) if followed_chain == chain => {
                    followed = Some((network.clone(), name));
                    break;
                }
                Some(_) => {}
                None => unknown = true,
            }
        }
        let Some((network, name)) = followed else {
            return Err(match unknown {
                true => Refused(503, "the network's node did not answer".into()),
                false => Refused(404, "pushd does not follow this chain".into()),
            });
        };
        let acts = noded_client::identity::account_of_key(
            &network.client,
            &name,
            key,
            &*self.reader,
        )
        .await
        .map_err(|error| {
            tracing::warn!(target: "pushd", network = network.name, %error, "identity not asked");
            Refused(503, "the network's node did not answer".into())
        })?;
        if acts.map(|(number, _)| number) != Some(account) {
            return Err(Refused(403, "the key does not act as this account".into()));
        }
        Ok(network)
    }

    /// Every kept key asked of identity again; one identity says no longer
    /// acts as its account is dropped. A node that did not answer, or that
    /// refused the query for a reason that is not the key's, keeps its rows.
    pub async fn recheck(&self) {
        for network in &self.networks {
            let Some((_, name)) = network.chain().await else {
                continue;
            };
            let rows = lock(&network.devices.rows).clone();
            let (mut dropped, mut missed) = (Vec::new(), Vec::new());
            for row in rows.iter().filter(|row| !row.token.is_empty()) {
                let Ok(key) = noded_client::hex::hex_decode(&row.key) else {
                    continue;
                };
                let acts = noded_client::identity::account_of_key(
                    &network.client,
                    &name,
                    key,
                    &*self.reader,
                )
                .await;
                match acts {
                    Ok(Some((number, _))) if number == row.account => {}
                    Ok(_) => dropped.push((row.key.clone(), row.kind.clone())),
                    Err(error) => missed.push(error),
                }
            }
            if let Some(error) = missed.last() {
                tracing::warn!(target: "pushd", network = network.name, kept = missed.len(), %error,
                    "identity not asked again: those devices stay");
            }
            if dropped.is_empty() {
                continue;
            }
            let edited = network.devices.edit(|rows| {
                rows.retain(|row| !dropped.contains(&(row.key.clone(), row.kind.clone())))
            });
            match edited {
                Ok(()) => tracing::info!(target: "pushd", network = network.name,
                    dropped = dropped.len(), "devices whose key left the account dropped"),
                Err(error) => tracing::warn!(target: "pushd", %error, "devices not saved"),
            }
        }
    }

    /// The door served on `listener` for as long as the runtime runs, and
    /// the hourly recheck beside it.
    pub fn serve(self: Arc<Self>, listener: std::net::TcpListener) -> Result<(), String> {
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let handle = rt::task::handle();
        let door = self.clone();
        handle.spawn(async move {
            loop {
                tokio::time::sleep(RECHECK_EVERY).await;
                door.recheck().await;
            }
        });
        let listener = handle
            .block_on(async { tokio::net::TcpListener::from_std(listener) })
            .map_err(|error| error.to_string())?;
        handle.spawn(async move {
            loop {
                let Ok((stream, peer)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                };
                let door = self.clone();
                let deadline = self.deadline;
                tokio::spawn(async move {
                    let io = hyper_util::rt::TokioIo::new(stream);
                    let service = hyper::service::service_fn(move |request| {
                        let door = door.clone();
                        async move { Ok::<_, hyper::Error>(door.answer(request, peer.ip()).await) }
                    });
                    let served = hyper::server::conn::http1::Builder::new()
                        .timer(hyper_util::rt::TokioTimer::new())
                        .header_read_timeout(deadline)
                        .serve_connection(io, service)
                        .with_upgrades()
                        .await;
                    if let Err(error) = served {
                        tracing::debug!(target: "pushd", %error, "a connection to the door ended");
                    }
                });
            }
        });
        Ok(())
    }

    /// Whether `peer` may ask the door once more this minute.
    pub(crate) fn admits(&self, headers: &hyper::HeaderMap, peer: IpAddr) -> bool {
        lock(&self.counts).take(client_address_from_trusted_loopback_proxy(headers, peer))
    }

    async fn health(&self) -> Response<Full<Bytes>> {
        let said =
            futures::future::join_all(self.networks.iter().map(|network| network.health())).await;
        let (status, lines) = health(said);
        reply(status, lines)
    }

    /// How long the door waits for what it was asked to read.
    pub(crate) fn deadline(&self) -> Duration {
        self.deadline
    }

    async fn body(
        &self,
        request: Request<hyper::body::Incoming>,
        peer: IpAddr,
    ) -> Result<Bytes, Response<Full<Bytes>>> {
        let (head, body) = request.into_parts();
        if !self.admits(&head.headers, peer) {
            return Err(reply(
                429,
                "too many registrations: retry in a minute\n".into(),
            ));
        }
        let body = http_body_util::Limited::new(body, SIGNED_BODY_LIMIT).collect();
        match tokio::time::timeout(self.deadline, body).await {
            Err(_) => Err(reply(
                408,
                "the registration did not arrive in time\n".into(),
            )),
            Ok(Err(_)) => Err(reply(413, "a registration is at most 4 KiB\n".into())),
            Ok(Ok(collected)) => Ok(collected.to_bytes()),
        }
    }

    async fn answer(
        self: &Arc<Self>,
        request: Request<hyper::body::Incoming>,
        peer: IpAddr,
    ) -> Response<Full<Bytes>> {
        let (method, path) = (request.method().clone(), request.uri().path().to_owned());
        match (method.as_str(), path.as_str()) {
            ("GET", "/") => reply(200, "pushd\n".into()),
            ("GET", "/v1/health") => match self.admits(request.headers(), peer) {
                true => self.health().await,
                false => reply(429, "too many asks: retry in a minute\n".into()),
            },
            ("GET", path) if path == ATTEND_ROUTE => {
                crate::attend::upgrade(self.clone(), request, peer)
            }
            ("POST", path) if path == SEEN_ROUTE => {
                let body = match self.body(request, peer).await {
                    Ok(body) => body,
                    Err(refused) => return refused,
                };
                let seen: Seen = match serde_json::from_slice(&body) {
                    Ok(seen) => seen,
                    Err(error) => return reply(400, format!("not a seen: {error}\n")),
                };
                match crate::attend::seen(self, seen).await {
                    Ok(()) => reply(204, String::new()),
                    Err(Refused(status, reason)) => reply(status, format!("{reason}\n")),
                }
            }
            ("POST", path) if path == ROUTE => {
                let body = match self.body(request, peer).await {
                    Ok(body) => body,
                    Err(refused) => return refused,
                };
                let registration: Registration = match serde_json::from_slice(&body) {
                    Ok(registration) => registration,
                    Err(error) => return reply(400, format!("not a registration: {error}\n")),
                };
                let (chain, account, kind) = (
                    registration.chain.clone(),
                    registration.account,
                    registration.kind.clone(),
                );
                match self.register(registration).await {
                    Ok(()) => {
                        tracing::info!(target: "pushd", chain, account, kind, "device registered");
                        reply(204, String::new())
                    }
                    Err(Refused(status, reason)) => {
                        tracing::info!(target: "pushd", chain, account, kind, status, reason, "registration refused");
                        reply(status, format!("{reason}\n"))
                    }
                }
            }
            _ => reply(404, "not here\n".into()),
        }
    }
}

/// A plain-text answer of `status`.
pub(crate) fn reply(status: u16, text: String) -> Response<Full<Bytes>> {
    Response::builder()
        .status(StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR))
        .header("content-type", "text/plain; charset=utf-8")
        .body(Full::new(Bytes::from(text)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonware_cryptography::Signer as _;

    #[test]
    fn a_row_of_a_kind_pushd_does_not_take_refuses_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("devices.json");
        let row = |kind: &str, account: u64| Row {
            account,
            key: "ab".into(),
            kind: kind.into(),
            token: "t".into(),
            env: "production".into(),
            at: 1,
            reader: "seed".into(),
        };
        let rows = [row("activity-start", 7), row("apns", 8)];
        std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
        let refused = Devices::load(&file).err().unwrap_or_default();
        assert!(refused.contains("\"activity-start\""), "{refused}");
    }

    fn key() -> ed25519::PrivateKey {
        ed25519::PrivateKey::decode([7u8; 32].as_slice()).unwrap()
    }

    pub(crate) fn signed(
        mut registration: Registration,
        key: &ed25519::PrivateKey,
        at: u64,
    ) -> Registration {
        use commonware_codec::Encode as _;
        registration.at = at;
        registration.key = noded_client::hex::hex_encode(&key.public_key().encode());
        let signature = key.sign(NAMESPACE, &registration.preimage());
        registration.sig = noded_client::hex::hex_encode(&signature.encode());
        registration
    }

    fn voip() -> Registration {
        Registration {
            chain: "testkit-0a1b2c3d".into(),
            account: 15,
            key: String::new(),
            scheme: KeyScheme::Ed25519,
            kind: "voip".into(),
            token: "ab12".into(),
            env: "sandbox".into(),
            at: 0,
            sig: String::new(),
            reader: String::new(),
        }
    }

    const NOW: u64 = 1_700_000_000_000;

    #[test]
    fn a_registration_is_its_keys_word_at_about_now() {
        let key = key();
        let good = signed(voip(), &key, NOW - 1000);
        assert!(checked(&good, NOW).is_ok());
        let tampered = Registration {
            token: "ab13".into(),
            ..good.clone()
        };
        assert!(checked(&tampered, NOW).unwrap_err().1.contains("signature"));
        let other = ed25519::PrivateKey::decode([8u8; 32].as_slice()).unwrap();
        let forged = Registration {
            key: good.key.clone(),
            ..signed(voip(), &other, NOW)
        };
        assert!(checked(&forged, NOW).is_err());
        let stale = signed(voip(), &key, NOW - AT_WINDOW_MS - 1);
        assert!(checked(&stale, NOW).unwrap_err().1.contains("time"));
        let early = signed(voip(), &key, NOW + AT_WINDOW_MS + 1);
        assert!(checked(&early, NOW).is_err());
        let fcm = signed(
            Registration {
                kind: "fcm".into(),
                env: "sandbox".into(),
                ..voip()
            },
            &key,
            NOW,
        );
        assert!(checked(&fcm, NOW).unwrap_err().1.contains("fcm"));
        let path = signed(
            Registration {
                token: "../../3/device/ab12".into(),
                ..voip()
            },
            &key,
            NOW,
        );
        assert!(checked(&path, NOW).unwrap_err().1.contains("hex"));
        let unknown = signed(
            Registration {
                kind: "sms".into(),
                ..voip()
            },
            &key,
            NOW,
        );
        assert_eq!(checked(&unknown, NOW).unwrap_err().0, 400);
        let reader = signed(
            Registration {
                reader: "ab".into(),
                ..voip()
            },
            &key,
            NOW,
        );
        assert!(checked(&reader, NOW).unwrap_err().1.contains("reader"));
        let reader = Registration {
            reader: noded_client::hex::hex_encode(&[9; 32]),
            ..good
        };
        assert!(checked(&reader, NOW).is_ok());
    }

    #[test]
    fn an_mldsa_registration_is_checked_by_its_scheme() {
        let key = mldsa::SigningKey::from_seed(&[7; mldsa::SEED_LEN]);
        let mut registration = Registration {
            scheme: KeyScheme::MlDsa65,
            at: NOW,
            ..voip()
        };
        registration.key = noded_client::hex::hex_encode(&key.public_key());
        registration.sig =
            noded_client::hex::hex_encode(&key.sign(NAMESPACE, &registration.preimage()));
        assert_eq!(
            checked(&registration, NOW),
            Ok(key.public_key()),
            "an ML-DSA-65 registration is taken"
        );
        let named_ed25519 = Registration {
            scheme: KeyScheme::Ed25519,
            ..registration.clone()
        };
        assert!(checked(&named_ed25519, NOW).is_err());
        let tampered = Registration {
            token: "ab13".into(),
            ..registration
        };
        assert!(checked(&tampered, NOW).unwrap_err().1.contains("signature"));
    }

    #[test]
    fn an_accounts_reader_is_its_newest_devices_and_leaves_with_it() {
        let devices = Devices::default();
        let row = |key: &str, token: &str, reader: &str, at| Row {
            account: 15,
            key: key.into(),
            kind: "apns".into(),
            token: token.into(),
            env: "production".into(),
            at,
            reader: reader.into(),
        };
        assert!(devices.put(row("aa", "t1", "r1", 1)).unwrap());
        assert!(devices.put(row("bb", "t2", "r2", 2)).unwrap());
        assert_eq!(devices.reader(15), Some("r2".into()));
        assert!(devices.drop_token("apns", "t2").unwrap());
        assert_eq!(devices.reader(15), Some("r1".into()));
        assert!(devices.put(row("aa", "", "", 3)).unwrap());
        assert_eq!(devices.reader(15), None);
        assert!(devices.put(row("cc", "t9", "r9", 4)).unwrap());
        assert!(devices.put(row("dd", "t9", "r10", 5)).unwrap());
        let moved_from = lock(&devices.rows)
            .iter()
            .find(|row| row.key == "cc")
            .map(|row| row.reader.clone());
        assert_eq!(
            moved_from,
            Some(String::new()),
            "a moved token keeps no seed"
        );
        assert_eq!(devices.reader(15), Some("r10".into()));
    }

    #[test]
    fn rows_keep_the_newest_token_per_key_and_kind() {
        let devices = Devices::default();
        let row = |key: &str, kind: &str, token: &str, at: u64| Row {
            account: 15,
            key: key.into(),
            kind: kind.into(),
            token: token.into(),
            env: "production".into(),
            at,
            reader: String::new(),
        };
        assert!(devices.put(row("bb", "voip", "t1", 10)).unwrap());
        assert!(devices.put(row("bb", "apns", "t2", 10)).unwrap());
        assert!(devices.put(row("aa", "fcm", "t3", 10)).unwrap());
        assert_eq!(devices.accounts(), vec![(15, "aa".into())]);
        assert!(devices.put(row("bb", "voip", "t1b", 11)).unwrap());
        assert!(!devices.put(row("bb", "voip", "t1", 10)).unwrap());
        assert_eq!(
            devices.tokens(15, "voip"),
            vec![("t1b".to_owned(), "production".to_owned())]
        );
        assert!(devices.put(row("aa", "fcm", "", 12)).unwrap());
        assert!(!devices.put(row("aa", "fcm", "t3", 10)).unwrap());
        assert!(devices.tokens(15, "fcm").is_empty());
        assert_eq!(devices.accounts(), vec![(15, "bb".into())]);
        assert!(devices.put(row("bb", "voip", "", 13)).unwrap());
        assert!(devices.put(row("bb", "apns", "", 13)).unwrap());
        assert!(devices.accounts().is_empty());
        assert!(devices.put(row("dd", "apns", "t4", 20)).unwrap());
        assert!(
            devices
                .put(Row {
                    account: 16,
                    ..row("ee", "apns", "t4", 21)
                })
                .unwrap()
        );
        assert!(devices.tokens(15, "apns").is_empty());
        assert_eq!(
            devices.tokens(16, "apns"),
            vec![("t4".to_owned(), "production".to_owned())]
        );
        assert!(!devices.put(row("dd", "apns", "t4", 20)).unwrap());
        assert_eq!(devices.accounts(), vec![(16, "ee".into())]);
    }

    #[test]
    fn the_file_round_trips_and_a_follower_reads_it_when_it_moved() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("testkit").join("devices.json");
        let devices = Devices::load(&file).unwrap();
        assert!(devices.accounts().is_empty());
        let fcm = |account, key: &str, token: &str| Row {
            account,
            key: key.into(),
            kind: "fcm".into(),
            token: token.into(),
            env: String::new(),
            at: 1,
            reader: String::new(),
        };
        devices.put(fcm(2, "aa", "t2")).unwrap();
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&file).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "a row may keep a reader's seed");
        }
        let follower = Devices::load(&file).unwrap();
        assert_eq!(follower.accounts(), vec![(2, "aa".into())]);
        assert!(!follower.follow(&file));
        std::thread::sleep(Duration::from_millis(20));
        devices.put(fcm(3, "bb", "t3")).unwrap();
        assert!(follower.follow(&file));
        assert_eq!(follower.accounts().len(), 2);
    }

    #[test]
    fn saves_at_once_leave_the_file_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("testkit").join("devices.json");
        let devices = Devices::load(&file).unwrap();
        std::thread::scope(|scope| {
            for account in 0..8 {
                let devices = &devices;
                scope.spawn(move || {
                    for at in 1..=20 {
                        devices
                            .put(Row {
                                account,
                                key: format!("key{account}"),
                                kind: "fcm".into(),
                                token: account.to_string().repeat(200),
                                env: String::new(),
                                at,
                                reader: String::new(),
                            })
                            .unwrap();
                    }
                });
            }
        });
        assert_eq!(Devices::load(&file).unwrap().accounts().len(), 8);
    }

    #[test]
    fn two_writers_keep_each_others_rows() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("testkit").join("devices.json");
        let row = |key: &str, token: &str| Row {
            account: 15,
            key: key.into(),
            kind: "apns".into(),
            token: token.into(),
            env: "production".into(),
            at: 1,
            reader: String::new(),
        };
        let door = Devices::load(&file).unwrap();
        door.put(row("aa", "dead")).unwrap();
        let child = Devices::load(&file).unwrap();
        door.put(row("bb", "new")).unwrap();
        assert!(child.drop_token("apns", "dead").unwrap());
        assert!(
            !child.drop_token("voip", "new").unwrap(),
            "another kind's row went"
        );
        door.put(row("cc", "newer")).unwrap();
        let kept = Devices::load(&file).unwrap().tokens(15, "apns");
        let tokens: Vec<_> = kept.iter().map(|(token, _)| token.as_str()).collect();
        assert_eq!(tokens, ["new", "newer"]);
    }

    #[test]
    fn a_dropped_token_still_refuses_its_replay() {
        let devices = Devices::default();
        let row = Row {
            account: 15,
            key: "aa".into(),
            kind: "apns".into(),
            token: "dead".into(),
            env: "production".into(),
            at: 5,
            reader: String::new(),
        };
        assert!(devices.put(row.clone()).unwrap());
        assert!(devices.drop_token("apns", "dead").unwrap());
        assert!(devices.tokens(15, "apns").is_empty());
        assert!(
            !devices.put(row).unwrap(),
            "a replay brought the dropped token back"
        );
    }

    #[test]
    fn a_drop_here_is_a_move_the_next_look_sees() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("testkit").join("devices.json");
        let door = Devices::load(&file).unwrap();
        door.put(Row {
            account: 15,
            key: "aa".into(),
            kind: "apns".into(),
            token: "dead".into(),
            env: "production".into(),
            at: 1,
            reader: String::new(),
        })
        .unwrap();
        let child = Devices::load(&file).unwrap();
        let read = std::fs::metadata(&file).unwrap().modified().unwrap();
        assert!(child.drop_token("apns", "dead").unwrap());
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(read)
            .unwrap();
        assert!(child.follow(&file), "a drop here was no move");
        assert!(child.accounts().is_empty());
        assert!(!child.follow(&file));
    }

    #[test]
    fn an_unfollowed_chain_is_a_404_only_once_every_node_named_its_chain() {
        let network = |chain: Option<&str>| {
            Arc::new(Followed {
                name: "testkit".into(),
                devices: Arc::new(Devices::default()),
                client: noded_client::Client::new("http://127.0.0.1:1"),
                chain: Mutex::new(chain.map(|chain| (chain.into(), "testkit".into()))),
                attend: PathBuf::new(),
            })
        };
        let registration = signed(voip(), &key(), crate::push::now_ms());
        let answer = |networks| {
            let door = Door::new(networks, Arc::new(key()));
            let refused = rt::task::handle().block_on(door.register(registration.clone()));
            refused.unwrap_err().0
        };
        let elsewhere = Some("elsewhere-0a1b2c3d");
        assert_eq!(answer(vec![network(elsewhere)]), 404);
        assert_eq!(answer(vec![network(elsewhere), network(None)]), 503);
    }

    fn door(networks: Vec<Arc<Followed>>, deadline: Duration) -> std::net::SocketAddr {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let door = Door {
            deadline,
            ..Door::new(networks, Arc::new(key()))
        };
        Arc::new(door).serve(listener).unwrap();
        at
    }

    #[test]
    fn a_desk_attending_through_the_door_is_answered_on_its_websocket() {
        use futures::{SinkExt as _, StreamExt as _};
        use tokio_tungstenite::tungstenite::Message;
        let at = door(Vec::new(), REQUEST_HEAD_AND_BODY_DEADLINE);
        let answer = rt::task::handle().block_on(async move {
            let stream = tokio::net::TcpStream::connect(at).await.unwrap();
            let url = format!("ws://{at}{ATTEND_ROUTE}");
            let (mut socket, _) = tokio_tungstenite::client_async(url, stream).await.unwrap();
            socket.send(Message::Text("{}".into())).await.unwrap();
            socket.next().await
        });
        let Some(Ok(Message::Close(Some(close)))) = answer else {
            panic!("the door closed no attend: {answer:?}");
        };
        assert!(
            close.reason.starts_with("400 not an attend"),
            "{}",
            close.reason
        );
    }

    fn sent(at: std::net::SocketAddr, request: &str) -> u16 {
        use std::io::{Read as _, Write as _};
        let mut stream = std::net::TcpStream::connect(at).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer[9..12].parse().unwrap()
    }

    fn post(client: &str, length: usize, body: &str) -> String {
        format!(
            "POST {ROUTE} HTTP/1.1\r\nhost: push\r\ncf-connecting-ip: {client}\r\n\
             content-length: {length}\r\nconnection: close\r\n\r\n{body}"
        )
    }

    #[test]
    fn a_client_over_its_limit_is_told_to_wait() {
        let at = door(Vec::new(), REQUEST_HEAD_AND_BODY_DEADLINE);
        for _ in 0..PER_CLIENT {
            assert_eq!(sent(at, &post("203.0.113.7", 2, "{}")), 400);
        }
        assert_eq!(sent(at, &post("203.0.113.7", 2, "{}")), 429);
        assert_eq!(sent(at, &post("203.0.113.8", 2, "{}")), 400);
        for host in 0..PER_CLIENT {
            assert_eq!(sent(at, &post(&format!("2001:db8::{host}"), 2, "{}")), 400);
        }
        assert_eq!(sent(at, &post("2001:db8::ffff", 2, "{}")), 429);
        let mut counts = Counts::default();
        for n in 0..OVERALL {
            assert!(counts.take(IpAddr::from([10, 0, (n >> 8) as u8, n as u8])));
        }
        assert!(!counts.take(IpAddr::from([10, 1, 0, 0])));
        assert_eq!(counts.per.len(), OVERALL as usize);
    }

    #[test]
    fn a_client_that_holds_its_request_back_is_let_go() {
        use std::io::{Read as _, Write as _};
        let at = door(Vec::new(), Duration::from_millis(200));
        let mut stream = std::net::TcpStream::connect(at).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        stream
            .write_all(format!("POST {ROUTE} HTTP/1.1\r\nhost: push\r\n").as_bytes())
            .unwrap();
        let ended = stream.read_to_end(&mut Vec::new());
        assert!(
            !matches!(&ended, Err(error) if matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            )),
            "the door held a connection whose headers never came: {ended:?}"
        );
        assert_eq!(sent(at, &post("203.0.113.7", 100, "{")), 408);
    }

    fn node(answer: fn(&[u8]) -> Result<identity::Reply, abi::Refusal>) -> String {
        use std::io::{BufRead as _, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = std::io::BufReader::new(stream.unwrap());
                let (mut request, mut line, mut length) = (String::new(), String::new(), 0);
                stream.read_line(&mut request).unwrap();
                while stream.read_line(&mut line).unwrap() > 2 {
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().unwrap();
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                stream.read_exact(&mut body).unwrap();
                let answered = match request.starts_with("GET /v1/status ") {
                    true => Ok(abi::encode(&binding_identity())),
                    false => asked_of_key(&body, answer),
                };
                let (status, body) = match answered {
                    Ok(body) => ("200 OK", body),
                    Err(refusal) => ("400 Bad Request", abi::encode(&refusal)),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/octet-stream\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                let stream = stream.get_mut();
                stream.write_all(head.as_bytes()).unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        url
    }

    const IDENTITY_AT: &str = "owner/identity";

    fn binding_identity() -> noded_client::wire::Status {
        noded_client::wire::Status {
            network: "testkit".into(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 4,
            tip: [5; 32],
            root: abi::Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: noded_client::wire::NODE_CONTRACT,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([(abi::role::IDENTITY, IDENTITY_AT)]),
        }
    }

    fn asked_of_key(
        body: &[u8],
        answer: fn(&[u8]) -> Result<identity::Reply, abi::Refusal>,
    ) -> Result<Vec<u8>, abi::Refusal> {
        let query: noded_client::wire::Query = abi::decode(body).unwrap();
        let noded_client::wire::Ask::Signed(frame) = query.ask else {
            panic!("an unsigned query");
        };
        let frame: noded_client::wire::Frame = abi::decode(&frame).unwrap();
        if frame.body.target != IDENTITY_AT {
            return Err(abi::Refusal::new(
                abi::reason::UNKNOWN_PROGRAM,
                frame.body.target,
            ));
        }
        let identity::Query::OfKey { key } = abi::decode(&frame.body.payload).unwrap() else {
            panic!("the recheck asks OfKey first");
        };
        answer(&key).map(|reply| abi::encode(&abi::encode(&reply)))
    }

    #[test]
    fn a_recheck_drops_a_leaver_and_keeps_a_row_the_node_did_not_judge() {
        let url = node(|key| match key[0] {
            0xaa => Ok(identity::Reply::Number(None)),
            0xbb => Err(abi::Refusal::new(
                abi::reason::UNAUTHORIZED,
                "account 16 is suspended",
            )),
            _ => Err(abi::Refusal::new(
                abi::reason::INVALID_INPUT,
                "the request body did not arrive whole",
            )),
        });
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("devices.json");
        let devices = Devices::load(&file).unwrap();
        for (account, key) in [(15, "aa"), (16, "bb"), (17, "cc")] {
            devices
                .put(Row {
                    account,
                    key: key.repeat(32),
                    kind: "fcm".into(),
                    token: format!("t{account}"),
                    env: String::new(),
                    at: 1,
                    reader: String::new(),
                })
                .unwrap();
        }
        let network = Followed {
            name: "testkit".into(),
            devices: devices.clone(),
            client: {
                let client = noded_client::Client::new(url);
                client.heard(noded_client::wire::Tip {
                    height: 1,
                    id: [1; 32],
                });
                client
            },
            chain: Mutex::new(Some(("testkit-0a1b2c3d".into(), "testkit".into()))),
            attend: PathBuf::new(),
        };
        let door = Door::new(vec![Arc::new(network)], Arc::new(key()));
        rt::task::handle().block_on(door.recheck());
        let kept = vec![(17, "cc".repeat(32))];
        assert_eq!(devices.accounts(), kept);
        assert_eq!(Devices::load(&file).unwrap().accounts(), kept);
    }

    #[test]
    fn health_is_whole_only_while_every_node_speaks_pushds_contract() {
        let speaks = noded_client::wire::NODE_CONTRACT;
        let same = said("duckpond", Ok(speaks));
        let older = said("dachshund", Ok(speaks - 1));
        let gone = said("gone", Err("connection refused".into()));
        let line = |contract| format!("node speaks contract {contract}, pushd speaks {speaks}");
        assert_eq!(
            health(vec![same.clone()]),
            (200, format!("duckpond: {}\n", line(speaks)))
        );
        assert_eq!(
            health(vec![same, older, gone]),
            (
                503,
                format!(
                    "duckpond: {}\ndachshund: {}\ngone: the node did not answer: connection refused\n",
                    line(speaks),
                    line(speaks - 1)
                )
            )
        );
        assert_eq!(health(Vec::new()).0, 503);
    }
}
