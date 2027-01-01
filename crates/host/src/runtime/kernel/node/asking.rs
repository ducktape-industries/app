//! What a view may not do on its own: the person's yes an op waits for before it is signed. An op to
//! a program in an office is known to ask when the request arrives; an op its own program marks as taking
//! something away, or as one that counts, is known once that program has been asked, so the task holds the press that
//! came with the request and spends it only if a card goes up. What counts is signed after the yes by a key of the
//! account that checks who is there (`backend::guard`), and where only other devices have one, the yes asks for it there.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use identity_contract::RemovalAgreement;
use program::within::Sealed;

use super::super::super::consent;
use super::super::confirming;
use super::super::labels::labels;
use super::*;
use crate::backend::guard::{self, By, Guard, Unsigned, Whose};
use crate::locale::Phrase;
use crate::runtime::roster;
use crate::runtime::view::Press;

const KEEPS_NOTHING: &str =
    "`key.keep` signs only what keeps the person's own devices together for this program";

const SIGNS_NOT: &str = "`device.sign` signs only for the programs that hand keys out on this network: send this by `op.submit`";

/// Who asks, and the queue the request came in on ([`consent::queue_in`]).
pub(super) struct Asker {
    waiting: &'static consent::Queue,
    pub(super) program: &'static str,
    view: Option<u64>,
    /// The place the view shows as it asks.
    showing: Option<String>,
}

impl Asker {
    pub(super) fn of(view: &View) -> Self {
        Self {
            waiting: consent::waiting(),
            program: view.program,
            view: crate::runtime::notifier::is_a_panes(view.instance).then_some(view.instance),
            showing: view.showing.clone(),
        }
    }

    /// `consent_refused` for the person's no, and `not_asked` where they were not asked: another ask
    /// of this view waits, or there is nowhere to ask. The ask goes with its task: aborted with its
    /// view, it is withdrawn.
    pub(super) async fn show(
        &self,
        words: crate::locale::InEach<consent::Card>,
    ) -> Result<(), wire::Error> {
        let refused = |code, message: &str| Err(wire::Error::new(code, message));
        let queued = consent::queue_in(self.waiting, self.program, self.view, words);
        let Some(mut told) = queued else {
            let waits = "another confirmation for this view is still waiting";
            return refused(refusal::NOT_ASKED, waits);
        };
        consent::moved();
        match told.answer().await {
            Some(true) => Ok(()),
            Some(false) => refused(refusal::CONSENT_REFUSED, "you didn’t approve it"),
            None => refused(refusal::NOT_ASKED, "there is nowhere to ask you about it"),
        }
    }

    /// The way they pick on a card that has some, by its place. None where they close it, or it was asked nowhere.
    async fn way(&self, words: crate::locale::InEach<consent::Card>) -> Option<usize> {
        let mut told = consent::queue_next_in(self.waiting, self.program, self.view, words);
        consent::moved();
        match told.chosen().await {
            Some(consent::Answer::Way(at)) => Some(at),
            _ => None,
        }
    }

    /// Has `guard` find the person, and where it does not, by whatever else they pick. None where they go on with it on
    /// another device of theirs, which they may where it `can_go_elsewhere`.
    async fn finds(
        &self,
        guard: &Guard,
        why: &Phrase,
        stands: std::time::Duration,
        can_go_elsewhere: bool,
    ) -> Result<Option<Arc<dyn noded_client::Signer>>, wire::Error> {
        let mut way = guard.way;
        loop {
            let unfound = match guard.by(way).checked(why, stands).await {
                Ok(signer) => return Ok(Some(signer)),
                Err(Unsigned::Unfound(unfound)) => unfound,
                Err(unsigned) => return Err(guard::refused(&unsigned.said())),
            };
            let card = consent::another_way(guard, way, &unfound, can_go_elsewhere);
            let picked = match card {
                Some((card, goes)) => self.way(card).await.and_then(|at| goes.get(at).copied()),
                None => None,
            };
            match picked {
                Some(consent::Goes::By(picked)) => way = picked,
                Some(consent::Goes::Elsewhere) => return Ok(None),
                None => return Err(guard::refused(&Unsigned::Unfound(unfound).said())),
            }
        }
    }
}

/// What lets a request put its card up.
pub(super) enum Admitted {
    /// It asks whatever its target says, and spent its press as it arrived.
    Already,
    /// The press it arrived with, if a card turns out to be needed.
    By(Option<Press>),
}

impl Admitted {
    /// `None` when the request is refused at once: it asks for a role and has no press or no key.
    pub(super) fn of(view: &mut View, id: u64, asks: bool) -> Option<Self> {
        match asks {
            true => may_ask(view, id).then_some(Self::Already),
            false => {
                let press = view.activation.clone();
                Some(Self::By(press.filter(Press::fresh_for_an_op)))
            }
        }
    }

    pub(super) fn admit(self, node: &Node) -> Result<(), wire::Error> {
        let pressed = match self {
            Self::Already => return Ok(()),
            Self::By(press) => press.is_some_and(|press| press.spend()),
        };
        if !pressed {
            return Err(unpressed());
        }
        match (node.seat.as_ref()).is_some_and(backend::NetworkSeat::seated) {
            true => Ok(()),
            false => Err(locked()),
        }
    }
}

/// What signs an op after the person's yes: the key that checked who is there, or none for the one that is seated.
pub(super) type Signer = Option<Arc<dyn noded_client::Signer>>;

/// The yes one op waits for, asked of the program it goes to.
struct Asking {
    asker: Asker,
    admitted: Admitted,
    signing: consent::Signing,
    role: Option<consent::RoleAsk>,
}

impl Asking {
    async fn yes(self, node: &Node) -> Result<Signer, wire::Error> {
        let Self {
            asker,
            admitted,
            signing,
            role,
        } = self;
        let weighed = super::super::describe::weighed(node, &signing).await?;
        let by = signs(node, &signing, weighed.counts).await?;
        let asks = role.is_some() || weighed.takes != consent::Takes::Nothing || by != By::TheSeat;
        if !asks {
            return Ok(None);
        }
        admitted.admit(node)?;
        let (words, description) = futures::future::join(
            confirming::words(node, &signing.target, signing.body.clone(), signing.own),
            description(node, &signing.target, signing.body.clone()),
        )
        .await;
        let read = consent::Read {
            words,
            description,
            ..read(node, &signing, weighed.takes, by).await
        };
        let elsewhere = Elsewhere::of(node, &signing, &read, asker.showing.as_deref());
        if let (By::Elsewhere(keys), None | Some(Elsewhere::IsThere)) = (&read.by, &elsewhere) {
            return Err(signed_elsewhere(keys));
        }
        let names = names(node, signing.own, [&signing], [&read]).await;
        let program = asker.program;
        asker.show(signing.words(role, &read, &names)).await?;
        let asks = Counted {
            own: signing.own,
            names: &names,
            changes_keys: signing.changes_keys(),
            can_go_elsewhere: elsewhere.is_some(),
        };
        let signer = checked(&asker, &read.by, asks).await?;
        match (signer, elsewhere) {
            (Some(signer), _) => Ok(signer),
            (None, Some(elsewhere)) => Err(elsewhere.ask(node, program).await),
            (None, None) => Err(goes_on_elsewhere()),
        }
    }
}

/// What signs, for the account in front, an op that `counts`. What a guest sends is its home network's to judge.
pub(super) async fn signs(
    node: &Node,
    signing: &consent::Signing,
    counts: bool,
) -> Result<By, wire::Error> {
    let own = signing.own.filter(|_| counts && node.guest().is_none());
    let Some(account) = own else {
        return Ok(By::TheSeat);
    };
    let seat = node.seat()?;
    let identity = signing.identity();
    let guards = guard::of_account(&node.client, &seat, identity, account).await?;
    let whose = Whose {
        chain: seat.chain(),
        account,
    };
    let by = By::of(guards, whose).await;
    by.map_err(|why| guard::refused(&why))
}

/// What counts for an account, as its person is checked for it.
pub(super) struct Counted<'a> {
    pub own: Option<u64>,
    pub names: &'a consent::Names,
    /// Among what asks each time ([`consent::Signing::changes_keys`]).
    pub changes_keys: bool,
    /// Another device of theirs can be asked for it.
    pub can_go_elsewhere: bool,
}

/// The signer the person's yes gives, once they passed this device's check where it takes one. None where another device
/// of theirs signs it.
pub(super) async fn checked(
    asker: &Asker,
    by: &By,
    asks: Counted<'_>,
) -> Result<Option<Signer>, wire::Error> {
    match by {
        By::TheSeat => Ok(Some(None)),
        By::Here(here) => {
            let name = asks.own.map(|own| asks.names.of(own)).unwrap_or_default();
            let stands = match asks.changes_keys {
                true => guard::ANEW,
                false => guard::STANDS,
            };
            let why = phrase!(confirm_this_as_name, name);
            let signer = asker
                .finds(here, &why, stands, asks.can_go_elsewhere)
                .await?;
            Ok(signer.map(Some))
        }
        By::Elsewhere(_) => Ok(None),
    }
}

/// What the view tells where the person's other device goes on with it.
pub(super) fn goes_on_elsewhere() -> wire::Error {
    let waits = &crate::sentences::it_waits_on_your_other_device;
    refused(refusal::ASKED_ELSEWHERE, waits)
}

pub(super) fn signed_elsewhere(keys: &[String]) -> wire::Error {
    refused(refusal::GUARD_ELSEWHERE, &guard::elsewhere(keys))
}

pub(super) fn refused(code: &str, said: &crate::locale::Phrase) -> wire::Error {
    let said = said.said(crate::contract::os().tongue());
    wire::Error::new(code, said.to_string())
}

/// Where another device of the person signs an op.
enum Elsewhere {
    /// The op answers a request, which waits in Approvals on every device of theirs already.
    IsThere,
    Asks {
        approvals: String,
        asked: approvals_trait::ToSign,
    },
}

/// The program that fills the network's approvals role.
pub(super) fn approvals(node: &Node) -> Option<String> {
    let roles = node.roster().roles()?;
    roles.bound(abi::role::APPROVALS).ok().cloned()
}

impl Elsewhere {
    /// None where nothing could ask for it: nobody fills the network's approvals role.
    fn of(
        node: &Node,
        signing: &consent::Signing,
        read: &consent::Read,
        showing: Option<&str>,
    ) -> Option<Self> {
        let approvals = approvals(node)?;
        if approvals == signing.target {
            return Some(Self::IsThere);
        }
        let from = roster::link_to(node.seat().ok()?.chain(), &signing.program, showing)?;
        let why = read.title(crate::contract::os().tongue());
        let asked = approvals_trait::ToSign {
            target: approvals_trait::Target::Op {
                program: signing.target.clone(),
                op: signing.body.clone(),
            },
            why: why.unwrap_or_else(|| signing.target.clone()),
            signers: vec![signing.own?],
            from,
        };
        Some(Self::Asks { approvals, asked })
    }

    /// Asks for it by the key seated here, and answers the view that it is signed elsewhere.
    async fn ask(self, node: &Node, program: &'static str) -> wire::Error {
        let Self::Asks { approvals, asked } = self else {
            return goes_on_elsewhere();
        };
        let asked = approvals_trait::Op::AskToSign(asked);
        let call = methods::Call {
            target: approvals,
            body: Sealed::of::<approvals_trait::Op>(&asked).bytes(),
        };
        let held = outbox::hold(node.clone(), program, call, None).await;
        let submitted = held.and_then(|held| wire::decode(&held).map_err(malformed));
        match submitted {
            Ok(methods::Submitted::Refused { refusal, .. }) | Err(refusal) => refusal,
            Ok(methods::Submitted::Applied { .. } | methods::Submitted::InDoubt { .. }) => {
                goes_on_elsewhere()
            }
        }
    }
}

/// `call` as it would be signed for `view`, and the office's card it asks for; `op.allow` stands in for that card.
pub(super) fn signing(
    view: &View,
    call: &methods::Call,
    own: Option<u64>,
) -> (consent::Signing, Option<consent::RoleAsk>) {
    let roster = view.connection.on.roster();
    let signing = consent::Signing {
        program: view.program.to_owned(),
        formerly: roster.renamed_from(view.program),
        offices: roster.offices(),
        target: call.target.clone(),
        body: call.body.clone(),
        own,
    };
    let role = signing
        .role()
        .filter(|_| !view.allowed.holds(&signing.target));
    (signing, role)
}

/// `op.submit`: signed once its target has said it takes nothing away, or once the person has
/// approved the card (`consent`). `op.allow` stands in for an office's card, never for what an op
/// takes away.
pub(in crate::runtime::kernel) fn spawn_submit(
    view: &mut View,
    id: u64,
    call: methods::Call,
    own: Option<u64>,
) {
    let (signing, role) = signing(view, &call, own);
    let payload = wire::encode(&call);
    let Some(admitted) = Admitted::of(view, id, role.is_some()) else {
        return;
    };
    let asking = Asking {
        asker: Asker::of(view),
        admitted,
        signing,
        role,
    };
    let (out, told) = tokio::sync::watch::channel(false);
    let program = view.program;
    let write = move |node: Node, ask: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            let signer = asking.yes(&node).await?;
            out.send_replace(true);
            submit(node, program, &ask, signer).await
        })
    };
    let stage = "host_call.op.submit";
    let follows = Some(Follow::Write(told));
    spawn_method(view, id, &payload, write, stage, follows);
}

/// `key.keep`: [`spawn_submit`] of what keeps the person's own devices together for the view's program, which its
/// notifier asks with nobody looking, and of nothing else.
pub(in crate::runtime::kernel) fn keep_device(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    let body = match methods::KeepDevice::decode_request(payload) {
        Ok(body) => body,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let offices = view.connection.on.roster().offices();
    let call = methods::Call {
        target: consent::identity_of(offices.as_ref()).to_owned(),
        body,
    };
    if !signing(view, &call, own).0.keeps_devices_together() {
        return view.refuse(id, abi::reason::UNAUTHORIZED, KEEPS_NOTHING);
    }
    spawn_submit(view, id, call, own);
}

pub(in crate::runtime::kernel) fn sign_for_program(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    let body = match methods::SignForProgram::decode_request(payload) {
        Ok(body) => body,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let roles = view.connection.on.roster().roles().unwrap_or_default();
    let hand_keys = [roles.bound("mls"), roles.bound("encryption")];
    let is_one = (hand_keys.into_iter().flatten()).any(|program| program == view.program);
    if !is_one {
        return view.refuse(id, abi::reason::UNAUTHORIZED, SIGNS_NOT);
    }
    let target = view.program.to_owned();
    spawn_submit(view, id, methods::Call { target, body }, own);
}

/// [`spawn_submit`] of an op the person pressed for in the app itself and `view` answers for: judged on
/// that press, which admits nothing else `view` asks.
pub(in crate::runtime::kernel) fn spawn_submit_on(
    view: &mut View,
    id: u64,
    call: methods::Call,
    own: Option<u64>,
    press: Press,
) {
    let before = view.activation.replace(press);
    spawn_submit(view, id, call, own);
    view.activation = before;
}

pub(in crate::runtime::kernel) fn allow(view: &mut View, id: u64, payload: &[u8]) {
    let target = match wire::decode_asked::<String>(payload) {
        Ok(target) => target.trim().to_owned(),
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if target.is_empty() {
        return view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "`op.allow` names no program",
        );
    }
    let target = view.program_named(&target);
    let offices = view.connection.on.roster().offices();
    let on = view.connection.on.get();
    let names = consent::Names {
        apps: on
            .map(|network| network.called([view.program, target.as_str()]))
            .unwrap_or_default(),
        ..Default::default()
    };
    let words = match consent::allowing(view.program, offices.as_ref(), &target, &names) {
        Ok(Some(words)) if !view.allowed.holds(&target) => words,
        Ok(_) => return view.done(id),
        Err(why) => return view.refuse(id, refusal::MALFORMED_REQUEST, why),
    };
    if !may_ask(view, id) {
        return;
    }
    let asker = Asker::of(view);
    let allowed = view.allowed.clone();
    let given = move |_: Node, _: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            asker.show(words).await?;
            allowed.give(target);
            done()
        })
    };
    let stage = "host_call.op.allow";
    spawn_method(view, id, payload, given, stage, None);
}

pub(super) fn may_ask(view: &mut View, id: u64) -> bool {
    if !view.take_activation_for_an_op() {
        view.reply(id, Err(unpressed()));
        return false;
    }
    if !(view.connection.seat.as_ref()).is_some_and(backend::NetworkSeat::seated) {
        view.reply(id, Err(locked()));
        return false;
    }
    connected(view, id).is_some()
}

fn unpressed() -> wire::Error {
    wire::Error::new(
        refusal::NEEDS_GESTURE,
        "this op asks the person and needs a press or key",
    )
}

pub(super) async fn description(
    node: &Node,
    target: &str,
    op: Vec<u8>,
) -> Option<methods::Description> {
    super::super::describe::described(node, target, op)
        .await
        .ok()
        .flatten()
}

/// What the op takes away, what signs it, and the account it takes a key off; nothing yet of what the op says.
pub(super) async fn read(
    node: &Node,
    signing: &consent::Signing,
    takes: consent::Takes,
    by: By,
) -> consent::Read {
    let own = match signing.removes() {
        Some(_) => signing.own,
        None => None,
    };
    let account = match own {
        Some(own) => account(node, &signing.target, own).await,
        None => None,
    };
    consent::Read {
        words: Vec::new(),
        description: None,
        filled: Vec::new(),
        takes,
        by,
        account: account.unwrap_or_default(),
    }
}

/// What the network's programs call what a card speaks of: the person's own account, those and the items `reads` hold,
/// and the apps the ops go between. What its program names nothing for, or could not be asked of, is shown by its number
/// or by the op's own word for it.
pub(super) async fn names<'a>(
    node: &Node,
    own: Option<u64>,
    signing: impl IntoIterator<Item = &'a consent::Signing>,
    reads: impl IntoIterator<Item = &'a consent::Read>,
) -> consent::Names {
    let signing: Vec<_> = signing.into_iter().collect();
    let identity = signing
        .first()
        .map_or(consent::identity_of(None), |first| first.identity());
    let apps =
        (signing.iter()).flat_map(|signing| [signing.program.as_str(), signing.target.as_str()]);
    let apps = node
        .on
        .get()
        .map(|network| network.called(apps))
        .unwrap_or_default();
    let consent::Spoken {
        mut accounts,
        keys,
        items,
    } = consent::Spoken::of(reads);
    accounts.extend(own);
    let kept = items.into_iter().map(|(program, paths)| async move {
        let called = labels(node, &program, paths).await;
        (program, called)
    });
    let (accounts, computers, items) = futures::join!(
        people(node, identity, accounts),
        computers(node, identity, keys),
        futures::future::join_all(kept),
    );
    consent::Names {
        accounts,
        computers,
        items: items.into_iter().collect(),
        apps,
    }
}

/// The names `accounts` have: what identity calls its own links to them.
async fn people(node: &Node, identity: &str, accounts: BTreeSet<u64>) -> BTreeMap<u64, String> {
    let paths = accounts
        .into_iter()
        .map(|account| vec![account.to_string()]);
    let called = labels(node, identity, paths.collect()).await;
    (called.into_iter())
        .filter_map(|(path, name)| Some((path.first()?.parse().ok()?, name)))
        .collect()
}

async fn computers(
    node: &Node,
    identity: &str,
    keys: BTreeSet<Vec<u8>>,
) -> BTreeMap<Vec<u8>, String> {
    if keys.is_empty() {
        return BTreeMap::new();
    }
    let are = keys.iter().cloned().map(identity::Reference::Key).collect();
    let who = identity::Query::Who { are };
    computer_names(keys, asked(node, identity, &who).await)
}

pub(super) fn computer_names(
    keys: BTreeSet<Vec<u8>>,
    reply: Told<identity::Reply>,
) -> BTreeMap<Vec<u8>, String> {
    let Ok(Some(identity::Reply::Known(holders))) = reply else {
        return BTreeMap::new();
    };
    if holders.len() != keys.len() {
        return BTreeMap::new();
    }
    keys.into_iter()
        .zip(holders)
        .filter_map(|(key, holder)| {
            let known = holder?.read()?;
            match known.kind() {
                Some(identity::Kind::Program {
                    category: identity::Category::Computer,
                    ..
                }) if !known.revoked() => Some((key, known.called())),
                _ => None,
            }
        })
        .collect()
}

/// The keys of an account, and which of them agreed to a removal where the program in the identity role has such a rule.
type Keys = (Vec<identity::Key>, Option<Vec<RemovalAgreement>>);

/// None where any of it could not be read: the card then says what the op's own words say.
async fn account(node: &Node, target: &str, account: u64) -> Option<consent::Held> {
    let held = identity::Query::Get { number: account };
    let agreed = identity_contract::Query::RemovalAgreements { account };
    let seat = node.seat().ok()?;
    let (held, agreed, guards) = futures::join!(
        asked(node, target, &held),
        asked(node, target, &agreed),
        guard::of_account(&node.client, &seat, target, account),
    );
    let (keys, agreements) = told(held, agreed)?;
    Some(consent::Held {
        keys,
        guards: guards.ok()?,
        agreements,
        device: node.signer().public_key(),
    })
}

/// `held` is the role's to answer. `agreed` is today's identity's alone, and another one refuses it as unknown.
pub(super) fn told(
    held: Told<identity::Reply>,
    agreed: Told<identity_contract::Reply>,
) -> Option<Keys> {
    let Ok(Some(identity::Reply::Account(Some(account)))) = held else {
        return None;
    };
    let agreements = match agreed {
        Ok(Some(identity_contract::Reply::RemovalAgreements(agreements))) => Some(agreements),
        Err(refusal) if is_unknown(&refusal) => None,
        _ => return None,
    };
    Some((account.keys().to_vec(), agreements))
}

fn is_unknown(refusal: &wire::Error) -> bool {
    [abi::reason::INVALID_INPUT, abi::reason::UNSUPPORTED].contains(&refusal.code.as_str())
}

/// None is an answer that did not read.
type Told<R> = Result<Option<R>, wire::Error>;

async fn asked<Q: borsh::BorshSerialize, R: borsh::BorshDeserialize>(
    node: &Node,
    program: &str,
    ask: &Q,
) -> Told<R> {
    let answer = backend::signed_query(
        &node.client,
        backend::Layer::Confirmed,
        &*node.signer(),
        &node.network,
        program,
        abi::encode(ask),
    )
    .await;
    Ok(abi::decode(&answer?).ok())
}
