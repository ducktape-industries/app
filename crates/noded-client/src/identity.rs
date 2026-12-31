//! The identity program's client, as every flow onto an account uses it:
//! read an account, ask which account a key holds, build the admission a
//! consent signs, submit an op. [`join`](crate::join) builds on it.

use abi::carrier::{self, valset};
use ducktape_locale::Phrase;
use futures::StreamExt as _;
use identity::{Admission, Op, Query, Reply};
use identity_contract as own;

use crate::landing::{Landed, Landing, land};
use crate::wire::Layer;
use crate::{Asked, Client, Error, Signer, words};

/// How long a consent stays good, in the chain's milliseconds.
pub const CONSENT_TTL_MS: u64 = 15 * 60 * 1000;
const RECOVERY_PAGE: u64 = 100;

/// Why identity did not do or answer what it was asked, to the person: nothing answered at the node,
/// which a later try may mend, or anything else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Missed {
    Unanswered(Phrase),
    Otherwise(Phrase),
}

impl From<Phrase> for Missed {
    fn from(why: Phrase) -> Self {
        Self::Otherwise(why)
    }
}

impl From<Error> for Missed {
    fn from(error: Error) -> Self {
        match error.unanswered() {
            true => Self::Unanswered(error.said()),
            false => Self::Otherwise(error.said()),
        }
    }
}

impl From<Asked> for Missed {
    fn from(asked: Asked) -> Self {
        match asked {
            Asked::Unsigned(refused) => refused.0.into(),
            Asked::Node(error) => error.into(),
        }
    }
}

impl From<Missed> for Phrase {
    fn from(missed: Missed) -> Self {
        match missed {
            Missed::Unanswered(why) | Missed::Otherwise(why) => why,
        }
    }
}

/// `query` asked of identity, in a query frame `signer` signs.
pub async fn ask(
    client: &Client,
    network: &str,
    query: Query,
    signer: &dyn Signer,
) -> Result<Reply, Missed> {
    Ok(told(client, network, &query, signer).await?)
}

pub(crate) async fn told(
    client: &Client,
    network: &str,
    query: &Query,
    signer: &dyn Signer,
) -> Result<Reply, Asked> {
    let reply = client
        .role_query(
            Layer::Confirmed,
            signer,
            network.as_bytes(),
            abi::role::IDENTITY,
            abi::encode(query),
        )
        .await?;
    abi::decode(&reply).map_err(|refusal| Asked::Node(Error::Decode(refusal)))
}

/// The account `number` on `network`.
pub async fn account_by_number(
    client: &Client,
    network: &str,
    number: u64,
    signer: &dyn Signer,
) -> Result<identity::Account, Phrase> {
    match ask(client, network, Query::Get { number }, signer).await? {
        Reply::Account(Some(account)) => Ok(account),
        _ => Err(phrase!(this_names_account_network_does, network)),
    }
}

/// The account `key` belongs to on `network` — its number and name — or
/// `None` while the key acts as no account there: it holds none, or identity
/// refuses it as `unauthorized` (a suspended account, the one way `OfKey`
/// refuses a key). Any other refusal (a body cut short, a trap) says nothing
/// of the key: it is an `Err`, as a node that did not answer is.
pub async fn account_of_key(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    signer: &dyn Signer,
) -> Result<Option<(u64, String)>, Missed> {
    let held = held(client, network, key, signer).await?;
    Ok(held.map(|(number, card)| (number, card.name)))
}

pub async fn number_of_key(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    signer: &dyn Signer,
) -> Result<Option<u64>, Missed> {
    match numbered(client, network, key, signer).await {
        Err(asked) if unauthorized(&asked) => Ok(None),
        number => Ok(number?),
    }
}

pub(crate) async fn held(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    signer: &dyn Signer,
) -> Result<Option<(u64, identity::Card)>, Asked> {
    match numbered(client, network, key, signer).await {
        Ok(Some(number)) => shown(client, network, number, signer).await,
        Ok(None) => Ok(None),
        Err(asked) if unauthorized(&asked) => Ok(None),
        Err(asked) => Err(asked),
    }
}

async fn shown(
    client: &Client,
    network: &str,
    number: u64,
    signer: &dyn Signer,
) -> Result<Option<(u64, identity::Card)>, Asked> {
    let get = Query::Get { number };
    match told(client, network, &get, signer).await? {
        Reply::Account(Some(account)) => Ok(Some((number, account.card))),
        _ => Ok(None),
    }
}

/// The picture `network` shows account `number` with, whose card is `card`: its own, or, where it set
/// none, the one the network lends it. None where the network lends none, as one does whose identity
/// knows no such question yet; an error where it did not say, which is no answer that there is none.
pub async fn picture(
    client: &Client,
    network: &str,
    (number, card): (u64, &identity::Card),
    signer: &dyn Signer,
) -> Result<Option<abi::BlobId>, Phrase> {
    if card.avatar.is_some() {
        return Ok(card.avatar);
    }
    let accounts = vec![number];
    let said = ask_if_known(
        client,
        (network, abi::role::IDENTITY),
        own::Query::Faces { accounts },
        signer,
    )
    .await?;
    let shown = match said {
        None => return Ok(None),
        Some(own::Reply::Faces(faces)) => faces.into_iter().next().flatten(),
        Some(_) => None,
    };
    match shown.and_then(|face| face.read()) {
        Some(face) => Ok(face.avatar),
        None => Err(phrase!(identity_on_network_did_not, network, number)),
    }
}

async fn numbered(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    signer: &dyn Signer,
) -> Result<Option<u64>, Asked> {
    let of_key = Query::OfKey { key };
    match told(client, network, &of_key, signer).await {
        Ok(Reply::Number(number)) => Ok(number),
        Ok(_) => Ok(None),
        Err(asked) => Err(asked),
    }
}

fn unauthorized(asked: &Asked) -> bool {
    match asked {
        Asked::Node(Error::Refused(refusal)) => refusal.reason == abi::reason::UNAUTHORIZED,
        Asked::Node(Error::StandIn(_)) => true,
        _ => false,
    }
}

/// What `key` holds on `network`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holds {
    /// An account: its number, its name and the [`picture`] its network shows it with, or why the
    /// network did not say which.
    Account(u64, String, Result<Option<abi::BlobId>, Phrase>),
    /// Nothing: `last`, the account it held, is revoked.
    Deleted,
    Nothing,
}

pub async fn holds(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    last: Option<u64>,
    signer: &dyn Signer,
) -> Result<Holds, Missed> {
    let number = match (numbered(client, network, key, signer).await, last) {
        (Err(asked), None) if unauthorized(&asked) => return Ok(Holds::Nothing),
        (number, _) => number.map_err(Missed::from)?,
    };
    let held = match number {
        Some(number) => shown(client, network, number, signer).await,
        None => Ok(None),
    };
    if let Some((number, card)) = held.map_err(Missed::from)? {
        let picture = picture(client, network, (number, &card), signer).await;
        return Ok(Holds::Account(number, card.name, picture));
    }
    let Some(number) = last else {
        return Ok(Holds::Nothing);
    };
    let get = Query::Get { number };
    let told = match told(client, network, &get, signer).await {
        Err(asked) if unauthorized(&asked) => return Ok(Holds::Nothing),
        told => told.map_err(Missed::from)?,
    };
    match told {
        Reply::Account(Some(account)) if account.revoked() => Ok(Holds::Deleted),
        Reply::Account(_) => Ok(Holds::Nothing),
        _ => Err(phrase!(identity_on_network_answered_get, network).into()),
    }
}

/// What not every program in the role is asked, and None where the one that fills it does not know the question or
/// leaves out what it is about.
async fn ask_if_known<Q: borsh::BorshSerialize, R: borsh::BorshDeserialize>(
    client: &Client,
    (network, role): (&str, &str),
    query: Q,
    signer: &dyn Signer,
) -> Result<Option<R>, Phrase> {
    let asked = client
        .role_query(
            Layer::Confirmed,
            signer,
            network.as_bytes(),
            role,
            abi::encode(&query),
        )
        .await;
    let reply = match asked {
        Err(Asked::Node(Error::Refused(refusal)))
            if [abi::reason::INVALID_INPUT, abi::reason::UNSUPPORTED]
                .contains(&refusal.reason.as_str()) =>
        {
            return Ok(None);
        }
        reply => reply.map_err(Asked::said)?,
    };
    let reply = abi::decode(&reply).map_err(|refusal| words::unread(&refusal.sentence))?;
    Ok(Some(reply))
}

pub async fn recovery_keys(
    client: &Client,
    network: &str,
    account: u64,
    signer: &dyn Signer,
) -> Result<Option<Vec<identity::RecoveryKey>>, Phrase> {
    let mut kept = Vec::new();
    let mut page = identity::PageRequest::first(RECOVERY_PAGE);
    loop {
        let asked = Query::RecoveryKeys { account, page };
        let answered =
            match ask_if_known(client, (network, abi::role::IDENTITY), asked, signer).await? {
                Some(Reply::RecoveryKeys(answered)) => answered,
                Some(_) => return Err(words::misanswered("identity", network)),
                None => return Ok(None),
            };
        kept.extend(answered.items);
        match answered.next {
            Some(next) => page = identity::PageRequest::resume(Some(next), RECOVERY_PAGE),
            None => return Ok(Some(kept)),
        }
    }
}

pub async fn recovery_seals(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    signer: &dyn Signer,
) -> Result<Vec<own::RecoverySeal>, Phrase> {
    let mut kept = Vec::new();
    let mut page = own::PageRequest::first(RECOVERY_PAGE);
    loop {
        let key = key.clone();
        let asked = own::Query::RecoverySeals { key, page };
        let answered =
            match ask_if_known(client, (network, abi::role::IDENTITY), asked, signer).await? {
                Some(own::Reply::RecoverySeals(answered)) => answered,
                Some(_) => return Err(words::misanswered("identity", network)),
                None => return Ok(kept),
            };
        kept.extend(answered.items);
        match answered.next {
            Some(next) => page = own::PageRequest::resume(Some(next), RECOVERY_PAGE),
            None => return Ok(kept),
        }
    }
}

/// What the devices of `account` keep under `name` for `program`, sealed. None where they keep nothing under it.
pub async fn shared_secret(
    client: &Client,
    network: &str,
    account: u64,
    (program, name): (&str, [u8; 32]),
    signer: &dyn Signer,
) -> Result<Option<Vec<u8>>, Phrase> {
    let asked = own::Query::SharedSecret {
        program: program.to_owned(),
        account,
        name,
    };
    match ask_if_known(client, (network, abi::role::IDENTITY), asked, signer).await? {
        Some(own::Reply::SharedSecret(secret)) => Ok(secret.map(|secret| secret.sealed)),
        Some(_) => Err(words::misanswered("identity", network)),
        None => Ok(None),
    }
}

pub async fn reads_as(
    client: &Client,
    network: &str,
    key: Vec<u8>,
    signer: &dyn Signer,
) -> Result<Option<u64>, Phrase> {
    let asked = client
        .role_query(
            Layer::Confirmed,
            signer,
            network.as_bytes(),
            abi::role::IDENTITY,
            abi::encode(&Query::ReadsAs { key }),
        )
        .await;
    let reply = match asked {
        Err(asked) if unauthorized(&asked) => return Ok(None),
        reply => reply.map_err(Asked::said)?,
    };
    match abi::decode(&reply).map_err(|refusal| words::unread(&refusal.sentence))? {
        Reply::Number(number) => Ok(number),
        _ => Err(words::misanswered("identity", network)),
    }
}

pub async fn generation(
    client: &Client,
    network: &str,
    key: &[u8],
    signer: &dyn Signer,
) -> Result<u64, Phrase> {
    let query = Query::Generation { key: key.to_vec() };
    match ask(client, network, query, signer).await? {
        Reply::Generation(generation) => Ok(generation),
        _ => Err(words::misanswered("identity", network)),
    }
}

pub async fn by_invite_alone(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
) -> Result<bool, Missed> {
    use abi::kernel::validators::QueryPolicy;
    let read = abi::encode(&carrier::Read::Valset(valset::Read::QueryPolicy));
    let (layer, on) = (Layer::Confirmed, network.as_bytes());
    let asked = client
        .query(layer, signer, on, carrier::PROGRAM, read)
        .await;
    let reply = match asked {
        Err(Asked::Node(Error::Refused(refusal))) if refusal.reason == abi::reason::UNSUPPORTED => {
            return Ok(false);
        }
        reply => reply?,
    };
    match abi::decode(&reply).map_err(|refusal| words::unread(&refusal.sentence))? {
        carrier::Answer::Valset(valset::Answer::QueryPolicy(policy)) => {
            Ok(policy == QueryPolicy::Closed)
        }
        _ => Err(words::misanswered("valset", network).into()),
    }
}

async fn ask_valset(
    client: &Client,
    network: &str,
    read: valset::Read,
    signer: &dyn Signer,
) -> Result<valset::Answer, Phrase> {
    let read = abi::encode(&carrier::Read::Valset(read));
    let (layer, on) = (Layer::Confirmed, network.as_bytes());
    let asked = client
        .query(layer, signer, on, carrier::PROGRAM, read)
        .await;
    let reply = asked.map_err(Asked::said)?;
    match abi::decode(&reply).map_err(|refusal| words::unread(&refusal.sentence))? {
        carrier::Answer::Valset(answer) => Ok(answer),
        _ => Err(words::misanswered("valset", network)),
    }
}

/// The keys of the computers that run the network.
async fn validators(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
) -> Result<Vec<Vec<u8>>, Phrase> {
    match ask_valset(client, network, valset::Read::Validators, signer).await? {
        valset::Answer::Validators(validators) => Ok(validators),
        _ => Err(words::misanswered("valset", network)),
    }
}

/// Whether the node that signs by `key` is a validator of the network, whose invites alone it takes.
pub async fn validates(client: &Client, network: &str, key: &dyn Signer) -> Result<bool, Phrase> {
    let validators = validators(client, network, key).await?;
    Ok(validators.contains(&key.public_key()))
}

/// How any device gets to a network, as the computers that run it say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WaysThere {
    pub alone: Option<Vec<u8>>,
    /// By the network's link: a computer says so for as long as an introducer the network chose takes its card.
    pub by_link: bool,
    /// The keys of the introducers it chose to be found through. None where nobody says which those are.
    pub through: Option<Vec<Vec<u8>>>,
    /// At the web address that one of them registered, as a browser opens it.
    pub on_the_web: Option<String>,
}

pub async fn ways_there(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
) -> Result<WaysThere, Phrase> {
    let validators = validators(client, network, signer).await?;
    let said = ask_valset(client, network, valset::Read::Speaking, signer).await?;
    let valset::Answer::Speaking(speaking) = said else {
        return Err(words::misanswered("valset", network));
    };
    let said = ask_valset(client, network, valset::Read::Members, signer).await?;
    let valset::Answer::Members(members) = said else {
        return Err(words::misanswered("valset", network));
    };
    let say = (speaking.iter()).filter(|(key, _)| validators.contains(key));
    let mut names = say.flat_map(|(_, names)| names);
    let mut run_it = (members.iter()).filter(|member| validators.contains(&member.key));
    let by_link = names.any(|name| name == valset::FOUND_BY_LINK);
    let through = match by_link {
        true => found_through(client, network, signer).await?,
        false => Some(Vec::new()),
    };
    let alone = match (members.as_slice(), validators.as_slice()) {
        ([member], [validator]) if member.key == *validator => Some(member.key.clone()),
        _ => None,
    };
    Ok(WaysThere {
        alone,
        by_link,
        through,
        on_the_web: run_it.find_map(|member| on_the_web(member.address.as_deref()?)),
    })
}

pub async fn computer_name(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
    key: Vec<u8>,
) -> Result<Option<String>, Phrase> {
    let asked = halo_role::Query::Beside { key: key.clone() };
    let other = match ask_if_known(client, (network, abi::role::HALO), asked, signer).await? {
        Some(halo_role::Reply::Beside(other)) => other,
        _ => None,
    };
    let keys = other.into_iter().chain([key]);
    let are = keys.map(own::Reference::Key).collect();
    let asked = own::Query::Who { are };
    let reply = ask_if_known(client, (network, abi::role::IDENTITY), asked, signer).await?;
    let Some(own::Reply::Known(known)) = reply else {
        return Ok(None);
    };
    Ok(known.into_iter().find_map(|account| {
        let account = account?.read()?;
        let computer = own::Sort::of(&account.kind()?) == own::Sort::Computer;
        let named = computer && !account.revoked() && !account.name.trim().is_empty();
        named.then_some(account.name)
    }))
}

/// That a network is over, as it says itself while a computer of it still answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub by: Option<u64>,
    pub name: Option<String>,
    pub at: u64,
}

pub async fn ended(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
) -> Result<Option<Ended>, Phrase> {
    let asked = ::validators::Query::Settings { at_height: None };
    let reply = ask_if_known(client, (network, abi::role::VALIDATORS), asked, signer).await?;
    let settings = match reply {
        Some(::validators::Reply::Settings(settings)) => settings.read(),
        _ => None,
    };
    let Some(ended) = settings.and_then(|settings| settings.ended.0?.read()) else {
        return Ok(None);
    };
    let name = match ended.by {
        Some(by) => name_of(client, network, signer, by).await,
        None => None,
    };
    Ok(Some(Ended {
        by: ended.by,
        name,
        at: ended.at,
    }))
}

async fn name_of(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
    account: u64,
) -> Option<String> {
    let are = vec![own::Reference::Account(account)];
    let asked = own::Query::Who { are };
    let reply = ask_if_known(client, (network, abi::role::IDENTITY), asked, signer).await;
    let Ok(Some(own::Reply::Known(known))) = reply else {
        return None;
    };
    let named = known.into_iter().flatten().find_map(|known| known.read())?;
    Some(named.name).filter(|name| !name.trim().is_empty())
}

/// The introducers that the network chose to be found through, of those it lists. None where its halo does not say.
async fn found_through(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
) -> Result<Option<Vec<Vec<u8>>>, Phrase> {
    let asked = halo_role::Query::OpensByLink;
    match ask_if_known(client, (network, abi::role::HALO), asked, signer).await? {
        Some(halo_role::Reply::OpensByLink(through)) => Ok(Some(through)),
        Some(_) => Err(words::misanswered("halo", network)),
        None => Ok(None),
    }
}

/// The web address of the node that registered `address`, where it takes sessions over TLS.
fn on_the_web(address: &str) -> Option<String> {
    let host = address.strip_prefix("wss://")?;
    crate::endpoint::endpoint_origin(&format!("https://{host}"))
}

/// An admission of `key` (of `scheme`) onto `account`, at the generation
/// identity holds for that key, good for [`CONSENT_TTL_MS`]: the preimage a
/// key already on the account signs to consent.
pub async fn admission(
    client: &Client,
    network: &str,
    scheme: abi::Scheme,
    key: Vec<u8>,
    account: u64,
    signer: &dyn Signer,
) -> Result<Admission, Phrase> {
    Ok(Admission {
        network: network.as_bytes().to_vec(),
        scheme,
        generation: generation(client, network, &key, signer).await?,
        key,
        account,
        expires_at: chain_time(client).await? + CONSENT_TTL_MS,
    })
}

/// The chain's time (unix ms): the newest block's, by which identity judges a
/// consent's end, so this device's clock has no say in it. A key on no account
/// yet may read it too.
async fn chain_time(client: &Client) -> Result<u64, Phrase> {
    let mut heads = (client.heads_kept().await).map_err(|error| error.said())?;
    match heads.next().await {
        Some(head) => head.map(|head| head.time).map_err(|error| error.said()),
        None => Err(phrase!(node_closed_connection_before_it)),
    }
}

/// An invite a device came to the node by: its 32-byte public key, and its secret's signature over
/// this use of it (identity's `InviteUse`, under `INVITE_NAMESPACE`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Invited {
    pub key: Vec<u8>,
    pub proof: Vec<u8>,
}

/// `op` as a device that came to the node by `invite` signs it: a `Create` or `AddKey` in its
/// invited form, which uses the invite up; any other op as it is.
pub fn invited(op: Op, invite: Option<Invited>) -> Op {
    let Some(Invited { key: invite, proof }) = invite else {
        return op;
    };
    match op {
        Op::Create { name, scheme } => Op::CreateInvited {
            name,
            scheme,
            invite,
            proof,
        },
        Op::AddKey {
            scheme,
            label,
            consent,
        } => Op::AddKeyInvited {
            scheme,
            label,
            consent,
            invite,
            proof,
        },
        op => op,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Signup {
    Account((u64, String)),
    NeedsInvite,
}

/// The account the signer's key holds, named as asked, by its number and name; made, with the
/// invite the device came to the node by, where the key holds none.
pub async fn account(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
    name: &str,
    invite: Option<Invited>,
) -> Result<Signup, Missed> {
    let name = name.trim();
    match account_of_key(client, network, signer.public_key(), signer).await? {
        Some((number, held)) if held == name => return Ok(Signup::Account((number, held))),
        Some((number, _)) => {
            let rename = Op::SetName {
                account: number,
                name: name.to_owned(),
            };
            settled(client, network, signer, &rename)
                .await
                .map_err(Unlanded::said)?;
            return Ok(Signup::Account((number, name.to_owned())));
        }
        None => {}
    }
    let needs_invite = invite.is_none() && by_invite_alone(client, network, signer).await?;
    if needs_invite {
        return Ok(Signup::NeedsInvite);
    }
    let create = Op::Create {
        name: name.to_owned(),
        scheme: signer.scheme(),
    };
    let output = settled(client, network, signer, &invited(create, invite))
        .await
        .map_err(Unlanded::said)?;
    let number = abi::decode::<u64>(&output).map_err(|refusal| words::unread(&refusal.sentence))?;
    Ok(Signup::Account((number, name.to_owned())))
}

/// Why an op is not known to have applied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unlanded {
    /// The network turned it down.
    Refused(abi::Refusal),
    /// It never left this device.
    Unsent(Phrase),
    /// Nothing here can tell whether it applied.
    Unknown(Phrase),
}

impl Unlanded {
    pub fn said(self) -> Phrase {
        match self {
            Unlanded::Refused(refusal) => rejected(refusal),
            Unlanded::Unsent(said) | Unlanded::Unknown(said) => said,
        }
    }
}

pub async fn settled(
    client: &Client,
    network: &str,
    signer: &dyn Signer,
    op: &impl borsh::BorshSerialize,
) -> Result<Vec<u8>, Unlanded> {
    let target = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| Unlanded::Unsent(error.said()))?;
    let landing = Landing::new(network.as_bytes(), &target, abi::encode(op));
    let landed = land(client, signer, landing)
        .await
        .map_err(|error| Unlanded::Unknown(error.said()))?;
    match landed {
        Landed::Carried { located, .. } => {
            match located.tx.receipt.map(|receipt| receipt.outcome) {
                Some(abi::Outcome::Applied { output }) => Ok(output),
                Some(abi::Outcome::Rejected(refusal)) => Err(Unlanded::Refused(refusal)),
                None => Err(Unlanded::Unknown(phrase!(network_took_it_but_its))),
            }
        }
        Landed::Refused { refusal, .. } => Err(Unlanded::Refused(refusal)),
        Landed::Unknown { .. } => Err(Unlanded::Unknown(phrase!(networks_answer_went_missing_so))),
        Landed::Unsigned(unsigned) => Err(Unlanded::Unsent(unsigned.0)),
    }
}

pub async fn submit(client: &Client, frame: Vec<u8>) -> Result<Vec<u8>, Missed> {
    let receipt = client.preconfirm(frame).await?;
    match receipt.outcome {
        abi::Outcome::Applied { output } => Ok(output),
        abi::Outcome::Rejected(refusal) => Err(rejected(refusal).into()),
    }
}

pub fn rejected(refusal: abi::Refusal) -> Phrase {
    if refusal.reason == abi::reason::ALREADY_EXISTS {
        return phrase!(this_devices_key_already_belongs);
    }
    words::refused(&refusal.sentence)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use crate::{FixedSigner, SignError};

    async fn node_answering_with_status_and_content_type(
        status: &'static str,
        kind: &'static str,
        body: Vec<u8>,
    ) -> Client {
        node_at(0, status, kind, body).await
    }

    async fn node_at(
        chain_time: u64,
        status: &'static str,
        kind: &'static str,
        body: Vec<u8>,
    ) -> Client {
        use futures::SinkExt as _;
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut asked = [0; 21];
                let read = stream.peek(&mut asked).await.unwrap_or(0);
                let names_nothing = &asked[..read] == b"GET /v1/capabilities ";
                if asked[..read].starts_with(b"GET /v1/heads ") {
                    let mut heads = tokio_tungstenite::accept_async(stream).await.unwrap();
                    let head = crate::wire::Head {
                        height: 1,
                        id: [1; 32],
                        time: chain_time,
                    };
                    let head = tokio_tungstenite::tungstenite::Message::Binary(abi::encode(&head));
                    heads.send(head).await.unwrap();
                    continue;
                }
                let mut reader = tokio::io::BufReader::new(&mut stream);
                let (mut line, mut length) = (String::new(), 0);
                while reader.read_line(&mut line).await.unwrap_or(0) > 2 {
                    if let Some((name, value)) = line.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let _ = reader.read_exact(&mut vec![0; length]).await;
                let (status, body) = match names_nothing {
                    true => ("404 Not Found", &b""[..]),
                    false => (status, &body[..]),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(body).await;
            }
        });
        let client = Client::new(url);
        client.heard(crate::wire::Tip {
            height: 1,
            id: [1; 32],
        });
        client.heard_roles(&abi::Roles::from_iter([(
            abi::role::IDENTITY,
            own::PROGRAM,
        )]));
        client
    }

    fn status_binding(identity: &str) -> crate::wire::Status {
        crate::wire::Status {
            network: "testkit".into(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 4,
            tip: [5; 32],
            root: abi::Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: crate::wire::NODE_CONTRACT,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([(abi::role::IDENTITY, identity)]),
        }
    }

    async fn node_binding_identity(
        binds: &'static str,
        serves: &'static str,
    ) -> (Client, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        node_serving(binds, serves, |_: Query| Ok(Reply::Generation(3))).await
    }

    async fn node_serving<Q, R>(
        binds: &'static str,
        serves: &'static str,
        answers: impl Fn(Q) -> Result<R, abi::Refusal> + Send + 'static,
    ) -> (Client, std::sync::Arc<std::sync::Mutex<Vec<String>>>)
    where
        Q: borsh::BorshDeserialize + 'static,
        R: borsh::BorshSerialize + 'static,
    {
        let served = move |target: &str, query: &[u8]| match target == serves {
            true => answers(abi::decode(query).unwrap()).map(|reply| abi::encode(&reply)),
            false => Err(runs_nowhere(target)),
        };
        node_answering(binds, served).await
    }

    fn runs_nowhere(program: &str) -> abi::Refusal {
        abi::Refusal::new(abi::reason::UNKNOWN_PROGRAM, program)
    }

    /// Answers each query by the program it goes to and its bytes.
    async fn node_answering(
        binds: &'static str,
        answers: impl Fn(&str, &[u8]) -> Result<Vec<u8>, abi::Refusal> + Send + 'static,
    ) -> (Client, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = asked.clone();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut reader = tokio::io::BufReader::new(&mut stream);
                let (mut request, mut line, mut length) = (String::new(), String::new(), 0);
                reader.read_line(&mut request).await.unwrap();
                while reader.read_line(&mut line).await.unwrap_or(0) > 2 {
                    let sized = line
                        .split_once(':')
                        .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
                    if let Some((_, value)) = sized {
                        length = value.trim().parse().unwrap_or(0);
                    }
                    line.clear();
                }
                let mut body = vec![0; length];
                let _ = reader.read_exact(&mut body).await;
                let (status, answer) = match request.starts_with("GET /v1/status ") {
                    true => ("200 OK", abi::encode(&status_binding(binds))),
                    false => {
                        let query: crate::wire::Query = abi::decode(&body).unwrap();
                        let crate::wire::Ask::Signed(frame) = query.ask else {
                            panic!("an unsigned query");
                        };
                        let frame: crate::wire::Frame = abi::decode(&frame).unwrap();
                        let target = frame.body.target.clone();
                        seen.lock().unwrap().push(target.clone());
                        match answers(&target, &frame.body.payload) {
                            Ok(reply) => ("200 OK", abi::encode(&reply)),
                            Err(refused) => ("400 Bad Request", abi::encode(&refused)),
                        }
                    }
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {BYTES}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.len()
                );
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&answer).await;
            }
        });
        let client = Client::new(url);
        client.heard(crate::wire::Tip {
            height: 1,
            id: [1; 32],
        });
        client.heard_roles(&abi::Roles::from_iter([(
            abi::role::IDENTITY,
            own::PROGRAM,
        )]));
        (client, asked)
    }

    #[tokio::test]
    async fn a_moved_identity_role_is_asked_where_the_status_now_binds_it() {
        let (client, asked) = node_binding_identity("owner/identity", "owner/identity").await;
        let answered = generation(&client, "testkit", &[1], &FixedSigner).await;
        assert_eq!(answered, Ok(3));
        assert_eq!(*asked.lock().unwrap(), [own::PROGRAM, "owner/identity"]);
        let again = generation(&client, "testkit", &[1], &FixedSigner).await;
        assert_eq!(again, Ok(3));
        assert_eq!(
            *asked.lock().unwrap(),
            [own::PROGRAM, "owner/identity", "owner/identity"],
            "the moved binding is kept"
        );
    }

    #[tokio::test]
    async fn an_unknown_identity_the_status_still_binds_is_refused_as_it_came() {
        let (client, asked) = node_binding_identity(own::PROGRAM, "nobody").await;
        let answered = generation(&client, "testkit", &[1], &FixedSigner).await;
        assert_eq!(answered, Err(words::refused(own::PROGRAM)));
        assert_eq!(*asked.lock().unwrap(), [own::PROGRAM]);
    }

    #[tokio::test]
    async fn a_key_that_holds_nothing_is_told_from_one_whose_account_is_deleted() {
        let own = Some(abi::BlobId::Sha256([7; 32]));
        let card = identity::Card {
            name: "mina".into(),
            avatar: own,
            bio: None,
            updated_at: 0,
        };
        let account = move |number, keys: Vec<Vec<u8>>| identity::Account {
            number,
            card: card.clone(),
            control: identity::Control::User {
                keys: (keys.into_iter())
                    .map(|key| identity::Key {
                        scheme: abi::Scheme::Ed25519,
                        key,
                        label: None,
                        added_at: 0,
                    })
                    .collect(),
            },
        };
        let answers = move |query: Query| match query {
            Query::OfKey { key } => Ok(Reply::Number((key == [9]).then_some(9))),
            Query::Get { number: 4 } => Ok(Reply::Account(Some(account(4, Vec::new())))),
            Query::Get { number: 5 } => Ok(Reply::Account(Some(account(5, vec![vec![2]])))),
            Query::Get { number: 6 } => Err(abi::Refusal::new(
                abi::reason::UNAUTHORIZED,
                "only people here read",
            )),
            Query::Get { number: 9 } => Ok(Reply::Account(Some(account(9, vec![vec![9]])))),
            query => panic!("{query:?}"),
        };
        let (client, _) = node_serving(own::PROGRAM, own::PROGRAM, answers).await;
        let holds =
            async |key, last| holds(&client, "testkit", vec![key], last, &FixedSigner).await;
        let mina = Holds::Account(9, "mina".into(), Ok(own));
        assert_eq!(holds(9, Some(4)).await, Ok(mina));
        assert_eq!(holds(1, Some(4)).await, Ok(Holds::Deleted));
        assert_eq!(holds(1, Some(5)).await, Ok(Holds::Nothing), "a removed key");
        assert_eq!(
            holds(1, Some(6)).await,
            Ok(Holds::Nothing),
            "one told no more"
        );
        assert_eq!(holds(1, None).await, Ok(Holds::Nothing));
    }

    #[tokio::test]
    async fn an_account_with_no_picture_is_told_of_the_one_its_network_lends_and_whether_it_said() {
        use identity_contract::{Query, Reply};
        let lent = abi::BlobId::Sha256([4; 32]);
        let mina = identity::Account {
            number: 9,
            card: identity::Card {
                name: "mina".into(),
                avatar: None,
                bio: None,
                updated_at: 0,
            },
            control: identity::Control::User { keys: Vec::new() },
        };
        let shown = async |lends: Result<Option<abi::BlobId>, &'static str>| {
            let mina = mina.clone();
            let answers = move |query: Query| match query {
                Query::OfKey { .. } => Ok(Reply::Number(Some(9))),
                Query::Get { number: 9 } => Ok(Reply::Account(Some(mina.clone()))),
                Query::Faces { accounts } if accounts == [9] => {
                    let avatar = lends.map_err(|reason| abi::Refusal::new(reason, "not told"))?;
                    let known = identity::Known {
                        avatar,
                        ..identity::Known::of(&mina)
                    };
                    let face = own::Face::of(known).map(abi::open::Open::from);
                    Ok(Reply::Faces(vec![face]))
                }
                query => panic!("{query:?}"),
            };
            let (client, _) = node_serving(own::PROGRAM, own::PROGRAM, answers).await;
            match holds(&client, "testkit", vec![9], None, &FixedSigner).await {
                Ok(Holds::Account(9, _, picture)) => picture.ok(),
                other => panic!("the key is let in all the same: {other:?}"),
            }
        };
        assert_eq!(shown(Ok(Some(lent))).await, Some(Some(lent)));
        assert_eq!(shown(Ok(None)).await, Some(None));
        let older_identity = Err(abi::reason::INVALID_INPUT);
        assert_eq!(shown(older_identity).await, Some(None), "it lends none");
        let failed = Err(abi::reason::PROTOCOL);
        assert_eq!(
            shown(failed).await,
            None,
            "it did not say that there is none"
        );
    }

    #[tokio::test]
    async fn an_account_takes_an_invite_where_the_validators_let_its_own_people_alone_read() {
        use abi::kernel::validators::QueryPolicy;
        let told = async |said: Result<QueryPolicy, &'static str>| {
            let answers = move |read: carrier::Read| {
                assert_eq!(read, carrier::Read::Valset(valset::Read::QueryPolicy));
                said.map(|policy| carrier::Answer::Valset(valset::Answer::QueryPolicy(policy)))
                    .map_err(|reason| abi::Refusal::new(reason, "no such read"))
            };
            let (client, _) = node_serving(own::PROGRAM, carrier::PROGRAM, answers).await;
            by_invite_alone(&client, "testkit", &FixedSigner).await
        };
        assert_eq!(told(Ok(QueryPolicy::Closed)).await, Ok(true));
        assert_eq!(told(Ok(QueryPolicy::Signed)).await, Ok(false));
        assert_eq!(told(Ok(QueryPolicy::Open)).await, Ok(false));
        assert_eq!(told(Err(abi::reason::UNSUPPORTED)).await, Ok(false));
        assert!(told(Err(abi::reason::PROTOCOL)).await.is_err());
    }

    #[tokio::test]
    async fn a_node_validates_its_network_where_its_key_is_among_the_validators() {
        let among = async |validators: Vec<Vec<u8>>| {
            let answers = move |read: carrier::Read| {
                assert_eq!(read, carrier::Read::Valset(valset::Read::Validators));
                let validators = valset::Answer::Validators(validators.clone());
                Ok(carrier::Answer::Valset(validators))
            };
            let (client, _) = node_serving(own::PROGRAM, carrier::PROGRAM, answers).await;
            validates(&client, "testkit", &FixedSigner).await
        };
        let another = vec![0; 32];
        assert_eq!(among(vec![another.clone()]).await, Ok(false));
        assert_eq!(
            among(vec![another, FixedSigner.public_key()]).await,
            Ok(true)
        );
    }

    /// The ways to a network that the computer `[1; 32]` alone runs, where each key speaks and registered so.
    async fn told_by(
        speaking: Vec<(Vec<u8>, Vec<String>)>,
        registered: Vec<(Vec<u8>, Option<&str>)>,
    ) -> Result<WaysThere, Phrase> {
        told_by_its_halo(Ok(Vec::new()), speaking, registered).await
    }

    /// The same, where its halo answers `through` when asked which introducers it is found through.
    async fn told_by_its_halo(
        through: Result<Vec<Vec<u8>>, abi::Refusal>,
        speaking: Vec<(Vec<u8>, Vec<String>)>,
        registered: Vec<(Vec<u8>, Option<&str>)>,
    ) -> Result<WaysThere, Phrase> {
        const HALO: &str = "halo-of-a-test";
        let member = |(key, address): (Vec<u8>, Option<&str>)| abi::kernel::validators::Member {
            key,
            address: address.map(str::to_owned),
            halo: String::new(),
        };
        let members: Vec<_> = registered.into_iter().map(member).collect();
        let reads = move |read| match read {
            carrier::Read::Valset(valset::Read::Validators) => {
                valset::Answer::Validators(vec![vec![1; 32]])
            }
            carrier::Read::Valset(valset::Read::Members) => {
                valset::Answer::Members(members.clone())
            }
            _ => valset::Answer::Speaking(speaking.clone()),
        };
        let answers = move |target: &str, query: &[u8]| match target {
            carrier::PROGRAM => {
                let read = abi::decode(query).unwrap();
                Ok(abi::encode(&carrier::Answer::Valset(reads(read))))
            }
            HALO => {
                assert_eq!(abi::decode(query), Ok(halo_role::Query::OpensByLink));
                let through = through.clone()?;
                Ok(abi::encode(&halo_role::Reply::OpensByLink(through)))
            }
            other => Err(runs_nowhere(other)),
        };
        let (client, _) = node_answering(own::PROGRAM, answers).await;
        client.heard_roles(&abi::Roles::from_iter([(abi::role::HALO, HALO)]));
        ways_there(&client, "testkit", &FixedSigner).await
    }

    #[tokio::test]
    async fn one_validator_is_not_necessarily_the_only_member() {
        let alone = async |keys: Vec<u8>| {
            let members = keys.into_iter().map(|key| (vec![key; 32], None)).collect();
            told_by(Vec::new(), members).await.unwrap().alone
        };
        assert_eq!(alone(vec![1]).await, Some(vec![1; 32]));
        assert_eq!(alone(vec![1, 2]).await, None);
        assert_eq!(alone(vec![2]).await, None);
        assert_eq!(alone(Vec::new()).await, None);
    }

    #[tokio::test]
    async fn the_computer_beside_the_member_can_name_it_but_a_person_cannot() {
        const HALO: &str = "paired";
        let named = async |other: Result<Option<Vec<u8>>, abi::Refusal>| {
            let answers = move |target: &str, query: &[u8]| match target {
                HALO => {
                    let asked = halo_role::Query::Beside { key: vec![1; 32] };
                    assert_eq!(abi::decode(query), Ok(asked));
                    let other = other.clone()?;
                    Ok(abi::encode(&halo_role::Reply::Beside(other)))
                }
                own::PROGRAM => {
                    let own::Query::Who { are } = abi::decode(query).unwrap() else {
                        panic!("not asked who holds the keys");
                    };
                    let accounts = are.into_iter().map(|reference| {
                        let own::Reference::Key(key) = reference else {
                            panic!("not a key")
                        };
                        let computer = key == [2; 32];
                        let keys = vec![own::Key {
                            scheme: abi::Scheme::Ed25519,
                            key,
                            label: None,
                            added_at: 0,
                        }];
                        let control = match computer {
                            true => own::Control::Program {
                                manager: 1,
                                category: own::Category::Computer,
                                life: own::Life::Active { keys },
                                script: None,
                            },
                            false => own::Control::User { keys },
                        };
                        let account = own::Account {
                            number: if computer { 2 } else { 1 },
                            card: own::Card {
                                name: if computer { "press" } else { "mina" }.into(),
                                avatar: None,
                                bio: None,
                                updated_at: 0,
                            },
                            control,
                        };
                        Some(abi::open::Open::of(&own::Known::of(&account)))
                    });
                    Ok(abi::encode(&own::Reply::Known(accounts.collect())))
                }
                other => Err(runs_nowhere(other)),
            };
            let (client, _) = node_answering(own::PROGRAM, answers).await;
            client.heard_roles(&abi::Roles::from_iter([
                (abi::role::HALO, HALO),
                (abi::role::IDENTITY, own::PROGRAM),
            ]));
            computer_name(&client, "testkit", &FixedSigner, vec![1; 32]).await
        };
        assert_eq!(named(Ok(Some(vec![2; 32]))).await, Ok(Some("press".into())));
        assert_eq!(named(Ok(None)).await, Ok(None));
        let failed = abi::Refusal::new(abi::reason::UNSUPPORTED, "no such query");
        assert_eq!(named(Err(failed)).await, Ok(None));
        let failed = abi::Refusal::new("internal", "it failed");
        assert!(
            named(Err(failed)).await.is_err(),
            "a failure read as no name"
        );
    }

    #[tokio::test]
    async fn a_network_is_found_by_its_link_where_a_computer_that_runs_it_says_so() {
        let (runs, left) = (vec![1; 32], vec![2; 32]);
        let is_found =
            async |speaking| told_by(speaking, Vec::new()).await.map(|ways| ways.by_link);
        let other = || vec!["stated".to_owned()];
        let found = || vec!["stated".to_owned(), valset::FOUND_BY_LINK.to_owned()];
        assert_eq!(is_found(vec![(runs.clone(), found())]).await, Ok(true));
        let one_that_left = vec![(runs, other()), (left, found())];
        assert_eq!(is_found(one_that_left).await, Ok(false));
        assert_eq!(is_found(Vec::new()).await, Ok(false));
    }

    #[tokio::test]
    async fn the_introducers_a_network_is_found_through_are_those_its_halo_says() {
        let chosen = vec![vec![7; 32]];
        let through = async |says, is_found| {
            let names = match is_found {
                true => vec![valset::FOUND_BY_LINK.to_owned()],
                false => Vec::new(),
            };
            let ways = told_by_its_halo(says, vec![(vec![1; 32], names)], Vec::new()).await;
            ways.map(|ways| (ways.by_link, ways.through))
        };
        let refuses = |reason| Err(abi::Refusal::new(reason, "no"));
        let said = through(Ok(chosen.clone()), true).await;
        assert_eq!(said, Ok((true, Some(chosen.clone()))));
        let said = through(Ok(chosen), false).await;
        assert_eq!(said, Ok((false, Some(Vec::new()))), "none finds it yet");
        let said = through(refuses(abi::reason::UNSUPPORTED), true).await;
        assert_eq!(said, Ok((true, None)), "a halo that knows no such question");
        let said = through(refuses(abi::reason::UNAUTHORIZED), true).await;
        assert!(said.is_err(), "{said:?}");
    }

    #[tokio::test]
    async fn a_network_is_on_the_web_where_a_computer_that_runs_it_registered_an_address_there() {
        let (runs, left) = (vec![1; 32], vec![2; 32]);
        let on_the_web = async |registered| {
            let ways = told_by(Vec::new(), registered).await.unwrap();
            ways.on_the_web
        };
        let garage = "wss://garage.example.org:443";
        for (address, opens) in [
            (Some(garage), Some("https://garage.example.org")),
            (
                Some("wss://garage.example.org:8443"),
                Some("https://garage.example.org:8443"),
            ),
            (Some("ws://192.168.0.7:8080"), None),
            (None, None),
        ] {
            let told = on_the_web(vec![(runs.clone(), address)]).await;
            assert_eq!(told.as_deref(), opens, "{address:?}");
        }
        assert_eq!(on_the_web(vec![(left, Some(garage))]).await, None);
    }

    #[tokio::test]
    async fn a_suspended_accounts_key_is_said_to_be_refused_and_not_to_hold_nothing() {
        let refused = abi::Refusal::new(abi::reason::UNAUTHORIZED, "account 7 is suspended");
        let client = node_answering_with_status_and_content_type(
            "400 Bad Request",
            BYTES,
            abi::encode(&refused),
        )
        .await;
        let held = holds(&client, "testkit", vec![1], Some(7), &FixedSigner).await;
        let why = words::refused("account 7 is suspended");
        assert_eq!(held, Err(Missed::Otherwise(why)));
    }

    const BYTES: &str = "application/octet-stream";
    const PLAIN: &str = "text/plain; charset=utf-8";

    #[tokio::test]
    async fn only_a_node_s_own_sentence_reaches_a_failure() {
        let client = node_answering_with_status_and_content_type(
            "503 Service Unavailable",
            PLAIN,
            b"the node is catching up".to_vec(),
        )
        .await;
        let error = client.status().await.unwrap_err().to_string();
        assert_eq!(error, "node answered 503: the node is catching up");
        let page = b"<html><head><title>301 Moved Permanently</title></head></html>".to_vec();
        let client =
            node_answering_with_status_and_content_type("301 Moved Permanently", "text/html", page)
                .await;
        let error = client.status().await.unwrap_err().to_string();
        assert_eq!(error, format!("node answered 301: {}", crate::NOT_A_NODE));
    }

    #[tokio::test]
    async fn a_refused_key_holds_no_account_and_a_failed_node_is_no_answer() {
        let refused = abi::Refusal::new(abi::reason::UNAUTHORIZED, "account 7 is suspended");
        let client = node_answering_with_status_and_content_type(
            "400 Bad Request",
            BYTES,
            abi::encode(&refused),
        )
        .await;
        let lookup = account_of_key(&client, "testkit", vec![1], &FixedSigner).await;
        assert_eq!(lookup, Ok(None));
        let trapped = abi::Refusal::new(abi::reason::TRAP, "out of fuel");
        let client = node_answering_with_status_and_content_type(
            "400 Bad Request",
            BYTES,
            abi::encode(&trapped),
        )
        .await;
        let lookup = account_of_key(&client, "testkit", vec![1], &FixedSigner).await;
        assert_eq!(lookup, Err(words::refused("out of fuel").into()));
        let client = node_answering_with_status_and_content_type(
            "503 Service Unavailable",
            PLAIN,
            b"down".to_vec(),
        )
        .await;
        let lookup = account_of_key(&client, "testkit", vec![1], &FixedSigner).await;
        assert!(lookup.is_err());
    }

    #[tokio::test]
    async fn an_identity_that_keeps_no_recovery_keys_is_told_from_one_that_failed() {
        let answering = |status, body: Vec<u8>| {
            node_answering_with_status_and_content_type(status, BYTES, body)
        };
        let refusing = |reason| {
            answering(
                "400 Bad Request",
                abi::encode(&abi::Refusal::new(reason, "no such query")),
            )
        };
        for without in [abi::reason::INVALID_INPUT, abi::reason::UNSUPPORTED] {
            let without = refusing(without).await;
            let keys = recovery_keys(&without, "testkit", 7, &FixedSigner).await;
            assert_eq!(keys, Ok(None));
            let seals = recovery_seals(&without, "testkit", vec![1], &FixedSigner).await;
            assert_eq!(seals, Ok(Vec::new()));
        }
        let failed = refusing(abi::reason::TRAP).await;
        let keys = recovery_keys(&failed, "testkit", 7, &FixedSigner).await;
        assert!(keys.is_err());
        let seals = recovery_seals(&failed, "testkit", vec![1], &FixedSigner).await;
        assert!(seals.is_err());
        let none = Reply::RecoveryKeys(identity::PageResponse {
            height: 9,
            items: Vec::new(),
            next: None,
        });
        let knowing = answering("200 OK", abi::encode(&abi::encode(&none))).await;
        let keys = recovery_keys(&knowing, "testkit", 7, &FixedSigner).await;
        assert_eq!(keys, Ok(Some(Vec::new())));
    }

    #[tokio::test]
    async fn an_admission_ends_by_the_chains_clock_on_a_device_twenty_minutes_slow() {
        let reply = abi::encode(&abi::encode(&Reply::Generation(3)));
        let device = rt::time::SystemTime::now()
            .duration_since(rt::time::UNIX_EPOCH)
            .unwrap();
        let chain = device.as_millis() as u64 + 20 * 60 * 1000;
        let client = node_at(chain, "200 OK", BYTES, reply).await;
        let built = admission(
            &client,
            "testkit",
            abi::Scheme::Secp256r1,
            vec![7; 32],
            12,
            &FixedSigner,
        )
        .await
        .unwrap();
        assert_eq!(
            built,
            Admission {
                network: b"testkit".to_vec(),
                scheme: abi::Scheme::Secp256r1,
                key: vec![7; 32],
                generation: 3,
                account: 12,
                expires_at: chain + CONSENT_TTL_MS,
            }
        );
    }

    fn locked() -> Phrase {
        Phrase::as_is("The key is locked.")
    }

    #[tokio::test]
    async fn a_refused_signature_is_the_flows_answer_in_both_languages() {
        struct Refusing;
        impl Signer for Refusing {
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
            ) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
                Box::pin(std::future::ready(Err(SignError(locked()))))
            }
        }
        let status = crate::wire::Status {
            network: "testkit".into(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 4,
            tip: [5; 32],
            root: abi::Root([6; 32]),
            epoch: 7,
            identity: vec![8],
            contract: crate::wire::NODE_CONTRACT,
            genesis: [9; 32],
            roles: abi::Roles::from_iter([
                (abi::role::PROGRAMS, "r"),
                (abi::role::VALIDATORS, "v"),
                (abi::role::IDENTITY, "i"),
                (abi::role::BLOBS, "b"),
                (abi::role::AWAITS, "a"),
            ]),
        };
        let client =
            node_answering_with_status_and_content_type("200 OK", BYTES, abi::encode(&status))
                .await;
        let create = Op::Create {
            name: "a".into(),
            scheme: abi::Scheme::Ed25519,
        };
        let submitted = settled(&client, "testkit", &Refusing, &create).await;
        assert_eq!(submitted, Err(Unlanded::Unsent(locked())));
        let asked = ask(&client, "testkit", Query::Get { number: 1 }, &Refusing).await;
        assert!(matches!(asked, Err(missed) if missed == locked().into()));
    }

    #[test]
    fn an_identity_refusal_reads_by_its_token() {
        let taken = abi::Refusal::new(abi::reason::ALREADY_EXISTS, "reworded upstream");
        assert!(
            rejected(taken)
                .english()
                .starts_with("This device's key already belongs")
        );
        let expired = abi::Refusal::new(abi::reason::UNAUTHORIZED, "the invite has expired");
        assert_eq!(
            rejected(expired),
            words::refused("the invite has expired"),
            "a sentence picked by a word in the program's"
        );
    }

    #[test]
    fn what_was_missed_says_whether_anything_answered() {
        let silent = [
            Error::Unreachable(words::own("reworded upstream")),
            Error::Offline(words::own("reworded upstream")),
            Error::Transport(words::own("Failed to fetch")),
        ];
        for error in silent {
            assert!(matches!(Missed::from(error), Missed::Unanswered(_)));
        }
        let answered = [
            Error::Refused(abi::Refusal::new(
                abi::reason::TRAP,
                "error sending request",
            )),
            Error::Decode(abi::Refusal::new(abi::reason::TRAP, "timed out")),
            Error::Failed {
                status: 503,
                sentence: "the session expired".into(),
            },
            Error::NotANode { status: 301 },
        ];
        for error in answered {
            let said = error.said();
            assert_eq!(Missed::from(error), Missed::Otherwise(said));
        }
    }
}
