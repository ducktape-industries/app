//! The `/v1` surface `noded` serves, borsh in and out, and the signed frame
//! every write and query carries.
//!
//! The types here mirror `crates/noded/src/wire.rs` and
//! `crates/kernel/node/src/frame.rs` on the kernel branch field for field.
//! They are copied, not linked, because the daemon's crates carry the whole
//! kernel (host, state, consensus) and a client has no use for it.
//! ponytail: a `noded-wire` leaf crate in ducktape would end the copy; ask
//! for one when a field moves.
//!
//! Nothing here knows a program. A target is whatever string the caller
//! hands over.

use abi::{ProgramId, Root};
use borsh::{BorshDeserialize, BorshSerialize};

use crate::{SignError, Signer};

pub mod storage;
pub mod traffic;

pub const NODE_CONTRACT: u32 = 13;
pub const FRAME_NAMESPACE: &[u8] = b"ducktape:frame";
pub const QUERY_NAMESPACE: &[u8] = b"ducktape:query";
pub const EGRESS_READ_NAMESPACE: &[u8] = b"ducktape:egress-read";
pub const READ_NAMESPACE: &[u8] = b"ducktape:read";
pub const READ_PARAM: &str = "read";

pub mod route {
    pub const STATUS: &str = "/v1/status";
    pub const CAPABILITIES: &str = "/v1/capabilities";
    pub const SUBMIT: &str = "/v1/submit";
    pub const QUERY: &str = "/v1/query";
    /// An off-chain read of a shared egress service: a frame signed under
    /// [`super::EGRESS_READ_NAMESPACE`], answered [`super::Fetched`].
    pub const EGRESS_READ: &str = "/v1/egress/read";
    pub const BLOB_GET: &str = "/v1/blob/get";
    /// A blob upload: a signed blobs-role `Put` and the bytes it names.
    pub const BLOB_PUT: &str = "/v1/blob/put";
    /// `/v1/changes/<program>[?keys]`: a websocket of each block's writes
    /// to the program (`?keys`: the keys alone), a ping carrying the block's
    /// height for a block that wrote nothing there and for each epoch's last
    /// block. A client that answers no ping for a whole epoch is cut.
    pub const CHANGES: &str = "/v1/changes";
    pub const HEADS: &str = "/v1/heads";
    pub const BLOCKS: &str = "/v1/blocks";
    pub const PROVE: &str = "/v1/prove";
    pub const BLOCK: &str = "/v1/block";
    pub const TX: &str = "/v1/tx";
    pub const BLOCK_FACTS: &str = "/v1/blocks/facts";
    pub const TXS: &str = "/v1/txs";
    pub const NETWORK: &str = "/v1/network";
    pub const TRAFFIC: &str = "/v1/traffic";
    pub const STORAGE: &str = "/v1/storage";
    /// The UDP port the node takes live sessions on (`live_wire::PORT_ROUTE`).
    pub const LIVE_PORT: &str = "/v1/live/port";
    /// The live session's websocket (`live_wire::ROUTE`).
    pub const LIVE: &str = "/v1/live";
    pub const BLOBS: &str = "/v1/blobs";
    pub const BLOBS_RANGES: &str = "/v1/blobs/ranges";
    pub const WATCH: &str = "/v1/watch";
    pub const SETUP: &str = "/v1/setup";
    pub const MODEL_ACCOUNTS: &str = "/v1/model/accounts";
    pub const CATALOG: &str = "/v1/catalog";
    pub const CATALOG_PUT: &str = "/v1/catalog/put";
    pub const CONSENT: &str = "/v1/consent";
}

/// What an off-chain egress read asks of a shared service: the GET's path and a byte range.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ReadAsk {
    pub path: String,
    pub offset: u64,
    pub limit: u64,
}

/// A shared service's answer to a read: the bytes from the asked offset and where the next read starts.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Fetched {
    pub status: u16,
    pub content_type: Option<String>,
    pub total: Option<u64>,
    pub body: Vec<u8>,
    pub next: Option<u64>,
}

/// The kernel's table of recent blocks (`host::RECENT`): every block
/// writes it, so its changes (`/v1/changes/$recent`) come once a block.
pub const RECENT: &str = "$recent";

/// The target a model accounts ask is signed for.
pub const MODEL_ACCOUNTS: &str = "$model-accounts";
pub const CONSENT: &str = "$consent";

/// The network an unfounded node is asked to found.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Found {
    pub network: String,
    pub time: u64,
    pub founder: Vec<u8>,
    pub halo: String,
    pub services: Vec<String>,
    pub picked: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ConsentAsk {
    pub account: u64,
    pub generation: u64,
    pub expires_at: u64,
    pub key: ConsentKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum ConsentKey {
    Node,
    Machine,
}

pub fn compute_service(node: &[u8]) -> String {
    format!(
        "compute-{}",
        crate::hex::hex_encode(node.get(..4).unwrap_or(node))
    )
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Consented {
    pub key: Vec<u8>,
    pub proof: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct CatalogAsk {
    pub after: Option<String>,
    pub limit: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct CatalogPage {
    pub offered: Vec<Offered>,
    pub next: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Offered {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub roles: Vec<String>,
    pub view: bool,
    pub founded: bool,
    pub required: bool,
    pub needs: Vec<String>,
    pub needed_by: Vec<String>,
    pub code: abi::BlobId,
    pub code_len: u64,
    pub params: Vec<u8>,
}

/// The network an unset node is asked to join as a halo node: the node it reads the chain from,
/// and the key of the account that keeps its model accounts.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Join {
    pub node: String,
    pub operator: Vec<u8>,
}

/// A page of the onboarding the release channel's newest programs pack carries, after a path.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct OnboardingAsk {
    pub after: Option<String>,
    pub limit: u32,
}

/// The onboarding's files in path order, and the last one's path when more follow.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct OnboardingPage {
    pub files: Vec<OnboardingFile>,
    pub next: Option<String>,
}

/// One onboarding file, by its path under the pack's `onboarding/`.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct OnboardingFile {
    pub path: String,
    pub bytes: Vec<u8>,
}

/// An ask on an unfounded node's setup channel.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum SetupAsk {
    /// The node's keys and where members could reach it.
    Facts,
    /// Found the network.
    Found(Found),
    Accounts(AccountsAsk),
    /// Join a network that runs already, as its halo node.
    Join(Join),
    Catalog,
    /// A page of what Start seeds a new network with.
    Onboarding(OnboardingAsk),
}

/// What the setup channel answers.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum SetupAnswer {
    /// The node's key and its halo address candidates.
    Facts {
        node: Vec<u8>,
        halo: Vec<String>,
    },
    /// Founded: the node runs the network now.
    Founded {
        node: Vec<u8>,
        machine: Option<Vec<u8>>,
    },
    /// Not founded, and why.
    Refused(String),
    Accounts(AccountsAnswer),
    /// Joined: the node serves the network's egress as a halo node now.
    Joined {
        node: Vec<u8>,
    },
    Catalog(Vec<Offered>),
    Onboarding(OnboardingPage),
}

/// A secret as an age file sealed to the one-time recipient the node handed out for it.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Sealed {
    pub to: [u8; 32],
    pub file: Vec<u8>,
}

/// An ask on the model accounts a node serves.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum AccountsAsk {
    /// A page of the accounts, after a name.
    List {
        after: Option<String>,
        limit: Option<u32>,
    },
    /// An account a key opens.
    AddKey {
        name: String,
        service: String,
        base: String,
        header: String,
        key: Sealed,
        headers: Vec<(String, String)>,
    },
    /// A browser login begun from the provider's facts.
    BeginLogin {
        facts: String,
    },
    /// A login finished with what the sign-in page showed.
    FinishLogin {
        login: String,
        pasted: Sealed,
    },
    /// An account removed.
    Remove {
        name: String,
    },
    Caught {
        login: String,
    },
    LocalTools {
        service: String,
        dir: Option<String>,
        manager: u64,
        agents: Vec<u64>,
    },
    /// A one-time recipient to seal one secret to.
    Recipient,
    Held {
        after: Option<String>,
        limit: Option<u32>,
    },
    MembersAdd {
        add: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, BorshSerialize, BorshDeserialize)]
pub enum Asker {
    Operator,
    Member(u64),
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct HeldAccount {
    pub name: String,
    pub service: String,
    pub base: String,
    pub kind: String,
    pub owner: Option<u64>,
    pub needs_login: bool,
}

/// A model account as a list names it.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct ListedAccount {
    pub name: String,
    pub service: String,
    pub base: String,
    pub kind: String,
}

/// What the model accounts endpoint answers.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum AccountsAnswer {
    /// A page of accounts.
    Accounts {
        accounts: Vec<ListedAccount>,
        next: Option<String>,
    },
    /// A login begun: the page to sign in at.
    Begun {
        login: String,
        url: String,
    },
    /// An account added.
    Added {
        name: String,
    },
    /// An account removed.
    Removed {
        name: String,
    },
    LocalTools {
        service: Option<String>,
    },
    /// The one-time recipient the node waits on for one secret.
    Recipient {
        recipient: [u8; 32],
    },
    Held {
        accounts: Vec<HeldAccount>,
        next: Option<String>,
        asker: Asker,
        members_add: bool,
    },
    MembersAdd {
        add: bool,
    },
}

/// `host::Layer`: which state a read sees.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Layer {
    Confirmed,
    Preconfirmed,
    /// The confirmed state and the predicted frames whose ops flush.
    Flushed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Tip {
    pub height: u64,
    pub id: [u8; 32],
}

/// A fresh salt for a write's frame: two writes of the same bytes are two
/// transactions.
pub fn salt() -> u64 {
    rand::random()
}

static CLIENT: std::sync::OnceLock<String> = std::sync::OnceLock::new();

pub fn name_client(client: String) {
    let _ = CLIENT.set(client);
}

pub fn client() -> Option<String> {
    CLIENT.get().cloned()
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Body {
    /// The signer's scheme: a device key is `Ed25519`, a passkey
    /// `Secp256r1`. The node decodes it as core's `KeyScheme`, whose three
    /// tags are `abi::Scheme`'s first three (0, 1, 2), so a body never
    /// carries `Bls12381`.
    pub scheme: abi::Scheme,
    pub signer: Vec<u8>,
    pub network: Vec<u8>,
    pub anchor: Tip,
    pub salt: Option<u64>,
    pub target: String,
    pub payload: Vec<u8>,
    pub client: Option<String>,
}

/// How many blocks after its anchor a frame may still be carried: core's
/// `host::ANCHOR_WINDOW` (`Tip::anchors`; the node's pool drops a frame
/// once it ages out). The client links no core crate, so it is said here,
/// once, beside the frame it bounds.
pub const ANCHOR_WINDOW: u64 = 256;

impl Body {
    /// What the signer signs under [`FRAME_NAMESPACE`].
    pub fn preimage(&self) -> Vec<u8> {
        abi::encode(self)
    }

    /// The id a block carries this frame under (a `Tx.hash`, what
    /// `chain.tx` looks up): core's `host::Submission::id`, the sha256 of
    /// the borsh of the body's submission, which is the body without its
    /// scheme and network.
    pub fn id(&self) -> [u8; 32] {
        use sha2::Digest as _;
        let submission = (
            &self.signer,
            &self.anchor,
            &self.salt,
            &self.target,
            &self.payload,
            &self.client,
        );
        sha2::Sha256::digest(abi::encode(&submission)).into()
    }

    /// The last height a block may carry this frame at: its anchor plus
    /// [`ANCHOR_WINDOW`]. Past it with the frame in no block, it lapsed.
    pub fn until(&self) -> u64 {
        self.anchor.height + ANCHOR_WINDOW
    }
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Frame {
    pub body: Body,
    pub proof: Vec<u8>,
}

impl Frame {
    pub async fn sign(
        signer: &dyn Signer,
        network: &[u8],
        anchor: Tip,
        salt: Option<u64>,
        target: &str,
        payload: Vec<u8>,
    ) -> Result<Frame, SignError> {
        Frame::signed(
            FRAME_NAMESPACE,
            signer,
            network,
            anchor,
            salt,
            target,
            payload,
        )
        .await
    }

    pub async fn query(
        signer: &dyn Signer,
        network: &[u8],
        anchor: Tip,
        target: &str,
        payload: Vec<u8>,
    ) -> Result<Frame, SignError> {
        Frame::signed(
            QUERY_NAMESPACE,
            signer,
            network,
            anchor,
            None,
            target,
            payload,
        )
        .await
    }

    pub async fn egress_read(
        signer: &dyn Signer,
        network: &[u8],
        anchor: Tip,
        service: &str,
        payload: Vec<u8>,
    ) -> Result<Frame, SignError> {
        Frame::signed(
            EGRESS_READ_NAMESPACE,
            signer,
            network,
            anchor,
            None,
            service,
            payload,
        )
        .await
    }

    pub async fn read(
        signer: &dyn Signer,
        network: &[u8],
        anchor: Tip,
    ) -> Result<Frame, SignError> {
        Frame::signed(
            READ_NAMESPACE,
            signer,
            network,
            anchor,
            None,
            "",
            Vec::new(),
        )
        .await
    }

    async fn signed(
        namespace: &[u8],
        signer: &dyn Signer,
        network: &[u8],
        anchor: Tip,
        salt: Option<u64>,
        target: &str,
        payload: Vec<u8>,
    ) -> Result<Frame, SignError> {
        let body = Body {
            scheme: abi::Scheme::Ed25519,
            signer: signer.public_key().to_vec(),
            network: network.to_vec(),
            anchor,
            salt,
            target: target.to_owned(),
            payload,
            client: client(),
        };
        let proof = signer.sign(namespace, &body.preimage()).await?.to_vec();
        Ok(Frame { body, proof })
    }

    pub fn encode(&self) -> Vec<u8> {
        abi::encode(self)
    }
}

/// Decoded by hand ([`Status::deserialize_reader`]): read whatever contract its node speaks, and one that does not read
/// names that contract.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize)]
pub struct Status {
    pub network: String,
    /// The chain's founding time (its genesis block's), unix ms — not now.
    /// With `network`, what [`keyring::bind`](crate::keyring::bind) tells
    /// two chains apart by.
    pub time: u64,
    pub block_time_ms: u64,
    pub epoch_length: u64,
    pub height: u64,
    pub tip: [u8; 32],
    pub root: Root,
    pub epoch: u64,
    pub identity: Vec<u8>,
    pub contract: u32,
    /// The genesis block's digest: with the network name, the chain's id.
    pub genesis: [u8; 32],
    pub roles: abi::Roles,
}

#[derive(BorshDeserialize)]
struct StatusHead {
    network: String,
    time: u64,
    block_time_ms: u64,
    epoch_length: u64,
    height: u64,
    tip: [u8; 32],
    root: Root,
    epoch: u64,
    identity: Vec<u8>,
    contract: u32,
}

impl BorshDeserialize for Status {
    fn deserialize_reader<R: borsh::io::Read>(reader: &mut R) -> borsh::io::Result<Self> {
        let head = StatusHead::deserialize_reader(reader)?;
        let mut rest = || -> borsh::io::Result<([u8; 32], abi::Roles)> {
            Ok((
                <[u8; 32]>::deserialize_reader(reader)?,
                abi::Roles::deserialize_reader(reader)?,
            ))
        };
        let (genesis, roles) = rest().map_err(|error| {
            borsh::io::Error::new(
                borsh::io::ErrorKind::InvalidData,
                format!(
                    "this node speaks contract {}, whose status this app does not read: {error}",
                    head.contract
                ),
            )
        })?;
        Ok(Status {
            network: head.network,
            time: head.time,
            block_time_ms: head.block_time_ms,
            epoch_length: head.epoch_length,
            height: head.height,
            tip: head.tip,
            root: head.root,
            epoch: head.epoch,
            identity: head.identity,
            contract: head.contract,
            genesis,
            roles,
        })
    }
}

impl Status {
    pub fn anchor(&self) -> Tip {
        Tip {
            height: self.height,
            id: self.tip,
        }
    }
}

/// Every member of the current epoch as the node sees it (`/v1/network`):
/// its applied tip when it answered, and the members in key order. No
/// member's `signed` exceeds `height`.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Network {
    pub height: u64,
    pub members: Vec<PeerStatus>,
}

/// One member: the newest block the node applied that this key sent a
/// finalize vote for, as the node's consensus engine heard it. A vote for a
/// block not applied yet counts once it is. `None` for a resident, for a
/// validator not heard since the node started or began validating, and for
/// every member while the node is not itself seated as a validator: it runs
/// no engine, so it hears no votes.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct PeerStatus {
    pub key: Vec<u8>,
    pub signed: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Preconfirm {
    Off,
    On,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Submit {
    pub frame: Vec<u8>,
    pub preconfirm: Preconfirm,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Submitted {
    Pooled,
    Preconfirmed(Receipt),
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Query {
    pub layer: Layer,
    pub ask: Ask,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Ask {
    Signed(Vec<u8>),
    Unsigned { target: String, payload: Vec<u8> },
}

/// `host::Receipt`: what a submit answers.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Receipt {
    pub program: ProgramId,
    pub outcome: abi::Outcome,
    pub events: Vec<Vec<u8>>,
    /// The runs this one's messages caused, in order.
    pub nested: Vec<Receipt>,
}

/// One block's writes to one program, as `/v1/changes/<program>` streams them.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Change {
    pub height: u64,
    pub root: Root,
    pub writes: Vec<(Vec<u8>, Option<Vec<u8>>)>,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Watch {
    Ask { id: u32, frame: Vec<u8> },
    Drop { id: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Pushed {
    Answer {
        id: u32,
        height: u64,
        outcome: Outcome,
    },
    Block {
        height: u64,
        root: Root,
        writes: Vec<(Vec<u8>, Option<Vec<u8>>)>,
        answers: Vec<(u32, Outcome)>,
    },
    /// A predicted frame over block `height` that moved the flushed layer: its keys, no values.
    Flushed {
        height: u64,
        writes: Vec<(Vec<u8>, Option<Vec<u8>>)>,
        answers: Vec<(u32, Outcome)>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum Outcome {
    Answered(Vec<u8>),
    Refused(abi::Refusal),
    Moved,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Head {
    pub height: u64,
    pub id: [u8; 32],
    pub time: u64,
}

/// `wire::Blocks`: a page of finalized blocks, newest first.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Blocks {
    pub before: Option<u64>,
    pub limit: u32,
    pub most: u32,
}

/// `wire::BlockRef`: a finalized block by height or by id.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum BlockRef {
    Height(u64),
    Id([u8; 32]),
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct BlockAsk {
    pub by: BlockRef,
    pub most: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Tx {
    pub hash: [u8; 32],
    pub signer: Vec<u8>,
    pub anchor: Tip,
    pub target: String,
    pub size: u32,
    pub payload: Option<Vec<u8>>,
    pub receipt: Option<Receipt>,
}

/// `wire::Finalized`: a block as the node's marshal archive keeps it.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Finalized {
    pub height: u64,
    pub id: [u8; 32],
    pub parent: [u8; 32],
    pub time: u64,
    pub epoch: u64,
    pub proposer: Option<Vec<u8>>,
    pub txs: Vec<Tx>,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Page {
    pub blocks: Vec<Finalized>,
    pub listed_from: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub enum TxRef {
    At { height: u64, position: u32 },
    Hash([u8; 32]),
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TxAsk {
    pub tx: TxRef,
    pub most: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Located {
    pub height: u64,
    pub position: u32,
    pub time: u64,
    pub tx: Tx,
}

/// `wire::FactsAsk`: a page of block facts, newest first, below `before` when it is given.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct FactsAsk {
    pub before: Option<u64>,
    pub limit: u32,
}

/// `wire::Facts`: one finalized block without its transactions; `txs` counts them.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct Facts {
    pub height: u64,
    pub id: [u8; 32],
    pub parent: [u8; 32],
    pub time: u64,
    pub epoch: u64,
    pub proposer: Option<Vec<u8>>,
    pub txs: u32,
}

/// `wire::FactsPage`: the facts a `FactsAsk` reaches, and the lowest height the node lists.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct FactsPage {
    pub blocks: Vec<Facts>,
    pub listed_from: Option<u64>,
}

/// `wire::TxPlace`: a transaction's block height and its position in that block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TxPlace {
    pub height: u64,
    pub position: u32,
}

/// `wire::TxRange`: the transactions older than `before` down to block `oldest`, newest first, sent to `target` when it is given.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TxRange {
    pub before: Option<TxPlace>,
    pub oldest: u64,
    pub target: Option<String>,
    pub limit: u32,
}

/// `wire::TxSummary`: a transaction as a list shows it, with no payload and of its receipt only whether it applied.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TxSummary {
    pub height: u64,
    pub position: u32,
    pub time: u64,
    pub hash: [u8; 32],
    pub signer: Vec<u8>,
    pub anchor: Tip,
    pub target: String,
    pub size: u32,
    pub applied: Option<bool>,
}

/// `wire::TxPage`: the rows a `TxRange` page answers, and the `before` that reads on while the range holds more.
#[derive(Clone, Debug, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct TxPage {
    pub txs: Vec<TxSummary>,
    pub next: Option<TxPlace>,
}

/// Unframes a blob the node handed over: `kind len\0body` → body.
pub fn unframe(framed: &[u8]) -> Option<&[u8]> {
    let nul = framed.iter().position(|byte| *byte == 0)?;
    Some(&framed[nul + 1..])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The signature the node verifies a proof against is commonware's
    /// ed25519 over the namespaced preimage (core's `KeyScheme::Ed25519`
    /// verifies exactly that); ed25519 is deterministic, so the frame's
    /// proof is that signature byte for byte.
    #[cfg(feature = "commonware")]
    #[test]
    fn frame_signs_its_body_and_names_the_signer() {
        use commonware_cryptography::{Signer as Commonware, ed25519};
        let key = ed25519::PrivateKey::from_seed(7);
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame = futures::executor::block_on(Frame::sign(
            &key,
            b"net",
            anchor,
            Some(5),
            "demo",
            vec![1, 2],
        ))
        .unwrap();
        assert_eq!(frame.body.signer, Commonware::public_key(&key).as_ref());
        assert_eq!(frame.body.scheme, abi::Scheme::Ed25519);
        let decoded: Frame = abi::decode(&frame.encode()).unwrap();
        assert_eq!(decoded, frame);
        assert_eq!(frame.proof.len(), 64);
        let reference = Commonware::sign(&key, FRAME_NAMESPACE, &frame.body.preimage());
        assert_eq!(frame.proof, reference.as_ref());
    }

    #[test]
    fn a_query_frame_names_its_anchor_and_carries_no_salt() {
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame = futures::executor::block_on(Frame::query(
            &crate::FixedSigner,
            b"net",
            anchor,
            "demo",
            vec![1],
        ))
        .unwrap()
        .encode();
        let decoded: Frame = abi::decode(&frame).unwrap();
        assert_eq!(decoded.body.target, "demo");
        assert_eq!(decoded.body.network, b"net");
        assert_eq!(decoded.body.anchor, anchor);
        assert_eq!(decoded.body.salt, None);
        let asked = Query {
            layer: Layer::Preconfirmed,
            ask: Ask::Signed(vec![7]),
        };
        assert_eq!(abi::encode(&asked), [1, 0, 1, 0, 0, 0, 7]);
    }

    #[cfg(feature = "commonware")]
    #[test]
    fn a_query_signs_under_its_own_namespace() {
        use commonware_cryptography::{Signer as Commonware, ed25519};
        let key = ed25519::PrivateKey::from_seed(7);
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame =
            futures::executor::block_on(Frame::query(&key, b"net", anchor, "demo", vec![1]))
                .unwrap();
        let reference = Commonware::sign(&key, QUERY_NAMESPACE, &frame.body.preimage());
        assert_eq!(frame.proof, reference.as_ref());
    }

    #[cfg(feature = "commonware")]
    #[test]
    fn a_read_pass_signs_under_its_own_namespace_and_names_nothing_it_reads() {
        use commonware_cryptography::{Signer as Commonware, ed25519};
        let key = ed25519::PrivateKey::from_seed(7);
        let anchor = Tip {
            height: 3,
            id: [4; 32],
        };
        let frame = futures::executor::block_on(Frame::read(&key, b"net", anchor)).unwrap();
        assert_eq!(frame.body.target, "");
        assert!(frame.body.payload.is_empty());
        let reference = Commonware::sign(&key, READ_NAMESPACE, &frame.body.preimage());
        assert_eq!(frame.proof, reference.as_ref());
    }

    #[test]
    fn a_frame_is_known_by_its_submission_id_until_its_window_closes() {
        use sha2::Digest as _;
        let body = Body {
            scheme: abi::Scheme::Ed25519,
            signer: vec![1],
            network: b"testkit".to_vec(),
            anchor: Tip {
                height: 161,
                id: [4; 32],
            },
            salt: Some(5),
            target: "t".into(),
            payload: vec![6],
            client: Some("c".into()),
        };
        let mut submission = vec![1, 0, 0, 0, 1];
        submission.extend(161u64.to_le_bytes());
        submission.extend([4; 32]);
        submission.push(1);
        submission.extend(5u64.to_le_bytes());
        submission.extend([1, 0, 0, 0, b't', 1, 0, 0, 0, 6]);
        submission.extend([1, 1, 0, 0, 0, b'c']);
        let id: [u8; 32] = sha2::Sha256::digest(&submission).into();
        assert_eq!(body.id(), id);
        let unnamed = Body {
            client: None,
            ..body.clone()
        };
        submission.truncate(submission.len() - 6);
        submission.push(0);
        let id: [u8; 32] = sha2::Sha256::digest(&submission).into();
        assert_eq!(unnamed.id(), id);
        assert_eq!(body.until(), 161 + 256);
    }

    #[test]
    fn a_body_encodes_in_the_nodes_field_order() {
        let body = Body {
            scheme: abi::Scheme::Ed25519,
            signer: vec![1],
            network: vec![2],
            anchor: Tip {
                height: 3,
                id: [4; 32],
            },
            salt: Some(5),
            target: "t".into(),
            payload: vec![6],
            client: Some("c".into()),
        };
        // core's `KeyScheme` tags: Ed25519 0, Secp256k1 1, Secp256r1 2
        assert_eq!(abi::encode(&abi::Scheme::Secp256k1), [1]);
        assert_eq!(abi::encode(&abi::Scheme::Secp256r1), [2]);
        let mut bytes = vec![0];
        bytes.extend([1, 0, 0, 0, 1, 1, 0, 0, 0, 2]);
        bytes.extend(3u64.to_le_bytes());
        bytes.extend([4; 32]);
        bytes.push(1);
        bytes.extend(5u64.to_le_bytes());
        bytes.extend([1, 0, 0, 0, b't', 1, 0, 0, 0, 6]);
        bytes.extend([1, 1, 0, 0, 0, b'c']);
        assert_eq!(body.preimage(), bytes);
    }

    #[test]
    fn a_tx_and_its_reads_follow_the_nodes_field_order() {
        let mut bytes = vec![9; 32];
        bytes.extend([1, 0, 0, 0, 1]);
        bytes.extend(3u64.to_le_bytes());
        bytes.extend([4; 32]);
        bytes.extend([1, 0, 0, 0, b't', 1, 0, 0, 0, 1, 1, 0, 0, 0, 6, 0]);
        let tx = Tx {
            hash: [9; 32],
            signer: vec![1],
            anchor: Tip {
                height: 3,
                id: [4; 32],
            },
            target: "t".into(),
            size: 1,
            payload: Some(vec![6]),
            receipt: None,
        };
        assert_eq!(abi::decode::<Tx>(&bytes).unwrap(), tx);
        let mut located = 7u64.to_le_bytes().to_vec();
        located.extend(2u32.to_le_bytes());
        located.extend(8u64.to_le_bytes());
        located.extend(&bytes);
        let at = Located {
            height: 7,
            position: 2,
            time: 8,
            tx,
        };
        assert_eq!(abi::decode::<Located>(&located).unwrap(), at);
        let mut ask = vec![0];
        ask.extend(7u64.to_le_bytes());
        ask.extend(2u32.to_le_bytes());
        ask.extend(9u32.to_le_bytes());
        let by_place = TxAsk {
            tx: TxRef::At {
                height: 7,
                position: 2,
            },
            most: 9,
        };
        assert_eq!(abi::encode(&by_place), ask);
        let page = Page {
            blocks: Vec::new(),
            listed_from: Some(3),
        };
        let mut listed = vec![0, 0, 0, 0, 1];
        listed.extend(3u64.to_le_bytes());
        assert_eq!(abi::decode::<Page>(&listed).unwrap(), page);
    }

    #[test]
    fn the_range_reads_follow_the_nodes_field_order() {
        let mut ask = vec![1];
        ask.extend(10u64.to_le_bytes());
        ask.extend(2u32.to_le_bytes());
        let facts_ask = FactsAsk {
            before: Some(10),
            limit: 2,
        };
        assert_eq!(abi::encode(&facts_ask), ask);
        let mut listed = vec![1, 0, 0, 0];
        listed.extend(9u64.to_le_bytes());
        listed.extend([1; 32]);
        listed.extend([2; 32]);
        listed.extend(8u64.to_le_bytes());
        listed.extend(0u64.to_le_bytes());
        listed.push(0);
        listed.extend(7u32.to_le_bytes());
        listed.push(0);
        let facts = FactsPage {
            blocks: vec![Facts {
                height: 9,
                id: [1; 32],
                parent: [2; 32],
                time: 8,
                epoch: 0,
                proposer: None,
                txs: 7,
            }],
            listed_from: None,
        };
        assert_eq!(abi::decode::<FactsPage>(&listed).unwrap(), facts);
        let mut range = vec![1];
        range.extend(9u64.to_le_bytes());
        range.extend(3u32.to_le_bytes());
        range.extend(4u64.to_le_bytes());
        range.extend([1, 1, 0, 0, 0, b't']);
        range.extend(5u32.to_le_bytes());
        let asked = TxRange {
            before: Some(TxPlace {
                height: 9,
                position: 3,
            }),
            oldest: 4,
            target: Some("t".into()),
            limit: 5,
        };
        assert_eq!(abi::encode(&asked), range);
        let mut page = vec![1, 0, 0, 0];
        page.extend(9u64.to_le_bytes());
        page.extend(2u32.to_le_bytes());
        page.extend(8u64.to_le_bytes());
        page.extend([4; 32]);
        page.extend([1, 0, 0, 0, 1]);
        page.extend(3u64.to_le_bytes());
        page.extend([5; 32]);
        page.extend([1, 0, 0, 0, b't']);
        page.extend(6u32.to_le_bytes());
        page.extend([1, 1]);
        page.push(1);
        page.extend(9u64.to_le_bytes());
        page.extend(1u32.to_le_bytes());
        let rows = TxPage {
            txs: vec![TxSummary {
                height: 9,
                position: 2,
                time: 8,
                hash: [4; 32],
                signer: vec![1],
                anchor: Tip {
                    height: 3,
                    id: [5; 32],
                },
                target: "t".into(),
                size: 6,
                applied: Some(true),
            }],
            next: Some(TxPlace {
                height: 9,
                position: 1,
            }),
        };
        assert_eq!(abi::decode::<TxPage>(&page).unwrap(), rows);
    }

    #[test]
    fn a_status_from_another_contract_reads_while_its_layout_is_this_one() {
        let newer = Status {
            network: "n".into(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 4,
            tip: [5; 32],
            root: Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: NODE_CONTRACT + 1,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([(abi::role::IDENTITY, "i")]),
        };
        let older = Status {
            contract: NODE_CONTRACT - 1,
            ..newer.clone()
        };
        for status in [newer, older] {
            assert_eq!(
                abi::decode::<Status>(&abi::encode(&status)).unwrap(),
                status
            );
        }
    }

    #[test]
    fn a_status_laid_out_another_way_names_the_contract_its_node_speaks() {
        let text = |text: &str| [&(text.len() as u32).to_le_bytes()[..], text.as_bytes()].concat();
        let mut bytes = text("n");
        for number in [1u64, 2, 3, 4] {
            bytes.extend(number.to_le_bytes());
        }
        bytes.extend([5; 32]);
        bytes.extend([6; 32]);
        bytes.extend(7u64.to_le_bytes());
        bytes.extend([1, 0, 0, 0, 8]);
        bytes.extend(4u32.to_le_bytes());
        bytes.extend([9; 32]);
        for role in ["r", "v", "i"] {
            bytes.extend(text(role));
        }
        let refusal = abi::decode::<Status>(&bytes).unwrap_err();
        assert!(
            refusal
                .sentence
                .contains("this node speaks contract 4, whose status this app does not read"),
            "{}",
            refusal.sentence
        );
    }

    #[test]
    fn a_status_decodes_the_nodes_field_order_ending_in_the_roles() {
        let text = |text: &str| [&(text.len() as u32).to_le_bytes()[..], text.as_bytes()].concat();
        let mut bytes = text("n");
        for number in [1u64, 2, 3, 4] {
            bytes.extend(number.to_le_bytes());
        }
        bytes.extend([5; 32]);
        bytes.extend([6; 32]);
        bytes.extend(7u64.to_le_bytes());
        bytes.extend([1, 0, 0, 0, 8]);
        bytes.extend(NODE_CONTRACT.to_le_bytes());
        bytes.extend([9; 32]);
        let rows = [
            (abi::role::AWAITS, "a"),
            (abi::role::BLOBS, "b"),
            (abi::role::EGRESS, "e"),
            (abi::role::IDENTITY, "i"),
            (abi::role::PROGRAMS, "r"),
            (abi::role::VALIDATORS, "v"),
        ];
        bytes.extend((rows.len() as u32).to_le_bytes());
        for (role, program) in rows {
            bytes.extend(text(role));
            bytes.extend(text(program));
        }
        let status = Status {
            network: "n".into(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 4,
            tip: [5; 32],
            root: Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: NODE_CONTRACT,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([
                (abi::role::PROGRAMS, "r"),
                (abi::role::VALIDATORS, "v"),
                (abi::role::IDENTITY, "i"),
                (abi::role::BLOBS, "b"),
                (abi::role::AWAITS, "a"),
                (abi::role::EGRESS, "e"),
            ]),
        };
        assert_eq!(abi::decode::<Status>(&bytes).unwrap(), status);
    }

    /// The bytes `host::Receipt` encodes a submission with one nested run
    /// to: program "a", Applied [7], no events, nested [program "b",
    /// Applied [], no events, nested []].
    #[test]
    fn receipt_decodes_the_hosts_nested_runs() {
        let bytes = [
            1, 0, 0, 0, b'a', 0, 1, 0, 0, 0, 7, 0, 0, 0, 0, 1, 0, 0, 0, //
            1, 0, 0, 0, b'b', 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let receipt: Receipt = abi::decode(&bytes).unwrap();
        assert_eq!(receipt.program, "a");
        assert_eq!(receipt.outcome, abi::Outcome::Applied { output: vec![7] });
        assert_eq!(receipt.nested.len(), 1);
        assert_eq!(receipt.nested[0].program, "b");
    }

    /// The bytes noded's own test pins `Network` to (noded/src/network.rs,
    /// `the_route_is_borsh_in_declaration_order`, core 4c12e1eac).
    #[test]
    fn network_decodes_the_nodes_bytes() {
        let mut bytes = Vec::new();
        bytes.extend(2u64.to_le_bytes());
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(1u32.to_le_bytes());
        bytes.extend([9, 1]);
        bytes.extend(1u64.to_le_bytes());
        bytes.extend(1u32.to_le_bytes());
        bytes.extend([7, 0]);
        let network = Network {
            height: 2,
            members: vec![
                PeerStatus {
                    key: vec![9],
                    signed: Some(1),
                },
                PeerStatus {
                    key: vec![7],
                    signed: None,
                },
            ],
        };
        assert_eq!(abi::decode::<Network>(&bytes).unwrap(), network);
        assert_eq!(abi::encode(&network), bytes);
    }

    #[test]
    fn the_watch_wire_keeps_the_nodes_tags() {
        let ask = Watch::Ask {
            id: 1,
            frame: vec![9],
        };
        assert_eq!(abi::encode(&ask), [0, 1, 0, 0, 0, 1, 0, 0, 0, 9]);
        assert_eq!(abi::encode(&Watch::Drop { id: 2 }), [1, 2, 0, 0, 0]);
        assert_eq!(abi::encode(&Outcome::Answered(vec![7])), [0, 1, 0, 0, 0, 7]);
        let refused = Outcome::Refused(abi::Refusal::new("r", "s"));
        assert_eq!(abi::encode(&refused)[0], 1);
        assert_eq!(abi::encode(&Outcome::Moved), [2]);
        let answer = Pushed::Answer {
            id: 3,
            height: 4,
            outcome: Outcome::Moved,
        };
        assert_eq!(
            abi::encode(&answer),
            [0, 3, 0, 0, 0, 4, 0, 0, 0, 0, 0, 0, 0, 2]
        );
        let block = Pushed::Block {
            height: 5,
            root: Root([0; 32]),
            writes: vec![(vec![8], None)],
            answers: vec![(6, Outcome::Moved)],
        };
        let mut bytes = vec![1];
        bytes.extend(5u64.to_le_bytes());
        bytes.extend([0; 32]);
        bytes.extend([1, 0, 0, 0, 1, 0, 0, 0, 8, 0]);
        bytes.extend([1, 0, 0, 0, 6, 0, 0, 0, 2]);
        assert_eq!(abi::encode(&block), bytes);
        assert_eq!(abi::decode::<Pushed>(&bytes).unwrap(), block);
    }

    #[test]
    fn unframe_drops_the_git_header() {
        assert_eq!(unframe(b"blob 3\0abc"), Some(&b"abc"[..]));
        assert_eq!(unframe(b"no header"), None);
    }

    #[test]
    fn a_submit_is_its_frame_then_one_preconfirm_byte() {
        let submit = |preconfirm| {
            abi::encode(&Submit {
                frame: vec![7],
                preconfirm,
            })
        };
        assert_eq!(submit(Preconfirm::Off), [1, 0, 0, 0, 7, 0]);
        assert_eq!(submit(Preconfirm::On), [1, 0, 0, 0, 7, 1]);
    }
}
