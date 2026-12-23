//! `store.*`: what a view keeps on this device, one file per program per network per account
//! (`<store>/<chain>/accounts/<n>/<program>.borsh`), or the device's own with no key seated,
//! answered once the session names the account, its first open carrying the account's per-key files.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use super::View;
use super::kernel::{done, in_turn, spawn_host_subscription, spawn_reply};
use super::wire::{self, methods, methods::Capability};
use crate::disk::{self, beside};

type Kept = BTreeMap<String, Vec<u8>>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Ask {
    File(Request),
    Changes,
    Turn(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Request {
    Get(String),
    Set(String, Option<Vec<u8>>),
    List(String),
}

#[derive(Default)]
pub(in crate::runtime) struct Waiting(Vec<(u64, Ask)>);

impl Ask {
    fn read(
        capability: Capability,
        operation: &str,
        payload: &[u8],
    ) -> Option<Result<Self, wire::Error>> {
        let read = match (capability, operation) {
            (Capability::Store, "get") => wire::decode_asked(payload)
                .map_err(malformed)
                .and_then(|asked: String| key(&asked).map(|()| Request::Get(asked))),
            (Capability::Store, "set") => wire::decode_asked(payload).map_err(malformed).and_then(
                |(asked, value): (String, Option<Vec<u8>>)| {
                    key(&asked).map(|()| Request::Set(asked, value))
                },
            ),
            (Capability::Store, "list") => wire::decode_asked(payload)
                .map_err(malformed)
                .map(Request::List),
            (Capability::Store, "turn") => {
                return Some(
                    wire::decode_asked(payload)
                        .map_err(malformed)
                        .and_then(|asked: String| key(&asked).map(|()| Self::Turn(asked))),
                );
            }
            (Capability::Store, "changes") => {
                return Some(match wire::decode_asked::<()>(payload).is_ok() {
                    true => Ok(Self::Changes),
                    false => Err(malformed("`store.changes` takes no payload")),
                });
            }
            _ => return None,
        };
        Some(read.map(Self::File))
    }
}

impl Request {
    fn stage(&self) -> &'static str {
        match self {
            Self::Get(_) => "io.store.get",
            Self::Set(..) => "io.store.set",
            Self::List(_) => "io.store.list",
        }
    }
}

pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
    props: &Option<Vec<u8>>,
) -> bool {
    let Some(asked) = Ask::read(capability, operation, payload) else {
        return false;
    };
    match (asked, file(view, props)) {
        (Err(refused), _) | (Ok(_), Err(refused)) => view.reply(id, Err(refused)),
        (Ok(Ask::Changes), Ok(whose)) => listen(view, id, &whose),
        (Ok(asked), Ok(Whose::Waiting(_))) => view.store_waiting.0.push((id, asked)),
        (Ok(asked), Ok(Whose::Ready(file))) => answered(view, id, file, asked),
    }
    true
}

fn answered(view: &mut View, id: u64, file: File, asked: Ask) {
    match asked {
        Ask::Changes => listen(view, id, &Whose::Ready(file)),
        Ask::Turn(asked) => turn(view, id, file, asked),
        Ask::File(request) => ask(view, id, file, request),
    }
}

fn applied(mut kept: Kept, request: &Request) -> (Vec<u8>, Option<Kept>) {
    match request {
        Request::Get(asked) => (wire::encode(&kept.remove(asked)), None),
        Request::Set(asked, value) => {
            let was = match value {
                Some(value) => kept.insert(asked.clone(), value.clone()),
                None => kept.remove(asked),
            };
            let changed = was.as_ref() != value.as_ref();
            (wire::encode(&()), changed.then_some(kept))
        }
        Request::List(prefix) => {
            let keys: Vec<String> = kept
                .into_keys()
                .filter(|key| key.starts_with(prefix.as_str()))
                .collect();
            (wire::encode(&keys), None)
        }
    }
}

async fn step(file: &File, request: &Request) -> Result<(Vec<u8>, bool), wire::Error> {
    if load(&file.path).await?.is_none() {
        moved(file).await?;
        carry(file).await?;
    }
    run(&file.path, request).await
}

async fn run(path: &Path, request: &Request) -> Result<(Vec<u8>, bool), wire::Error> {
    if !matches!(request, Request::Set(..)) {
        let kept = load(path).await?.unwrap_or_default();
        return Ok((applied(kept, request).0, false));
    }
    let request = request.clone();
    let landing = disk::change(path, move |bytes| {
        let kept = match bytes {
            Some(bytes) => methods::decode::<Kept>(bytes).map_err(disk::unreadable)?,
            None => Kept::new(),
        };
        let changed = applied(kept, &request).1;
        Ok(match changed {
            Some(kept) => Some(methods::encode(&kept)),
            None => bytes.map(<[u8]>::to_vec),
        })
    });
    let wrote = landing.await.map_err(fault)?;
    Ok((wire::encode(&()), wrote))
}

async fn hold(path: PathBuf) -> Result<Box<dyn Send>, wire::Error> {
    let held = crate::contract::os().disk().hold(&path);
    held.await.map_err(fault)
}

fn turn(view: &mut View, id: u64, file: File, asked: String) {
    let path = turn_path(&file, &asked);
    spawn_host_subscription(view, id, move |mut items| async move {
        let (tell, held) = tokio::sync::oneshot::channel();
        let name = path.to_string_lossy().into_owned();
        in_turn(&name, move || async move {
            let _ = tell.send(hold(path).await);
        });
        let held = match held.await {
            Ok(Ok(held)) => held,
            Ok(Err(refused)) => {
                let _ = items.send(Err(refused)).await;
                return;
            }
            Err(_) => {
                let died = "the store job died";
                let _ = items
                    .send(Err(refusal(methods::refusal::HOST_FAULT, died)))
                    .await;
                return;
            }
        };
        let _held = held;
        if items.send(done()).await {
            std::future::pending::<()>().await;
        }
    });
}

async fn carry(file: &File) -> Result<(), wire::Error> {
    if file.carried.is_empty() {
        return Ok(());
    }
    let device = load(&file.device).await?.unwrap_or_default();
    let mut carried = Kept::new();
    for (key, keyed) in &file.carried {
        let own = load(keyed).await?.unwrap_or_else(|| {
            device
                .iter()
                .filter(|(entry, _)| entry.split('/').any(|part| part == key))
                .map(|(entry, value)| (entry.clone(), value.clone()))
                .collect()
        });
        for (entry, value) in own {
            carried.entry(entry).or_insert(value);
        }
    }
    let carried = (!carried.is_empty()).then(|| methods::encode(&carried));
    let first = disk::change(&file.path, move |kept| {
        Ok(kept.map(<[u8]>::to_vec).or_else(|| carried.clone()))
    });
    first.await.map(drop).map_err(fault)
}

pub(super) const SHARED_ACROSS_INSTANCES: bool = cfg!(feature = "sockets");

fn turn_path(file: &File, name: &str) -> PathBuf {
    beside(&file.path, &format!("turn-{}", escaped(name)))
}

pub(super) async fn turn_hold(file: &File, name: &str) -> Result<Box<dyn Send>, wire::Error> {
    hold(turn_path(file, name)).await
}

pub(super) async fn value(file: &File, key: &str) -> Result<Option<Vec<u8>>, wire::Error> {
    let (answer, _) = step(file, &Request::Get(key.to_owned())).await?;
    wire::decode(&answer).map_err(malformed)
}

pub(super) async fn put(file: &File, key: &str, value: Option<Vec<u8>>) -> Result<(), wire::Error> {
    let (_, wrote) = step(file, &Request::Set(key.to_owned(), value)).await?;
    if wrote {
        told(file, key.to_owned(), 0);
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn scratch_file(program: &str) -> File {
    let root = std::env::temp_dir().join(format!("ducktape-keys-{}", rand::random::<u64>()));
    located(&root, "dev#01", Seat::Device, program)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct File {
    path: PathBuf,
    device: PathBuf,
    carried: Vec<(String, PathBuf)>,
    was: Vec<File>,
}

impl File {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Whose {
    Ready(File),
    Waiting(PathBuf),
}

impl Whose {
    fn device(&self) -> &Path {
        match self {
            Self::Ready(file) => &file.device,
            Self::Waiting(device) => device,
        }
    }

    fn owner(&self) -> Option<PathBuf> {
        match self {
            Self::Ready(file) => Some(file.path.clone()),
            Self::Waiting(_) => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seat<'a> {
    Device,
    Account(u64, &'a [String]),
}

async fn moved(file: &File) -> Result<(), wire::Error> {
    for was in &file.was {
        for (from, to) in [(&was.device, &file.device), (&was.path, &file.path)] {
            let taken = disk::latest(to).await.map_err(fault)?.is_some();
            if taken {
                continue;
            }
            let Some(kept) = disk::latest(from).await.map_err(fault)? else {
                continue;
            };
            let first = disk::change(to, move |now| {
                Ok(Some(now.map_or_else(|| kept.clone(), <[u8]>::to_vec)))
            });
            first.await.map_err(fault)?;
            disk::change(from, |_| Ok(None)).await.map_err(fault)?;
        }
    }
    Ok(())
}

#[cfg(feature = "web")]
pub(crate) fn carried(network: &super::Network, root: &Path, program: &str) -> PathBuf {
    let renamed = network.roster.renamed_from(program);
    carried_from(root, &renamed, program)
}

#[cfg(any(test, feature = "web"))]
fn carried_from(root: &Path, renamed: &[String], program: &str) -> PathBuf {
    let to = root.join(escaped(program));
    for from in renamed {
        let from = root.join(escaped(from));
        let due = from.exists() && !to.exists();
        if !due {
            continue;
        }
        if let Err(refused) = std::fs::rename(&from, &to) {
            tracing::warn!(
                target: "ducktape::app",
                reason = "carry_refused",
                from = %from.display(),
                to = %to.display(),
                error = %refused,
                "a renamed program's folder stayed under its old id"
            );
        }
    }
    to
}

pub(super) fn instance(view: &View) -> usize {
    std::sync::Arc::as_ptr(&view.alive) as usize
}

struct Listener {
    instance: usize,
    owner: Option<PathBuf>,
    send: tokio::sync::mpsc::UnboundedSender<String>,
}

type Listeners = HashMap<PathBuf, Vec<Listener>>;

fn listeners() -> std::sync::MutexGuard<'static, Listeners> {
    static LISTENERS: OnceLock<Mutex<Listeners>> = OnceLock::new();
    LISTENERS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn listen(view: &mut View, id: u64, whose: &Whose) {
    let (send, mut keys) = tokio::sync::mpsc::unbounded_channel();
    listeners()
        .entry(whose.device().to_owned())
        .or_default()
        .push(Listener {
            instance: instance(view),
            owner: whose.owner(),
            send,
        });
    spawn_host_subscription(view, id, move |mut items| async move {
        while let Some(key) = keys.recv().await {
            if !items.send(Ok(wire::encode(&key))).await {
                return;
            }
        }
    });
}

pub(super) fn follow(view: &mut View, props: &Option<Vec<u8>>) {
    let Ok(whose) = file(view, props) else {
        return;
    };
    let (instance, owner) = (instance(view), whose.owner());
    for listener in listeners().values_mut().flatten() {
        if listener.instance == instance {
            listener.owner.clone_from(&owner);
        }
    }
    let Whose::Ready(file) = whose else {
        return;
    };
    for (id, asked) in std::mem::take(&mut view.store_waiting.0) {
        answered(view, id, file.clone(), asked);
    }
}

fn told(file: &File, key: String, writer: usize) {
    let mut listeners = listeners();
    let Some(listening) = listeners.get_mut(&file.device) else {
        return;
    };
    listening.retain(|listener| {
        listener.instance == writer
            || listener.owner.as_ref() != Some(&file.path)
            || listener.send.send(key.clone()).is_ok()
    });
    if listening.is_empty() {
        listeners.remove(&file.device);
    }
}

fn ask(view: &mut View, id: u64, file: File, request: Request) {
    let (tell, answer) = tokio::sync::oneshot::channel();
    spawn_reply(view, id, async move {
        answer
            .await
            .unwrap_or_else(|_| Err(refusal(methods::refusal::HOST_FAULT, "the store job died")))
    });
    let writer = instance(view);
    let name = file.path.to_string_lossy().into_owned();
    in_turn(&name, move || async move {
        let _timed = crate::perf::time(crate::perf::Key::Shell, request.stage());
        let answered = step(&file, &request).await;
        if let (Ok((_, true)), Request::Set(key, _)) = (&answered, request) {
            told(&file, key, writer);
        }
        let _ = tell.send(answered.map(|(answer, _)| answer));
    });
}

fn file(view: &View, props: &Option<Vec<u8>>) -> Result<Whose, wire::Error> {
    file_of(view, props, view.program)
}

pub(super) fn file_of(
    view: &View,
    props: &Option<Vec<u8>>,
    program: &'static str,
) -> Result<Whose, wire::Error> {
    let connection = &view.connection;
    if connection.stale() {
        return Err(wire::Error::new(
            methods::refusal::STALE_CONNECTION,
            "view belongs to a previous network connection",
        ));
    }
    if connection.chain.is_empty() {
        return Err(wire::Error::new(
            methods::refusal::NOT_CONNECTED,
            "not connected to a network",
        ));
    }
    let store = device_store();
    let session = props.as_deref().and_then(session_of).unwrap_or_default();
    let carried = carried_keys(view, &session.signer);
    let seat = match (session.signer.is_empty(), session.account) {
        (true, _) => Seat::Device,
        (false, Some(number)) => Seat::Account(number, &carried),
        (false, None) => {
            return Ok(Whose::Waiting(path(&store, &connection.chain, program)));
        }
    };
    let was = connection
        .on
        .roster()
        .renamed_from(program)
        .iter()
        .map(|from| located(&store, &connection.chain, seat, from))
        .collect();
    Ok(Whose::Ready(File {
        was,
        ..located(&store, &connection.chain, seat, program)
    }))
}

pub(super) fn carried_keys(view: &View, signer: &str) -> Vec<String> {
    let seat = view.connection.seat.as_ref();
    let device = seat.map_or_else(Vec::new, crate::backend::NetworkSeat::device_keys);
    account_keys(device, signer)
}

fn account_keys(device: Vec<String>, signer: &str) -> Vec<String> {
    match device.iter().any(|key| key == signer) {
        true => device,
        false => vec![signer.to_owned()],
    }
}

pub(super) fn of_network(chain: &str, name: &str) -> PathBuf {
    device_store().join(escaped(chain)).join(name)
}

fn accounts(network: &Path, account: u64) -> PathBuf {
    network.join("accounts").join(account.to_string())
}

pub(super) fn session_of(props: &[u8]) -> Option<methods::Session> {
    wire::decode::<methods::Session>(props).ok()
}

pub(super) fn signer_of(props: &[u8]) -> Option<String> {
    session_of(props).map(|session| session.signer)
}

pub(super) fn device_store() -> PathBuf {
    crate::backend::dirs().config.join("store")
}

pub(super) fn path(store: &Path, chain: &str, program: &str) -> PathBuf {
    store
        .join(escaped(chain))
        .join(format!("{}.borsh", escaped(program)))
}

pub(super) fn left_beside(chain: &str, program: &str, props: &Option<Vec<u8>>) -> Option<PathBuf> {
    let session = props.as_deref().and_then(session_of).unwrap_or_default();
    let network = device_store().join(escaped(chain));
    let folder = match (chain.is_empty(), session.signer.is_empty(), session.account) {
        (true, _, _) | (false, false, None) => return None,
        (false, true, _) => network,
        (false, false, Some(number)) => accounts(&network, number),
    };
    let kind = super::left::THIS_RUN;
    Some(folder.join(format!("{}.{kind}", escaped(program))))
}

pub(super) fn left_folders(store: &Path, kind: &str) -> Vec<PathBuf> {
    let mut homes = folders_in(store);
    let accounts = homes.iter().map(|network| network.join("accounts"));
    let accounts: Vec<PathBuf> = accounts.flat_map(|of| folders_in(&of)).collect();
    homes.extend(accounts);
    let folders = homes.iter().flat_map(|home| folders_in(home));
    folders
        .filter(|folder| folder.extension().is_some_and(|its| its == kind))
        .collect()
}

fn folders_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect()
}

fn located(store: &Path, chain: &str, seat: Seat, program: &str) -> File {
    let device = path(store, chain, program);
    let network = store.join(escaped(chain));
    let (path, carried) = match seat {
        Seat::Device => (device.clone(), Vec::new()),
        Seat::Account(number, keys) => (
            accounts(&network, number).join(format!("{}.borsh", escaped(program))),
            keys.iter()
                .map(|key| (key.clone(), path(&network, key, program)))
                .collect(),
        ),
    };
    File {
        path,
        device,
        carried,
        was: Vec::new(),
    }
}

pub(crate) fn escaped(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte.is_ascii_alphanumeric() || byte == b'-' {
            true => char::from(byte).to_string(),
            false => format!("_{byte:02x}"),
        })
        .collect()
}

fn refusal(reason: &'static str, error: impl std::fmt::Display) -> wire::Error {
    wire::Error::new(reason, error.to_string())
}

fn fault(error: impl std::fmt::Display) -> wire::Error {
    refusal(methods::refusal::HOST_FAULT, error)
}

fn malformed(error: impl std::fmt::Display) -> wire::Error {
    refusal(methods::refusal::MALFORMED_REQUEST, error)
}

fn key(key: &str) -> Result<(), wire::Error> {
    match key.is_empty() {
        true => Err(malformed("a store key is not empty")),
        false => Ok(()),
    }
}

async fn load(path: &Path) -> Result<Option<Kept>, wire::Error> {
    let kept = disk::latest_or_set_aside(path, methods::decode::<Kept>);
    kept.await.map_err(fault)
}

#[cfg(test)]
mod tests;
