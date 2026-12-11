//! This device, signed in: each network's key as one state ([`KeySeat`]),
//! owned here alone, and the frames an open key signs. Every write a view
//! submits is signed here — a view never sees a private key or a password.

use futures::future::Either;
use noded_client::SignError;
use noded_client::hex::hex_encode;
use noded_client::wire::{Frame, Tip, salt};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use view_wire::Error;
use view_wire::methods::refusal;

use super::{RpcClient, refused};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum KeySeat {
    #[default]
    Closed,
    Opening,
    Open(String),
    Password,
    Locked,
    Failed(String),
}

#[derive(Default)]
enum Phase {
    #[default]
    Closed,
    Opening {
        ticket: u64,
        _open_runs_while_held: async_channel::Sender<()>,
    },
    Open(Arc<dyn noded_client::Signer>),
    Password,
    Locked,
    Failed(String),
}

impl Phase {
    fn shown(&self) -> KeySeat {
        match self {
            Phase::Closed => KeySeat::Closed,
            Phase::Opening { .. } => KeySeat::Opening,
            Phase::Open(key) => KeySeat::Open(hex_encode(&key.public_key())),
            Phase::Password => KeySeat::Password,
            Phase::Locked => KeySeat::Locked,
            Phase::Failed(sentence) => KeySeat::Failed(sentence.clone()),
        }
    }
}

#[derive(Default)]
struct Seat {
    phase: Phase,
    holders: BTreeSet<u64>,
    device: Vec<String>,
}

static SEATS: std::sync::Mutex<BTreeMap<String, Seat>> = std::sync::Mutex::new(BTreeMap::new());

static OPENS: AtomicU64 = AtomicU64::new(0);

static MOVES: std::sync::Mutex<Vec<async_channel::Sender<()>>> = std::sync::Mutex::new(Vec::new());

fn moves() -> std::sync::MutexGuard<'static, Vec<async_channel::Sender<()>>> {
    MOVES
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn seat_moves() -> async_channel::Receiver<()> {
    let (sender, receiver) = async_channel::bounded(1);
    moves().push(sender);
    receiver
}

fn moved() {
    moves().retain(|watcher| {
        !matches!(
            watcher.try_send(()),
            Err(async_channel::TrySendError::Closed(()))
        )
    });
}

fn seats() -> std::sync::MutexGuard<'static, BTreeMap<String, Seat>> {
    SEATS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn key_of(network: &str) -> Option<Arc<dyn noded_client::Signer>> {
    match &seats().get(network)?.phase {
        Phase::Open(key) => Some(key.clone()),
        _ => None,
    }
}

const LOCKED: &str = "this device's key is locked; unlock it first";

pub fn key_seat(network: &str) -> KeySeat {
    seats()
        .get(network)
        .map_or(KeySeat::Closed, |seat| seat.phase.shown())
}

pub fn seated(network: &str) -> bool {
    key_of(network).is_some()
}

pub fn device_keys(network: &str) -> Vec<String> {
    seats()
        .get(network)
        .map(|seat| seat.device.clone())
        .unwrap_or_default()
}

pub fn seat_device_keys(network: &str, keys: Vec<String>) {
    seats().entry(network.to_owned()).or_default().device = keys;
}

/// The seat is one for the process: a test that seats a key or locks it
/// holds this for its whole run, so no other test's lock or seat lands in
/// the middle of it.
#[cfg(any(test, feature = "test-support"))]
pub fn seat_serial() -> SeatSerial {
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let serial = SeatSerial(
        SERIAL
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()),
    );
    seats().clear();
    serial
}

/// One test's hold on the seat ([`seat_serial`]): held across the test's
/// awaits on purpose, which is what it is for.
#[cfg(any(test, feature = "test-support"))]
pub struct SeatSerial(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

fn locked_seat() -> Error {
    Error::new(refusal::SESSION_LOCKED, LOCKED)
}

pub async fn seat_key(network: &str, key: Arc<dyn noded_client::Signer>) -> String {
    let pubkey = hex_encode(&key.public_key());
    seats().entry(network.to_owned()).or_default().phase = Phase::Open(key);
    moved();
    pubkey
}

pub type Opened = Result<Option<Arc<dyn noded_client::Signer>>, String>;

pub fn open_key(
    client: super::RpcClient,
    network: &str,
    keyring: &str,
    unlock: bool,
) -> Option<impl Future<Output = Option<Option<crate::contract::NetworkKeys>>> + 'static> {
    let (keyring, asked) = (keyring.to_owned(), network.to_owned());
    open_with(network, unlock, async move {
        let keys = match super::upgrade::network_keys(&asked, &keyring).await {
            Ok(keys) => keys,
            Err(sentence) => return (Err(sentence), None),
        };
        let held = [&keys.classical, &keys.moved].into_iter().flatten();
        seat_device_keys(
            &asked,
            held.map(|key| hex_encode(&key.public_key())).collect(),
        );
        let reader = query_signer(&asked);
        let opened = super::upgrade::account_key(&client, &asked, &keyring, &keys, &*reader).await;
        (opened, Some(keys))
    })
}

pub fn open_with<T: 'static>(
    network: &str,
    unlock: bool,
    opener: impl Future<Output = (Opened, T)> + 'static,
) -> Option<impl Future<Output = Option<T>> + 'static> {
    let ticket = OPENS.fetch_add(1, Ordering::Relaxed) + 1;
    let (open_runs_while_held, ended) = async_channel::bounded::<()>(1);
    {
        let mut seats = seats();
        let seat = seats.entry(network.to_owned()).or_default();
        let opens = match seat.phase {
            Phase::Open(_) => false,
            Phase::Opening { .. } | Phase::Locked => unlock,
            Phase::Closed | Phase::Password | Phase::Failed(_) => true,
        };
        if !opens {
            return None;
        }
        seat.phase = Phase::Opening {
            ticket,
            _open_runs_while_held: open_runs_while_held,
        };
    }
    moved();
    let network = network.to_owned();
    Some(async move {
        let opener = std::pin::pin!(opener);
        let ended = std::pin::pin!(async move { ended.recv().await.is_err() });
        match futures::future::select(opener, ended).await {
            Either::Left(((opened, said), _)) => {
                settle(&network, ticket, opened);
                Some(said)
            }
            Either::Right(_) => None,
        }
    })
}

fn settle(network: &str, ticket: u64, opened: Opened) {
    {
        let mut seats = seats();
        let Some(seat) = seats.get_mut(network) else {
            return;
        };
        if !matches!(seat.phase, Phase::Opening { ticket: out, .. } if out == ticket) {
            return;
        }
        seat.phase = match opened {
            Ok(Some(key)) => Phase::Open(key),
            Ok(None) => Phase::Password,
            Err(sentence) => Phase::Failed(sentence),
        };
    }
    moved();
}

#[cfg(any(test, feature = "test-support"))]
pub fn answer_open(network: &str, opened: Opened) {
    let ticket = {
        let mut seats = seats();
        let seat = seats.entry(network.to_owned()).or_default();
        match seat.phase {
            Phase::Opening { ticket, .. } => ticket,
            _ => {
                let ticket = OPENS.fetch_add(1, Ordering::Relaxed) + 1;
                let (open_runs_while_held, _) = async_channel::bounded(1);
                seat.phase = Phase::Opening {
                    ticket,
                    _open_runs_while_held: open_runs_while_held,
                };
                ticket
            }
        }
    };
    settle(network, ticket, opened);
}

pub fn lock_signer() -> bool {
    let held = seats().values_mut().fold(false, |held, seat| {
        let open = matches!(seat.phase, Phase::Open(_));
        seat.phase = Phase::Locked;
        held || open
    });
    moved();
    held
}

pub fn hold_seat(network: &str, holder: u64) {
    seats()
        .entry(network.to_owned())
        .or_default()
        .holders
        .insert(holder);
}

pub fn unseat(network: &str, holder: u64) -> bool {
    let mut seats = seats();
    let Some(seat) = seats.get_mut(network) else {
        return false;
    };
    if !seat.holders.remove(&holder) {
        return false;
    }
    let held_by_another = !seat.holders.is_empty();
    if held_by_another {
        return false;
    }
    seats.remove(network);
    drop(seats);
    moved();
    true
}

/// The seated key as the signer of a flow that waits between its
/// signatures (`noded_client::join`): made for the key seated when the flow
/// starts, it looks the seat up again at each signature, so a lock in the
/// meantime refuses the signature ([`LOCKED`]) where a copy would sign.
pub struct Seated {
    network: String,
    scheme: abi::Scheme,
    public: Vec<u8>,
}

impl noded_client::Signer for Seated {
    fn scheme(&self) -> abi::Scheme {
        self.scheme
    }

    fn public_key(&self) -> Vec<u8> {
        self.public.clone()
    }

    /// Refused, as locked, also when another key was seated since: its
    /// signature would not be this signer's.
    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
        let key = key_of(&self.network).filter(|key| key.public_key() == self.public);
        Box::pin(async move {
            match key {
                Some(key) => key.sign(namespace, message).await,
                None => Err(SignError(LOCKED.into())),
            }
        })
    }
}

/// The signer for the key seated now; locked, none.
pub fn seated_signer(network: &str) -> Result<Seated, Error> {
    let key = key_of(network).ok_or_else(locked_seat)?;
    Ok(Seated {
        network: network.to_owned(),
        scheme: key.scheme(),
        public: key.public_key(),
    })
}

/// `payload` for `target` in a frame the seated key signs, anchored at the
/// node's tip.
pub async fn seated_frame(
    client: &RpcClient,
    network: &str,
    target: &str,
    payload: Vec<u8>,
) -> Result<Frame, Error> {
    let key = key_of(network).ok_or_else(locked_seat)?;
    let anchor = anchor(client).await?;
    let frame = Frame::sign(
        &*key,
        network.as_bytes(),
        anchor,
        Some(salt()),
        target,
        payload,
    )
    .await;
    frame.map_err(|refusal| Error::new(refusal::SESSION_LOCKED, refusal.0))
}

pub async fn seated_role_frame(
    client: &RpcClient,
    network: &str,
    role: &str,
    payload: Vec<u8>,
) -> Result<Frame, Error> {
    let key = key_of(network).ok_or_else(locked_seat)?;
    let anchor = anchor(client).await?;
    let target = client.bound(role).await.map_err(refused)?;
    let frame = Frame::sign(
        &*key,
        network.as_bytes(),
        anchor,
        Some(salt()),
        &target,
        payload,
    )
    .await;
    frame.map_err(|refusal| Error::new(refusal::SESSION_LOCKED, refusal.0))
}

pub async fn anchor(client: &RpcClient) -> Result<Tip, Error> {
    Ok(client.status().await.map_err(refused)?.anchor())
}

/// The seated key's public half.
pub async fn seated_key(network: &str) -> Result<Vec<u8>, Error> {
    let key = key_of(network).ok_or_else(locked_seat)?;
    Ok(key.public_key())
}

pub fn seated_scheme(network: &str) -> Result<abi::Scheme, Error> {
    let key = key_of(network).ok_or_else(locked_seat)?;
    Ok(key.scheme())
}

fn seated_holding(key: &[u8]) -> Result<Arc<dyn noded_client::Signer>, Error> {
    seats()
        .values()
        .find_map(|seat| match &seat.phase {
            Phase::Open(open) if open.public_key() == key => Some(open.clone()),
            _ => None,
        })
        .ok_or_else(locked_seat)
}

pub fn seated_scheme_of(key: &[u8]) -> Result<abi::Scheme, Error> {
    Ok(seated_holding(key)?.scheme())
}

pub async fn seated_sign(key: &[u8], namespace: &[u8], message: &[u8]) -> Result<Vec<u8>, Error> {
    let signer = seated_holding(key)?;
    let proof = signer
        .sign(namespace, message)
        .await
        .map_err(|refusal| Error::new(refusal::SESSION_LOCKED, refusal.0))?;
    Ok(proof)
}

/// A query `signer` signs: [`query_signer`] for the network in hand, the
/// reader for another (a followed set's, `runtime::notifier::follow`).
pub async fn signed_query(
    client: &RpcClient,
    layer: noded_client::wire::Layer,
    signer: &dyn noded_client::Signer,
    network: &str,
    target: &str,
    payload: Vec<u8>,
) -> Result<Vec<u8>, Error> {
    client
        .query(layer, signer, network.as_bytes(), target, payload)
        .await
        .map_err(|asked| match asked {
            noded_client::Asked::Unsigned(refusal) => {
                Error::new(refusal::SESSION_LOCKED, refusal.0)
            }
            noded_client::Asked::Node(error) => refused(error),
        })
}

pub fn query_signer(network: &str) -> Arc<dyn noded_client::Signer> {
    key_of(network).unwrap_or_else(|| crate::contract::os().reader())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonware_cryptography::{Signer as _, ed25519};

    fn open_key(
        network: &str,
        keyring: &str,
        unlock: bool,
    ) -> Option<impl Future<Output = Option<Option<crate::contract::NetworkKeys>>> + 'static> {
        super::open_key(super::super::rpc_client(""), network, keyring, unlock)
    }

    #[tokio::test]
    async fn a_seated_signer_refuses_once_the_key_is_locked() {
        let _serial = seat_serial();
        async fn sign(signer: &Seated) -> Result<Vec<u8>, SignError> {
            noded_client::Signer::sign(signer, b"ns", b"message").await
        }
        seat_key("a", Arc::new(ed25519::PrivateKey::from_seed(3))).await;
        let seated = seated_signer("a").unwrap();
        assert!(sign(&seated).await.is_ok());
        lock_signer();
        assert_eq!(sign(&seated).await, Err(SignError(LOCKED.into())));
        seat_key("a", Arc::new(ed25519::PrivateKey::from_seed(4))).await;
        assert_eq!(sign(&seated).await, Err(SignError(LOCKED.into())));
        lock_signer();
        assert!(seated_signer("a").is_err());
    }

    #[tokio::test]
    async fn a_session_that_never_held_a_seat_leaves_it_seated() {
        let _serial = seat_serial();
        seat_key("kept", Arc::new(ed25519::PrivateKey::from_seed(9))).await;
        assert!(
            !unseat("kept", 3),
            "a session that never held the seat let it go"
        );
        assert!(seated("kept"));
    }

    #[tokio::test]
    async fn a_seat_two_sessions_hold_stays_until_the_last_one_leaves() {
        let _serial = seat_serial();
        seat_key("shared", Arc::new(ed25519::PrivateKey::from_seed(8))).await;
        hold_seat("shared", 1);
        seat_key("shared", Arc::new(ed25519::PrivateKey::from_seed(8))).await;
        hold_seat("shared", 2);
        assert!(
            !unseat("shared", 1),
            "one session leaving dropped the seat the other holds"
        );
        assert!(seated("shared"));
        assert!(unseat("shared", 2));
        assert!(!seated("shared"));
    }

    fn node_binding(identity: &'static str) -> RpcClient {
        use std::io::{BufRead as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = RpcClient::new(format!("http://{}", listener.local_addr().unwrap()));
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                while reader.read_line(&mut line).unwrap_or(0) > 2 {
                    line.clear();
                }
                let status = crate::backend::NodeStatus {
                    roles: abi::Roles::from_iter([(abi::role::IDENTITY, identity)]),
                    ..crate::session::tests::status(7)
                };
                let body = abi::encode(&status);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        client
    }

    #[tokio::test]
    async fn a_seated_role_frame_goes_where_its_own_status_read_binds_the_role() {
        let _serial = seat_serial();
        seat_key("bound", Arc::new(ed25519::PrivateKey::from_seed(7))).await;
        let client = node_binding("owner/identity");
        client.heard_roles(&abi::Roles::from_iter([(abi::role::IDENTITY, "identity")]));
        let frame = seated_role_frame(&client, "bound", abi::role::IDENTITY, vec![1])
            .await
            .unwrap();
        assert_eq!(
            frame.body.target, "owner/identity",
            "the stale binding was used"
        );
        lock_signer();
    }

    #[tokio::test]
    async fn each_network_signs_with_its_own_key_and_one_lock_locks_every_one() {
        let _serial = seat_serial();
        let public = |seed| noded_client::Signer::public_key(&ed25519::PrivateKey::from_seed(seed));
        let reader = noded_client::Signer::public_key(&*crate::contract::os().reader());
        seat_key("a", Arc::new(ed25519::PrivateKey::from_seed(5))).await;
        seat_key("b", Arc::new(ed25519::PrivateKey::from_seed(6))).await;
        assert_eq!(seated_key("a").await.unwrap(), public(5));
        assert_eq!(seated_key("b").await.unwrap(), public(6));
        assert!(seated_key("c").await.is_err(), "no key was seated for c");
        let queries = |network| noded_client::Signer::public_key(&*query_signer(network));
        assert_eq!((queries("b"), queries("c")), (public(6), reader));
        assert!(seated_sign(&public(5), b"ns", b"message").await.is_ok());
        hold_seat("a", 1);
        assert!(unseat("a", 1));
        assert!(!seated("a") && seated("b"), "leaving a keeps b's key");
        assert!(seated_sign(&public(5), b"ns", b"message").await.is_err());
        seat_key("a", Arc::new(ed25519::PrivateKey::from_seed(5))).await;
        assert!(lock_signer());
        assert!(!seated("a") && !seated("b"), "one Lock locks every network");
    }

    #[tokio::test]
    async fn a_lock_while_a_password_open_is_out_is_not_undone_when_it_lands() {
        let _serial = seat_serial();
        answer_open("p", Ok(None));
        assert_eq!(key_seat("p"), KeySeat::Password);
        let (land, landed) = futures::channel::oneshot::channel::<Opened>();
        let open = open_with("p", true, async move { (landed.await.unwrap(), ()) }).unwrap();
        assert_eq!(key_seat("p"), KeySeat::Opening);
        lock_signer();
        let key: Arc<dyn noded_client::Signer> = Arc::new(ed25519::PrivateKey::from_seed(10));
        let _ = land.send(Ok(Some(key)));
        open.await;
        assert_eq!(
            key_seat("p"),
            KeySeat::Locked,
            "a password open landed over a Lock"
        );
    }

    fn opening(network: &str) -> u64 {
        match &seats()[network].phase {
            Phase::Opening { ticket, .. } => *ticket,
            _ => panic!("{network} is not opening"),
        }
    }

    struct MarksWhenDropped(Arc<std::sync::atomic::AtomicBool>);

    impl Drop for MarksWhenDropped {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    fn never_answering() -> (
        Arc<std::sync::atomic::AtomicBool>,
        impl Future<Output = (Opened, ())> + 'static,
    ) {
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let marks = MarksWhenDropped(dropped.clone());
        let open = async move {
            let _marks = marks;
            std::future::pending::<(Opened, ())>().await
        };
        (dropped, open)
    }

    #[tokio::test]
    async fn an_open_the_seat_stops_waiting_on_is_dropped_though_it_never_answers() {
        let _serial = seat_serial();
        hold_seat("h", 1);
        let (first_dropped, first) = never_answering();
        let first = open_with("h", false, first).unwrap();
        let (second_dropped, second) = never_answering();
        let second = open_with("h", true, second).unwrap();
        assert_eq!(first.await, None, "an open Unlock replaced still ran");
        assert!(first_dropped.load(Ordering::Relaxed));
        lock_signer();
        assert_eq!(second.await, None, "an open a Lock ended still ran");
        assert!(second_dropped.load(Ordering::Relaxed));
        let (third_dropped, third) = never_answering();
        let third = open_with("h", true, third).unwrap();
        assert!(unseat("h", 1));
        assert_eq!(third.await, None, "an open its last session left still ran");
        assert!(third_dropped.load(Ordering::Relaxed));
    }

    #[test]
    fn a_locked_seat_opens_only_on_unlock_and_takes_only_its_newest_open() {
        let _serial = seat_serial();
        let key = || {
            let key: Arc<dyn noded_client::Signer> = Arc::new(ed25519::PrivateKey::from_seed(9));
            Ok(Some(key))
        };
        hold_seat("a", 1);
        assert!(open_key("a", "", false).is_some());
        let first = opening("a");
        assert!(
            open_key("a", "", false).is_none(),
            "a second open started beside the first"
        );
        assert!(!lock_signer(), "nothing was open to lock");
        settle("a", first, key());
        assert_eq!(
            key_seat("a"),
            KeySeat::Locked,
            "an open out across a lock seated its key"
        );
        assert!(
            open_key("a", "", false).is_none(),
            "a locked key reopened without Unlock"
        );
        assert!(open_key("a", "", true).is_some());
        let second = opening("a");
        assert!(
            open_key("a", "", true).is_some(),
            "Unlock did not replace an open still out"
        );
        let third = opening("a");
        settle("a", second, key());
        assert_eq!(
            key_seat("a"),
            KeySeat::Opening,
            "a replaced open seated its key"
        );
        settle("a", third, key());
        assert!(matches!(key_seat("a"), KeySeat::Open(_)));
        assert!(seated("a"));
    }

    #[tokio::test]
    async fn an_open_reads_its_networks_keys_once_and_hands_them_on() {
        let _serial = seat_serial();
        let keyring = "read-once";
        crate::contract::os()
            .make_device_key(keyring, "once", crate::contract::KeyKind::Ed25519)
            .await
            .expect("a key is made");
        let open = open_key("once", keyring, false).expect("an open starts");
        let handed = open.await.flatten().and_then(|keys| keys.classical);
        assert_eq!(
            crate::contract::testing::network_key_reads_for_test(keyring),
            1,
            "an open read its network's keys more than once"
        );
        assert_eq!(
            handed.map(|key| key.public_key()),
            key_of("once").map(|key| key.public_key()),
            "the open handed on another key than it seated"
        );
    }
}
