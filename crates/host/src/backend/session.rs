//! This device, signed in: each network's key as one state ([`KeySeat`]), held by the app's
//! [`KeySeats`] alone under its chain, and the frames an open key signs. Every write a view
//! submits is signed here — a view never sees a private key or a password.

use ducktape_locale::Phrase;
use futures::future::Either;
use noded_client::SignError;
use noded_client::hex::hex_encode;
use noded_client::identity::Missed;
use noded_client::wire::{Frame, Tip, salt, sign};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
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
    Failed(Unopened),
}

impl KeySeat {
    pub fn waits_for_the_node(&self) -> bool {
        matches!(self, Self::Failed(Unopened::Node(Missed::Unanswered(_))))
    }
}

/// Why a key asked to open did not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unopened {
    /// It asks the person for itself, and no window shows its network.
    Unasked,
    /// This device did not hand it over.
    Device(Phrase),
    /// The node did not say which of this device's keys the account holds.
    Node(Missed),
}

impl Unopened {
    pub fn said(&self) -> Phrase {
        match self {
            Self::Unasked => UNASKED,
            Self::Device(why) | Self::Node(Missed::Unanswered(why) | Missed::Otherwise(why)) => {
                why.clone()
            }
        }
    }
}

/// Whom this device's key store may ask as a network's key opens: the person, where a window shows the network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks {
    Person,
    Nobody,
}

impl From<Phrase> for Unopened {
    fn from(why: Phrase) -> Self {
        Self::Device(why)
    }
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
    Failed(Unopened),
}

impl Phase {
    fn shown(&self) -> KeySeat {
        match self {
            Phase::Closed => KeySeat::Closed,
            Phase::Opening { .. } => KeySeat::Opening,
            Phase::Open(key) => KeySeat::Open(hex_encode(&key.public_key())),
            Phase::Password => KeySeat::Password,
            Phase::Locked => KeySeat::Locked,
            Phase::Failed(why) => KeySeat::Failed(why.clone()),
        }
    }
}

#[derive(Default)]
struct Seat {
    phase: Phase,
    holders: BTreeSet<u64>,
    device: Vec<String>,
}

impl Seat {
    fn opens_by(&self, ticket: u64) -> bool {
        matches!(self.phase, Phase::Opening { ticket: out, .. } if out == ticket)
    }
}

/// One app's seats, each network's under its chain: made once with the app and handed to
/// whatever signs for it, so two apps (tests in one process) never share a key. An open key
/// stays seated for the app's run after its last session leaves, until Lock or until this
/// device leaves its network.
#[derive(Clone, Default)]
pub struct KeySeats(Arc<Held>);

/// The person's one answer every key of this device opens on, by the number of the opening that asked for it: none
/// until a key is first read or made, and none after a refusal; Lock takes it away until an Unlock is answered.
#[derive(Clone, Copy, Default)]
enum Answer {
    #[default]
    None,
    Locked,
    Stands(u64),
}

#[derive(Default)]
struct Held {
    seats: Mutex<BTreeMap<String, Seat>>,
    answer: Mutex<Answer>,
    opens: AtomicU64,
    moves: Mutex<Vec<async_channel::Sender<()>>>,
    refusals: Mutex<Vec<async_channel::Sender<RefusedReader>>>,
}

/// Who read a network, by its chain and the key that signed the read, and was refused by its node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefusedReader {
    pub chain: String,
    pub key: Vec<u8>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

const LOCKED: Phrase = crate::sentences::this_devices_key_is_locked;

const UNASKED: Phrase = crate::sentences::this_networks_key_asks_you;

fn locked_seat() -> SignError {
    SignError(LOCKED)
}

/// Why a seat signed nothing, as a view hears it: by its code, beside the sentence in English.
pub fn unsigned(refusal: SignError) -> Error {
    Error::new(refusal::SESSION_LOCKED, refusal.0.english().to_string())
}

impl KeySeats {
    /// The seat of the network whose chain is `chain`; `network` is its name, which the frames
    /// and queries it signs are bound to.
    pub fn of(&self, chain: &str, network: &str) -> NetworkSeat {
        NetworkSeat {
            seats: self.clone(),
            chain: chain.to_owned(),
            network: network.to_owned(),
        }
    }

    fn seats(&self) -> MutexGuard<'_, BTreeMap<String, Seat>> {
        lock(&self.0.seats)
    }

    pub fn seat_moves(&self) -> async_channel::Receiver<()> {
        let (sender, receiver) = async_channel::bounded(1);
        lock(&self.0.moves).push(sender);
        receiver
    }

    fn moved(&self) {
        lock(&self.0.moves).retain(|watcher| {
            !matches!(
                watcher.try_send(()),
                Err(async_channel::TrySendError::Closed(()))
            )
        });
    }

    /// Each reader a node refuses from now on, of whichever network.
    pub fn refusals(&self) -> async_channel::Receiver<RefusedReader> {
        let (sender, receiver) = async_channel::unbounded();
        lock(&self.0.refusals).push(sender);
        receiver
    }

    fn refused(&self, reader: &RefusedReader) {
        lock(&self.0.refusals).retain(|hears| hears.try_send(reader.clone()).is_ok());
    }

    fn ticket(&self) -> u64 {
        self.0.opens.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// The person's answer that stands: a key opened on it asks nobody.
    pub fn answer(&self) -> Option<u64> {
        match *lock(&self.0.answer) {
            Answer::Stands(ticket) => Some(ticket),
            Answer::None | Answer::Locked => None,
        }
    }

    /// Locks every network's key; whether one was open.
    pub fn lock_signer(&self) -> bool {
        let mut seats = self.seats();
        let held = seats.values_mut().fold(false, |held, seat| {
            let open = matches!(seat.phase, Phase::Open(_));
            seat.phase = Phase::Locked;
            held || open
        });
        *lock(&self.0.answer) = Answer::Locked;
        drop(seats);
        crate::contract::os().keys_locked();
        self.moved();
        held
    }

    fn seated_holding(&self, key: &[u8]) -> Result<Arc<dyn noded_client::Signer>, SignError> {
        self.seats()
            .values()
            .find_map(|seat| match &seat.phase {
                Phase::Open(open) if open.public_key() == key => Some(open.clone()),
                _ => None,
            })
            .ok_or_else(locked_seat)
    }

    /// `message` signed by the open key whose public half is `key`, whichever network seated it.
    pub async fn seated_sign(
        &self,
        key: &[u8],
        namespace: &[u8],
        message: &[u8],
    ) -> Result<Vec<u8>, SignError> {
        let signer = self.seated_holding(key)?;
        signer.sign(namespace, message).await
    }
}

/// One network's seat in its app's [`KeySeats`].
#[derive(Clone)]
pub struct NetworkSeat {
    seats: KeySeats,
    chain: String,
    network: String,
}

impl PartialEq for NetworkSeat {
    fn eq(&self, other: &Self) -> bool {
        let same_app = Arc::ptr_eq(&self.seats.0, &other.seats.0);
        same_app && self.chain == other.chain && self.network == other.network
    }
}

impl Eq for NetworkSeat {}

impl std::fmt::Debug for NetworkSeat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("NetworkSeat"))
            .field("chain", &self.chain)
            .field("network", &self.network)
            .finish()
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_SEATS: KeySeats = KeySeats::default();
}

/// This test thread's key seats: a test's app holds its own, apart from every other test's.
#[cfg(any(test, feature = "test-support"))]
pub fn test_seats() -> KeySeats {
    TEST_SEATS.with(KeySeats::clone)
}

/// This test thread's seat of the network `network` names (its name taken as its chain).
#[cfg(any(test, feature = "test-support"))]
pub fn test_seat(network: &str) -> NetworkSeat {
    test_seats().of(network, network)
}

pub type Opened = Result<Option<Arc<dyn noded_client::Signer>>, Unopened>;

impl NetworkSeat {
    pub fn network(&self) -> &str {
        &self.network
    }

    pub fn chain(&self) -> &str {
        &self.chain
    }

    pub fn seats(&self) -> &KeySeats {
        &self.seats
    }

    /// A client for a node of this network, whose read passes this seat's key signs, and whose refused readers
    /// `KeySeats::refusals` tells of, each with what it was to this device ([`NetworkSeat::stood_in`]).
    pub fn client(&self, base: impl Into<String>) -> RpcClient {
        let seat = self.clone();
        let reader = move |_: &str| seat.query_signer();
        let seat = self.clone();
        let refused = move |key: &[u8]| {
            seat.seats.refused(&RefusedReader {
                chain: seat.chain.clone(),
                key: key.to_vec(),
            });
            seat.stood_in(key)
        };
        super::rpc_client(base)
            .reading_as(Arc::new(reader))
            .telling_refusals(Arc::new(refused))
    }

    fn open(&self) -> Option<Arc<dyn noded_client::Signer>> {
        match &self.seats.seats().get(&self.chain)?.phase {
            Phase::Open(key) => Some(key.clone()),
            _ => None,
        }
    }

    pub fn key_seat(&self) -> KeySeat {
        (self.seats.seats().get(&self.chain)).map_or(KeySeat::Closed, |seat| seat.phase.shown())
    }

    pub fn seated(&self) -> bool {
        self.open().is_some()
    }

    /// The signer of the key `public` here, which signs while that key is the one open.
    pub fn signer_of(&self, scheme: abi::Scheme, public: Vec<u8>) -> Seated {
        Seated {
            seat: self.clone(),
            scheme,
            public,
        }
    }

    pub fn device_keys(&self) -> Vec<String> {
        (self.seats.seats().get(&self.chain)).map_or_else(Vec::new, |seat| seat.device.clone())
    }

    pub fn seat_device_keys(&self, keys: Vec<String>) {
        self.seats
            .seats()
            .entry(self.chain.clone())
            .or_default()
            .device = keys;
    }

    pub async fn seat_key(&self, key: Arc<dyn noded_client::Signer>) -> String {
        let pubkey = hex_encode(&key.public_key());
        self.seats
            .seats()
            .entry(self.chain.clone())
            .or_default()
            .phase = Phase::Open(key);
        self.seats.moved();
        pubkey
    }

    pub fn open_key(
        &self,
        client: RpcClient,
        keyring: &str,
        unlock: bool,
        asks: Asks,
    ) -> Option<impl Future<Output = Option<Option<crate::contract::NetworkKeys>>> + 'static> {
        let (keyring, seat) = (keyring.to_owned(), self.clone());
        self.opened_by(unlock, move |ticket| async move {
            let answered = |opened| {
                if asks == Asks::Person {
                    seat.answered(ticket, unlock, opened);
                }
            };
            let read = match asks {
                Asks::Person => super::upgrade::network_keys(&keyring).await.map(Some),
                Asks::Nobody => super::upgrade::network_keys_unasked(&keyring).await,
            };
            let keys = match read {
                Ok(Some(keys)) => keys,
                Ok(None) => return (Err(Unopened::Unasked), None),
                Err(sentence) => {
                    answered(false);
                    return (Err(sentence.into()), None);
                }
            };
            let held: Vec<_> = [&keys.classical, &keys.moved]
                .into_iter()
                .flatten()
                .map(|key| hex_encode(&key.public_key()))
                .collect();
            if !held.is_empty() {
                answered(true);
            }
            seat.seat_device_keys(held);
            let opened = super::upgrade::key_to_open(&client, &seat, &keyring, &keys).await;
            if matches!(opened, Ok(Some(_))) {
                answered(true);
            }
            (opened, Some(keys))
        })
    }

    pub fn open_with<T: 'static>(
        &self,
        unlock: bool,
        opener: impl Future<Output = (Opened, T)> + 'static,
    ) -> Option<impl Future<Output = Option<T>> + 'static> {
        self.opened_by(unlock, |_| opener)
    }

    fn answered(&self, ticket: u64, unlock: bool, opened: bool) {
        {
            let seats = self.seats.seats();
            if !(seats.get(&self.chain)).is_some_and(|seat| seat.opens_by(ticket)) {
                return;
            }
            let mut answer = lock(&self.seats.0.answer);
            *answer = match (*answer, opened) {
                (Answer::Locked, _) if !unlock => return,
                (Answer::Locked, false) | (Answer::Stands(_), true) => return,
                (_, true) => Answer::Stands(ticket),
                (_, false) => Answer::None,
            };
        }
        self.seats.moved();
    }

    fn opened_by<T: 'static, O: Future<Output = (Opened, T)> + 'static>(
        &self,
        unlock: bool,
        opener: impl FnOnce(u64) -> O,
    ) -> Option<impl Future<Output = Option<T>> + 'static> {
        let ticket = self.seats.ticket();
        let (open_runs_while_held, ended) = async_channel::bounded::<()>(1);
        {
            let mut seats = self.seats.seats();
            let seat = seats.entry(self.chain.clone()).or_default();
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
        self.seats.moved();
        let (seat, opener) = (self.clone(), opener(ticket));
        Some(async move {
            let opener = std::pin::pin!(opener);
            let ended = std::pin::pin!(async move { ended.recv().await.is_err() });
            match futures::future::select(opener, ended).await {
                Either::Left(((opened, said), _)) => {
                    seat.settle(ticket, opened);
                    Some(said)
                }
                Either::Right(_) => None,
            }
        })
    }

    fn settle(&self, ticket: u64, opened: Opened) {
        {
            let mut seats = self.seats.seats();
            let Some(seat) = seats.get_mut(&self.chain) else {
                return;
            };
            if !seat.opens_by(ticket) {
                return;
            }
            seat.phase = match opened {
                Ok(Some(key)) => Phase::Open(key),
                Ok(None) => Phase::Password,
                Err(why) => Phase::Failed(why),
            };
        }
        self.seats.moved();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn answer_open(&self, opened: Opened) {
        let ticket = {
            let mut seats = self.seats.seats();
            let seat = seats.entry(self.chain.clone()).or_default();
            match seat.phase {
                Phase::Opening { ticket, .. } => ticket,
                _ => {
                    let ticket = self.seats.ticket();
                    let (open_runs_while_held, _) = async_channel::bounded(1);
                    seat.phase = Phase::Opening {
                        ticket,
                        _open_runs_while_held: open_runs_while_held,
                    };
                    ticket
                }
            }
        };
        self.settle(ticket, opened);
    }

    pub fn hold_seat(&self, holder: u64) {
        (self.seats.seats().entry(self.chain.clone()).or_default())
            .holders
            .insert(holder);
    }

    pub fn unseat(&self, holder: u64) -> bool {
        let mut seats = self.seats.seats();
        let Some(seat) = seats.get_mut(&self.chain) else {
            return false;
        };
        if !seat.holders.remove(&holder) {
            return false;
        }
        let held_by_another = !seat.holders.is_empty();
        if held_by_another {
            return false;
        }
        let open_for_the_run = matches!(seat.phase, Phase::Open(_));
        if open_for_the_run {
            return false;
        }
        seats.remove(&self.chain);
        drop(seats);
        self.seats.moved();
        true
    }

    pub fn drop_key(&self) {
        let dropped = self.seats.seats().remove(&self.chain).is_some();
        if dropped {
            self.seats.moved();
        }
    }

    /// The signer for the key seated now; locked, none.
    pub fn seated_signer(&self) -> Result<Seated, SignError> {
        let key = self.open().ok_or_else(locked_seat)?;
        Ok(Seated {
            seat: self.clone(),
            scheme: key.scheme(),
            public: key.public_key(),
        })
    }

    pub async fn signer_once_seated(&self) -> Option<Seated> {
        let moves = self.seats.seat_moves();
        loop {
            if let Ok(signer) = self.seated_signer() {
                return Some(signer);
            }
            moves.recv().await.ok()?;
        }
    }

    pub fn seated_scheme(&self) -> Result<abi::Scheme, SignError> {
        Ok(self.open().ok_or_else(locked_seat)?.scheme())
    }

    /// `payload` for `target` in a frame the seated key signs, anchored at the node's tip.
    pub async fn seated_frame(
        &self,
        client: &RpcClient,
        target: &str,
        payload: Vec<u8>,
    ) -> Result<Frame, Error> {
        let key = self.open().ok_or_else(|| unsigned(locked_seat()))?;
        let anchor = anchor(client).await?;
        let frame = sign(
            &*key,
            self.network.as_bytes(),
            anchor,
            Some(salt()),
            target,
            payload,
        )
        .await;
        frame.map_err(unsigned)
    }

    /// The seated key's public half.
    pub async fn seated_key(&self) -> Result<Vec<u8>, SignError> {
        let key = self.open().ok_or_else(locked_seat)?;
        Ok(key.public_key())
    }

    /// Why what a node says of the reader `key` is no word of this device: the reader stood in for this seat's own key,
    /// as it does until that one opens. Where the seat was never asked for a key, the reader is all this device is there.
    fn stood_in(&self, key: &[u8]) -> Option<SignError> {
        let seats = self.seats.seats();
        let is_this_devices = match &seats.get(&self.chain)?.phase {
            Phase::Closed => true,
            Phase::Open(open) => open.public_key() == key,
            Phase::Opening { .. } | Phase::Password | Phase::Locked | Phase::Failed(_) => false,
        };
        (!is_this_devices).then(locked_seat)
    }

    /// What a query of this network is signed by: its seated key, else the device's reader.
    pub fn query_signer(&self) -> Arc<dyn noded_client::Signer> {
        self.open()
            .unwrap_or_else(|| crate::contract::os().reader())
    }
}

/// The seated key as the signer of a flow that waits between its
/// signatures (`noded_client::join`): made for the key seated when the flow
/// starts, it looks the seat up again at each signature, so a lock in the
/// meantime refuses the signature ([`LOCKED`]) where a copy would sign.
#[derive(Clone)]
pub struct Seated {
    seat: NetworkSeat,
    scheme: abi::Scheme,
    public: Vec<u8>,
}

impl Seated {
    fn open(&self) -> Option<Arc<dyn noded_client::Signer>> {
        (self.seat.open()).filter(|key| key.public_key() == self.public)
    }

    /// Whether its key is the one open now.
    pub fn is_open(&self) -> bool {
        self.open().is_some()
    }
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
        let key = self.open();
        Box::pin(async move {
            match key {
                Some(key) => key.sign(namespace, message).await,
                None => Err(locked_seat()),
            }
        })
    }
}

async fn anchor(client: &RpcClient) -> Result<Tip, Error> {
    let newest = client.status().await.map_err(refused)?.anchor();
    client.anchor_near(newest).await.map_err(refused)
}

/// A query `signer` signs: a network seat's `query_signer` for the network in hand, the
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
            noded_client::Asked::Unsigned(refusal) => unsigned(refusal),
            noded_client::Asked::Node(error) => refused(error),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonware_cryptography::{Signer as _, ed25519};

    fn seat(seats: &KeySeats, network: &str) -> NetworkSeat {
        seats.of(&format!("{network}-chain"), network)
    }

    #[tokio::test]
    async fn a_seated_signer_refuses_once_the_key_is_locked() {
        async fn sign(signer: &Seated) -> Result<Vec<u8>, SignError> {
            noded_client::Signer::sign(signer, b"ns", b"message").await
        }
        let seats = KeySeats::default();
        let a = seat(&seats, "a");
        a.seat_key(Arc::new(ed25519::PrivateKey::from_seed(3)))
            .await;
        let seated = a.seated_signer().unwrap();
        assert!(sign(&seated).await.is_ok());
        seats.lock_signer();
        assert_eq!(sign(&seated).await, Err(locked_seat()));
        a.seat_key(Arc::new(ed25519::PrivateKey::from_seed(4)))
            .await;
        assert_eq!(sign(&seated).await, Err(locked_seat()));
        seats.lock_signer();
        assert!(a.seated_signer().is_err());
    }

    #[test]
    fn whom_a_node_refuses_is_told_by_its_network_and_key() {
        let seats = KeySeats::default();
        let refusals = seats.refusals();
        let client = seat(&seats, "a").client("http://127.0.0.1:1");
        let said = |reason: &str| abi::Refusal::new(reason, "no");
        client.refused(&[1], said(abi::reason::PROTOCOL));
        client.refused(&[2], said(abi::reason::UNAUTHORIZED));
        let told = RefusedReader {
            chain: "a-chain".into(),
            key: vec![2],
        };
        assert_eq!(refusals.try_recv(), Ok(told));
        assert!(refusals.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_reader_that_stands_in_for_a_key_yet_to_open_is_refused_as_that_key_being_locked() {
        let seats = KeySeats::default();
        let a = seat(&seats, "a");
        let heard = |key: &[u8]| {
            let refusal = abi::Refusal::new(abi::reason::UNAUTHORIZED, "none of theirs");
            let refused = a.client("http://127.0.0.1:1").refused(key, refusal);
            super::super::refused(refused).code
        };
        let stand_in = a.query_signer().public_key();
        let said_of_it = abi::reason::UNAUTHORIZED;
        assert_eq!(heard(&stand_in), said_of_it, "it has no other key here");
        let _open = a.open_key(super::super::rpc_client(""), "", false, Asks::Person);
        assert_eq!(heard(&stand_in), refusal::SESSION_LOCKED, "opening");
        a.settle(opening(&a), Ok(None));
        assert_eq!(heard(&stand_in), refusal::SESSION_LOCKED, "at the password");
        let own: Arc<dyn noded_client::Signer> = Arc::new(ed25519::PrivateKey::from_seed(3));
        a.seat_key(own.clone()).await;
        assert_eq!(heard(&stand_in), refusal::SESSION_LOCKED, "a late refusal");
        assert_eq!(heard(&own.public_key()), said_of_it, "its own key");
        seats.lock_signer();
        assert_eq!(heard(&stand_in), refusal::SESSION_LOCKED, "locked");
    }

    #[tokio::test]
    async fn a_session_that_never_held_a_seat_leaves_it_seated() {
        let kept = seat(&KeySeats::default(), "kept");
        kept.seat_key(Arc::new(ed25519::PrivateKey::from_seed(9)))
            .await;
        assert!(
            !kept.unseat(3),
            "a session that never held the seat let it go"
        );
        assert!(kept.seated());
    }

    #[tokio::test]
    async fn an_open_key_stays_seated_after_the_last_session_leaves_until_lock() {
        let seats = KeySeats::default();
        let shared = seat(&seats, "shared");
        shared
            .seat_key(Arc::new(ed25519::PrivateKey::from_seed(8)))
            .await;
        shared.hold_seat(1);
        shared
            .seat_key(Arc::new(ed25519::PrivateKey::from_seed(8)))
            .await;
        shared.hold_seat(2);
        assert!(
            !shared.unseat(1),
            "one session leaving dropped the seat the other holds"
        );
        assert!(shared.seated());
        assert!(
            !shared.unseat(2),
            "the last session leaving dropped the open key"
        );
        assert!(shared.seated());
        let reread =
            (shared.open_key(super::super::rpc_client(""), "", false, Asks::Person)).is_some();
        assert!(!reread, "a session coming back read the store again");
        seats.lock_signer();
        assert!(!shared.seated(), "a Lock left the key seated");
    }

    #[tokio::test]
    async fn a_network_this_device_left_drops_its_key() {
        let left = seat(&KeySeats::default(), "left");
        left.seat_key(Arc::new(ed25519::PrivateKey::from_seed(13)))
            .await;
        left.drop_key();
        assert!(!left.seated(), "a network left kept its key seated");
        let reread =
            (left.open_key(super::super::rpc_client(""), "", false, Asks::Person)).is_some();
        assert!(reread, "a network joined again never read its key");
    }

    #[tokio::test]
    async fn two_networks_of_one_name_are_two_seats() {
        let seats = KeySeats::default();
        let first = seats.of("dachshund-1", "dachshund");
        let second = seats.of("dachshund-2", "dachshund");
        first
            .seat_key(Arc::new(ed25519::PrivateKey::from_seed(11)))
            .await;
        assert!(first.seated());
        assert!(
            !second.seated(),
            "a key opened for one chain was seated for another of its name"
        );
    }

    #[tokio::test]
    async fn one_apps_seats_are_not_anothers() {
        let (one, other) = (KeySeats::default(), KeySeats::default());
        seat(&one, "a")
            .seat_key(Arc::new(ed25519::PrivateKey::from_seed(12)))
            .await;
        assert!(
            !seat(&other, "a").seated(),
            "another app's seat held the key"
        );
        assert!(!other.lock_signer());
        assert!(
            seat(&one, "a").seated(),
            "another app's Lock locked this one"
        );
    }

    #[tokio::test]
    async fn each_network_signs_with_its_own_key_and_one_lock_locks_every_one() {
        let seats = KeySeats::default();
        let (a, b, c) = (seat(&seats, "a"), seat(&seats, "b"), seat(&seats, "c"));
        let public =
            |seed| noded_client::Signer::public_key(&ed25519::PrivateKey::from_seed(seed)).to_vec();
        let reader = noded_client::Signer::public_key(&*crate::contract::os().reader()).to_vec();
        a.seat_key(Arc::new(ed25519::PrivateKey::from_seed(5)))
            .await;
        b.seat_key(Arc::new(ed25519::PrivateKey::from_seed(6)))
            .await;
        assert_eq!(a.seated_key().await.unwrap(), public(5));
        assert_eq!(b.seated_key().await.unwrap(), public(6));
        assert!(c.seated_key().await.is_err(), "no key was seated for c");
        let queries =
            |seat: &NetworkSeat| noded_client::Signer::public_key(&*seat.query_signer()).to_vec();
        assert_eq!((queries(&b), queries(&c)), (public(6), reader));
        assert!(
            seats
                .seated_sign(&public(5), b"ns", b"message")
                .await
                .is_ok()
        );
        a.drop_key();
        assert!(!a.seated() && b.seated(), "leaving a keeps b's key");
        assert!(
            seats
                .seated_sign(&public(5), b"ns", b"message")
                .await
                .is_err()
        );
        a.seat_key(Arc::new(ed25519::PrivateKey::from_seed(5)))
            .await;
        assert!(seats.lock_signer());
        assert!(!a.seated() && !b.seated(), "one Lock locks every network");
    }

    #[tokio::test]
    async fn a_lock_while_a_password_open_is_out_is_not_undone_when_it_lands() {
        let seats = KeySeats::default();
        let p = seat(&seats, "p");
        p.answer_open(Ok(None));
        assert_eq!(p.key_seat(), KeySeat::Password);
        let (land, landed) = futures::channel::oneshot::channel::<Opened>();
        let open = p
            .open_with(true, async move { (landed.await.unwrap(), ()) })
            .unwrap();
        assert_eq!(p.key_seat(), KeySeat::Opening);
        seats.lock_signer();
        let key: Arc<dyn noded_client::Signer> = Arc::new(ed25519::PrivateKey::from_seed(10));
        let _ = land.send(Ok(Some(key)));
        open.await;
        assert_eq!(
            p.key_seat(),
            KeySeat::Locked,
            "a password open landed over a Lock"
        );
    }

    fn opening(seat: &NetworkSeat) -> u64 {
        match &seat.seats.seats()[&seat.chain].phase {
            Phase::Opening { ticket, .. } => *ticket,
            _ => panic!("{} is not opening", seat.network),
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
        let seats = KeySeats::default();
        let h = seat(&seats, "h");
        h.hold_seat(1);
        let (first_dropped, first) = never_answering();
        let first = h.open_with(false, first).unwrap();
        let (second_dropped, second) = never_answering();
        let second = h.open_with(true, second).unwrap();
        assert_eq!(first.await, None, "an open Unlock replaced still ran");
        assert!(first_dropped.load(Ordering::Relaxed));
        seats.lock_signer();
        assert_eq!(second.await, None, "an open a Lock ended still ran");
        assert!(second_dropped.load(Ordering::Relaxed));
        let (third_dropped, third) = never_answering();
        let third = h.open_with(true, third).unwrap();
        assert!(h.unseat(1));
        assert_eq!(third.await, None, "an open its last session left still ran");
        assert!(third_dropped.load(Ordering::Relaxed));
    }

    #[test]
    fn a_locked_seat_opens_only_on_unlock_and_takes_only_its_newest_open() {
        let seats = KeySeats::default();
        let a = seat(&seats, "a");
        let key = || {
            let key: Arc<dyn noded_client::Signer> = Arc::new(ed25519::PrivateKey::from_seed(9));
            Ok(Some(key))
        };
        let open = |unlock| {
            a.open_key(super::super::rpc_client(""), "", unlock, Asks::Person)
                .is_some()
        };
        a.hold_seat(1);
        assert!(open(false));
        let first = opening(&a);
        assert!(!open(false), "a second open started beside the first");
        assert!(!seats.lock_signer(), "nothing was open to lock");
        a.settle(first, key());
        assert_eq!(
            a.key_seat(),
            KeySeat::Locked,
            "an open out across a lock seated its key"
        );
        assert!(!open(false), "a locked key reopened without Unlock");
        assert!(open(true));
        let second = opening(&a);
        assert!(open(true), "Unlock did not replace an open still out");
        let third = opening(&a);
        a.settle(second, key());
        assert_eq!(
            a.key_seat(),
            KeySeat::Opening,
            "a replaced open seated its key"
        );
        a.settle(third, key());
        assert!(matches!(a.key_seat(), KeySeat::Open(_)));
        assert!(a.seated());
    }

    #[tokio::test]
    async fn a_lock_tells_the_os_the_keys_are_locked_even_with_none_open() {
        let seats = KeySeats::default();
        let told = crate::contract::testing::keys_locked_for_test();
        assert!(!seats.lock_signer(), "nothing was open to lock");
        assert_eq!(
            crate::contract::testing::keys_locked_for_test(),
            told + 1,
            "a Lock left the OS's answer to the person standing"
        );
    }

    #[tokio::test]
    async fn a_device_new_to_a_network_makes_and_seats_an_mldsa_key_alone() {
        use crate::contract::KeyKind;
        use crate::contract::testing::held_key_for_test;
        use noded_client::Signer as _;
        let seats = KeySeats::default();
        let fresh = seat(&seats, "fresh");
        let keyring = "never-met";
        let open = (fresh.open_key(super::super::rpc_client(""), keyring, false, Asks::Person))
            .expect("an open starts");
        open.await;
        assert_eq!(fresh.seated_scheme().ok(), Some(abi::Scheme::MlDsa65));
        assert!(held_key_for_test(keyring, KeyKind::MlDsa65));
        assert!(
            !held_key_for_test(keyring, KeyKind::Ed25519),
            "a new device made a classical key"
        );
        let made = fresh.seated_signer().expect("a key is seated").public_key();
        let unreachable = super::super::rpc_client("http://127.0.0.1:41");
        let again = seat(&KeySeats::default(), "fresh");
        let open =
            (again.open_key(unreachable, keyring, false, Asks::Person)).expect("an open starts");
        open.await;
        assert_eq!(
            again.seated_signer().map(|key| key.public_key()).ok(),
            Some(made),
            "a kept key waited on a node"
        );
    }

    #[tokio::test]
    async fn an_open_reads_its_networks_keys_once_and_hands_them_on() {
        let seats = KeySeats::default();
        let once = seat(&seats, "once");
        let keyring = "read-once";
        crate::contract::testing::keep_classical_key_for_test(keyring);
        let open = (once.open_key(super::super::rpc_client(""), keyring, false, Asks::Person))
            .expect("an open starts");
        let handed = open.await.flatten().and_then(|keys| keys.classical);
        assert_eq!(
            crate::contract::testing::network_key_reads_for_test(keyring),
            1,
            "an open read its network's keys more than once"
        );
        assert_eq!(
            handed.map(|key| key.public_key()),
            once.open().map(|key| key.public_key()),
            "the open handed on another key than it seated"
        );
    }

    async fn read(seat: &NetworkSeat, unlock: bool, asks: Asks) -> KeySeat {
        let client = super::super::rpc_client("");
        let open = (seat.open_key(client, seat.chain(), unlock, asks)).expect("an open starts");
        open.await;
        seat.key_seat()
    }

    #[tokio::test]
    async fn an_answer_stands_from_the_read_the_person_let_through_until_one_they_refuse() {
        use crate::contract::testing::{keys_asked_for_test, refuse_keys_for_test};
        let seats = KeySeats::default();
        let [shown, behind, late] = ["shown", "behind", "late"].map(|net| seats.of(net, net));
        assert_eq!(seats.answer(), None);
        assert!(matches!(
            read(&shown, false, Asks::Person).await,
            KeySeat::Open(_)
        ));
        let stands = seats.answer();
        assert!(stands.is_some(), "the person's answer did not stand");
        assert!(matches!(
            read(&behind, false, Asks::Nobody).await,
            KeySeat::Open(_)
        ));
        assert_eq!(seats.answer(), stands, "a read that asked nobody answered");
        assert_eq!(keys_asked_for_test(), ["shown"]);
        refuse_keys_for_test(true);
        assert!(matches!(
            read(&late, false, Asks::Person).await,
            KeySeat::Failed(Unopened::Device(_))
        ));
        assert_eq!(seats.answer(), None, "an answer stood past a refusal");
    }

    #[tokio::test]
    async fn a_lock_ends_the_answer_until_an_unlock_is_answered() {
        use crate::contract::testing::refuse_keys_for_test;
        let seats = KeySeats::default();
        let [locked, joined] = ["locked", "joined"].map(|net| seats.of(net, net));
        read(&locked, false, Asks::Person).await;
        seats.lock_signer();
        assert_eq!(seats.answer(), None, "an answer stood past Lock");
        read(&joined, false, Asks::Person).await;
        assert!(joined.seated());
        assert_eq!(
            seats.answer(),
            None,
            "a network joined after Lock would unlock the others"
        );
        refuse_keys_for_test(true);
        read(&locked, true, Asks::Person).await;
        assert_eq!(seats.answer(), None, "a refused Unlock answered");
        refuse_keys_for_test(false);
        read(&locked, true, Asks::Person).await;
        assert!(seats.answer().is_some(), "Unlock left the others locked");
    }

    #[tokio::test]
    async fn a_lock_pressed_while_an_unlock_is_out_ends_its_answer() {
        let seats = KeySeats::default();
        let seat = seats.of("home", "home");
        let out = seat.open_key(super::super::rpc_client(""), "home", true, Asks::Person);
        seats.lock_signer();
        out.expect("an open starts").await;
        assert_eq!(seats.answer(), None);
        assert_eq!(seat.key_seat(), KeySeat::Locked);
    }

    #[tokio::test]
    async fn a_key_that_asks_for_itself_stays_shut_while_nobody_may_be_asked() {
        use crate::contract::testing::{each_key_asks_for_test, keys_asked_for_test};
        let seat = KeySeats::default().of("home", "home");
        each_key_asks_for_test(true);
        assert_eq!(
            read(&seat, false, Asks::Nobody).await,
            KeySeat::Failed(Unopened::Unasked)
        );
        assert!(keys_asked_for_test().is_empty(), "it asked the person");
        assert!(matches!(
            read(&seat, false, Asks::Person).await,
            KeySeat::Open(_)
        ));
    }
}
