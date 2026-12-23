//! One network asked to wake this device, or no more: its route read, this device's address sealed to
//! the relay the route names and the whole enrollment to the sending node, and the row it keeps held
//! against what this device sealed last.
use abi::open::Open;
use ducktape_host::backend::{keyring_of, rpc_client, upgrade};
use ducktape_host::contract::os;
use ducktape_host::locale::{Both, Phrase, Tongue, phrase};
use noded_client::hex::{hex_decode, hex_encode};
use noded_client::identity;
use noded_client::wire::{Layer, Status, salt, sign};
use noded_client::{Asked, Client, Signer, words};
use notifications_contract as notifications;
use push_contract::{
    Enrollment, Holder, Op, Query, ROLE, Reads, Registration, Reply, Routed, Token,
};
use sha2::{Digest as _, Sha256};
use std::sync::Arc;
use wake::{Network, Sealing};

use crate::{Address, Device, Kept, Off, Reached};

const READER: &str = "notices on this device";
pub(crate) const NO_KEY: Both<&str> = Both::new(
    "this device keeps no key for that network",
    "이 기기에 그 네트워크의 키가 없습니다",
);
pub(crate) const KEY_MOVED: Both<&str> = Both::new(
    "another key is kept for that network now",
    "이제 그 네트워크에는 다른 키가 보관되어 있습니다",
);
const NO_NODE: Both<&str> = Both::new(
    "no listed node serves that network",
    "목록에 그 네트워크의 노드가 없습니다",
);
const UNREAD: Both<&str> = Both::new(
    "the push program answered something this app does not read",
    "푸시 프로그램이 이 앱이 읽지 못하는 답을 했습니다",
);

/// What one network should keep of this device: its enrollment, or none once it left the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Want {
    pub chain: String,
    pub account: u64,
    pub key: String,
    pub keyring: String,
    pub leaves: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Enrolled {
    On,
    /// The network wakes this device for nothing.
    Off(Off),
}

/// Why nothing settled.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failed {
    /// Refused: the same asking would be refused again.
    Stopped(Phrase),
    /// The network was not reached.
    Missed(Phrase),
    /// This device's own store or key said no, so the network was not asked.
    Device(Phrase),
}

impl Failed {
    /// The network said nothing yet, so the same look is due again.
    fn is_open(&self) -> bool {
        !matches!(self, Failed::Stopped(_))
    }
}

pub(crate) type Settled<T> = Result<T, Failed>;

fn unread() -> Failed {
    Failed::Stopped(UNREAD.into())
}

fn unkeyed(why: &str) -> Phrase {
    phrase(
        format!("this device's key for that network does not read: {why}"),
        format!("그 네트워크에 쓰는 이 기기의 키를 읽지 못했습니다: {why}"),
    )
}

fn unsealed(refused: &delivery::Refused) -> Phrase {
    phrase(
        format!("this device's address could not be sealed: {refused}"),
        format!("이 기기의 주소를 봉인하지 못했습니다: {refused}"),
    )
}

pub(crate) fn unreached(error: noded_client::Error) -> Failed {
    match error.refused_by_the_node() {
        true => Failed::Stopped(error.said()),
        false => Failed::Missed(error.said()),
    }
}

pub(crate) fn unasked(asked: Asked) -> Failed {
    match asked {
        Asked::Unsigned(refused) => Failed::Device(refused.0),
        Asked::Node(error) => unreached(error),
    }
}

/// The rows this device keeps, read and written through here alone: networks settle side by side, in
/// this tab and in others, and one item holds every row, so each changes it in its turn. A row is the
/// only place its seeds stand, so it is kept before a network hears of them, and let go once that
/// network gave back what it was told.
#[derive(Clone)]
pub(crate) struct Rows(Kept);

impl Rows {
    pub(crate) fn new(items: Kept) -> Self {
        Self(items)
    }

    async fn with<T, W>(&self, work: impl FnOnce(Kept) -> W + Send + 'static) -> Result<T, Phrase>
    where
        T: Send + 'static,
        W: Future<Output = Result<T, Phrase>> + 'static,
    {
        let items = self.0.clone();
        match rt::task::blocking_on(move || work(items)).await {
            Ok(done) => done,
            Err(lost) => Err(phrase(
                format!("what this device was asked to keep was lost: {lost}"),
                format!("이 기기에 보관하려던 정보가 유실됐습니다: {lost}"),
            )),
        }
    }

    pub(crate) async fn all(&self) -> Result<Vec<Network>, Phrase> {
        self.with(|items| async move { wake::enrolled(&*items).await })
            .await
    }

    pub(crate) async fn speak(&self, tongue: Tongue) -> Result<(), Phrase> {
        self.with(move |items| async move { wake::speaks(&*items, tongue).await })
            .await
    }

    async fn of(&self, chain: &str) -> Settled<Option<Network>> {
        let rows = self.all().await.map_err(Failed::Device)?;
        Ok(rows.into_iter().find(|row| row.chain == chain))
    }

    /// The row kept for `chain`: what `made` makes of the one that stands there now.
    pub(crate) async fn keep(
        &self,
        chain: &str,
        made: impl FnOnce(Option<Network>) -> Network + Send + 'static,
    ) -> Settled<Network> {
        let chain = chain.to_owned();
        let kept = self.with(|items| async move { wake::keep(&*items, &chain, made).await });
        kept.await.map_err(Failed::Device)
    }

    async fn forget(&self, chain: &str) -> Settled<()> {
        let chain = chain.to_owned();
        let left = self.with(|items| async move { wake::without(&*items, &chain).await });
        left.await.map_err(Failed::Device)
    }
}

/// Who this device is on the network the node at `url` serves; no account where it keeps no key.
pub(crate) async fn reach(url: String) -> Settled<Reached> {
    let os = os();
    let client = rpc_client(url);
    let status = client.status().await.map_err(unreached)?;
    let chain = ducktape_host::runtime::chain_of(&status);
    let keyring = keyring_of(status.network.clone(), status.time, status.genesis)
        .await
        .map_err(Failed::Missed)?;
    let nobody = Reached {
        chain,
        keyring: keyring.clone(),
        ..Reached::default()
    };
    let keys = upgrade::network_keys(&keyring)
        .await
        .map_err(Failed::Device)?;
    if keys.moved.is_none() && keys.classical.is_none() {
        return Ok(nobody);
    }
    let reader = os.reader();
    let network = &status.network;
    let moved = upgrade::moved_key(&client, network, keys.moved, &*reader)
        .await
        .map_err(Failed::Missed)?;
    let Some(key) = moved.or(keys.classical).map(|key| key.public_key()) else {
        return Ok(nobody);
    };
    let found = identity::account_of_key(&client, network, key.clone(), &*reader)
        .await
        .map_err(Failed::Missed)?;
    Ok(Reached {
        account: found.map(|(number, _)| number),
        key: hex_encode(&key),
        ..nobody
    })
}

/// The key this device keeps under `want`'s keyring, if it is still the one `want` names. It makes
/// none: a key only this device knows is on no account.
pub(crate) async fn signer(want: &Want) -> Settled<Arc<dyn Signer>> {
    let kept = os()
        .network_keys(&want.keyring)
        .await
        .map_err(|refused| Failed::Device(refused.sentence()))?;
    let mut keys = [kept.moved, kept.classical]
        .into_iter()
        .flatten()
        .peekable();
    if keys.peek().is_none() {
        return Err(Failed::Stopped(NO_KEY.into()));
    }
    keys.find(|key| hex_encode(&key.public_key()) == want.key)
        .ok_or_else(|| Failed::Stopped(KEY_MOVED.into()))
}

struct Asking<'a> {
    client: Client,
    status: Status,
    want: &'a Want,
    key: Vec<u8>,
}

impl Asking<'_> {
    fn network(&self) -> &str {
        &self.status.network
    }

    /// The program that fills `role` there; none where nothing does.
    async fn bound(&self, role: &str) -> Settled<Option<String>> {
        match self.client.bound(role).await {
            Ok(program) => Ok(Some(program)),
            Err(noded_client::Error::Refused(_)) => Ok(None),
            Err(error) => Err(unreached(error)),
        }
    }

    async fn ask(&self, query: Query) -> Settled<Reply> {
        let reader = os().reader();
        let network = self.network().as_bytes();
        let answer = self
            .client
            .role_query(
                Layer::Preconfirmed,
                &*reader,
                network,
                ROLE,
                abi::encode(&query),
            )
            .await
            .map_err(unasked)?;
        abi::decode(&answer).map_err(|_| unread())
    }

    async fn registration(&self) -> Settled<Option<Registration>> {
        let asked = Query::Registered {
            account: self.want.account,
            key: self.key.clone(),
        };
        match self.ask(asked).await? {
            Reply::Registered(None) => Ok(None),
            Reply::Registered(Some(row)) => row.read().map(Some).ok_or_else(unread),
            _ => Err(unread()),
        }
    }

    /// The network's route, and the network its sender signs from as the relay knows it.
    async fn route(&self) -> Settled<Option<(Routed, Vec<u8>)>> {
        let route = match self.ask(Query::Routed).await? {
            Reply::Routed(Some(route)) => route.read().ok_or_else(unread)?,
            Reply::Routed(None) => return Ok(None),
            _ => return Err(unread()),
        };
        match self.ask(Query::Outbound).await? {
            Reply::Authority(Some(sends)) => Ok(Some((route, sends.path.sending_network().into()))),
            Reply::Authority(None) => Ok(None),
            _ => Err(unread()),
        }
    }

    async fn submit(&self, program: &str, op: Vec<u8>) -> Settled<()> {
        let signer = signer(self.want).await?;
        let frame = sign(
            &*signer,
            self.network().as_bytes(),
            self.status.anchor(),
            Some(salt()),
            program,
            op,
        )
        .await
        .map_err(|refused| Failed::Device(refused.0))?;
        let receipt = self
            .client
            .preconfirm(frame.encode())
            .await
            .map_err(unreached)?;
        match receipt.outcome {
            abi::Outcome::Applied { .. } => Ok(()),
            abi::Outcome::Rejected(refusal) => {
                Err(Failed::Stopped(words::refused(&refusal.sentence)))
            }
        }
    }

    /// Takes this device's enrollment out, where the network keeps one.
    async fn unregister(&self) -> Settled<()> {
        let Some(program) = self.bound(ROLE).await? else {
            return Ok(());
        };
        match self.registration().await? {
            Some(_) => self.submit(&program, abi::encode(&Op::Unregister)).await,
            None => Ok(()),
        }
    }

    /// Takes back all `row` put on its network: the enrollment, and the key it read notices with.
    async fn take_back(&self, row: &Network) -> Settled<()> {
        let unregistered = self.unregister().await;
        if unregistered.as_ref().is_err_and(Failed::is_open) {
            return unregistered;
        }
        let (account, key) = (row.account, wake::reader_key(&row.reader));
        if self.reads_as(key.clone()).await? == Some(account)
            && let Some(program) = self.bound(abi::role::IDENTITY).await?
        {
            let op = abi::encode(&::identity::Op::RemoveKey { account, key });
            self.submit(&program, op).await?;
        }
        unregistered
    }

    async fn reads_as(&self, key: Vec<u8>) -> Settled<Option<u64>> {
        identity::reads_as(&self.client, self.network(), key, &*os().reader())
            .await
            .map_err(Failed::Missed)
    }

    /// The key notices are read with, on this device's account.
    async fn reads(&self, seed: &[u8; 32]) -> Settled<()> {
        let (account, key) = (self.want.account, wake::reader_key(seed));
        if self.reads_as(key.clone()).await? == Some(account) {
            return Ok(());
        }
        let program = self.client.bound(abi::role::IDENTITY).await;
        let op = abi::encode(&::identity::Op::AddReaderKey {
            account,
            scheme: abi::Scheme::Ed25519,
            key,
            label: Some(READER.into()),
        });
        self.submit(&program.map_err(unreached)?, op).await
    }

    /// Tells the network how far this device received its notices, where it does not know yet.
    async fn received(&self, through: u64) -> Settled<()> {
        let asked = notifications::Query::Received {
            account: self.want.account,
        };
        let reader = os().reader();
        let answer = self
            .client
            .role_query(
                Layer::Preconfirmed,
                &*reader,
                self.network().as_bytes(),
                notifications::ROLE,
                abi::encode(&asked),
            )
            .await
            .map_err(unasked)?;
        let known = match abi::decode(&answer) {
            Ok(notifications::Reply::Received(known)) => known,
            _ => return Err(unread()),
        };
        if through <= known.unwrap_or_default() {
            return Ok(());
        }
        let program = self
            .client
            .bound(notifications::ROLE)
            .await
            .map_err(unreached)?;
        let op = abi::encode(&notifications::Op::Received { through });
        self.submit(&program, op).await
    }
}

/// The row to enroll as on `network`: the one kept, brought to what this device is there now, or a new
/// one. The seeds stay while the account does, so its reader key is one however often this device enrolls.
fn row(want: &Want, network: &str, url: &str, kept: Option<Network>, generation: u64) -> Network {
    let same = kept.filter(|row| row.network == network && row.account == want.account);
    let (letters, reader, sealed) = match same {
        Some(row) => {
            let sealed = row.sealed.filter(|_| row.key == want.key);
            (row.letters, row.reader, sealed)
        }
        None => (rand::random(), rand::random(), None),
    };
    Network {
        chain: want.chain.clone(),
        network: network.to_owned(),
        url: url.to_owned(),
        account: want.account,
        key: want.key.clone(),
        keyring: want.keyring.clone(),
        generation,
        letters,
        reader,
        sealed,
    }
}

pub(crate) fn digest(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

/// Everything an enrollment was sealed for: any of it moving makes the row the network keeps useless.
pub(crate) fn made_for(route: &Routed, sending: &[u8], address: &Address, row: &Network) -> String {
    let of = (
        (address, &route.relay.key, sending),
        (&route.key, row.account, row.generation),
        (delivery::Pending::from_seed(row.letters).recipient(),),
    );
    digest(&abi::encode(&of))
}

pub(crate) fn stands(held: Option<&Registration>, row: &Network, made_for: &str) -> bool {
    let (Some(held), Some(sealed)) = (held, &row.sealed) else {
        return false;
    };
    sealed.made_for == made_for && sealed.digest == digest(&held.sealed)
}

fn fresh() -> delivery::Seeds {
    delivery::Seeds {
        ephemeral: rand::random(),
        file_key: rand::random(),
        nonce: rand::random(),
    }
}

fn sealed(
    asking: &Asking,
    program: &str,
    (route, sending): &(Routed, Vec<u8>),
    address: Address,
    row: &Network,
) -> Result<push_contract::Sealed<Open<Enrollment>>, delivery::Refused> {
    let token = Token {
        network: sending.clone(),
        address,
    };
    let enrollment = Enrollment::Device(push_contract::Enrolled {
        holder: Holder {
            network: asking.network().as_bytes().to_vec(),
            account: row.account,
            key: asking.key.clone(),
            generation: row.generation,
        },
        sender: route.key,
        letters: Reads::new(delivery::Pending::from_seed(row.letters).recipient()),
        token: token.seal(&route.relay.key, &fresh())?,
    });
    enrollment.seal(program, &fresh())
}

/// Brings one network's enrollment to `want`, over `node`, or the node the kept row names. The row is
/// kept before the network is asked for anything, so a push that comes before this answers is one the
/// device opens, and a look that fails halfway is taken up by the next with the same seeds.
pub(crate) async fn settle(
    device: &dyn Device,
    rows: &Rows,
    want: &Want,
    node: Option<String>,
    tongue: Tongue,
) -> Settled<Enrolled> {
    let kept = rows.of(&want.chain).await?;
    let url = node
        .or_else(|| kept.as_ref().map(|row| row.url.clone()))
        .ok_or_else(|| Failed::Stopped(NO_NODE.into()))?;
    let client = rpc_client(url.clone());
    let status = client.status().await.map_err(unreached)?;
    let asking = Asking {
        client,
        status,
        want,
        key: hex_decode(&want.key).map_err(|why| Failed::Stopped(unkeyed(&why)))?,
    };
    if want.leaves {
        let left = match &kept {
            Some(row) => asking.take_back(row).await,
            None => Ok(()),
        };
        if !left.as_ref().is_err_and(Failed::is_open) {
            rows.forget(&want.chain).await?;
        }
        return left.map(|()| Enrolled::Off(Off::NoAccount));
    }
    let Some(program) = asking.bound(ROLE).await? else {
        return Ok(Enrolled::Off(Off::NoPush));
    };
    let Some(route) = asking.route().await? else {
        return Ok(Enrolled::Off(Off::NoPush));
    };
    let Some(address) = device.address(route.0.relay.clone()).await else {
        asking.unregister().await?;
        return Ok(Enrolled::Off(Off::NoAddress));
    };
    let generation = identity::generation(
        &asking.client,
        asking.network(),
        &asking.key,
        &*os().reader(),
    )
    .await
    .map_err(Failed::Missed)?;
    let (wanted, network) = (want.clone(), asking.network().to_owned());
    let enrolling = move |kept| row(&wanted, &network, &url, kept, generation);
    let mut row = rows.keep(&want.chain, enrolling).await?;
    asking.reads(&row.reader).await?;
    let made_for = made_for(&route.0, &route.1, &address, &row);
    let held = asking.registration().await?;
    if !stands(held.as_ref(), &row, &made_for) {
        let sealed = sealed(&asking, &program, &route, address, &row)
            .map_err(|refused| Failed::Stopped(unsealed(&refused)))?;
        row.sealed = Some(Sealing {
            digest: digest(&sealed.bytes),
            made_for,
        });
        row = rows.keep(&want.chain, move |_| row).await?;
        let op = abi::encode(&Op::Enroll {
            sender: route.0.key,
            sealed,
        });
        asking.submit(&program, op).await?;
    }
    let items = device.items();
    for woken in wake::read_again(&*items, &row, tongue).await {
        device.show(woken);
    }
    let through = wake::received(&*items, &want.chain).await;
    if let Err(error) = asking.received(through).await {
        tracing::info!(target: "ducktape::push", chain = want.chain, ?error,
            "this device did not say how far it received its notices");
    }
    Ok(Enrolled::On)
}
