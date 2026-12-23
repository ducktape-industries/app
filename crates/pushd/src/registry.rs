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
//! another account) leaves the old key's row the same way. Identity keeps,
//! for each account, how many times a key stopped acting for it
//! (`Query::Departures`): the door reads that count for the accounts it
//! holds devices for when it starts and at each block that writes
//! identity, asks identity again of each key of an account whose count
//! moved, and drops one that no longer acts as its account. Where identity
//! answers no count (one from before it), every key the door holds is asked
//! again at those same moments.
//!
//! The rows of each network live in `<data>/<network>/devices.json`,
//! written whole, readable by its owner alone (a row keeps its reader's
//! seed until the device leaves), and renamed into place. The process that
//! runs a network's notifiers ([`Devices::follow`]) reads the file again
//! when the door tells it it took a registration (`attend.rs`), so
//! the door and the notifiers need not share a process: with several
//! networks the supervisor holds the door and each child its network. Both
//! write it (the door a registration, the child a token APNs or FCM calls
//! gone), so each write is one [`Devices::edit`] under the file's lock.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use commonware_codec::{Copying, DecodeExt as _};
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
    moved: tokio::sync::Notify,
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
            moved: tokio::sync::Notify::new(),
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

    pub async fn moved(&self) {
        self.moved.notified().await;
    }

    pub fn written_elsewhere(&self) {
        self.moved.notify_one();
    }

    #[cfg(test)]
    pub fn tokens(&self, account: u64, kind: &str) -> Vec<(String, String)> {
        (self.keyed_tokens(account, kind).into_iter())
            .map(|(_, token, env)| (token, env))
            .collect()
    }

    pub fn keyed_tokens(&self, account: u64, kind: &str) -> Vec<(String, String, String)> {
        lock(&self.rows)
            .iter()
            .filter(|row| row.account == account && row.kind == kind && !row.token.is_empty())
            .map(|row| (row.key.clone(), row.token.clone(), row.env.clone()))
            .collect()
    }

    pub fn keys(&self, account: u64) -> Vec<String> {
        let keys: std::collections::BTreeSet<String> = lock(&self.rows)
            .iter()
            .filter(|row| row.account == account && !row.token.is_empty())
            .map(|row| row.key.clone())
            .collect();
        keys.into_iter().collect()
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
        self.moved.notify_one();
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
    ed25519::PrivateKey::decode(Copying(seed.as_slice()))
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
            let public = ed25519::PublicKey::decode(Copying(key.as_slice()))
                .map_err(|_| bad("the key is not an Ed25519 public key"))?;
            let signature = ed25519::Signature::decode(Copying(sig.as_slice()))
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

fn departed_since(kept: &HashMap<u64, u64>, accounts: &[u64], counts: Vec<u64>) -> Vec<(u64, u64)> {
    let moved = |(account, count): (&u64, u64)| {
        let unasked = kept.get(account) != Some(&count);
        unasked.then_some((*account, count))
    };
    accounts.iter().zip(counts).filter_map(moved).collect()
}

fn asked_again(moved: &Option<Vec<(u64, u64)>>, holding: Vec<u64>) -> Vec<u64> {
    match moved {
        Some(moved) => moved.iter().map(|(account, _)| *account).collect(),
        None => holding,
    }
}

fn keep_answered(kept: &mut HashMap<u64, u64>, moved: Vec<(u64, u64)>, missed: &[u64]) {
    for (account, count) in moved {
        let answered = !missed.contains(&account);
        if answered {
            kept.insert(account, count);
        }
    }
}

/// The door: the networks it registers devices for and the key its
/// identity queries are signed with.
pub struct Door {
    pub networks: Vec<Arc<Followed>>,
    pub reader: Arc<dyn noded_client::Signer>,
    deadline: Duration,
    attends: Mutex<HashMap<String, u64>>,
}

impl Door {
    pub fn new(networks: Vec<Arc<Followed>>, reader: Arc<dyn noded_client::Signer>) -> Self {
        Self {
            networks,
            reader,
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
        if let Err(error) = crate::attend::told(&network.attend).await {
            tracing::warn!(target: "pushd", network = network.name, %error,
                "the notifiers' socket did not answer: they read the registration when they start");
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

    async fn departures_followed(&self, network: &Followed) -> String {
        let roles = match network.client.status().await {
            Ok(status) => status.roles,
            Err(error) => return format!("status not read: {error}"),
        };
        let Ok(identity) = roles.bound(abi::role::IDENTITY) else {
            return "the network binds no identity role".to_owned();
        };
        let mut writes = ducktape_host::runtime::writes(&network.client, identity);
        let mut kept = HashMap::new();
        loop {
            let moved = self.departed(network, &kept).await;
            let holding = (network.devices.accounts().into_iter())
                .map(|(account, _)| account)
                .collect();
            let accounts = asked_again(&moved, holding);
            let missed = self.recheck(network, &accounts).await;
            keep_answered(&mut kept, moved.unwrap_or_default(), &missed);
            if writes.next().await.is_none() {
                return "identity's changes ended".to_owned();
            }
        }
    }

    async fn departed(
        &self,
        network: &Followed,
        kept: &HashMap<u64, u64>,
    ) -> Option<Vec<(u64, u64)>> {
        let Some((_, name)) = network.chain().await else {
            return Some(Vec::new());
        };
        let accounts: Vec<u64> = (network.devices.accounts().into_iter())
            .map(|(account, _)| account)
            .collect();
        let query = identity::Query::Departures {
            accounts: accounts.clone(),
        };
        match noded_client::identity::ask(&network.client, &name, query, &*self.reader).await {
            Ok(identity::Reply::Departures(counts)) => {
                Some(departed_since(kept, &accounts, counts))
            }
            Ok(_) => None,
            Err(error) => {
                tracing::warn!(target: "pushd", network = network.name, %error,
                    "identity's departures not read: every device's key is asked again");
                None
            }
        }
    }

    async fn recheck(&self, network: &Followed, accounts: &[u64]) -> Vec<u64> {
        let Some((_, name)) = network.chain().await else {
            return accounts.to_vec();
        };
        let rows = lock(&network.devices.rows).clone();
        let (mut dropped, mut missed) = (Vec::new(), Vec::new());
        let departed = |row: &&Row| accounts.contains(&row.account) && !row.token.is_empty();
        for row in rows.iter().filter(departed) {
            let Ok(key) = noded_client::hex::hex_decode(&row.key) else {
                continue;
            };
            let acts =
                noded_client::identity::account_of_key(&network.client, &name, key, &*self.reader)
                    .await;
            match acts {
                Ok(Some((number, _))) if number == row.account => {}
                Ok(_) => dropped.push((row.key.clone(), row.kind.clone())),
                Err(error) => missed.push((row.account, error)),
            }
        }
        if let Some((_, error)) = missed.last() {
            tracing::warn!(target: "pushd", network = network.name, kept = missed.len(), %error,
                "identity did not answer: those devices are asked again at its next write");
        }
        if !dropped.is_empty() {
            let edited = network.devices.edit(|rows| {
                rows.retain(|row| !dropped.contains(&(row.key.clone(), row.kind.clone())))
            });
            match edited {
                Ok(()) => tracing::info!(target: "pushd", network = network.name,
                    dropped = dropped.len(), "devices whose key left the account dropped"),
                Err(error) => tracing::warn!(target: "pushd", %error, "devices not saved"),
            }
            let _ = crate::attend::told(&network.attend).await;
        }
        missed.into_iter().map(|(account, _)| account).collect()
    }

    pub fn serve(
        self: Arc<Self>,
        listener: std::net::TcpListener,
    ) -> Result<tokio::sync::mpsc::UnboundedReceiver<String>, String> {
        listener
            .set_nonblocking(true)
            .map_err(|error| error.to_string())?;
        let handle = rt::task::handle();
        let (lost, ended) = tokio::sync::mpsc::unbounded_channel();
        for network in self.networks.clone() {
            let (door, lost, name) = (self.clone(), lost.clone(), network.name.clone());
            let followed = handle.spawn(async move { door.departures_followed(&network).await });
            handle.spawn(async move {
                let ended =
                    (followed.await).unwrap_or_else(|died| format!("its task died: {died}"));
                let _ = lost.send(format!("{name}: {ended}"));
            });
        }
        let listener = handle
            .block_on(async { tokio::net::TcpListener::from_std(listener) })
            .map_err(|error| error.to_string())?;
        handle.spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    continue;
                };
                let door = self.clone();
                let deadline = self.deadline;
                tokio::spawn(async move {
                    let io = hyper_util::rt::TokioIo::new(stream);
                    let service = hyper::service::service_fn(move |request| {
                        let door = door.clone();
                        async move { Ok::<_, hyper::Error>(door.answer(request).await) }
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
        Ok(ended)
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
    ) -> Result<Bytes, Response<Full<Bytes>>> {
        let (_, body) = request.into_parts();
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
    ) -> Response<Full<Bytes>> {
        let (method, path) = (request.method().clone(), request.uri().path().to_owned());
        match (method.as_str(), path.as_str()) {
            ("GET", "/") => reply(200, "pushd\n".into()),
            ("GET", "/v1/health") => self.health().await,
            ("GET", path) if path == ATTEND_ROUTE => crate::attend::upgrade(self.clone(), request),
            ("POST", path) if path == SEEN_ROUTE => {
                let body = match self.body(request).await {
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
                let body = match self.body(request).await {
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
        ed25519::PrivateKey::decode(Copying(&[7u8; 32])).unwrap()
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
        let other = ed25519::PrivateKey::decode(Copying(&[8u8; 32])).unwrap();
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
    fn only_the_accounts_whose_departures_moved_are_asked_again() {
        let mut kept = HashMap::new();
        let moved = departed_since(&kept, &[15, 16], vec![0, 2]);
        assert_eq!(moved, [(15, 0), (16, 2)]);
        keep_answered(&mut kept, moved, &[]);
        assert_eq!(
            departed_since(&kept, &[15, 16], vec![0, 2]),
            Vec::<(u64, u64)>::new()
        );
        let moved = departed_since(&kept, &[15, 16, 17], vec![1, 2, 0]);
        assert_eq!(moved, [(15, 1), (17, 0)]);
        keep_answered(&mut kept, moved, &[17]);
        let again = departed_since(&kept, &[15, 16, 17], vec![1, 2, 0]);
        assert_eq!(
            again,
            [(17, 0)],
            "an account identity did not answer for is asked again"
        );
    }

    #[test]
    fn an_identity_that_counts_no_departures_has_every_held_key_asked_again() {
        assert_eq!(asked_again(&Some(vec![(16, 2)]), vec![15, 16]), [16]);
        assert_eq!(
            asked_again(&Some(Vec::new()), vec![15, 16]),
            Vec::<u64>::new()
        );
        assert_eq!(asked_again(&None, vec![15, 16]), [15, 16]);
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
        let missed = rt::task::handle().block_on(door.recheck(&door.networks[0], &[15, 16, 17]));
        assert_eq!(
            missed,
            [17],
            "the row the node did not judge is asked again"
        );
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

    const FAKE_IDENTITY: &str = "identity";

    #[derive(Debug, PartialEq, Eq)]
    struct OfKeyAsked {
        node: &'static str,
        key: Vec<u8>,
        revoked: bool,
    }

    fn asked(node: &'static str, key: u8, revoked: bool) -> OfKeyAsked {
        OfKeyAsked {
            node,
            key: vec![key; 32],
            revoked,
        }
    }

    #[derive(Default)]
    struct FakeIdentity {
        accounts: HashMap<Vec<u8>, u64>,
        revoked: std::collections::HashSet<Vec<u8>>,
        departures: HashMap<u64, u64>,
        changes: Vec<noded_client::wire::Change>,
        following: Vec<tokio::sync::mpsc::UnboundedSender<noded_client::wire::Change>>,
    }

    /// A node on loopback whose identity answers `OfKey` and `Get` and, where it `departures`,
    /// counts departures, else refuses that query as an identity from before it does. Where it
    /// serves `changes`, its socket of identity's changes replays each to one that opens late;
    /// else that socket is refused, as a node refuses a reader it does not let read.
    struct FakeNode {
        name: &'static str,
        departures: bool,
        changes: bool,
        genesis: u8,
        kept: Mutex<FakeIdentity>,
        told: tokio::sync::mpsc::UnboundedSender<OfKeyAsked>,
    }

    impl FakeNode {
        fn start(
            name: &'static str,
            departures: bool,
            changes: bool,
            genesis: u8,
            told: tokio::sync::mpsc::UnboundedSender<OfKeyAsked>,
        ) -> (Arc<Self>, String) {
            let key_of = |(account, key): (u64, u8)| (vec![key; 32], account);
            let kept = FakeIdentity {
                accounts: fake_keys(genesis).into_iter().map(key_of).collect(),
                ..FakeIdentity::default()
            };
            let node = Arc::new(Self {
                name,
                departures,
                changes,
                genesis,
                kept: Mutex::new(kept),
                told,
            });
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let serving = node.clone();
            rt::task::handle().spawn(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(serving.clone().served(stream));
                }
            });
            (node, url)
        }

        fn revoke(&self, account: u64, key: u8) {
            let mut kept = lock(&self.kept);
            kept.revoked.insert(vec![key; 32]);
            *kept.departures.entry(account).or_default() += 1;
            let change = noded_client::wire::Change {
                height: 5 + kept.changes.len() as u64,
                root: abi::Root([0; 32]),
                writes: vec![(vec![key; 32], None)],
            };
            kept.changes.push(change.clone());
            kept.following
                .retain(|follower| follower.send(change.clone()).is_ok());
        }

        fn status(&self) -> noded_client::wire::Status {
            noded_client::wire::Status {
                network: self.name.into(),
                genesis: [self.genesis; 32],
                roles: abi::Roles::from_iter([(abi::role::IDENTITY, FAKE_IDENTITY)]),
                ..binding_identity()
            }
        }

        async fn served(self: Arc<Self>, mut stream: tokio::net::TcpStream) {
            let Some((head, body)) = fake_request(&mut stream).await else {
                return;
            };
            let mut words = head.split(' ');
            let method = words.next().unwrap_or_default().to_owned();
            let target = words.next().unwrap_or_default();
            let path = target.split('?').next().unwrap_or_default().to_owned();
            let changes = format!("/v1/changes/{FAKE_IDENTITY}");
            match (method.as_str(), path.as_str()) {
                ("GET", "/v1/status") => {
                    fake_answer(&mut stream, 200, abi::encode(&self.status())).await
                }
                ("POST", "/v1/query") => match self.asked(&body) {
                    Some(Ok(reply)) => fake_answer(&mut stream, 200, reply).await,
                    Some(Err(refusal)) => {
                        fake_answer(&mut stream, 400, abi::encode(&refusal)).await
                    }
                    None => fake_answer(&mut stream, 404, Vec::new()).await,
                },
                ("GET", path) if path == changes => match self.changes {
                    true => self.follow(stream, &head).await,
                    false => {
                        let refusal =
                            abi::Refusal::new(abi::reason::UNAUTHORIZED, "identity is not read");
                        fake_answer(&mut stream, 400, abi::encode(&refusal)).await
                    }
                },
                _ => fake_answer(&mut stream, 404, Vec::new()).await,
            }
        }

        fn asked(&self, body: &[u8]) -> Option<Result<Vec<u8>, abi::Refusal>> {
            let query: noded_client::wire::Query = abi::decode(body).ok()?;
            let noded_client::wire::Ask::Signed(frame) = query.ask else {
                return None;
            };
            let frame: noded_client::wire::Frame = abi::decode(&frame).ok()?;
            if frame.body.target != FAKE_IDENTITY {
                return None;
            }
            let reply = match abi::decode(&frame.body.payload).ok()? {
                identity::Query::OfKey { key } => {
                    let (acting, revoked) = {
                        let kept = lock(&self.kept);
                        (
                            kept.accounts.get(&key).copied(),
                            kept.revoked.contains(&key),
                        )
                    };
                    let _ = self.told.send(OfKeyAsked {
                        node: self.name,
                        key,
                        revoked,
                    });
                    identity::Reply::Number(acting.filter(|_| !revoked))
                }
                identity::Query::Get { number } => {
                    identity::Reply::Account(Some(fake_account(number)))
                }
                identity::Query::Departures { accounts } if self.departures => {
                    let kept = lock(&self.kept);
                    let count =
                        |account: &u64| kept.departures.get(account).copied().unwrap_or_default();
                    identity::Reply::Departures(accounts.iter().map(count).collect())
                }
                identity::Query::Departures { .. } => {
                    let refusal =
                        abi::Refusal::new(abi::reason::INVALID_INPUT, "Unexpected variant tag: 34");
                    return Some(Err(refusal));
                }
                _ => return None,
            };
            Some(Ok(abi::encode(&abi::encode(&reply))))
        }

        async fn follow(&self, mut stream: tokio::net::TcpStream, head: &str) {
            use futures::{SinkExt as _, StreamExt as _};
            use tokio::io::AsyncWriteExt as _;
            use tokio_tungstenite::tungstenite::{Message, handshake, protocol::Role};
            let key = fake_header(head, "sec-websocket-key").unwrap_or_default();
            let accepted = format!(
                "HTTP/1.1 101 Switching Protocols\r\nconnection: upgrade\r\nupgrade: websocket\r\n\
                 sec-websocket-accept: {}\r\n\r\n",
                handshake::derive_accept_key(key.as_bytes())
            );
            if stream.write_all(accepted.as_bytes()).await.is_err() {
                return;
            }
            let mut socket =
                tokio_tungstenite::WebSocketStream::from_raw_socket(stream, Role::Server, None)
                    .await;
            let (follower, mut changes) = tokio::sync::mpsc::unbounded_channel();
            {
                let mut kept = lock(&self.kept);
                for change in &kept.changes {
                    let _ = follower.send(change.clone());
                }
                kept.following.push(follower);
            }
            loop {
                tokio::select! {
                    change = changes.recv() => {
                        let Some(change) = change else {
                            return;
                        };
                        if socket.send(Message::Binary(abi::encode(&change))).await.is_err() {
                            return;
                        }
                    }
                    heard = socket.next() => match heard {
                        Some(Ok(_)) => {}
                        _ => return,
                    },
                }
            }
        }
    }

    async fn fake_request(stream: &mut tokio::net::TcpStream) -> Option<(String, Vec<u8>)> {
        use tokio::io::AsyncReadExt as _;
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.ok()?);
        }
        let head = String::from_utf8(head).ok()?;
        let length =
            fake_header(&head, "content-length").map_or(0, |value| value.parse().unwrap_or(0));
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await.ok()?;
        Some((head, body))
    }

    fn fake_header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.lines()
            .filter_map(|line| line.split_once(':'))
            .find(|(field, _)| field.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
    }

    async fn fake_answer(stream: &mut tokio::net::TcpStream, status: u16, body: Vec<u8>) {
        use tokio::io::AsyncWriteExt as _;
        let reason = match status {
            200 => "OK",
            400 => "Bad Request",
            _ => "Not Found",
        };
        let head = format!(
            "HTTP/1.1 {status} {reason}\r\ncontent-type: application/octet-stream\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(&body).await;
        let _ = stream.shutdown().await;
    }

    fn fake_account(number: u64) -> identity::Account {
        let card = identity::Card {
            name: format!("account {number}"),
            avatar: None,
            bio: None,
            updated_at: 0,
        };
        identity::Account {
            number,
            card,
            control: identity::Control::User { keys: Vec::new() },
        }
    }

    /// Accounts 15 and 16, each with one key: its network's byte plus 1, plus 2.
    fn fake_keys(network: u8) -> [(u64, u8); 2] {
        [(15, network + 1), (16, network + 2)]
    }

    fn hex_key(key: u8) -> String {
        format!("{key:02x}").repeat(32)
    }

    fn fake_followed(
        folder: &Path,
        name: &str,
        client: noded_client::Client,
        network: u8,
    ) -> Arc<Followed> {
        std::fs::create_dir_all(folder.join(name)).unwrap();
        let file = folder.join(name).join("devices.json");
        let row = |(account, key): (u64, u8)| Row {
            account,
            key: hex_key(key),
            kind: "fcm".into(),
            token: format!("t{account}"),
            env: String::new(),
            at: 1,
            reader: String::new(),
        };
        let rows: Vec<Row> = fake_keys(network).into_iter().map(row).collect();
        std::fs::write(&file, serde_json::to_vec(&rows).unwrap()).unwrap();
        Arc::new(Followed {
            name: name.into(),
            devices: Devices::load(&file).unwrap(),
            client,
            chain: Mutex::default(),
            attend: PathBuf::new(),
        })
    }

    /// The accounts `network` holds a device for, as the door holds them and as its file does.
    fn rows(folder: &Path, network: &Followed) -> Vec<(u64, String)> {
        let held = network.devices.accounts();
        let file = folder.join(&network.name).join("devices.json");
        assert_eq!(Devices::load(&file).unwrap().accounts(), held);
        held
    }

    type Lost = tokio::sync::mpsc::UnboundedReceiver<String>;

    type Heard = tokio::sync::mpsc::UnboundedReceiver<OfKeyAsked>;

    async fn heard_all(
        heard: &mut Heard,
        lost: &mut Lost,
        wanted: &[OfKeyAsked],
        seen: &mut Vec<OfKeyAsked>,
    ) {
        while !wanted.iter().all(|asked| seen.contains(asked)) {
            tokio::select! {
                biased;
                ended = lost.recv() => panic!("a network was lost: {ended:?}"),
                asked = heard.recv() => seen.push(asked.expect("the fake nodes are up")),
            }
        }
    }

    async fn rows_written(network: &Followed, lost: &mut Lost) {
        tokio::select! {
            biased;
            ended = lost.recv() => panic!("a network was lost: {ended:?}"),
            () = network.devices.moved() => {}
        }
    }

    fn drained(heard: &mut Heard) -> Vec<OfKeyAsked> {
        std::iter::from_fn(|| heard.try_recv().ok()).collect()
    }

    /// One door over two nodes, one whose identity counts departures and one whose identity
    /// refuses that query: a key revoked on either, after the door's start lookup, is asked of
    /// its node again and its row alone dropped, the other network's rows as they were.
    #[test]
    fn a_key_revoked_on_either_node_is_asked_again_and_only_its_row_is_dropped() {
        let (told, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let folder = tempfile::tempdir().unwrap();
        let (counting, at) = FakeNode::start("pond", true, true, 0xa0, told.clone());
        let pond = fake_followed(folder.path(), "pond", noded_client::Client::new(at), 0xa0);
        let (refusing, at) = FakeNode::start("dachs", false, true, 0xb0, told);
        let dachs = fake_followed(folder.path(), "dachs", noded_client::Client::new(at), 0xb0);
        let door = Arc::new(Door::new(
            vec![pond.clone(), dachs.clone()],
            Arc::new(key()),
        ));
        let mut lost = door
            .serve(std::net::TcpListener::bind("127.0.0.1:0").unwrap())
            .unwrap();
        let mut seen = Vec::new();
        let start = [
            asked("pond", 0xa1, false),
            asked("pond", 0xa2, false),
            asked("dachs", 0xb1, false),
            asked("dachs", 0xb2, false),
        ];
        rt::task::handle().block_on(async {
            heard_all(&mut heard, &mut lost, &start, &mut seen).await;
            counting.revoke(15, 0xa1);
            rows_written(&pond, &mut lost).await;
        });
        seen.extend(drained(&mut heard));
        assert!(seen.contains(&asked("pond", 0xa1, true)), "{seen:?}");
        assert_eq!(rows(folder.path(), &pond), [(16, hex_key(0xa2))]);
        assert_eq!(
            rows(folder.path(), &dachs),
            [(15, hex_key(0xb1)), (16, hex_key(0xb2))]
        );
        rt::task::handle().block_on(async {
            refusing.revoke(15, 0xb1);
            rows_written(&dachs, &mut lost).await;
        });
        seen.extend(drained(&mut heard));
        assert!(seen.contains(&asked("dachs", 0xb1, true)), "{seen:?}");
        assert_eq!(rows(folder.path(), &pond), [(16, hex_key(0xa2))]);
        assert_eq!(rows(folder.path(), &dachs), [(16, hex_key(0xb2))]);
    }

    /// A network whose identity changes end (here its node refuses their socket) is the door's
    /// report, by the network's name, that it is lost: the supervisor's cue to end pushd.
    #[test]
    fn a_network_whose_identity_changes_end_is_reported_lost_by_name() {
        let (told, _heard) = tokio::sync::mpsc::unbounded_channel();
        let folder = tempfile::tempdir().unwrap();
        let (_node, at) = FakeNode::start("pond", true, false, 0xa0, told);
        let pond = fake_followed(folder.path(), "pond", noded_client::Client::new(at), 0xa0);
        let door = Arc::new(Door::new(vec![pond], Arc::new(key())));
        let mut lost = door
            .serve(std::net::TcpListener::bind("127.0.0.1:0").unwrap())
            .unwrap();
        let ended = rt::task::handle().block_on(lost.recv());
        assert_eq!(ended.as_deref(), Some("pond: identity's changes ended"));
    }

    /// A network whose feed of identity's changes dies (here its task panics: no reader for the
    /// node's reads) is reported lost by name all the same, never left silent.
    #[test]
    fn a_network_whose_identity_feed_dies_is_reported_lost_by_name() {
        let (told, _heard) = tokio::sync::mpsc::unbounded_channel();
        let folder = tempfile::tempdir().unwrap();
        let (_node, at) = FakeNode::start("pond", true, true, 0xa0, told);
        let readers: noded_client::Readers = Arc::new(|_: &str| -> Arc<dyn noded_client::Signer> {
            panic!("the shell installed no services")
        });
        let client = noded_client::Client::new(at).reading_as(readers);
        let pond = fake_followed(folder.path(), "pond", client, 0xa0);
        let door = Arc::new(Door::new(vec![pond], Arc::new(key())));
        let mut lost = door
            .serve(std::net::TcpListener::bind("127.0.0.1:0").unwrap())
            .unwrap();
        let ended = rt::task::handle().block_on(lost.recv());
        assert_eq!(ended.as_deref(), Some("pond: identity's changes ended"));
    }

    /// A reader whose signature panics, as one whose services were never installed does.
    struct Unread;

    impl noded_client::Signer for Unread {
        fn scheme(&self) -> abi::Scheme {
            abi::Scheme::Ed25519
        }

        fn public_key(&self) -> Vec<u8> {
            vec![0; 32]
        }

        fn sign<'a>(
            &'a self,
            _: &'a [u8],
            _: &'a [u8],
        ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
            panic!("the shell installed no services")
        }
    }

    /// A network whose door task dies (here its reader panics) is reported lost by name, not
    /// left to the report channel's close, which another network's task would hold open.
    #[test]
    fn a_network_whose_door_task_dies_is_reported_lost_by_name() {
        let (told, _heard) = tokio::sync::mpsc::unbounded_channel();
        let folder = tempfile::tempdir().unwrap();
        let (_node, at) = FakeNode::start("pond", true, true, 0xa0, told);
        let pond = fake_followed(folder.path(), "pond", noded_client::Client::new(at), 0xa0);
        let door = Arc::new(Door::new(vec![pond], Arc::new(Unread)));
        let mut lost = door
            .serve(std::net::TcpListener::bind("127.0.0.1:0").unwrap())
            .unwrap();
        let ended = rt::task::handle().block_on(lost.recv()).unwrap_or_default();
        assert!(ended.starts_with("pond: its task died"), "{ended}");
    }
}
