//! A ducktape client's side of a node: the `/v1` surface `noded` serves
//! ([`wire`], [`Client`]), and the flows onto an account every client runs
//! the same way: the identity program's asks ([`identity`]), a new device
//! joining from one already on the account over the network itself
//! ([`join`]), and the rule that binds a network's keys on this device to
//! one chain ([`keyring`]). The desktop app and the phone both link it.
//!
//! Of core it links the crates that say what a client, a node and a
//! joining device all speak (`abi`, `node-wire`, `live-wire`, `device-code`)
//! and holds no key. What signs is a [`Signer`]: a key core's own crates
//! hold (`keyscheme::Signer`, feature `keyscheme`) or the phone's, which
//! never leaves the phone's key store. The sentences the flows answer are
//! product copy both apps show.

#[macro_use(phrase)]
extern crate ducktape_locale as _;

pub mod capabilities;
pub mod endpoint;
pub mod form;
pub mod fs;
pub mod hex;
pub mod identity;
pub mod ids;
pub mod join;
pub mod keyring;
mod known;
#[cfg(feature = "known-by")]
pub mod known_by;
pub mod landing;
mod listing;
mod net;
pub mod programs;
mod session;
mod tells;
mod unpacked;
#[cfg(not(target_family = "wasm"))]
pub mod ways;
pub mod wire;
pub mod words;

pub use listing::Listing;
#[cfg(not(target_family = "wasm"))]
pub use net::{Settled, Socket, is_offline};
pub use session::LaneSaid;

use abi::{BlobId, Refusal};
use borsh::{BorshDeserialize, BorshSerialize};
use bytes::Bytes;
use ducktape_locale::{Phrase, phrase};
use futures::{Stream, StreamExt as _};
use std::time::Duration;

use wire::{
    Ask, BlockAsk, Blocks, Change, FactsAsk, FactsPage, Finalized, Frame, Head, Layer, Located,
    Network, Page, PartPut, Preconfirm, Pushed, Query, Receipt, Status, Submit, Submitted, Tip,
    TxAsk, TxFind, TxFound, TxPage, TxRange, TxRef, Watch, route,
};

/// What signs a frame or a consent: one key of one scheme, wherever it is
/// kept. `sign` answers its signature over commonware's
/// `union_unique(namespace, message)`, which is what the node checks a
/// frame's proof and identity a consent against, or why it could not sign
/// (the key is locked, the key store refused). `scheme` and `public_key`
/// cannot fail: a signer is made for one key, known when it is made, so a
/// frame never names one key and carries another's proof.
pub trait Signer: Send + Sync {
    fn scheme(&self) -> abi::Scheme;
    fn public_key(&self) -> Vec<u8>;
    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, std::result::Result<Vec<u8>, SignError>>;
}

/// Why a [`Signer`] did not sign, in words for the person: it is no `Display`, whose text would be
/// one language's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignError(pub Phrase);

/// A core signer, whose key is in memory, so it never refuses. Feature `keyscheme`: core's crate
/// links commonware-cryptography, and so aws-lc-rs, so a client whose key is another (the phone's)
/// leaves it off.
#[cfg(feature = "keyscheme")]
impl<S: keyscheme::Signer> Signer for S {
    fn scheme(&self) -> abi::Scheme {
        keyscheme::Signer::scheme(self).scheme()
    }

    fn public_key(&self) -> Vec<u8> {
        keyscheme::Signer::public_key(self)
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, std::result::Result<Vec<u8>, SignError>> {
        let proof = keyscheme::Signer::sign(self, namespace, message);
        Box::pin(std::future::ready(Ok(proof)))
    }
}

/// A blob read's connect deadline: a node that has not taken the
/// connection (TCP and TLS) in 10 s is not reached; the handshake takes
/// well under a second even on a weak phone link.
const READ_CONNECT: Duration = Duration::from_secs(10);

/// A blob read's idle deadline: 30 s with no byte at all ends it, as the
/// live link's own idle does (`backend::live`); it starts again on every
/// byte, so a slow blob that keeps coming never trips it.
const READ_IDLE: Duration = Duration::from_secs(30);

pub const NOT_A_NODE: &str = "this address does not answer as a ducktape node";

#[derive(Clone, Debug)]
pub enum Error {
    /// the node refused: a decoded `Refusal` (HTTP 400)
    Refused(Refusal),
    /// the node failed or answered a status this client does not read
    Failed { status: u16, sentence: String },
    /// what answered at the node's address is not the node: its body is someone else's page
    NotANode { status: u16 },
    /// no connection was made: nothing reached the node
    Unreachable(Phrase),
    /// the transport failed after the request may have gone out: whether
    /// the node acted on it is not known
    Transport(Phrase),
    /// no connection was made because this device has no way out to the
    /// internet
    Offline(Phrase),
    /// Nothing was signed, so nothing was asked: the node proved no block of the network this device knows it as, or
    /// the key gave no signature.
    Another(Phrase),
    /// The node answers no stranger, and the reader it refused stands in for this device's own key: no word of this
    /// device. It holds why that key did not read.
    StandIn(SignError),
    /// the body did not decode as the type asked for
    Decode(Refusal),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Refused(refusal) | Error::Decode(refusal) => {
                write!(f, "{}: {}", refusal.reason, refusal.sentence)
            }
            Error::Failed { status, sentence } => write!(f, "node answered {status}: {sentence}"),
            Error::NotANode { status } => write!(f, "node answered {status}: {NOT_A_NODE}"),
            Error::Unreachable(why)
            | Error::Transport(why)
            | Error::Offline(why)
            | Error::Another(why)
            | Error::StandIn(SignError(why)) => f.write_str(&why.english()),
        }
    }
}

impl Error {
    /// What went wrong, to the person: the app's sentence, around the fault's own words.
    pub fn said(&self) -> Phrase {
        match self {
            Error::Refused(refusal) => words::refused(&refusal.sentence),
            Error::Decode(refusal) => words::unread(&refusal.sentence),
            Error::NotANode { .. } => phrase!(what_answered_is_not_ducktape),
            Error::Failed { status, sentence } => {
                phrase!(node_answered_status_sentence, status, sentence)
            }
            Error::Unreachable(why) | Error::Offline(why) => words::unreached(why),
            Error::Transport(why) => phrase!(nodes_answer_did_not_come, why),
            Error::Another(why) | Error::StandIn(SignError(why)) => why.clone(),
        }
    }

    /// What stood in the way of an answer, to stand inside a sentence that already says none came.
    pub fn why(&self) -> Phrase {
        match self {
            Error::Unreachable(why) | Error::Transport(why) | Error::Offline(why) => why.clone(),
            other => other.said(),
        }
    }

    /// Nothing came back that a node or anything else wrote, whatever words the transport has for it.
    pub fn unanswered(&self) -> bool {
        matches!(
            self,
            Error::Unreachable(_) | Error::Offline(_) | Error::Transport(_)
        )
    }

    pub fn refused_by_the_node(&self) -> bool {
        matches!(self, Error::Refused(_) | Error::StandIn(_))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Asked {
    Unsigned(SignError),
    Node(Error),
}

impl Asked {
    /// Why nothing was answered, to the person.
    pub fn said(self) -> Phrase {
        match self {
            Asked::Unsigned(refused) => refused.0,
            Asked::Node(error) => error.said(),
        }
    }

    /// Why nothing was answered, to a log.
    pub fn logged(self) -> String {
        self.said().english().to_string()
    }
}

pub type Readers = std::sync::Arc<dyn Fn(&str) -> std::sync::Arc<dyn Signer> + Send + Sync>;

/// What a read carries to say who asks: signed by `key`, at the block `at`.
#[derive(Clone)]
struct Pass {
    key: Vec<u8>,
    at: Tip,
    signed: String,
}

impl Pass {
    fn stands(&self, key: &[u8], newest: Tip) -> bool {
        let in_window = newest.height < self.at.height + wire::ANCHOR_WINDOW;
        in_window & (self.key == key)
    }
}

/// Told the key of each reader the node refused to answer, it says why where that one stood in for this device's own.
pub type Refusals = std::sync::Arc<dyn Fn(&[u8]) -> Option<SignError> + Send + Sync>;

#[derive(Clone)]
pub struct Client {
    base: String,
    readers: Option<Readers>,
    refusals: Option<Refusals>,
    pass: std::sync::Arc<std::sync::Mutex<Option<Pass>>>,
    session: std::sync::Arc<session::Session>,
}

impl Client {
    pub fn new(base: impl Into<String>) -> Client {
        let base = base.into().trim_end_matches('/').to_owned();
        let session = session::of(&base);
        Client::on(base, session)
    }

    pub fn at(address: impl Into<String>) -> Client {
        let base = address.into().trim_end_matches('/').to_owned();
        Client::on(base, session::Session::over(net::Net::new))
    }

    fn on(base: String, session: std::sync::Arc<session::Session>) -> Client {
        Client {
            session,
            base,
            readers: None,
            refusals: None,
            pass: Default::default(),
        }
    }

    #[cfg(all(feature = "test-support", not(target_family = "wasm")))]
    pub fn unanswered(self, asked: impl Fn(&str) + Send + Sync + 'static) -> Client {
        let asked: std::sync::Arc<dyn Fn(&str) + Send + Sync> = std::sync::Arc::new(asked);
        let session = session::Session::over(|deadlines| {
            let net = match deadlines {
                Some(_) => self.reads(),
                None => self.http(),
            };
            net.clone().unanswered(asked.clone())
        });
        Client { session, ..self }
    }

    pub fn reading_as(mut self, readers: Readers) -> Client {
        self.readers = Some(readers);
        self
    }

    /// The key whoever reads by this client signs with on `network`; none where nobody does.
    #[cfg(feature = "test-support")]
    pub fn reads_as(&self, network: &str) -> Option<Vec<u8>> {
        let readers = self.readers.as_ref()?;
        Some(readers(network).public_key())
    }

    pub fn telling_refusals(mut self, refusals: Refusals) -> Client {
        self.refusals = Some(refusals);
        self
    }

    /// What the node's `refusal` of a read signed by `key` comes to: told where it is of who read, not of what was asked.
    pub fn refused(&self, key: &[u8], refusal: Refusal) -> Error {
        let of_the_reader = refusal.reason == abi::reason::UNAUTHORIZED;
        let told = self.refusals.as_ref().filter(|_| of_the_reader);
        match told.and_then(|refusals| refusals(key)) {
            Some(why) => Error::StandIn(why),
            None => Error::Refused(refusal),
        }
    }

    pub fn endpoint(&self) -> &str {
        &self.base
    }

    pub(crate) fn http(&self) -> &net::Net {
        &self.session.http
    }

    fn reads(&self) -> &net::Net {
        &self.session.reads
    }

    pub fn way_lost(&self) {
        self.session.way_lost();
    }

    /// Lets go of the connections this process keeps to the node for its requests, which may have ended
    /// unheard: the next one opens its own. What is followed stays as it stands.
    pub fn connects_anew(&self) {
        self.session.connects_anew();
    }

    async fn asked_status(&self) -> Result<Status> {
        let status: Status = answered(self.reads().get(&self.url(route::STATUS))).await?;
        self.heard(status.anchor());
        self.heard_roles(&status.roles);
        self.session
            .block_time_ms
            .send_replace(Some(status.block_time_ms));
        self.session.known().network = Some(status.network.clone());
        Ok(status)
    }

    pub async fn access(&self, after: Option<u64>) -> Result<String> {
        let url = match after {
            Some(after) => format!("{}?after={after}", self.url(route::ACCESS)),
            None => self.url(route::ACCESS),
        };
        let answer = self.http().get(&url).await?;
        let status = answer.status();
        let body = answer.bytes().await?;
        let text = String::from_utf8_lossy(&body).into_owned();
        if status != 200 {
            return Err(Error::Failed {
                status,
                sentence: text,
            });
        }
        Ok(text)
    }

    pub async fn artifact(&self) -> Result<Option<wire::Artifact>> {
        answered(self.reads().get(&self.url(route::ARTIFACT))).await
    }

    pub fn heard(&self, tip: Tip) {
        let newest = &mut self.session.known().newest;
        if newest.is_none_or(|newest| newest.height < tip.height) {
            *newest = Some(tip);
        }
    }

    pub fn heard_roles(&self, roles: &abi::Roles) {
        self.session.known().roles = Some(roles.clone());
    }

    pub fn block_time(&self) -> Option<u64> {
        *self.session.block_time_ms.borrow()
    }

    pub fn presume_block_time(&self, kept_ms: u64) {
        self.session.block_time_ms.send_if_modified(|known| {
            let nobody_said = known.is_none();
            *known = known.or(Some(kept_ms));
            nobody_said
        });
    }

    pub async fn learn_block_time(&self) {
        if self.block_time().is_none() {
            let _ = self.a_status().await;
        }
    }

    pub async fn bound(&self, role: &str) -> Result<String> {
        let known = self.session.known().roles.clone();
        let roles = match known {
            Some(roles) => roles,
            None => self.a_status().await?.roles,
        };
        roles.bound(role).cloned().map_err(Error::Refused)
    }

    pub async fn role_query(
        &self,
        layer: Layer,
        signer: &dyn Signer,
        network: &[u8],
        role: &str,
        payload: Vec<u8>,
    ) -> std::result::Result<Vec<u8>, Asked> {
        let target = self.bound(role).await.map_err(Asked::Node)?;
        match self
            .query(layer, signer, network, &target, payload.clone())
            .await
        {
            Err(Asked::Node(Error::Refused(refusal)))
                if refusal.reason == abi::reason::UNKNOWN_PROGRAM =>
            {
                let roles = self.status().await.map_err(Asked::Node)?.roles;
                let now = roles
                    .bound(role)
                    .cloned()
                    .map_err(|unbound| Asked::Node(Error::Refused(unbound)))?;
                match now == target {
                    true => Err(Asked::Node(Error::Refused(refusal))),
                    false => self.query(layer, signer, network, &now, payload).await,
                }
            }
            answer => answer,
        }
    }

    /// Every member's sync state as the node sees it.
    pub async fn network(&self) -> Result<Network> {
        self.fetch(route::NETWORK).await
    }

    pub async fn live_port(&self) -> Result<Option<u16>> {
        answered(self.reads().get(&self.url(live_wire::PORT_ROUTE))).await
    }

    pub async fn preconfirm(&self, frame: Vec<u8>) -> Result<Receipt> {
        let submit = Submit {
            frame,
            preconfirm: Preconfirm::On,
        };
        match self.post(route::SUBMIT, &submit).await? {
            Submitted::Preconfirmed(receipt) => Ok(receipt),
            Submitted::Pooled => Err(Error::Decode(Refusal::new(
                abi::reason::PROTOCOL,
                "the node pooled a frame this app asked it to preconfirm",
            ))),
        }
    }

    pub async fn query(
        &self,
        layer: Layer,
        signer: &dyn Signer,
        network: &[u8],
        target: &str,
        payload: Vec<u8>,
    ) -> std::result::Result<Vec<u8>, Asked> {
        let anchor = self.anchor().await.map_err(Asked::Node)?;
        let frame = wire::sign_query(signer, network, anchor, target, payload.clone())
            .await
            .map_err(Asked::Unsigned)?;
        match self.signed_query(layer, frame).await {
            Err(Error::Refused(refusal)) if refusal.reason == abi::reason::ANCHOR => {
                let fresh = self.anchor_after(anchor).await.map_err(Asked::Node)?;
                if fresh == anchor {
                    return Err(Asked::Node(Error::Refused(refusal)));
                }
                let frame = wire::sign_query(signer, network, fresh, target, payload)
                    .await
                    .map_err(Asked::Unsigned)?;
                self.signed_query(layer, frame).await.map_err(Asked::Node)
            }
            answer => answer.map_err(Asked::Node),
        }
    }

    pub async fn ask_frame(
        &self,
        signer: &dyn Signer,
        network: &[u8],
        target: &str,
        payload: Vec<u8>,
    ) -> std::result::Result<Frame, Asked> {
        let anchor = self.anchor().await.map_err(Asked::Node)?;
        wire::sign_query(signer, network, anchor, target, payload)
            .await
            .map_err(Asked::Unsigned)
    }

    /// The block to sign over. The computers this device knows the network by say one themselves, so there the node is
    /// not asked for its newest first.
    pub async fn anchor(&self) -> Result<Tip> {
        let heard = self.session.known().newest;
        #[cfg(feature = "known-by")]
        if let Some(by) = known_by::of(&self.base) {
            return by.anchor(self, heard).await;
        }
        match heard {
            Some(newest) => Ok(newest),
            None => Ok(self.a_status().await?.anchor()),
        }
    }

    /// The block to sign over once the node turned `refused` down: what it says is its newest from now on, be it before
    /// what was heard.
    #[cfg_attr(not(feature = "known-by"), allow(unused_variables))]
    pub async fn anchor_after(&self, refused: Tip) -> Result<Tip> {
        let newest = self.status().await?.anchor();
        self.session.known().newest = Some(newest);
        #[cfg(feature = "known-by")]
        if let Some(by) = known_by::of(&self.base) {
            by.lapses(refused).await;
        }
        self.anchor_near(newest).await
    }

    /// The block to sign over where the node's newest is `newest`: one finalized by the computers this device knows
    /// the network by, where it knows any.
    pub async fn anchor_near(&self, newest: Tip) -> Result<Tip> {
        #[cfg(feature = "known-by")]
        if let Some(by) = known_by::of(&self.base) {
            return by.anchor(self, Some(newest)).await;
        }
        Ok(newest)
    }

    /// The network whose name the node's readers sign: the one this device knows it by, else the one it says it serves.
    async fn network_read(&self) -> Result<String> {
        #[cfg(feature = "known-by")]
        if let Some(by) = known_by::of(&self.base) {
            return Ok(by.seated().network);
        }
        let known = self.session.known().network.clone();
        match known {
            Some(network) => Ok(network),
            None => Ok(self.a_status().await?.network),
        }
    }

    async fn signed_query(&self, layer: Layer, frame: Frame) -> Result<Vec<u8>> {
        let ask = Ask::Signed(frame.encode());
        let asked = abi::encode(&Query { layer, ask });
        let url = self.url(route::QUERY);
        match answered(self.http().read_with(&url, &[], asked)).await {
            Err(Error::Refused(refusal)) => Err(self.refused(&frame.body.signer, refusal)),
            answer => answer,
        }
    }

    /// The framed bytes (`kind len\0body`) of a blob the node holds, read
    /// under the reads' deadlines ([`READ_CONNECT`], [`READ_IDLE`]).
    pub async fn blob(&self, id: BlobId) -> Result<Option<Vec<u8>>> {
        let Some(mut blob) = self.blob_stream(id).await? else {
            return Ok(None);
        };
        let mut bytes = Vec::new();
        while let Some(piece) = blob.next().await? {
            bytes.extend_from_slice(&piece);
        }
        Ok(Some(bytes))
    }

    /// [`Client::blob`]'s framed bytes in the pieces they come in
    /// ([`BlobStream::next`]), never held whole; `None` when the node holds
    /// no such blob.
    pub async fn blob_stream(&self, id: BlobId) -> Result<Option<BlobStream>> {
        let answer = self.read_stream(route::BLOB_GET, abi::encode(&id)).await?;
        BlobStream::of(answer.pieces()).await
    }

    pub async fn blobs_stream(&self, ids: &[BlobId]) -> Result<BlobsStream> {
        let answer = self
            .read_stream(route::BLOBS, abi::encode(&ids.to_vec()))
            .await?;
        BlobsStream::of(answer.pieces()).await
    }

    pub async fn blob_ranges_stream(&self, ranges: &[(BlobId, u64, u64)]) -> Result<BlobsStream> {
        let body = abi::encode(&ranges.to_vec());
        let pieces =
            match (self.known_capabilities().await?).serves(capabilities::BLOBS_RANGES_ZSTD) {
                true => {
                    let answer = self.read_stream(route::BLOBS_RANGES_ZSTD, body).await?;
                    unpacked::unpacked(answer.pieces())?
                }
                false => {
                    let answer = self.read_stream(route::BLOBS_RANGES, body).await?;
                    answer.pieces()
                }
            };
        let lengths = ranges.iter().map(|(_, _, length)| *length).collect();
        BlobsStream::with_lengths(pieces, Some(lengths)).await
    }

    /// How many bytes the body of each blob is, none for one the node does not hold. A node that does not say it
    /// (`capabilities::BLOBS_SIZES`) answers no sizes at all.
    pub async fn blob_sizes(&self, ids: &[BlobId]) -> Result<Option<Vec<Option<u64>>>> {
        if !(self.known_capabilities().await?).serves(capabilities::BLOBS_SIZES) {
            return Ok(None);
        }
        let served: Vec<wire::Served> = self.read_post(route::BLOBS_SIZES, &ids.to_vec()).await?;
        if served.len() != ids.len() {
            return Err(undecoded("size answer count differs from the request"));
        }
        let size = |served: wire::Served| match served.held().map_err(Error::Refused)? {
            Some(size) => abi::decode(&size).map(Some).map_err(Error::Decode),
            None => Ok(None),
        };
        let sizes: Result<Vec<Option<u64>>> = served.into_iter().map(size).collect();
        sizes.map(Some)
    }

    pub async fn put_part(
        &self,
        frame: &[u8],
        from: u64,
        blobs: impl Stream<Item = std::io::Result<Vec<u8>>> + rt::MaybeSend + 'static,
    ) -> Result<PartPut> {
        let opening = [
            &(frame.len() as u32).to_le_bytes()[..],
            frame,
            &from.to_le_bytes(),
        ]
        .concat();
        let body = futures::stream::once(async { Ok(opening) }).chain(blobs);
        let url = self.url(route::BLOB_PUT_PART);
        answered(self.http().post_stream(&url, body)).await
    }

    pub async fn prove<B: BorshSerialize, T: BorshDeserialize>(&self, asked: &B) -> Result<T> {
        self.read_post(route::PROVE, asked).await
    }

    pub async fn blocks(&self, page: &Blocks) -> Result<Page> {
        self.read_post(route::BLOCKS, page).await
    }

    pub async fn block(&self, ask: &BlockAsk) -> Result<Option<Finalized>> {
        self.read_post(route::BLOCK, ask).await
    }

    pub async fn tx(&self, ask: &TxAsk) -> Result<Option<Located>> {
        self.read_post(route::TX, ask).await
    }

    pub async fn tx_find(&self, ask: &TxFind) -> Result<TxFound> {
        let capabilities = self.known_capabilities().await?;
        if capabilities.serves(capabilities::TX_FIND) {
            return self.read_post(route::TX_FIND, ask).await;
        }
        let located = self
            .tx(&TxAsk {
                tx: TxRef::Hash(ask.hash),
                most: ask.most,
            })
            .await?;
        Ok(TxFound {
            located,
            covers: None,
        })
    }

    pub async fn block_facts(&self, ask: &FactsAsk) -> Result<FactsPage> {
        self.read_post(route::BLOCK_FACTS, ask).await
    }

    pub async fn txs(&self, range: &TxRange) -> Result<TxPage> {
        self.read_post(route::TXS, range).await
    }

    /// Each block's writes to `program`, values and all, heard out on the session they were asked on, though it goes
    /// on as another: whoever waits here for one write would miss it between the two.
    pub async fn changes(&self, program: &str) -> Result<rt::BoxStream<'static, Result<Change>>> {
        self.writes(wire::Follow {
            keys: false,
            ..wire::Follow::keys(program)
        })
        .await
    }

    /// Each block's writes to `program`, the keys alone: every value `None`.
    pub async fn changed_keys(
        &self,
        program: &str,
    ) -> Result<rt::BoxStream<'static, Result<Change>>> {
        self.writes(wire::Follow::keys(program)).await
    }

    /// The writes `follow` is told: on the one session the node's follows share, where it serves them, else
    /// on a `/v1/changes` socket.
    async fn writes(&self, follow: wire::Follow) -> Result<rt::BoxStream<'static, Result<Change>>> {
        let _opens = self.session.opens(self);
        let asks = |_: &capabilities::Capabilities| follow.clone();
        let taken = self.passing(|signed| async {
            let on = self.sent_on_session(signed, &asks).await?;
            if let session::On::Session(following, loss) = &on {
                let opened = following.opened().await;
                opened.map_err(|ended| loss.ended(ended))?;
            }
            Ok(on)
        });
        let (following, loss) = match taken.await? {
            session::On::Session(following, loss) => (following, loss),
            session::On::Socket(_) => {
                let keys = match follow.keys {
                    true => "?keys",
                    false => "",
                };
                let path = format!("{}/{}{keys}", route::CHANGES, follow.program.as_str());
                return self.follow::<Change>(path).await;
            }
        };
        let pushed = session::pushes(self.session.clone(), following, loss);
        Ok(Box::pin(pushed.filter_map(|pushed| {
            std::future::ready(pushed.map(changed).transpose())
        })))
    }

    /// A follow of the `writes` it names of `program`'s changes and of the queries `Watching` asks on it: on
    /// the one session the node's follows share, where it serves them, else on a socket of its own. On the session it is
    /// answered as soon as the follow is sent, so that what is asked on it goes right behind it: that the node took it, or
    /// why it did not, is the first thing heard.
    pub async fn watch(
        &self,
        program: &str,
        writes: wire::Writes,
    ) -> Result<(Watching, rt::BoxStream<'static, Result<Heard>>)> {
        let named = |serves: &capabilities::Capabilities| serves.follow(program, writes.clone());
        let _opens = self.session.opens(self);
        let pass = self.pass().await?;
        let signed = pass.as_ref().map(|pass| pass.signed.clone());
        let follow = match self.sent_on_session(signed, &named).await? {
            session::On::Session(following, loss) => {
                let watching = Watching(Way::Session(following.watching()));
                let heard = self.clone().hears(pass, following, loss.clone());
                let heard = session::until_it_goes_on(Box::pin(heard), loss);
                return Ok((watching, Box::pin(heard)));
            }
            session::On::Socket(serves) => named(&serves),
        };
        let path = follow.socket();
        let (sending, socket) = self
            .read(&path, |url, pass| async move {
                let pass = self.socket_pass(pass).await?;
                self.http().duplex(&ws(&url), pass.as_deref()).await
            })
            .await?;
        let pushed = socket.map(|message| {
            message.and_then(|bytes| match abi::decode(&bytes) {
                Ok(pushed) => Ok(Heard::Pushed(pushed)),
                Err(refusal) => Err(Error::Decode(refusal)),
            })
        });
        let stands = futures::stream::iter([Ok(Heard::Stands)]);
        Ok((
            Watching(Way::Socket(sending)),
            Box::pin(stands.chain(pushed)),
        ))
    }

    /// What a follow sent under `pass` hears: that it stands, then what it is told, or why it does not. Turned down for
    /// the block its pass was signed over, the pass of the next one is signed over another.
    fn hears(
        self,
        pass: Option<Pass>,
        following: wire::follows::Following,
        loss: session::Loss,
    ) -> impl Stream<Item = Result<Heard>> {
        let opened = async move {
            let taken = following.opened().await;
            let refused = match taken {
                Ok(()) => {
                    let pushed = session::pushes(self.session.clone(), following, loss);
                    let pushed = pushed.map(|pushed| pushed.map(Heard::Pushed));
                    let stands = futures::stream::iter([Ok(Heard::Stands)]);
                    return stands.chain(pushed).left_stream();
                }
                Err(ended) => loss.ended(ended),
            };
            let refused = match aged_out(&pass, &refused) {
                Some(at) => self.signs_over_another(at).await.err().unwrap_or(refused),
                None => self.answered_to(&pass, refused),
            };
            futures::stream::iter([Err(refused)]).right_stream()
        };
        futures::stream::once(opened).flatten()
    }

    /// The follow `asks` of what the node serves, sent on the session under the pass `signed`.
    async fn sent_on_session(
        &self,
        signed: Option<String>,
        asks: &impl Fn(&capabilities::Capabilities) -> wire::Follow,
    ) -> Result<session::On<wire::follows::Following>> {
        let asked = |follows: &wire::follows::Follows, serves: &capabilities::Capabilities| {
            follows.follow(signed.clone(), asks(serves))
        };
        self.session.on(self, asked).await
    }

    fn live_url(&self) -> String {
        let base = self.base.replacen("http", "ws", 1);
        format!("{base}{}", live_wire::ROUTE)
    }

    #[cfg(not(target_family = "wasm"))]
    pub async fn live_line(&self, unsent: usize) -> Result<(net::Socket, net::Settled)> {
        let url = self.live_url();
        let opening = self.http().socket(&url, None, None, Some(unsent));
        let silent = |_| Error::Transport(phrase!(it_stayed_silent));
        (tokio::time::timeout(live_wire::IDLE, opening).await).map_err(silent)?
    }

    /// The live session's websocket: its binary messages each way, ending only when the
    /// connection reports its end, as the watch socket's do.
    pub async fn live_socket(
        &self,
    ) -> Result<(
        futures::channel::mpsc::UnboundedSender<Vec<u8>>,
        rt::BoxStream<'static, Result<Vec<u8>>>,
    )> {
        self.http().duplex(&self.live_url(), None).await
    }

    pub async fn heads_kept(&self) -> Result<rt::BoxStream<'static, Result<Head>>> {
        let (heads, _) = self.heads_opened().await?;
        let heard = self.clone();
        Ok(Box::pin(heads.inspect(move |head| {
            if let Ok(head) = head {
                heard.heard(Tip {
                    height: head.height,
                    id: head.id,
                });
            }
        })))
    }

    /// The heads of one process of the node: they end with it, or before it where the session goes on as another,
    /// which a later process may hold.
    pub async fn heads_of_one_process(&self) -> Result<rt::BoxStream<'static, Result<Head>>> {
        let (heads, on_a_session) = self.heads_opened().await?;
        Ok(match on_a_session {
            Some(loss) => Box::pin(session::until_it_goes_on(heads, loss)),
            None => heads,
        })
    }

    async fn heads_opened(
        &self,
    ) -> Result<(rt::BoxStream<'static, Result<Head>>, Option<session::Loss>)> {
        let on = self.session.on(self, |follows, _| follows.heads()).await?;
        if let session::On::Session(heads, loss) = on {
            let heads = session::heads(self.session.clone(), heads, loss.clone());
            return Ok((Box::pin(heads), Some(loss)));
        }
        let socket = self
            .http()
            .socket_kept(&ws(&self.url(route::HEADS)), None)
            .await?;
        let heads = socket.map(|message| {
            message.and_then(|bytes| abi::decode::<Head>(&bytes).map_err(Error::Decode))
        });
        Ok((Box::pin(heads), None))
    }

    pub async fn answering(&self, the_last_stream_opened: bool) -> Result<()> {
        let mut tries = std::pin::pin!(self.tries_until_answered(the_last_stream_opened));
        let mut missed = None;
        while let Some(tried) = tries.next().await {
            match tried {
                Ok(()) => return Ok(()),
                Err(error) => {
                    tracing::debug!(target: "ducktape::app", %error, "status not answered");
                    missed = Some(error);
                }
            }
        }
        let unasked = || Error::Transport(phrase!(no_status_was_asked));
        Err(missed.unwrap_or_else(unasked))
    }

    pub fn misses_until_answered(
        &self,
        the_last_stream_opened: bool,
    ) -> impl Stream<Item = Error> + '_ {
        let tries = self.tries_until_answered(the_last_stream_opened);
        let misses = tries.filter_map(|tried| std::future::ready(tried.err()));
        let any_client_was_answered = futures::stream::once(async move {
            let mut block_time_ms = self.session.block_time_ms.subscribe();
            let _ = block_time_ms.wait_for(Option::is_some).await;
        });
        misses.chain(any_client_was_answered.filter_map(|()| std::future::ready(None::<Error>)))
    }

    pub fn tries_until_answered(
        &self,
        the_last_stream_opened: bool,
    ) -> impl Stream<Item = Result<()>> + '_ {
        let first = match the_last_stream_opened {
            true => None,
            false => self.block_time(),
        };
        futures::stream::unfold(Some(first), move |pace: Option<Option<u64>>| async move {
            if let Some(ms) = pace? {
                rt::time::sleep(Duration::from_millis(ms)).await;
            }
            match self.status().await {
                Ok(_) => Some((Ok(()), None)),
                Err(error) => Some((Err(error), self.block_time().map(Some))),
            }
        })
    }

    async fn follow<T: BorshDeserialize + 'static>(
        &self,
        path: String,
    ) -> Result<rt::BoxStream<'static, Result<T>>> {
        let socket = self
            .read(&path, |url, pass| async move {
                let pass = self.socket_pass(pass).await?;
                self.http().socket_kept(&ws(&url), pass.as_deref()).await
            })
            .await?;
        let told = socket
            .map(|message| message.and_then(|bytes| abi::decode(&bytes).map_err(Error::Decode)));
        Ok(Box::pin(told))
    }

    pub async fn setup(&self, closed: Vec<u8>) -> Result<SetUp> {
        let url = self.url(route::SETUP_ASK);
        let answer = self.http().post(&url, closed).await?;
        let status = answer.status();
        set_up(status, answer.bytes().await?.to_vec())
    }

    pub async fn core(&self, asked: &wire::CoreAsk) -> Result<wire::CoreOffer> {
        let body = abi::encode(asked);
        let offered = self
            .read(route::CORE, |url, pass| {
                let body = body.clone();
                async move {
                    let answer = self.http().post_with(&url, &carrying(pass), body).await?;
                    accepted(answer).await?.bytes().await
                }
            })
            .await?;
        match abi::open::read(&offered) {
            Some(offer) => Ok(offer),
            None => abi::decode(&offered).map_err(Error::Decode),
        }
    }

    pub async fn catalog_put(&self, frame: Vec<u8>) -> Result<Submitted> {
        let opening = [&(frame.len() as u32).to_le_bytes()[..], &frame].concat();
        self.post_raw(route::CATALOG_PUT, opening).await
    }

    /// Sent once, unlike a read: what the far end of the lane does on it is not known here.
    pub async fn lane_call(&self, call: &wire::LaneCall) -> Result<Vec<u8>> {
        let call = abi::encode(call);
        self.read(route::LANE_CALL, |url, pass| {
            let call = call.clone();
            async move { answered(self.http().post_with(&url, &carrying(pass), call)).await }
        })
        .await
    }

    /// What the far end of `call`'s lane goes on saying, once the node opened a stream to it: `None` where the
    /// node carries no lane on a session.
    pub async fn lane_said(
        &self,
        call: &wire::LaneCall,
    ) -> Result<Option<rt::BoxStream<'static, Result<LaneSaid>>>> {
        let _opens = self.session.opens(self);
        let on = self
            .passing(|pass| async move {
                let asked = |follows: &wire::follows::Follows,
                             serves: &capabilities::Capabilities| {
                    match serves.serves(capabilities::SESSION_LANES) {
                        true => follows.listen(pass.clone(), call.clone()).map(Some),
                        false => Some(None),
                    }
                };
                let on = self.session.on(self, asked).await?;
                if let session::On::Session(Some(listening), loss) = &on {
                    let opened = listening.opened().await;
                    opened.map_err(|ended| loss.ended(ended))?;
                }
                Ok(on)
            })
            .await?;
        Ok(match on {
            session::On::Session(Some(listening), loss) => {
                let said = session::said(self.session.clone(), listening, loss.clone());
                Some(Box::pin(session::until_it_goes_on(Box::pin(said), loss)))
            }
            session::On::Session(None, _) | session::On::Socket(_) => None,
        })
    }

    fn url(&self, route: &str) -> String {
        format!("{}{route}", self.base)
    }

    pub async fn halo_door(&self, settled: bool) -> Result<Option<wire::HaloDoor>> {
        let route = match settled {
            true => route::HALO_DOOR_SETTLED,
            false => route::HALO_DOOR,
        };
        let door: Option<abi::open::Open<wire::HaloDoor>> = self.fetch(route).await?;
        Ok(door.and_then(|door| door.read()))
    }

    /// What the node says of its network to whoever looks it up: refused by one that does not run the network.
    #[cfg(feature = "known-by")]
    pub async fn card(&self) -> Result<finding::Card> {
        let signed: finding::Signed = self.fetch(route::CARD).await?;
        signed.read().map_err(|why| {
            tracing::warn!(target: "ducktape::app", %why, "a node's card does not hold together");
            Error::Another(phrase!(this_isnt_network_this_device))
        })
    }

    /// The network's card and how its computers changed since the set of that digest, by which a device that knows the
    /// set knows the network.
    #[cfg(feature = "known-by")]
    pub async fn card_since(&self, set: light::SetDigest) -> Result<finding::Found> {
        let route = format!("{}?since={}", route::CARD, hex::hex_encode(&set));
        self.fetch(&route).await
    }

    /// Where the computer that answers is, which it tells its network's own alone.
    pub async fn whereabouts(&self) -> Result<Option<wire::Whereabouts>> {
        let told: abi::open::Open<wire::Whereabouts> = self
            .read(route::WHEREABOUTS, |url, pass| async move {
                answered(self.http().get_with(&url, &carrying(pass))).await
            })
            .await?;
        Ok(told.read())
    }

    async fn fetch<T: BorshDeserialize>(&self, route: &str) -> Result<T> {
        answered(self.http().get(&self.url(route))).await
    }

    async fn post<B: BorshSerialize, T: BorshDeserialize>(
        &self,
        route: &str,
        body: &B,
    ) -> Result<T> {
        self.post_raw(route, abi::encode(body)).await
    }

    async fn post_raw<T: BorshDeserialize>(&self, route: &str, body: Vec<u8>) -> Result<T> {
        answered(self.http().post(&self.url(route), body)).await
    }

    async fn read_post<B: BorshSerialize, T: BorshDeserialize>(
        &self,
        route: &str,
        body: &B,
    ) -> Result<T> {
        let body = abi::encode(body);
        self.read(route, |url, pass| {
            let body = body.clone();
            async move { answered(self.http().read_with(&url, &carrying(pass), body)).await }
        })
        .await
    }

    async fn read_stream(&self, route: &str, body: Vec<u8>) -> Result<net::Answer> {
        self.read(route, |url, pass| {
            let body = body.clone();
            async move { accepted(self.reads().read_with(&url, &carrying(pass), body).await?).await }
        })
        .await
    }

    async fn read<T, F, Answer>(&self, path: &str, ask: F) -> Result<T>
    where
        F: Fn(String, Option<String>) -> Answer,
        Answer: std::future::Future<Output = Result<T>>,
    {
        self.passing(|pass| ask(self.url(path), pass)).await
    }

    async fn passing<T, F, Answer>(&self, ask: F) -> Result<T>
    where
        F: Fn(Option<String>) -> Answer,
        Answer: std::future::Future<Output = Result<T>>,
    {
        let sent = self.pass().await?;
        let answer = self.asked_on(&sent, &ask).await;
        let refused = answer.as_ref().err();
        let Some(at) = refused.and_then(|refused| aged_out(&sent, refused)) else {
            return answer;
        };
        self.signs_over_another(at).await?;
        let fresh = self.pass().await?;
        self.asked_on(&fresh, &ask).await
    }

    /// The node turned down what was signed over `at`: no pass is over that block from here on.
    async fn signs_over_another(&self, at: Tip) -> Result<()> {
        *self
            .pass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.anchor_after(at).await.map(drop)
    }

    async fn asked_on<T, F, Answer>(&self, pass: &Option<Pass>, ask: &F) -> Result<T>
    where
        F: Fn(Option<String>) -> Answer,
        Answer: std::future::Future<Output = Result<T>>,
    {
        let answer = ask(pass.as_ref().map(|pass| pass.signed.clone())).await;
        answer.map_err(|error| self.answered_to(pass, error))
    }

    /// What `error` comes to for whoever `pass` says asked.
    fn answered_to(&self, pass: &Option<Pass>, error: Error) -> Error {
        match (pass, error) {
            (Some(pass), Error::Refused(refusal)) => self.refused(&pass.key, refusal),
            (_, error) => error,
        }
    }

    async fn socket_pass(&self, pass: Option<String>) -> Result<Option<String>> {
        let Some(pass) = pass else {
            return Ok(None);
        };
        let carried = match net::SOCKET_TAKES_HEADERS {
            true => true,
            false => (self.known_capabilities().await?).serves(capabilities::READ_PROTOCOL),
        };
        Ok(carried.then_some(pass))
    }

    /// `None` for a client nobody reads by. Where one does, a pass that could not be made is no read: asked without it,
    /// the node would answer as it answers a stranger.
    async fn pass(&self) -> Result<Option<Pass>> {
        let Some(readers) = self.readers.clone() else {
            return Ok(None);
        };
        let network = self.network_read().await?;
        let signer = readers(&network);
        let key = signer.public_key();
        let newest = self.session.known().newest;
        let kept = self
            .pass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let stands = |kept: &Pass| newest.is_some_and(|newest| kept.stands(&key, newest));
        if let Some(pass) = kept.filter(stands) {
            return Ok(Some(pass));
        }
        let anchor = self.anchor().await?;
        let frame = wire::sign_read(signer.as_ref(), network.as_bytes(), anchor)
            .await
            .map_err(|SignError(why)| Error::Another(why))?;
        let signed = hex::hex_encode(&frame.encode());
        let pass = Pass {
            key,
            at: anchor,
            signed,
        };
        *self
            .pass
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(pass.clone());
        Ok(Some(pass))
    }
}

/// The block `refused` turns down, where that is the one `pass` is signed over.
fn aged_out(pass: &Option<Pass>, refused: &Error) -> Option<Tip> {
    let of_its_block =
        matches!(refused, Error::Refused(refusal) if refusal.reason == abi::reason::ANCHOR);
    pass.as_ref().filter(|_| of_its_block).map(|pass| pass.at)
}

/// The writes of a block a follow is told, as `/v1/changes` tells them.
fn changed(pushed: Pushed) -> Option<Change> {
    match pushed {
        Pushed::Block {
            height,
            root,
            writes,
            ..
        } => Some(Change {
            height,
            root,
            writes,
        }),
        Pushed::Flushed { .. }
        | Pushed::Answer { .. }
        | Pushed::Seed { .. }
        | Pushed::Seeded { .. } => None,
    }
}

/// What a [`Client::watch`] hears.
#[derive(Debug, PartialEq, Eq)]
pub enum Heard {
    /// The node took the follow: whatever changes from here on is told. The first thing heard, where it did.
    Stands,
    Pushed(Pushed),
}

pub struct Watching(Way);

enum Way {
    Socket(futures::channel::mpsc::UnboundedSender<Vec<u8>>),
    Session(wire::follows::Watching),
}

impl Watching {
    pub fn send(&self, watch: Watch) -> bool {
        match &self.0 {
            Way::Socket(socket) => socket.unbounded_send(abi::encode(&watch)).is_ok(),
            Way::Session(session) => session.send(watch),
        }
    }
}

/// A blob read in pieces ([`Client::blob_stream`]).
pub struct BlobStream {
    blob: BlobsStream,
}

impl BlobStream {
    async fn of(chunks: rt::BoxStream<'static, Result<Bytes>>) -> Result<Option<Self>> {
        let mut blob = BlobsStream::initial(chunks, None);
        blob.blobs = 1;
        match blob.next_blob().await? {
            Some(true) => Ok(Some(Self { blob })),
            Some(false) => match blob.next_blob().await? {
                None => Ok(None),
                Some(_) => Err(undecoded("the blob answer runs past its end")),
            },
            None => Err(undecoded("the blob answer did not decode")),
        }
    }

    pub async fn next(&mut self) -> Result<Option<Bytes>> {
        match self.blob.piece().await? {
            Some(piece) if self.blob.buffered.is_empty() => Ok(Some(piece)),
            Some(_) => Err(undecoded("the blob runs past its length")),
            None => match self.blob.next_blob().await? {
                None => Ok(None),
                Some(_) => Err(undecoded("the blob answer runs past its end")),
            },
        }
    }
}

pub struct BlobsStream {
    chunks: rt::BoxStream<'static, Result<Bytes>>,
    buffered: Bytes,
    received: u64,
    blobs: usize,
    left: usize,
    lengths: Option<std::collections::VecDeque<u64>>,
}

impl BlobsStream {
    fn initial(
        chunks: rt::BoxStream<'static, Result<Bytes>>,
        lengths: Option<std::collections::VecDeque<u64>>,
    ) -> Self {
        Self {
            chunks,
            buffered: Bytes::new(),
            received: 0,
            blobs: 0,
            left: 0,
            lengths,
        }
    }

    async fn of(chunks: rt::BoxStream<'static, Result<Bytes>>) -> Result<Self> {
        Self::with_lengths(chunks, None).await
    }

    async fn with_lengths(
        chunks: rt::BoxStream<'static, Result<Bytes>>,
        lengths: Option<std::collections::VecDeque<u64>>,
    ) -> Result<Self> {
        let mut blobs = Self::initial(chunks, lengths);
        blobs.blobs = u32::from_le_bytes(blobs.head::<4>().await?) as usize;
        let wrong_count = blobs
            .lengths
            .as_ref()
            .is_some_and(|lengths| lengths.len() != blobs.blobs);
        if wrong_count {
            return Err(undecoded("range answer count differs from the request"));
        }
        Ok(blobs)
    }

    pub async fn next_blob(&mut self) -> Result<Option<bool>> {
        while self.piece().await?.is_some() {}
        if self.blobs == 0 {
            return match self.filled().await? {
                true => Err(undecoded("the blobs answer runs past its end")),
                false => Ok(None),
            };
        }
        self.blobs -= 1;
        let length = self
            .lengths
            .as_mut()
            .and_then(|lengths| lengths.pop_front());
        match self.head::<1>().await? {
            [0] => Ok(Some(false)),
            [1] => {
                self.left = match length {
                    Some(length) => usize::try_from(length).map_err(|_| {
                        undecoded("range length exceeds this platform's address space")
                    })?,
                    None => u32::from_le_bytes(self.head::<4>().await?) as usize,
                };
                Ok(Some(true))
            }
            _ => Err(undecoded("the blobs answer did not decode")),
        }
    }

    /// How many bytes of the blob under way are still to come: all of them, as [`Self::next_blob`] answers.
    pub fn left(&self) -> usize {
        self.left
    }

    pub async fn piece(&mut self) -> Result<Option<Bytes>> {
        if self.left == 0 {
            return Ok(None);
        }
        if !self.filled().await? {
            return Err(undecoded("the blob ended before its length"));
        }
        let piece = self.buffered.split_to(self.buffered.len().min(self.left));
        self.left -= piece.len();
        Ok(Some(piece))
    }

    async fn head<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut head = [0; N];
        let mut at = 0;
        while at < N {
            if !self.filled().await? {
                return Err(undecoded("the blobs answer ended inside an item's head"));
            }
            let took = self.buffered.len().min(N - at);
            head[at..at + took].copy_from_slice(&self.buffered.split_to(took));
            at += took;
        }
        Ok(head)
    }

    async fn filled(&mut self) -> Result<bool> {
        while self.buffered.is_empty() {
            match self.chunks.next().await {
                Some(chunk) => {
                    self.buffered = chunk?;
                    self.received += self.buffered.len() as u64;
                }
                None => return Ok(false),
            }
        }
        Ok(true)
    }
}

impl Drop for BlobsStream {
    fn drop(&mut self) {
        tracing::info!(
            target: "ducktape::perf",
            ranges = self.lengths.is_some(),
            bytes_received = self.received,
            "blob_download"
        );
    }
}

fn ws(url: &str) -> String {
    url.replacen("http", "ws", 1)
}

fn carrying(pass: Option<String>) -> Vec<(String, String)> {
    let header = |pass| (wire::READ_HEADER.to_owned(), pass);
    pass.map(header).into_iter().collect()
}

fn undecoded(sentence: &str) -> Error {
    Error::Decode(Refusal::new(abi::reason::PROTOCOL, sentence))
}

async fn answered<T: BorshDeserialize>(
    sent: impl std::future::Future<Output = Result<net::Answer>>,
) -> Result<T> {
    let body = accepted(sent.await?).await?.bytes().await?;
    abi::decode(&body).map_err(Error::Decode)
}

async fn accepted(answer: net::Answer) -> Result<net::Answer> {
    let status = answer.status();
    if status == 200 {
        return Ok(answer);
    }
    let plain = answer.plain();
    let body = answer.bytes().await?;
    Err(refusal(status, plain, &body))
}

/// What a node answers a closed setup ask: its closed answer, or the start of it that takes asks,
/// where the ask was closed for another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetUp {
    Answered(Vec<u8>),
    AnotherRun(Vec<u8>),
}

/// `body` posted to an address that is no node's, with nothing beside it that says who sends it: the answer's
/// status.
pub async fn post_elsewhere(url: &str, body: Vec<u8>) -> Result<u16> {
    let answer = net::Net::new(Some((READ_CONNECT, READ_IDLE)))
        .post(url, body)
        .await?;
    Ok(answer.status())
}

fn set_up(status: u16, body: Vec<u8>) -> Result<SetUp> {
    match status {
        200 => Ok(SetUp::Answered(body)),
        409 => Ok(SetUp::AnotherRun(body)),
        status => Err(Error::Failed {
            status,
            sentence: String::from_utf8_lossy(&body).into_owned(),
        }),
    }
}

pub(crate) fn refusal(status: u16, plain: bool, body: &[u8]) -> Error {
    let as_a_node_says_it = plain || body.is_empty();
    match (status, abi::decode(body)) {
        (400, Ok(refusal)) => Error::Refused(refusal),
        _ if as_a_node_says_it => Error::Failed {
            status,
            sentence: String::from_utf8_lossy(body).into_owned(),
        },
        _ => Error::NotANode { status },
    }
}

/// A key that signs with fixed bytes, for the tests that read a frame's
/// shape, not its proof.
#[cfg(all(test, not(target_family = "wasm")))]
pub(crate) struct FixedSigner;

#[cfg(all(test, not(target_family = "wasm")))]
impl Signer for FixedSigner {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        vec![1; 32]
    }

    fn sign<'a>(
        &'a self,
        _: &'a [u8],
        _: &'a [u8],
    ) -> rt::Fut<'a, std::result::Result<Vec<u8>, SignError>> {
        Box::pin(std::future::ready(Ok(vec![2; 64])))
    }
}

/// As `FixedSigner`, by the key every byte of which is this one.
#[cfg(all(test, not(target_family = "wasm")))]
struct SeatedSigner(u8);

#[cfg(all(test, not(target_family = "wasm")))]
impl Signer for SeatedSigner {
    fn scheme(&self) -> abi::Scheme {
        FixedSigner.scheme()
    }

    fn public_key(&self) -> Vec<u8> {
        vec![self.0; 32]
    }

    fn sign<'a>(
        &'a self,
        _: &'a [u8],
        _: &'a [u8],
    ) -> rt::Fut<'a, std::result::Result<Vec<u8>, SignError>> {
        Box::pin(std::future::ready(Ok(vec![2; 64])))
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    mod offered;
    mod tells;

    use super::*;

    /// One request off a socket, its body read whole whether sent by
    /// length or chunked (an upload is chunked), then `answer` with 200.
    async fn served_once(listener: tokio::net::TcpListener, answer: Vec<u8>) -> (String, Vec<u8>) {
        served(&listener, "200 OK", &answer).await
    }

    async fn served(
        listener: &tokio::net::TcpListener,
        status: &str,
        answer: &[u8],
    ) -> (String, Vec<u8>) {
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
        let (stream, _) = listener.accept().await.unwrap();
        let mut stream = tokio::io::BufReader::new(stream);
        let mut head = String::new();
        let (mut length, mut chunked) = (0, false);
        loop {
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            if line == "\r\n" {
                break;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(value) = lower.strip_prefix("content-length:") {
                length = value.trim().parse().unwrap();
            }
            chunked |= lower.starts_with("transfer-encoding:") && lower.contains("chunked");
            head.push_str(&line);
        }
        let mut body = vec![0; length];
        stream.read_exact(&mut body).await.unwrap();
        while chunked {
            let mut size = String::new();
            stream.read_line(&mut size).await.unwrap();
            let size = usize::from_str_radix(size.trim(), 16).unwrap();
            let mut chunk = vec![0; size + 2];
            stream.read_exact(&mut chunk).await.unwrap();
            body.extend_from_slice(&chunk[..size]);
            chunked = size > 0;
        }
        let reply = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            answer.len()
        );
        stream.write_all(reply.as_bytes()).await.unwrap();
        stream.write_all(answer).await.unwrap();
        (head, body)
    }

    fn pass_in(request: &str) -> Option<&str> {
        request.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            let carried = name.eq_ignore_ascii_case(wire::READ_HEADER);
            carried.then(|| value.trim())
        })
    }

    #[test]
    fn the_setup_channel_refuses_in_its_own_plain_words() {
        let older = set_up(400, b"the ask is not a setup ask".to_vec());
        let said = matches!(
            &older,
            Err(Error::Failed { status: 400, sentence }) if sentence == "the ask is not a setup ask"
        );
        assert!(said, "{older:?}");
        let answered = set_up(200, vec![7]);
        assert!(
            matches!(&answered, Ok(SetUp::Answered(body)) if body == &[7]),
            "{answered:?}"
        );
        let run = vec![200; 16];
        let another = set_up(409, run.clone());
        assert!(
            matches!(&another, Ok(SetUp::AnotherRun(named)) if *named == run),
            "{another:?}"
        );
    }

    #[test]
    fn only_a_decoded_refusal_is_the_nodes_and_any_other_page_is_a_lost_connection() {
        let refused = abi::encode(&Refusal::new(abi::reason::UNAUTHORIZED, "no"));
        assert!(refusal(400, false, &refused).refused_by_the_node());
        let page = b"<html>Sign in to the hotel's network</html>";
        for (status, plain, body) in [
            (400, false, &page[..]),
            (403, false, &page[..]),
            (403, true, b"forbidden"),
            (404, false, &page[..]),
            (502, false, &page[..]),
        ] {
            let answered = refusal(status, plain, body);
            assert!(!answered.refused_by_the_node(), "{answered}");
        }
        let undecoded = Error::Decode(Refusal::new(abi::reason::PROTOCOL, "cut short"));
        assert!(!undecoded.refused_by_the_node());
    }

    fn read_by_a_signer(listener: &tokio::net::TcpListener, anchor: Tip) -> Client {
        let readers: Readers = std::sync::Arc::new(|_: &str| {
            let signer: std::sync::Arc<dyn Signer> = std::sync::Arc::new(FixedSigner);
            signer
        });
        let base = format!("http://{}", listener.local_addr().unwrap());
        let client = Client::new(base).reading_as(readers);
        client.session.known().network = Some("net".into());
        client.heard(anchor);
        client
    }

    #[tokio::test]
    async fn a_read_carries_its_readers_pass_until_the_pass_ages_out() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let anchor = Tip {
            height: 5,
            id: [4; 32],
        };
        let client = read_by_a_signer(&listener, anchor);
        let base = client.endpoint().to_owned();
        let served = tokio::spawn(served_once(listener, abi::encode(&7u8)));
        assert_eq!(client.prove::<u8, u8>(&1).await.unwrap(), 7);
        let (head, _) = served.await.unwrap();
        assert_eq!(head.split(' ').nth(1), Some(route::PROVE));
        let pass = pass_in(&head).unwrap();
        let frame: Frame = abi::decode(&hex::hex_decode(pass).unwrap()).unwrap();
        assert_eq!(frame.body.anchor, anchor);
        assert_eq!(frame.body.network, b"net");
        assert_eq!(frame.body.signer, [1; 32]);
        let last = anchor.height + wire::ANCHOR_WINDOW - 1;
        client.heard(Tip {
            height: last,
            id: [5; 32],
        });
        assert_eq!(client.pass().await.unwrap().unwrap().signed, pass);
        let aged = Tip {
            height: last + 1,
            id: [6; 32],
        };
        client.heard(aged);
        let renewed = client.pass().await.unwrap().unwrap().signed;
        let frame: Frame = abi::decode(&hex::hex_decode(&renewed).unwrap()).unwrap();
        assert_eq!(frame.body.anchor, aged);
        assert!(Client::new(base).pass().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_read_carries_the_pass_of_the_key_that_reads_now() {
        let seated = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(1));
        let seat = seated.clone();
        let readers: Readers = std::sync::Arc::new(move |_: &str| {
            let signer: std::sync::Arc<dyn Signer> = std::sync::Arc::new(SeatedSigner(
                seat.load(std::sync::atomic::Ordering::Relaxed),
            ));
            signer
        });
        let client = Client::new("http://127.0.0.1:1").reading_as(readers);
        client.session.known().network = Some("net".into());
        client.heard(Tip {
            height: 5,
            id: [4; 32],
        });
        let read_by = async || {
            let pass = client.pass().await.unwrap().unwrap().signed;
            let frame: Frame = abi::decode(&hex::hex_decode(&pass).unwrap()).unwrap();
            frame.body.signer
        };
        assert_eq!(read_by().await, [1; 32]);
        seated.store(2, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            read_by().await,
            [2; 32],
            "the key that read before signs on"
        );
    }

    #[tokio::test]
    async fn whom_the_node_refuses_is_told_by_the_key_that_read_and_what_it_was_to_this_device() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let readers: Readers = std::sync::Arc::new(|_: &str| {
            let signer: std::sync::Arc<dyn Signer> = std::sync::Arc::new(SeatedSigner(1));
            signer
        });
        let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let hears = told.clone();
        let refusals = move |key: &[u8]| {
            hears.lock().unwrap().push(key.to_vec());
            (key == [2; 32]).then(|| SignError(Phrase::as_is("the key is not open yet")))
        };
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()))
            .reading_as(readers)
            .telling_refusals(std::sync::Arc::new(refusals));
        client.session.known().network = Some("net".into());
        client.heard(Tip {
            height: 5,
            id: [4; 32],
        });
        let of_the_reader = abi::reason::UNAUTHORIZED;
        let answers = [of_the_reader, of_the_reader, abi::reason::PROTOCOL]
            .map(|reason| abi::encode(&Refusal::new(reason, "no")));
        let node = tokio::spawn(async move {
            for answer in answers {
                served(&listener, "400 Bad Request", &answer).await;
            }
        });
        let its_own = client.prove::<u8, u8>(&1).await;
        assert!(matches!(its_own, Err(Error::Refused(_))), "{its_own:?}");
        let signer = SeatedSigner(2);
        for is_of_the_reader in [true, false] {
            let asked = client.query(Layer::Confirmed, &signer, b"net", "chat", Vec::new());
            let refused = asked.await.unwrap_err();
            let is_a_stand_ins = matches!(refused, Asked::Node(Error::StandIn(_)));
            assert_eq!(is_a_stand_ins, is_of_the_reader, "{refused:?}");
        }
        node.await.unwrap();
        assert_eq!(*told.lock().unwrap(), [[1; 32], [2; 32]]);
    }

    #[tokio::test]
    async fn a_watch_whose_pass_aged_out_opens_again_on_a_fresh_one() {
        use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let readers: Readers = std::sync::Arc::new(|_: &str| {
            let signer: std::sync::Arc<dyn Signer> = std::sync::Arc::new(FixedSigner);
            signer
        });
        let base = format!("http://{}", listener.local_addr().unwrap());
        let client = Client::new(base).reading_as(readers);
        client.session.known().network = Some("net".into());
        let slept = Tip {
            height: 5,
            id: [4; 32],
        };
        client.heard(slept);
        client.heard_capabilities(Default::default());
        let fresh = Status {
            network: "net".into(),
            time: 1,
            block_time_ms: 1000,
            epoch_length: 3,
            height: 900,
            tip: [5; 32],
            root: abi::Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: wire::NODE_CONTRACT,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([(abi::role::IDENTITY, "identity")]),
        };
        let answers = [
            ("404 Not Found", Vec::new()),
            (
                "400 Bad Request",
                abi::encode(&Refusal::new(abi::reason::ANCHOR, "aged")),
            ),
            ("200 OK", abi::encode(&fresh)),
            (
                "400 Bad Request",
                abi::encode(&Refusal::new(abi::reason::PROTOCOL, "stop")),
            ),
        ];
        let served = tokio::spawn(async move {
            let mut asked = Vec::new();
            for (status, body) in answers {
                let (stream, _) = listener.accept().await.unwrap();
                let mut stream = tokio::io::BufReader::new(stream);
                let mut request = String::new();
                stream.read_line(&mut request).await.unwrap();
                while stream.read_line(&mut request).await.unwrap() > 2 {}
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(&body).await.unwrap();
                asked.push(request);
            }
            asked
        });
        let refused = client
            .watch("speech", wire::Writes::Every)
            .await
            .err()
            .unwrap();
        assert!(
            matches!(&refused, Error::Refused(refusal) if refusal.reason == abi::reason::PROTOCOL),
            "{refused}"
        );
        let asked = served.await.unwrap();
        let anchor_of = |request: &str| {
            let watched = format!("{}/speech?keys", route::WATCH);
            assert_eq!(request.split(' ').nth(1), Some(watched.as_str()));
            let pass = pass_in(request).unwrap();
            let frame: Frame = abi::decode(&hex::hex_decode(pass).unwrap()).unwrap();
            frame.body.anchor
        };
        assert!(asked[0].starts_with(&format!("GET {} ", route::CAPABILITIES)));
        assert_eq!(anchor_of(&asked[1]), slept);
        assert!(asked[2].starts_with(&format!("GET {} ", route::STATUS)));
        assert_eq!(anchor_of(&asked[3]), fresh.anchor());
    }

    #[tokio::test]
    async fn a_blob_upload_part_is_the_frame_by_its_length_where_it_starts_then_each_blob_in_order()
    {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let held = abi::encode(&PartPut::Held(23));
        let served = tokio::spawn(served_once(listener, held));
        let blobs = [b"chunk 3\0abc".to_vec(), b"chunk 0\0".to_vec()];
        let answer = client
            .put_part(&[7; 300], 4, futures::stream::iter(blobs.clone().map(Ok)))
            .await
            .unwrap();
        assert_eq!(answer, PartPut::Held(23));
        let (head, body) = served.await.unwrap();
        assert!(head.starts_with("POST /v1/blob/put/part "), "{head}");
        let mut sent = 300u32.to_le_bytes().to_vec();
        sent.extend([7; 300]);
        sent.extend(4u64.to_le_bytes());
        sent.extend(blobs.concat());
        assert_eq!(body, sent);
    }

    /// A client, and the node it asks: a socket whose one connection
    /// `answer` serves once it was asked something.
    async fn reading<F: Future<Output = ()> + Send + 'static>(
        answer: impl FnOnce(tokio::net::TcpStream) -> F + Send + 'static,
    ) -> Client {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            stream.peek(&mut [0]).await.unwrap();
            answer(stream).await
        });
        client
    }

    /// Stops the clock until what it returns is dropped: `advance` alone
    /// moves it. A paused clock moves itself whenever the runtime waits,
    /// except while a blocking task runs.
    pub(crate) fn stopped_clock() -> std::sync::mpsc::Sender<()> {
        tokio::time::pause();
        let (stopped, dropped) = std::sync::mpsc::channel();
        tokio::task::spawn_blocking(move || dropped.recv());
        stopped
    }

    /// A blob read the node takes and never answers gives up once nothing
    /// has come for the idle deadline: a transport failure, not a wait for
    /// good.
    #[tokio::test]
    async fn a_blob_read_gives_up_on_a_node_that_says_nothing() {
        let _stopped = stopped_clock();
        let (asked, node) = tokio::sync::oneshot::channel();
        let client = reading(|stream| async move { asked.send(stream).unwrap() }).await;
        let mut read = std::pin::pin!(client.blob(BlobId::Sha256([0; 32])));
        let _silent = tokio::select! {
            read = &mut read => panic!("{read:?}"),
            node = node => node.unwrap(),
        };
        tokio::time::advance(READ_IDLE / 2).await;
        assert!(futures::poll!(&mut read).is_pending(), "gave up early");
        tokio::time::advance(READ_IDLE).await;
        let read = read.await;
        assert!(matches!(read, Err(Error::Transport(_))), "{read:?}");
    }

    // A body cut short after its head says why, not only that the body did
    // not read: reqwest's causes come with its own words.
    #[tokio::test]
    async fn a_body_cut_short_says_its_cause() {
        use tokio::io::AsyncWriteExt as _;
        let client = reading(|mut stream| async move {
            let head = "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n";
            stream.write_all(head.as_bytes()).await.unwrap();
            stream.write_all(&[1; 10]).await.unwrap();
        })
        .await;
        let read = client.blob(BlobId::Sha256([0; 32])).await;
        let Err(Error::Transport(why)) = read else {
            panic!("{read:?}");
        };
        let sentence = why.english();
        let step = "error decoding response body: ";
        assert!(sentence.starts_with(step), "{sentence}");
        assert!(sentence.len() > step.len(), "{sentence}");
    }

    /// A blob that keeps coming, a byte at a time, for longer than the idle
    /// deadline is read whole: the deadline is on silence, not on the read.
    #[tokio::test]
    async fn a_slow_blob_that_keeps_coming_is_read_whole() {
        use tokio::io::AsyncWriteExt as _;
        let _stopped = stopped_clock();
        let blob = vec![7u8; 6];
        let sent = abi::encode(&Some(blob.clone()));
        let (opening, bytes) = sent.split_at(sent.len() - blob.len());
        let (asked, node) = tokio::sync::oneshot::channel();
        let client = reading(|stream| async move { asked.send(stream).unwrap() }).await;
        let opened = async {
            let mut node = node.await.unwrap();
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", sent.len());
            node.write_all(head.as_bytes()).await.unwrap();
            node.write_all(opening).await.unwrap();
            node
        };
        let (read, mut node) = tokio::join!(client.blob_stream(BlobId::Sha256([0; 32])), opened);
        let mut read = read.unwrap().unwrap();
        for byte in bytes {
            let mut piece = std::pin::pin!(read.next());
            assert!(futures::poll!(&mut piece).is_pending());
            tokio::time::advance(READ_IDLE * 3 / 4).await;
            node.write_all(&[*byte]).await.unwrap();
            assert_eq!(piece.await.unwrap().as_deref(), Some(&[*byte][..]));
        }
        assert!(read.next().await.unwrap().is_none());
    }

    /// A blob streamed is the framed bytes as they come, in pieces; one
    /// that ends before the length its answer gave fails, never reads as
    /// whole.
    #[tokio::test]
    async fn a_blob_streams_in_pieces_and_a_short_one_fails() {
        use tokio::io::AsyncWriteExt as _;
        let answering = |sent: Vec<u8>| async move {
            let (took, mut taken) = tokio::sync::mpsc::unbounded_channel::<()>();
            let client = reading(|mut stream| async move {
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", sent.len());
                let (first, rest) = sent.split_at(sent.len().div_ceil(2));
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(first).await.unwrap();
                taken.recv().await;
                stream.write_all(rest).await.unwrap();
            })
            .await;
            (client, took)
        };
        let read = |sent: Vec<u8>| async move {
            let (client, took) = answering(sent).await;
            let mut stream = client.blob_stream(BlobId::Sha256([0; 32])).await?.unwrap();
            let mut pieces = Vec::new();
            while let Some(piece) = stream.next().await? {
                pieces.push(piece);
                let _ = took.send(());
            }
            Ok::<_, Error>(pieces)
        };
        let blob = b"program 9\0\0asm\x01\0\0\0!".to_vec();
        let whole = abi::encode(&Some(blob.clone()));
        let pieces = read(whole.clone()).await.unwrap();
        assert!(pieces.len() > 1, "{pieces:?}");
        assert_eq!(pieces.concat(), blob);
        let short = whole[..whole.len() - 2].to_vec();
        assert!(matches!(read(short).await, Err(Error::Decode(_))));
        let (none, _took) = answering(abi::encode(&None::<Vec<u8>>)).await;
        assert!(
            none.blob_stream(BlobId::Sha256([0; 32]))
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_whole_blob_read_preserves_the_single_response_contract() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let id = BlobId::Sha256([0; 32]);
        for held in [Some(b"program 3\0abc".to_vec()), Some(Vec::new()), None] {
            let sent = abi::encode(&held);
            let request_len = abi::encode(&id).len();
            let client = reading(move |mut stream| async move {
                let mut request = Vec::new();
                loop {
                    assert_ne!(stream.read_buf(&mut request).await.unwrap(), 0);
                    let head = request.windows(4).position(|part| part == b"\r\n\r\n");
                    if head.is_some_and(|head| request.len() >= head + 4 + request_len) {
                        break;
                    }
                }
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", sent.len());
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(&sent).await.unwrap();
            })
            .await;
            assert_eq!(client.blob(id).await.unwrap(), held);
        }
    }

    #[tokio::test]
    async fn a_single_blob_counts_its_real_header_and_body_once() {
        let body = b"program 3\0abc".to_vec();
        let wire = abi::encode(&Some(body.clone()));
        for size in 1..=wire.len() {
            let mut chunks = vec![Ok(Bytes::new())];
            chunks.extend(
                wire.chunks(size)
                    .map(|part| Ok(Bytes::copy_from_slice(part))),
            );
            chunks.push(Ok(Bytes::new()));
            let mut blob = BlobStream::of(futures::stream::iter(chunks).boxed())
                .await
                .unwrap()
                .unwrap();
            let mut read = Vec::new();
            while let Some(piece) = blob.next().await.unwrap() {
                read.extend_from_slice(&piece);
            }
            assert_eq!(read, body);
            assert_eq!(blob.blob.received, wire.len() as u64);
        }
    }

    #[tokio::test]
    async fn a_single_blob_rejects_short_and_excess_bodies() {
        let wire = abi::encode(&Some(b"abc".to_vec()));
        let mut excess = wire.clone();
        excess.push(0);
        let mut blob = BlobStream::of(futures::stream::iter([Ok(Bytes::from(excess))]).boxed())
            .await
            .unwrap()
            .unwrap();
        assert!(blob.next().await.is_err());
        let cut = wire[..wire.len() - 1].to_vec();
        let mut blob =
            BlobStream::of(futures::stream::iter([Ok(Bytes::from(cut.clone()))]).boxed())
                .await
                .unwrap()
                .unwrap();
        assert_eq!(blob.next().await.unwrap().unwrap().as_ref(), b"ab");
        assert!(blob.next().await.is_err());
        assert_eq!(blob.blob.received, cut.len() as u64);
        for bad in [vec![], vec![1], vec![2], vec![0, 1]] {
            assert!(abi::decode::<Option<Vec<u8>>>(&bad).is_err());
            assert!(
                BlobStream::of(futures::stream::iter([Ok(Bytes::from(bad))]).boxed())
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn a_blobs_answer_reads_the_same_whatever_its_pieces() {
        let (first, second) = (b"program 3\0abc".to_vec(), b"program 1\0z".to_vec());
        let answer = [
            3u32.to_le_bytes().to_vec(),
            abi::encode(&Some(first.clone())),
            vec![0],
            abi::encode(&Some(second.clone())),
        ]
        .concat();
        let streamed = |bytes: Vec<u8>, size: usize| {
            let chunks: Vec<Result<Bytes>> = bytes
                .chunks(size)
                .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
                .collect();
            BlobsStream::of(futures::stream::iter(chunks).boxed())
        };
        for size in 1..=answer.len() {
            let mut blobs = streamed(answer.clone(), size).await.unwrap();
            let mut read = Vec::new();
            while let Some(held) = blobs.next_blob().await.unwrap() {
                let mut bytes = Vec::new();
                while let Some(piece) = blobs.piece().await.unwrap() {
                    bytes.extend_from_slice(&piece);
                }
                read.push(held.then_some(bytes));
            }
            assert_eq!(blobs.received, answer.len() as u64);
            assert_eq!(
                read,
                [Some(first.clone()), None, Some(second.clone())],
                "pieces of {size}"
            );
        }
        let mut cut = streamed(answer[..answer.len() - 1].to_vec(), 4)
            .await
            .unwrap();
        assert_eq!(cut.next_blob().await.unwrap(), Some(true));
        assert_eq!(cut.next_blob().await.unwrap(), Some(false));
        assert_eq!(cut.next_blob().await.unwrap(), Some(true));
        let ended = loop {
            match cut.piece().await {
                Ok(Some(_)) => continue,
                other => break other,
            }
        };
        assert!(matches!(ended, Err(Error::Decode(_))));
        let mut longer = streamed([answer.clone(), vec![9]].concat(), 5)
            .await
            .unwrap();
        for _ in 0..3 {
            longer.next_blob().await.unwrap();
        }
        assert!(matches!(longer.next_blob().await, Err(Error::Decode(_))));
    }

    #[tokio::test]
    async fn a_watch_carries_asks_out_and_pushes_in_and_a_node_without_it_answers_404() {
        tokio::time::timeout(LIBTEST_SLOW_MARK, a_watch_carries_both_ways())
            .await
            .expect("the watch test was still waiting at libtest's slow-test mark");
    }

    const LIBTEST_SLOW_MARK: Duration = Duration::from_secs(60);

    async fn a_watch_carries_both_ways() {
        use futures::SinkExt as _;
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio_tungstenite::tungstenite::Message;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        client.heard_capabilities(Default::default());
        let pushed = Pushed::Answer {
            id: 1,
            height: 4,
            outcome: wire::Outcome::Answered(vec![7]),
        };
        let sent = pushed.clone();
        async fn names_flushed(listener: &tokio::net::TcpListener) {
            let (mut stream, _) = listener.accept().await.unwrap();
            let (mut asked, mut byte) = (Vec::new(), [0; 1]);
            while !asked.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).await.unwrap();
                asked.push(byte[0]);
            }
            let names = abi::encode(&vec![capabilities::FLUSHED.to_owned()]);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                names.len()
            );
            stream.write_all(head.as_bytes()).await.unwrap();
            stream.write_all(&names).await.unwrap();
        }
        let served = tokio::spawn(async move {
            names_flushed(&listener).await;
            let (stream, _) = listener.accept().await.unwrap();
            let mut peeked = [0; 512];
            let line = loop {
                let read = stream.peek(&mut peeked).await.unwrap();
                let head = String::from_utf8_lossy(&peeked[..read]).into_owned();
                if let Some((line, _)) = head.split_once("\r\n") {
                    break line.to_owned();
                }
            };
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let asked = socket.next().await.unwrap().unwrap().into_data();
            socket
                .send(Message::Binary(abi::encode(&sent)))
                .await
                .unwrap();
            socket.close(None).await.unwrap();
            while socket.next().await.is_some() {}
            drop(socket);
            names_flushed(&listener).await;
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut head = Vec::new();
            let mut byte = [0; 1];
            while !head.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).await.unwrap();
                head.push(byte[0]);
            }
            let refused = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
            stream.write_all(refused).await.unwrap();
            (line, asked)
        });
        let (watching, mut heard) = client.watch("chat", wire::Writes::Every).await.unwrap();
        let ask = Watch::Ask {
            id: 1,
            frame: vec![9],
        };
        assert!(watching.send(ask.clone()));
        assert_eq!(heard.next().await.unwrap().unwrap(), Heard::Stands);
        let answer = heard.next().await.unwrap().unwrap();
        assert_eq!(answer, Heard::Pushed(pushed));
        assert!(heard.next().await.is_none(), "the node's close ends it");
        let refused = client.watch("chat", wire::Writes::Every).await.err();
        assert!(
            matches!(refused, Some(Error::Failed { status: 404, .. })),
            "{refused:?}"
        );
        let (path, asked) = served.await.unwrap();
        assert_eq!(path, "GET /v1/watch/chat?keys&flushed HTTP/1.1");
        assert_eq!(asked, abi::encode(&ask));
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod range_tests;

ducktape_locale::sentences!();
