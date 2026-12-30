//! `op.farewell`: the one op a view leaves with the host, put in its network's outbox once as the view goes,
//! while the key it was left under is seated; code that replaces the view's takes it over. The program it goes
//! to is asked, as it is left, whether the person would confirm it. What this run cannot say the next does ([`kept`]).
use super::super::super::super::consent;
use super::super::super::{describe, done};
use super::*;
use crate::backend::guard;
use futures::FutureExt as _;
use kept::Kept;

mod kept;
pub(super) use kept::clear_kept;

const UNASKABLE: &str = "the person confirms this op, and nobody is there to ask once the view has gone: send it with `op.submit`";

type Verdict = Result<(), wire::Error>;
type Judged = futures::future::Shared<oneshot::Receiver<Verdict>>;

pub(in crate::runtime) struct Farewell {
    sender: Sender,
    call: methods::Call,
    judged: Judged,
    kept: Option<Kept>,
}

async fn verdict(judged: Judged) -> Verdict {
    judged
        .await
        .unwrap_or_else(|lost| Err(wire::Error::new(refusal::HOST_FAULT, lost.to_string())))
}

pub(in crate::runtime::kernel) fn leave(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    view.farewell = None;
    let left = wire::decode_asked::<Option<methods::Call>>(payload).map_err(malformed);
    let call = match left.and_then(|left| left.map(named).transpose()) {
        Ok(Some(call)) => led(view, call),
        Ok(None) => return view.reply(id, done()),
        Err(refusal) => return view.reply(id, Err(refusal)),
    };
    let (signing, role) = asking::signing(view, &call, own);
    if role.is_some() {
        return view.refuse(id, refusal::NOT_ASKED, UNASKABLE);
    }
    let Some(node) = connected(view, id) else {
        return;
    };
    let sender = match Sender::of(&node) {
        Ok(sender) => sender,
        Err(refusal) => return view.reply(id, Err(refusal)),
    };
    let (says, judged) = oneshot::channel::<Verdict>();
    let judged = judged.shared();
    let of_this_network = sender.guest.is_none();
    let kept = of_this_network.then(|| Kept::new(kept::path(&view.connection.chain)));
    let written = kept
        .as_ref()
        .map(|kept| kept.write(sender.key.clone(), view.program, call.clone()));
    rt::task::spawn(async move {
        let verdict = match unasked(&node, &signing).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(wire::Error::new(refusal::NOT_ASKED, UNASKABLE)),
            Err(refusal) => Err(refusal),
        };
        if let Some(written) = written.filter(|_| verdict.is_ok()) {
            written.await;
        }
        let _ = says.send(verdict);
    });
    view.farewell = Some(Farewell {
        sender,
        call,
        judged: judged.clone(),
        kept,
    });
    let told = move |_, _, _| -> Answered {
        Box::pin(async move { verdict(judged).await.and_then(|()| done()) })
    };
    let stage = "host_call.op.farewell";
    spawn_method(view, id, payload, told, stage, None);
}

/// Whether the op goes without the person: it takes nothing away, and no key that checks them has to sign it.
async fn unasked(node: &Node, signing: &consent::Signing) -> Result<bool, wire::Error> {
    let weighed = describe::weighed(node, signing).await?;
    if weighed.takes != consent::Takes::Nothing {
        return Ok(false);
    }
    let by = asking::signs(node, signing, weighed.counts).await?;
    Ok(by == guard::By::TheSeat)
}

impl Farewell {
    pub(in crate::runtime) fn send(
        self,
        connection: &crate::runtime::Connection,
        program: &'static str,
    ) {
        let Some(node) = node_on(connection) else {
            return;
        };
        let Self {
            mut sender,
            call,
            judged,
            kept,
        } = self;
        let kept = kept.map(Kept::going);
        if sender.signer().is_err() {
            return;
        }
        if sender.guest.is_none() {
            sender.node_once_let_go = Some(node.client.clone());
        }
        let open_until_it_lands = sender.asks.clone();
        let going = rt::task::spawn(async move {
            match verdict(judged).await {
                Ok(()) => said(sender, node, program, call, kept).await,
                Err(refusal) => unsaid(program, &refusal),
            }
            drop(open_until_it_lands);
        });
        let mut under_way = under_way();
        under_way.retain(|(_, going)| !going.is_finished());
        under_way.push((connection.on.clone(), going));
    }
}

async fn said(
    sender: Sender,
    node: Node,
    program: &'static str,
    call: methods::Call,
    kept: Option<Kept>,
) {
    match hold_write(sender, node, program, call, Kind::Farewell, None).await {
        Ok(_) => {
            if let Some(kept) = kept {
                kept.said();
            }
        }
        Err(refusal) => unsaid(program, &refusal),
    }
}

fn unsaid(program: &'static str, refusal: &wire::Error) {
    tracing::warn!(target: "ducktape::app", program, error = %refusal.message, "a view's farewell was not sent");
}

pub(in crate::runtime) fn say_kept(
    network: &Arc<Network>,
    connection: &crate::runtime::Connection,
) {
    let Some(node) = node_on(connection).filter(|node| node.guest().is_none()) else {
        return;
    };
    let path = kept::path(&connection.chain);
    let rev = connection.rev;
    let (mut key, mut reached) = (network.key.subscribe(), network.reached.subscribe());
    rt::task::spawn(async move {
        loop {
            key.borrow_and_update();
            say_those_of_the_seated_key(&node, &path).await;
            tokio::select! {
                _ = reached.wait_for(|now| now.rev != rev) => return,
                moved = key.changed() => if moved.is_err() { return },
            }
        }
    });
}

async fn say_those_of_the_seated_key(node: &Node, path: &std::path::Path) {
    for (number, (key, program, call)) in kept::read(path).await {
        let sender = Sender::of(node).ok().filter(|sender| sender.key == key);
        let Some(sender) = sender else {
            continue;
        };
        let (node, path) = (node.clone(), path.to_owned());
        rt::task::spawn(async move {
            if let Some(kept) = Kept::found(&path, number).await {
                said(
                    sender,
                    node,
                    crate::runtime::intern(&program),
                    call,
                    Some(kept),
                )
                .await;
            }
        });
    }
}

type UnderWay = Vec<(crate::runtime::roster::On, rt::task::Task)>;

fn under_way() -> std::sync::MutexGuard<'static, UnderWay> {
    static UNDER_WAY: Mutex<UnderWay> = Mutex::new(Vec::new());
    UNDER_WAY
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(in crate::runtime) fn farewells(networks: &[Arc<Network>]) -> impl Future<Output = ()> + use<> {
    for network in networks {
        for seat in crate::runtime::lock(&network.seats).values() {
            if let crate::runtime::Slot::Ready(view) = &mut crate::runtime::lock(seat).slot {
                view.say_farewell();
            }
        }
    }
    said_to_the_end(under_way_of(|on| {
        networks.iter().any(|network| on.is(network))
    }))
}

pub(in crate::runtime) fn farewells_under_way() -> impl Future<Output = ()> {
    said_to_the_end(under_way_of(|_| true))
}

fn under_way_of(whose: impl Fn(&crate::runtime::roster::On) -> bool) -> Vec<rt::task::Task> {
    let mut under_way = under_way();
    let those = under_way.extract_if(.., |(on, _)| whose(on));
    those.map(|(_, going)| going).collect()
}

async fn said_to_the_end(going: Vec<rt::task::Task>) {
    futures::future::join_all(going).await;
}

#[cfg(test)]
mod tests;
