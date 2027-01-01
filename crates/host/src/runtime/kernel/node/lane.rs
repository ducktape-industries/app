//! `lane.call`: one question to another node on a lane of the asking view's program, by the connected node alone.
//! `lane.follow`: what a node goes on saying, the ask signed for its lane's program to judge, over this device's own
//! link to it or on the connected node's session (ARCHITECTURE.md, What a computer says beside the chain).
use ::program::lane_follow::{Followed, LANE_FOLLOW, statement};
use futures::StreamExt as _;
use noded_client::LaneSaid;

use super::*;

fn is_under(program: &str, lane: &str) -> bool {
    lane.strip_prefix(program)
        .is_some_and(|name| name.starts_with('/'))
}

pub(in crate::runtime::kernel) fn own_lane(program: &str, ask: &[u8]) -> Result<(), String> {
    let call = methods::CallLane::decode_request(ask).map_err(|error| error.to_string())?;
    match is_under(program, &call.lane) {
        true => Ok(()),
        false => Err(format!(
            "`lane.call` reaches the lanes under {program}/, not {}",
            call.lane
        )),
    }
}

pub(in crate::runtime::kernel) fn lane_call(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let call = methods::CallLane::decode_request(&ask).map_err(malformed)?;
        let call = noded::LaneCall {
            node: call.node,
            lane: call.lane,
            meta: call.meta,
            body: call.body,
        };
        let answer = node
            .client
            .lane_call(&call)
            .await
            .map_err(|error| match error {
                noded_client::Error::Failed { status: 404, .. } => wire::Error::new(
                    refusal::UNKNOWN_REQUEST,
                    "This computer does not carry lane calls.",
                ),
                error => refused(error),
            })?;
        Ok(methods::CallLane::encode_reply(&answer))
    })
}

pub(in crate::runtime::kernel) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::FollowLane::decode_request(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error.to_string()),
    };
    let Some(node) = connected(view, id) else {
        return;
    };
    open(view, id, node, ask);
}

pub(super) fn open(view: &mut View, id: u64, node: Node, ask: methods::LaneFollow) {
    let program = view.program;
    let follows = Follow::Lane(ask.clone());
    spawn_subscription(view, id, follows, move |mut items| async move {
        let node = &node;
        let last = match may_follow(node, program, &ask.lane).await {
            Ok(()) => {
                followed(
                    node,
                    ask,
                    |call| said_over_a_link_of_this_device(node, call),
                    &mut items,
                )
                .await
            }
            Err(refused) => Some(Err(refused)),
        };
        if let Some(last) = last {
            items.end(last);
        }
    });
}

/// Another program's lane is shared by the code the network lists for it, so it waits until this app has read
/// that code, whatever an earlier one said.
async fn may_follow(node: &Node, asker: &str, lane: &str) -> Result<(), wire::Error> {
    if is_under(asker, lane) {
        return Ok(());
    }
    let gone = || wire::Error::new(refusal::NOT_CONNECTED, "not connected to a workspace");
    let (program, name) = lane.rsplit_once('/').unwrap_or_default();
    let mut read = node.on.get().ok_or_else(gone)?.faces.read();
    loop {
        read.borrow_and_update();
        let network = node.on.get().ok_or_else(gone)?;
        let listed = network.roster().code(program);
        let shares = listed.map(|code| network.faces.shares_lane(program, code, name));
        drop(network);
        match shares {
            Some(Some(true)) => return Ok(()),
            Some(None) => read.changed().await.map_err(|_| gone())?,
            Some(Some(false)) | None => {
                let why = format!("{lane} is not shared with the views of other programs");
                return Err(wire::Error::new(refusal::NOT_SHARED, why));
            }
        }
    }
}

async fn signed(node: &Node, ask: methods::LaneFollow) -> Result<noded::LaneCall, wire::Error> {
    let methods::LaneFollow {
        lane,
        node: to,
        ask,
    } = ask;
    let signer = node.signer();
    let words = statement(node.network.as_bytes(), &lane, &to, &ask);
    let signature = signer.sign(LANE_FOLLOW.as_bytes(), &words).await;
    let followed = Followed {
        ask,
        key: signer.public_key(),
        signature: signature.map_err(backend::unsigned)?,
    };
    Ok(noded::LaneCall {
        node: to,
        lane,
        meta: Vec::new(),
        body: abi::encode(&followed),
    })
}

type Said = rt::BoxStream<'static, noded_client::Result<LaneSaid>>;

#[cfg(feature = "reach")]
async fn said_over_a_link_of_this_device(node: &Node, call: noded::LaneCall) -> Option<Said> {
    let seat = node.seat.clone()?;
    backend::reach::lane_said_over_a_link_of_this_device(&node.client, seat, call).await
}

#[cfg(not(feature = "reach"))]
async fn said_over_a_link_of_this_device(_: &Node, _: noded::LaneCall) -> Option<Said> {
    None
}

/// Its last item, or none where the view has let it go.
async fn followed<Direct>(
    node: &Node,
    ask: methods::LaneFollow,
    direct: impl Fn(noded::LaneCall) -> Direct,
    items: &mut Items,
) -> Option<Answer>
where
    Direct: Future<Output = Option<Said>>,
{
    let call = match signed(node, ask).await {
        Ok(call) => call,
        Err(refused) => return Some(Err(refused)),
    };
    loop {
        let said = match direct(call.clone()).await {
            Some(said) => Ok(Some(said)),
            None => node.client.lane_said(&call).await,
        };
        let said = match said {
            Ok(Some(said)) => Some(said),
            Ok(None) => return Some(Err(uncarried())),
            Err(error) if is_of_the_way(&error) => None,
            Err(error) => return Some(Err(refused(error))),
        };
        let opened = said.is_some();
        if let Some(said) = said {
            match told(said, items).await {
                Told::Lost => {}
                Told::Last(last) => return Some(last),
                Told::LetGo => return None,
            }
        }
        let misses = node.client.misses_until_answered(opened);
        misses.for_each(|_| std::future::ready(())).await;
    }
}

enum Told {
    /// The way it was heard on ended, and it may be heard on another.
    Lost,
    Last(Answer),
    LetGo,
}

async fn told(mut said: Said, items: &mut Items) -> Told {
    let item = |heard| methods::FollowLane::encode_reply(&heard);
    if !items.send(Ok(item(methods::LaneHeard::Opened))).await {
        return Told::LetGo;
    }
    while let Some(Ok(said)) = said.next().await {
        let bytes = match said {
            LaneSaid::Bytes(bytes) => bytes,
            LaneSaid::Finished => return Told::Last(Ok(item(methods::LaneHeard::Finished))),
            LaneSaid::Broken(why) => {
                return Told::Last(Err(wire::Error::new(refusal::LANE_BROKEN, why)));
            }
        };
        if !items.send(Ok(item(methods::LaneHeard::Bytes(bytes)))).await {
            return Told::LetGo;
        }
    }
    Told::Lost
}

fn is_of_the_way(error: &noded_client::Error) -> bool {
    use noded_client::Error;
    matches!(
        error,
        Error::Unreachable(_) | Error::Transport(_) | Error::Offline(_)
    )
}

fn uncarried() -> wire::Error {
    wire::Error::new(
        refusal::UNKNOWN_REQUEST,
        "This computer does not carry followed lanes.",
    )
}

#[cfg(test)]
mod tests;
