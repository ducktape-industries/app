//! What a view may not do on its own: the person's yes an op waits for before it is signed. An op to
//! a role's program is known to ask when the request arrives; an op its own program marks as taking
//! something away is known once that program has been asked, so the task holds the press that came
//! with the request and spends it only if a card goes up.
use std::collections::BTreeSet;

use super::super::super::consent;
use super::*;
use crate::runtime::view::Press;

/// Who asks, and the queue the request came in on ([`consent::queue_in`]).
pub(super) struct Asker {
    waiting: &'static consent::Queue,
    pub(super) program: &'static str,
    instance: u64,
}

impl Asker {
    pub(super) fn of(view: &View) -> Self {
        Self {
            waiting: consent::waiting(),
            program: view.program,
            instance: view.instance,
        }
    }

    /// `consent_refused` for anything but the person's yes, and while another ask of this view
    /// waits. The ask goes with its task: aborted with its view, it is withdrawn.
    pub(super) async fn show(
        self,
        words: crate::locale::Both<consent::Card>,
    ) -> Result<(), wire::Error> {
        let refused = |message: &str| wire::Error::new(refusal::CONSENT_REFUSED, message);
        let queued = consent::queue_in(self.waiting, self.program, self.instance, words);
        let Some(mut told) = queued else {
            return Err(refused(
                "another confirmation for this view is still waiting",
            ));
        };
        consent::moved();
        match told.answer().await {
            Some(true) => Ok(()),
            _ => Err(refused("the person did not confirm")),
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
            false => Some(Self::By(view.activation.clone().filter(Press::fresh))),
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

/// The yes a method's task waits for before it asks the node ([`spawn_method`]).
pub(super) enum Asking {
    /// A card worded when the request arrived.
    Given {
        asker: Asker,
        words: crate::locale::Both<consent::Card>,
    },
    /// One op, asked of the program it goes to.
    Signed {
        asker: Asker,
        admitted: Admitted,
        signing: consent::Signing,
        role: Option<consent::RoleAsk>,
    },
}

impl Asking {
    pub(super) async fn yes(self, node: &Node) -> Result<(), wire::Error> {
        let (asker, admitted, signing, role) = match self {
            Self::Given { asker, words } => return asker.show(words).await,
            Self::Signed {
                asker,
                admitted,
                signing,
                role,
            } => (asker, admitted, signing, role),
        };
        let takes = super::super::describe::takes(node, &signing).await?;
        let asks = role.is_some() || takes != consent::Takes::Nothing;
        if !asks {
            return Ok(());
        }
        admitted.admit(node)?;
        let description = description(node, &signing.target, signing.body.clone()).await;
        let read = read(node, &signing, takes, description).await;
        let names = names(node, signing.identity(), signing.own, [&read]).await;
        asker.show(signing.words(role, &read, &names)).await
    }
}

/// `call` as it would be signed for `view`, renamed to the program that has the name it is sent to
/// now, and the role's card it asks for; `op.allow` stands in for that card.
pub(super) fn signing(
    view: &View,
    call: &mut methods::Call,
    own: Option<u64>,
) -> (consent::Signing, Option<consent::RoleAsk>) {
    let roster = view.connection.on.roster();
    call.target = roster.current(&call.target);
    let signing = consent::Signing {
        program: view.program.to_owned(),
        roles: roster.roles(),
        target: call.target.clone(),
        body: call.body.clone(),
        own,
    };
    let role = signing
        .role()
        .filter(|_| !view.allowed.holds(&signing.target));
    (signing, role)
}

/// `op.submit`, to the program that has the name it is sent to now: signed once its target has said it takes nothing away, or once the person has
/// approved the card (`consent`). `op.allow` stands in for a role's card, never for what an op
/// takes away.
pub(in crate::runtime::kernel) fn spawn_submit(
    view: &mut View,
    id: u64,
    mut call: methods::Call,
    own: Option<u64>,
) {
    let (signing, role) = signing(view, &mut call, own);
    let payload = wire::encode(&call);
    let Some(admitted) = Admitted::of(view, id, role.is_some()) else {
        return;
    };
    let asking = Asking::Signed {
        asker: Asker::of(view),
        admitted,
        signing,
        role,
    };
    let write = submit(view.program);
    let stage = "host_call.op.submit";
    let follows = Some(Follow::Write);
    spawn_method(view, id, &payload, write, stage, Some(asking), follows);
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
    let roster = view.connection.on.roster();
    let target = roster.current(&target);
    let roles = roster.roles();
    let words = match consent::allowing(view.program, roles.as_ref(), &target) {
        Ok(Some(words)) if !view.allowed.holds(&target) => words,
        Ok(_) => return view.done(id),
        Err(why) => return view.refuse(id, refusal::MALFORMED_REQUEST, why),
    };
    if !may_ask(view, id) {
        return;
    }
    let asking = Asking::Given {
        asker: Asker::of(view),
        words,
    };
    let allowed = view.allowed.clone();
    let given = move |_: Node, _: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            allowed.give(target);
            done()
        })
    };
    let stage = "host_call.op.allow";
    spawn_method(view, id, payload, given, stage, Some(asking), None);
}

fn may_ask(view: &mut View, id: u64) -> bool {
    if !view.take_activation() {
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

pub(super) async fn read(
    node: &Node,
    signing: &consent::Signing,
    takes: consent::Takes,
    description: Option<methods::Description>,
) -> consent::Read {
    let keys = match (signing.removes(), signing.own) {
        (Some(_), Some(own)) => held_keys(node, &signing.target, own).await,
        _ => Vec::new(),
    };
    consent::Read {
        description,
        filled: Vec::new(),
        takes,
        keys,
        signer: node.signer().public_key(),
    }
}

/// The names of the accounts a card speaks of, the person's own with them. One the network's identity program names
/// none for, or that could not be read, is shown by its number.
pub(super) async fn names<'a>(
    node: &Node,
    identity: &str,
    own: Option<u64>,
    reads: impl IntoIterator<Item = &'a consent::Read>,
) -> consent::Names {
    let accounts: BTreeSet<u64> = (reads.into_iter())
        .flat_map(consent::Read::accounts)
        .chain(own)
        .collect();
    let paths: Vec<Vec<String>> = (accounts.iter())
        .map(|account| vec![account.to_string()])
        .collect();
    let limit = paths.len() as u64;
    let mut names = consent::Names::default();
    let mut next = None;
    while names.0.len() < accounts.len() {
        let ask = identity::Query::LinkPreviews(store::labels::LinkPreviews {
            paths: paths.clone(),
            page: store::PageRequest::resume(next, limit),
        });
        let Some(identity::Reply::LinkPreviews(page)) = asked(node, identity, &ask).await else {
            break;
        };
        let named = page.items.into_iter().filter_map(|(path, name)| {
            let account = path.first()?.parse().ok()?;
            Some((account, name?))
        });
        names.0.extend(named);
        next = page.next;
        if next.is_none() {
            break;
        }
    }
    names
}

async fn held_keys(node: &Node, target: &str, account: u64) -> Vec<identity::Key> {
    let ask = identity::Query::Get { number: account };
    match asked(node, target, &ask).await {
        Some(identity::Reply::Account(Some(account))) => account.keys().to_vec(),
        _ => Vec::new(),
    }
}

async fn asked(node: &Node, program: &str, ask: &identity::Query) -> Option<identity::Reply> {
    let answer = backend::signed_query(
        &node.client,
        backend::Layer::Confirmed,
        &*node.signer(),
        &node.network,
        program,
        abi::encode(ask),
    )
    .await;
    abi::decode(&answer.ok()?).ok()
}
