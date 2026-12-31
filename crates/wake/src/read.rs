//! What the device asks a network with the reader key it keeps for it: the finished notice by its
//! number, who said it, when a ring is over, the panels its programs make, and how far along one thing is.
use std::sync::Arc;

use abi::ProgramId;
use abi::open::Open;
use ducktape_locale::Phrase;
use ed25519_dalek::{Signer as _, SigningKey};
use futures::StreamExt as _;
use noded_client::wire::{Layer, Outcome, Pushed, Watch, Writes};
use noded_client::{Asked, Client, Heard, SignError, Signer, Watching};
use notifications_role::{Panel, PanelsFor, Query, ROLE, Reply, Told};
use push_role::{SaidBy, Says};
use store::progress::{Progress, ProgressAsk};

use crate::said::{self, linked};
use crate::{Face, Items, Network, item_of, pictures};

struct Reader(SigningKey);

impl Reader {
    fn of(seed: &[u8; 32]) -> Reader {
        Reader(SigningKey::from_bytes(seed))
    }
}

/// The key a network reads `seed`'s signature by.
pub fn reader_key(seed: &[u8; 32]) -> Vec<u8> {
    Reader::of(seed).public_key()
}

pub(crate) fn client(network: &Network) -> Client {
    let seed = network.reader;
    let reader = move |_: &str| -> Arc<dyn Signer> { Arc::new(Reader::of(&seed)) };
    Client::new(network.url.clone()).reading_as(Arc::new(reader))
}

impl Signer for Reader {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        self.0.verifying_key().to_bytes().to_vec()
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
        let signed = self
            .0
            .sign(&commonware_utils::union_unique(namespace, message));
        Box::pin(std::future::ready(Ok(signed.to_bytes().to_vec())))
    }
}

const UNREAD: Phrase = crate::sentences::network_answered_notice_in_shape;
const SILENT: Phrase = crate::sentences::network_says_nothing_of_this;
const UNANSWERED: Phrase = crate::sentences::this_notice_takes_no_answer;

/// Why a network told nothing of what it was asked.
#[derive(Debug)]
pub(crate) enum Untold {
    /// What the client met on its way to an answer.
    Met(Asked),
    /// It answered in a shape this app does not read.
    Unread,
    /// The node that answered has not come to the notice yet.
    Behind,
}

impl Untold {
    /// Nothing came back from it at all.
    pub(crate) fn unanswered(&self) -> bool {
        matches!(self, Untold::Met(Asked::Node(error)) if error.unanswered())
    }

    pub(crate) fn said(&self) -> Phrase {
        match self {
            Untold::Met(Asked::Unsigned(SignError(why))) => why.clone(),
            Untold::Met(Asked::Node(error)) => error.said(),
            Untold::Unread => UNREAD,
            Untold::Behind => phrase!(networks_node_has_not_come),
        }
    }
}

impl From<Untold> for Phrase {
    fn from(untold: Untold) -> Phrase {
        untold.said()
    }
}

async fn ask(client: &Client, network: &Network, query: Query) -> Result<Reply, Untold> {
    let reader = Reader::of(&network.reader);
    let answer = client
        .role_query(
            Layer::Preconfirmed,
            &reader,
            network.network.as_bytes(),
            ROLE,
            abi::encode(&query),
        )
        .await
        .map_err(Untold::Met)?;
    abi::decode(&answer).map_err(|_| Untold::Unread)
}

async fn told(client: &Client, network: &Network, change: u64) -> Result<Option<Told>, Untold> {
    finished(ask(client, network, Query::Told { seq: change }).await?)
}

fn finished(answer: Reply) -> Result<Option<Told>, Untold> {
    match answer {
        Reply::Told(None) => Ok(None),
        Reply::Told(Some(told)) => told.read().map(Some).ok_or(Untold::Unread),
        _ => Err(Untold::Unread),
    }
}

/// What the network says of `change`: none only once its node has come to that change and has
/// nothing of it. A node behind the one that sent the push answers none too, and that says nothing.
pub(crate) async fn asked(
    client: &Client,
    network: &Network,
    change: u64,
) -> Result<Option<Told>, Untold> {
    let notice = told(client, network, change).await?;
    if notice.is_some() {
        return Ok(notice);
    }
    match ask(client, network, Query::Head).await? {
        Reply::Head(head) if head >= change => told(client, network, change).await,
        Reply::Head(_) => Err(Untold::Behind),
        _ => Err(Untold::Unread),
    }
}

async fn notice(network: &Network, change: u64) -> Result<Option<Told>, Untold> {
    asked(&client(network), network, change).await
}

/// An account as its network names and draws it.
pub(crate) struct Who {
    pub(crate) name: String,
    pub(crate) face: String,
    pub(crate) agent: bool,
}

impl Who {
    /// As they are shown until their face is read.
    pub(crate) fn unpictured(&self) -> Face {
        Face {
            name: self.name.clone(),
            picture: String::new(),
            agent: self.agent,
        }
    }
}

impl From<SaidBy> for Who {
    fn from(by: SaidBy) -> Self {
        let face = by.face.map(|blob| pictures::spelled(&[blob]));
        Self {
            name: by.name,
            face: face.unwrap_or_default(),
            agent: by.agent,
        }
    }
}

pub(crate) async fn who(client: &Client, network: &Network, account: u64) -> Option<Who> {
    let reader = Reader::of(&network.reader);
    let asked =
        noded_client::identity::account_by_number(client, &network.network, account, &reader);
    let found = asked.await.ok()?;
    let shown = (account, &found.card);
    let face = noded_client::identity::picture(client, &network.network, shown, &reader).await;
    Some(Who::from(SaidBy {
        name: found.card.name,
        face: face.ok().flatten(),
        agent: matches!(found.control, identity::Control::Program { .. }),
    }))
}

pub(crate) async fn panels(
    client: &Client,
    network: &Network,
    rows: u8,
) -> Result<Vec<(ProgramId, Open<Panel>)>, Phrase> {
    let of = PanelsFor {
        account: network.account,
        rows,
    };
    match ask(client, network, Query::Panels { of }).await? {
        Reply::Panels(panels) => Ok(panels),
        _ => Err(UNREAD),
    }
}

/// How far along what `address` names is, none where its program has nothing of it.
pub(crate) async fn progress(
    client: &Client,
    network: &Network,
    asks: &ProgressAsk,
    address: &str,
) -> Result<Option<Progress>, Phrase> {
    let (program, path) = ducklink::parts(address).ok_or(UNREAD)?;
    let reader = Reader::of(&network.reader);
    let answer = client
        .query(
            Layer::Preconfirmed,
            &reader,
            network.network.as_bytes(),
            &program,
            asks.asked(path),
        )
        .await
        .map_err(Asked::said)?;
    asks.read(&answer).ok_or(UNREAD)
}

pub async fn answer(
    network: &Network,
    change: u64,
    typed: &str,
) -> Result<(ProgramId, Vec<u8>), Phrase> {
    let told = notice(network, change).await?.ok_or(UNANSWERED)?;
    let (program, said) = told.said.0.ok_or(UNANSWERED)?;
    let said = said.read().ok_or(UNREAD)?;
    let op = said.answer.ok_or(UNANSWERED)?;
    Ok((program, [op, abi::encode(&typed.to_owned())].concat()))
}

/// What answers a ring, and what leaves it once answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Links {
    pub answer: String,
    pub leave: String,
}

pub async fn links(network: &Network, ring: u64) -> Result<Links, Phrase> {
    let words = notice(network, ring).await?.and_then(|told| told.words);
    let words = words.ok_or(SILENT)?;
    let words = words.read().ok_or(UNREAD)?;
    Ok(Links {
        answer: linked(&network.chain, words.link.as_deref()),
        leave: linked(&network.chain, words.leave.as_deref()),
    })
}

/// What the notice `id` opens, read from its network now: for one pressed whose words this device could not
/// read as it came.
pub async fn leads(items: &dyn Items, id: &str) -> Result<String, Phrase> {
    let known = item_of(items, id).await;
    let (network, change) = known.ok_or(phrase!(this_device_cannot_tell_which))?;
    let says = notice(&network, change).await?.and_then(Says::of);
    let says = says.ok_or(phrase!(its_network_has_nothing_of))?;
    match (says.notice.read(), says.words.read()) {
        (Some(notice), Some(words)) => Ok(said::leads(&network, &notice.change.source, &words)),
        _ => Err(UNREAD),
    }
}

/// Follows ring `ring` until its network says it is over: true then. The node holds the one question
/// and answers it again as its answer moves. False once the network cannot be followed, or no longer,
/// for that ends no ring: its end comes as a push.
pub async fn ended(network: &Network, ring: u64) -> bool {
    let client = client(network);
    let Ok(program) = client.bound(ROLE).await else {
        return false;
    };
    let told = Query::Told { seq: ring };
    while let Ok((watching, mut pushed)) = client.watch(&program, Writes::Under(Vec::new())).await {
        if !stand(&client, &watching, network, &program, &told).await {
            return false;
        }
        let mut heard = false;
        while let Some(Ok(told)) = pushed.next().await {
            let Heard::Pushed(told) = told else {
                continue;
            };
            let said = match answered(told) {
                None => continue,
                Some(Outcome::Refused(_)) => return false,
                Some(Outcome::Moved) => Ok(None),
                Some(Outcome::Answered(answer)) => abi::decode(&answer)
                    .map_err(|_| Untold::Unread)
                    .and_then(finished),
            };
            heard = true;
            let said = match said {
                Ok(None) => asked(&client, network, ring).await,
                said => said,
            };
            if over(said) {
                return true;
            }
        }
        if !heard {
            break;
        }
    }
    false
}

/// Whether `watching` took `query` to answer from now on.
async fn stand(
    client: &Client,
    watching: &Watching,
    network: &Network,
    program: &str,
    query: &Query,
) -> bool {
    let reader = Reader::of(&network.reader);
    let chain = network.network.as_bytes();
    let asked = client.ask_frame(&reader, chain, program, abi::encode(query));
    asked.await.is_ok_and(|frame| {
        let frame = frame.encode();
        watching.send(Watch::Ask { id: 0, frame })
    })
}

/// What a follow of one question says of it, if anything.
fn answered(pushed: Pushed) -> Option<Outcome> {
    match pushed {
        Pushed::Answer { outcome, .. } => Some(outcome),
        Pushed::Block { answers, .. } | Pushed::Flushed { answers, .. } => {
            answers.into_iter().next().map(|(_, outcome)| outcome)
        }
        Pushed::Seed { .. } | Pushed::Seeded { .. } => None,
    }
}

/// Whether its network said that a ring is over; a network that gave no answer did not.
fn over(answered: Result<Option<Told>, Untold>) -> bool {
    answered.is_ok_and(|told| !told.is_some_and(|told| told.stands))
}
