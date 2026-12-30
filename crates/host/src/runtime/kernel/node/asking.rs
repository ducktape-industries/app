//! What a view may not do on its own: the person's yes an op waits for before it is signed. An op to
//! a program in an office is known to ask when the request arrives; an op its own program marks as taking
//! something away is known once that program has been asked, so the task holds the press that came
//! with the request and spends it only if a card goes up.
use super::super::super::consent;
use super::super::labels::labels;
use super::*;
use crate::runtime::view::Press;

const KEEPS_NOTHING: &str =
    "`key.keep` signs only what keeps the person's own devices together for this program";

const SIGNS_NOT: &str = "`device.sign` signs only for the programs that hand keys out on this network: send this by `op.submit`";

/// Who asks, and the queue the request came in on ([`consent::queue_in`]).
pub(super) struct Asker {
    waiting: &'static consent::Queue,
    pub(super) program: &'static str,
    view: Option<u64>,
}

impl Asker {
    pub(super) fn of(view: &View) -> Self {
        Self {
            waiting: consent::waiting(),
            program: view.program,
            view: crate::runtime::notifier::is_a_panes(view.instance).then_some(view.instance),
        }
    }

    /// `consent_refused` for the person's no, and `not_asked` where they were not asked: another ask
    /// of this view waits, or there is nowhere to ask. The ask goes with its task: aborted with its
    /// view, it is withdrawn.
    pub(super) async fn show(
        self,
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

/// The yes a method's task waits for before it asks the node ([`spawn_method`]).
pub(super) enum Asking {
    /// A card worded when the request arrived.
    Given {
        asker: Asker,
        words: crate::locale::InEach<consent::Card>,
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
    let asking = Asking::Signed {
        asker: Asker::of(view),
        admitted,
        signing,
        role,
    };
    let (out, told) = tokio::sync::watch::channel(false);
    let write = submit(view.program, out);
    let stage = "host_call.op.submit";
    let follows = Some(Follow::Write(told));
    spawn_method(view, id, &payload, write, stage, Some(asking), follows);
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
    let words = match consent::allowing(view.program, offices.as_ref(), &target) {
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

pub(super) async fn read(
    node: &Node,
    signing: &consent::Signing,
    takes: consent::Takes,
    description: Option<methods::Description>,
) -> consent::Read {
    let own = match signing.removes() {
        Some(_) => signing.own,
        None => None,
    };
    let (keys, agreements) = match own {
        Some(own) => keys_and_agreements(node, &signing.target, own).await,
        None => None,
    }
    .unwrap_or_default();
    consent::Read {
        description,
        filled: Vec::new(),
        takes,
        keys,
        agreements,
        signer: node.signer().public_key(),
    }
}

/// What the network's programs call what a card speaks of, the person's own account with it. What its program names
/// nothing for, or could not be asked of, is shown by its number or by the op's own word for it.
pub(super) async fn names<'a>(
    node: &Node,
    identity: &str,
    own: Option<u64>,
    reads: impl IntoIterator<Item = &'a consent::Read>,
) -> consent::Names {
    let consent::Spoken {
        mut accounts,
        items,
    } = consent::Spoken::of(reads);
    accounts.extend(own);
    let ask = |ask| async move { asked(node, identity, &ask).await };
    let kept = items.into_iter().map(|(program, paths)| async move {
        let called = labels(node, &program, paths).await;
        (program, called)
    });
    let (accounts, items) = futures::future::join(
        backend::identity::names(&accounts, ask),
        futures::future::join_all(kept),
    )
    .await;
    consent::Names {
        accounts,
        items: items.into_iter().collect(),
    }
}

async fn keys_and_agreements(
    node: &Node,
    target: &str,
    account: u64,
) -> Option<(Vec<identity::Key>, Vec<identity::RemovalAgreement>)> {
    use identity::{Query, Reply};
    let (held, agreed) = (
        Query::Get { number: account },
        Query::RemovalAgreements { account },
    );
    let (held, agreed) =
        futures::future::join(asked(node, target, &held), asked(node, target, &agreed)).await;
    match (held?, agreed?) {
        (Reply::Account(Some(account)), Reply::RemovalAgreements(agreements)) => {
            Some((account.keys().to_vec(), agreements))
        }
        _ => None,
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
