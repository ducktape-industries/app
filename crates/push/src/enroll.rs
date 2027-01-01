//! One network asked to wake this device, or no more: its route read, this device's address sealed to
//! the relay the route names and the whole enrollment to the sending node, and the row it keeps held
//! against what this device sealed last. The cards it moves here follow in the same look (`cards`).
use abi::open::{Later, Open};
use ducktape_host::backend::{keyring_of, rpc_client, upgrade};
use ducktape_host::contract::os;
use ducktape_host::locale::{Phrase, Tongue};
use ducktape_host::render::Worn;
use noded_client::hex::{hex_decode, hex_encode};
use noded_client::identity;
use noded_client::wire::{Layer, Status, salt, sign};
use noded_client::{Asked, Client, Signer, words};
use notifications_role as notifications;
use push_role::{Enrollment, Holder, Op, Query, ROLE, Reads, Registration, Reply, Routed, Token};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::sync::Arc;
use wake::{Network, Own, Sealing, Talk};

use crate::{Address, Device, Here, Kept, Off, Reached, cards};

const READER: &str = "notices on this device";
/// A notice gets the same resolution as a face (`Message.swift`), not the full logo.
const LOGO_SIDE: u32 = 180;
/// `Letter::open` reads one that names this device's key by its digest, which leaves a notice's words the room.
const BY_DIGEST: Later<bool> = Later(true);
pub(crate) const NO_KEY: Phrase = crate::sentences::this_device_keeps_no_key;
pub(crate) const KEY_MOVED: Phrase = crate::sentences::another_key_is_kept_for;
pub(crate) const UNKNOWN: Phrase = crate::sentences::this_device_no_longer_knows;
pub(crate) const ELSEWHERE: Phrase = crate::sentences::another_network_answers_at_that;
pub(crate) const UNOPENED: Phrase = crate::sentences::this_devices_key_for_that;
const NO_NODE: Phrase = crate::sentences::no_listed_node_serves_that;
const UNREAD: Phrase = crate::sentences::push_program_answered_something_this;

/// What one network should keep of this device: its enrollment, or none once it left the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Want {
    pub chain: String,
    pub account: u64,
    pub key: String,
    pub keyring: String,
    pub leaves: bool,
}

impl Want {
    pub(crate) fn of(row: &Network) -> Want {
        Want {
            chain: row.chain.clone(),
            account: row.account,
            key: row.key.clone(),
            keyring: row.keyring.clone(),
            leaves: false,
        }
    }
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

    pub(crate) fn said(self) -> Phrase {
        match self {
            Failed::Stopped(said) | Failed::Missed(said) | Failed::Device(said) => said,
        }
    }
}

pub(crate) type Settled<T> = Result<T, Failed>;

pub(crate) fn unread() -> Failed {
    Failed::Stopped(UNREAD)
}

fn unkeyed(why: &str) -> Phrase {
    phrase!(this_devices_key_for_that_network, why)
}

pub(crate) fn unsealed(refused: &delivery::Refused) -> Phrase {
    phrase!(this_devices_address_could_not, refused)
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
            Err(lost) => Err(phrase!(what_this_device_was_asked, lost)),
        }
    }

    pub(crate) async fn all(&self) -> Result<Vec<Network>, Phrase> {
        self.with(|items| async move { wake::enrolled(&*items).await })
            .await
    }

    /// What was lent here to an account this device is no longer, by `here`, opens nothing any more.
    pub(crate) async fn take_back(&self, here: Here) -> Result<(), Phrase> {
        let gone = move |chain: &str, account| here.is_no_longer(chain, account);
        self.with(move |items| async move { wake::take_back(&*items, gone).await })
            .await
    }

    pub(crate) async fn speak(
        &self,
        tongue: Tongue,
        names: BTreeMap<String, String>,
        drawn_in: Option<Own>,
    ) -> Result<(), Phrase> {
        self.with(move |items| async move {
            wake::speaks(&*items, tongue).await?;
            wake::calls(&*items, &names).await?;
            match drawn_in {
                Some(highlight) => wake::draws_in(&*items, highlight).await,
                None => Ok(()),
            }
        })
        .await
    }

    /// What each network wears in the app, by its chain, for its notices: none of one that wears nothing there.
    pub(crate) async fn wear(
        &self,
        worn: BTreeMap<String, Worn>,
        before: BTreeMap<String, Worn>,
    ) -> Result<BTreeMap<String, Worn>, Phrase> {
        self.with(move |items| async move {
            let logos = worn.iter().filter_map(|(chain, mark)| {
                let logo = match mark {
                    Worn::Nothing => return None,
                    Worn::Unread => None,
                    Worn::Picture(_) if before.get(chain) == Some(mark) => None,
                    Worn::Picture(logo) => Some(logo.squared(LOGO_SIDE).unwrap_or_default()),
                };
                Some((chain.clone(), logo))
            });
            wake::wears(&*items, &logos.collect()).await?;
            Ok(worn)
        })
        .await
    }

    /// What each network here has unread, as `unread` says it: none for one it knows nothing of yet.
    pub(crate) async fn stand(
        &self,
        unread: impl Fn(&str) -> Option<(u64, Vec<Talk>)> + Send + 'static,
    ) -> Result<(), Phrase> {
        self.with(move |items| async move {
            for network in wake::enrolled(&*items).await? {
                if let Some((through, talks)) = unread(&network.chain) {
                    wake::stand(&*items, &network, through, talks).await?;
                }
            }
            Ok(())
        })
        .await
    }

    pub(crate) async fn of(&self, chain: &str) -> Settled<Option<Network>> {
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
    let keys = upgrade::network_keys_unasked(&keyring)
        .await
        .map_err(Failed::Device)?
        .ok_or(Failed::Missed(UNOPENED))?;
    if keys.moved.is_none() && keys.classical.is_none() {
        return Ok(nobody);
    }
    let reader = os.reader();
    let network = &status.network;
    let moved = upgrade::moved_key(&client, network, keys.moved, &*reader)
        .await
        .map_err(|missed| Failed::Missed(missed.into()))?;
    let Some(key) = moved.or(keys.classical).map(|key| key.public_key()) else {
        return Ok(nobody);
    };
    let account = identity::number_of_key(&client, network, key.clone(), &*reader)
        .await
        .map_err(|missed| Failed::Missed(missed.into()))?;
    Ok(Reached {
        account,
        key: hex_encode(&key),
        ..nobody
    })
}

/// The key this device keeps under `want`'s keyring, if it is still the one `want` names. It makes
/// none: a key only this device knows is on no account.
pub(crate) async fn signer(want: &Want) -> Settled<Arc<dyn Signer>> {
    let kept = upgrade::network_keys_unasked(&want.keyring)
        .await
        .map_err(Failed::Device)?
        .ok_or(Failed::Missed(UNOPENED))?;
    let mut keys = [kept.moved, kept.classical]
        .into_iter()
        .flatten()
        .peekable();
    if keys.peek().is_none() {
        return Err(Failed::Stopped(NO_KEY));
    }
    keys.find(|key| hex_encode(&key.public_key()) == want.key)
        .ok_or(Failed::Stopped(KEY_MOVED))
}

pub(crate) type Route = (Routed, Vec<u8>);

pub(crate) struct Asking<'a> {
    pub(crate) client: Client,
    status: Status,
    pub(crate) want: &'a Want,
    pub(crate) key: Vec<u8>,
    pub(crate) reader: Arc<dyn Signer>,
}

impl<'a> Asking<'a> {
    pub(crate) async fn at(url: String, want: &'a Want) -> Settled<Self> {
        let client = rpc_client(url);
        let status = client.status().await.map_err(unreached)?;
        if ducktape_host::runtime::chain_of(&status) != want.chain {
            return Err(Failed::Stopped(ELSEWHERE));
        }
        let key = hex_decode(&want.key).map_err(|why| Failed::Stopped(unkeyed(&why)))?;
        let reader = match signer(want).await {
            Err(Failed::Stopped(_)) => os().reader(),
            kept => kept?,
        };
        Ok(Asking {
            client,
            status,
            want,
            key,
            reader,
        })
    }

    pub(crate) fn network(&self) -> &str {
        &self.status.network
    }

    pub(crate) fn holder(&self, row: &Network) -> Holder {
        Holder {
            network: self.network().as_bytes().to_vec(),
            account: row.account,
            key: self.key.clone(),
            generation: row.generation,
        }
    }

    /// The program that fills `role` there; none where nothing does.
    async fn bound(&self, role: &str) -> Settled<Option<String>> {
        match self.client.bound(role).await {
            Ok(program) => Ok(Some(program)),
            Err(noded_client::Error::Refused(_)) => Ok(None),
            Err(error) => Err(unreached(error)),
        }
    }

    pub(crate) async fn ask(&self, query: Query) -> Settled<Reply> {
        let network = self.network().as_bytes();
        let answer = self
            .client
            .role_query(
                Layer::Preconfirmed,
                &*self.reader,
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

    async fn route(&self) -> Settled<Option<Route>> {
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

    pub(crate) async fn way(&self) -> Settled<Option<(String, Route)>> {
        let Some(program) = self.bound(ROLE).await? else {
            return Ok(None);
        };
        let route = self.route().await?;
        Ok(route.map(|route| (program, route)))
    }

    async fn address(&self, device: &dyn Device, route: &Route) -> Settled<Option<Address>> {
        let address = device.address(route.0.relay.clone()).await;
        if address.is_none() {
            self.unregister().await?;
        }
        Ok(address)
    }

    pub(crate) async fn submit(&self, program: &str, op: Vec<u8>) -> Settled<()> {
        let signer = signer(self.want).await?;
        let newest = self.status.anchor();
        let anchor = self.client.anchor_near(newest).await.map_err(unreached)?;
        let frame = sign(
            &*signer,
            self.network().as_bytes(),
            anchor,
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
        identity::reads_as(&self.client, self.network(), key, &*self.reader)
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
        let answer = self
            .client
            .role_query(
                Layer::Preconfirmed,
                &*self.reader,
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
        BY_DIGEST,
    );
    digest(&abi::encode(&of))
}

pub(crate) fn stands(held: Option<&Registration>, row: &Network, made_for: &str) -> bool {
    let (Some(held), Some(sealed)) = (held, &row.sealed) else {
        return false;
    };
    sealed.made_for == made_for && sealed.digest == digest(&held.sealed)
}

pub(crate) fn fresh() -> delivery::Seeds {
    delivery::Seeds {
        ephemeral: rand::random(),
        file_key: rand::random(),
        nonce: rand::random(),
    }
}

fn sealed(
    asking: &Asking,
    program: &str,
    (route, sending): &Route,
    address: Address,
    row: &Network,
) -> Result<push_role::Sealed<Open<Enrollment>>, delivery::Refused> {
    let token = Token {
        network: sending.clone(),
        address,
    };
    let enrollment = Enrollment::Device(push_role::Enrolled {
        holder: asking.holder(row),
        sender: route.key,
        letters: Reads::new(delivery::Pending::from_seed(row.letters).recipient()),
        token: token.seal(&route.relay.key, &fresh())?,
        by_digest: BY_DIGEST,
    });
    enrollment.seal(program, &fresh())
}

pub(crate) async fn send(row: &Network, program: &str, op: Vec<u8>) -> Settled<()> {
    let want = Want::of(row);
    Asking::at(row.url.clone(), &want)
        .await?
        .submit(program, op)
        .await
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
    if want.leaves
        && let Some(cards) = device.cards()
    {
        cards::clear(cards, &want.chain);
    }
    let kept = rows.of(&want.chain).await?;
    let url = node
        .or_else(|| kept.as_ref().map(|row| row.url.clone()))
        .ok_or(Failed::Stopped(NO_NODE))?;
    let asking = Asking::at(url.clone(), want).await?;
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
    let way = asking.way().await?;
    let reached = match &way {
        Some(way) => match asking.address(device, &way.1).await? {
            Some(address) => Ok((way, address)),
            None => Err(Off::NoAddress),
        },
        None => Err(Off::NoPush),
    };
    if let (Err(off), false) = (&reached, device.reads_unwoken()) {
        return Ok(Enrolled::Off(off.clone()));
    }
    let generation = identity::generation(
        &asking.client,
        asking.network(),
        &asking.key,
        &*asking.reader,
    )
    .await
    .map_err(Failed::Missed)?;
    let (wanted, network) = (want.clone(), asking.network().to_owned());
    let enrolling = move |kept| row(&wanted, &network, &url, kept, generation);
    let row = rows.keep(&want.chain, enrolling).await?;
    asking.reads(&row.reader).await?;
    let enrolled = match reached {
        Ok((way, address)) => {
            enroll(&asking, device, rows, way, address, row.clone(), tongue).await?;
            Enrolled::On
        }
        Err(off) => Enrolled::Off(off),
    };
    if let Some(cards) = device.cards()
        && let Err(error) = cards::settle(cards, &asking, &row, way.as_ref()).await
    {
        tracing::info!(target: "ducktape::push", chain = want.chain, ?error,
            "this device's cards are not settled");
    }
    Ok(enrolled)
}

async fn enroll(
    asking: &Asking<'_>,
    device: &dyn Device,
    rows: &Rows,
    (program, route): &(String, Route),
    address: Address,
    mut row: Network,
    tongue: Tongue,
) -> Settled<()> {
    let chain = asking.want.chain.as_str();
    let made_for = made_for(&route.0, &route.1, &address, &row);
    let held = asking.registration().await?;
    if !stands(held.as_ref(), &row, &made_for) {
        let sealed = sealed(asking, program, route, address, &row)
            .map_err(|refused| Failed::Stopped(unsealed(&refused)))?;
        row.sealed = Some(Sealing {
            digest: digest(&sealed.bytes),
            made_for,
        });
        row = rows.keep(chain, move |_| row).await?;
        let op = abi::encode(&Op::Enroll {
            sender: route.0.key,
            sealed,
        });
        asking.submit(program, op).await?;
    }
    let Rows(items) = rows;
    for woken in wake::read_again(&**items, &row, tongue).await {
        device.show(woken);
    }
    let through = wake::received(&**items, chain).await;
    if let Err(error) = asking.received(through).await {
        tracing::info!(target: "ducktape::push", chain, ?error,
            "this device did not say how far it received its notices");
    }
    Ok(())
}
