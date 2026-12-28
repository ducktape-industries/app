//! `lane.follow` against a node that carries lanes on its session: what it is asked, what the view hears of
//! the far end, and whose lanes a view may follow.
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use futures::{SinkExt as _, StreamExt as _};
use noded_client::capabilities::{SESSION_FOLLOWS, SESSION_LANES};
use tokio::net::TcpListener;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::runtime::kernel::node::tests::{
    TIP, answer, connection_to, drained, request_line, status_at,
};
use crate::runtime::kernel::tests::view;
use crate::runtime::roster::{Network, On};

const FAR: [u8; 32] = [7; 32];
const ASK: &[u8] = b"which one";
const OWN: &str = "request-test/feed/one";
const OTHERS: &str = "owner/other/feed";
const OTHER: &str = "owner/other";

struct Carrier {
    node: Node,
    network: Arc<Network>,
    asked: Receiver<noded::LaneCall>,
    /// What the far end's stream comes to next; `None` closes the session it is on.
    tells: UnboundedSender<Option<noded::Told>>,
}

type Telling = Arc<tokio::sync::Mutex<UnboundedReceiver<Option<noded::Told>>>>;

fn carrier(named: &[&str]) -> Carrier {
    carrier_up_after(named, std::future::ready)
}

fn carrier_up_once_its_status_was_missed(named: &[&str]) -> (Carrier, oneshot::Receiver<()>) {
    let (tell, missed) = oneshot::channel();
    let comes_up = |listener: TcpListener| async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let line = request_line(&stream).await;
            drop(stream);
            if line.contains(noded::route::STATUS) {
                tell.send(()).unwrap();
                return listener;
            }
        }
    };
    (carrier_up_after(named, comes_up), missed)
}

fn carrier_up_after<Up>(
    named: &[&str],
    comes_up: impl FnOnce(TcpListener) -> Up + Send + 'static,
) -> Carrier
where
    Up: Future<Output = TcpListener> + Send + 'static,
{
    let named = abi::encode(
        &named
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>(),
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let network = Network::new();
    let node = Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(backend::test_seat("test-network")),
        on: On::of(&network),
        unsealing: Default::default(),
    };
    let (heard, asked) = channel();
    let (tells, telling) = unbounded_channel();
    let telling: Telling = Arc::new(tokio::sync::Mutex::new(telling));
    handle().spawn(async move {
        let listener = comes_up(TcpListener::from_std(listener).unwrap()).await;
        while let Ok((mut stream, _)) = listener.accept().await {
            let (named, heard, telling) = (named.clone(), heard.clone(), telling.clone());
            tokio::spawn(async move {
                let line = request_line(&stream).await;
                if line.contains(noded::route::STATUS) {
                    return answer(&mut stream, "200 OK", &abi::encode(&status_at(TIP))).await;
                }
                if line.contains(noded::route::CAPABILITIES) {
                    return answer(&mut stream, "200 OK", &named).await;
                }
                if let Ok(socket) = tokio_tungstenite::accept_async(stream).await {
                    carries(socket, heard, telling).await;
                }
            });
        }
    });
    Carrier {
        node,
        network,
        asked,
        tells,
    }
}

async fn carries(
    mut socket: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    heard: std::sync::mpsc::Sender<noded::LaneCall>,
    telling: Telling,
) {
    let mut telling = telling.lock().await;
    let mut lane = None;
    loop {
        let (id, told) = tokio::select! {
            asked = socket.next() => {
                let Some(Ok(Message::Binary(asked))) = asked else {
                    return;
                };
                let noded::SessionAsk { id, asked, .. } = abi::decode(&asked).unwrap();
                match asked {
                    noded::SessionAsked::Lane(call) => {
                        lane = Some(id);
                        heard.send(call).unwrap();
                    }
                    noded::SessionAsked::Heads => {}
                    _ => continue,
                }
                (id, noded::Told::Status(200))
            }
            Some(told) = telling.recv(), if lane.is_some() => match (lane, told) {
                (Some(lane), Some(told)) => (lane, told),
                _ => return,
            },
        };
        let told = abi::encode(&noded::SessionTold { id, told });
        socket.send(Message::Binary(told)).await.unwrap();
    }
}

fn following(carrier: &Carrier, lane: &str) -> View {
    let mut view = view();
    view.connection = crate::runtime::Connection {
        components: None,
        client: Some(carrier.node.client.clone()),
        network: carrier.node.network.clone(),
        seat: carrier.node.seat.clone(),
        chain: String::new(),
        rev: 0,
        live: None,
        on: carrier.node.on.clone(),
    };
    let ask = methods::LaneFollow {
        lane: lane.into(),
        node: FAR.to_vec(),
        ask: ASK.to_vec(),
    };
    let request = wire::Request {
        id: 1,
        kind: methods::FollowLane::KIND.into(),
        payload: methods::FollowLane::encode_request(&ask),
    };
    view.answer(request, &None);
    assert_eq!(view.pending, [], "it is heard as its node tells it");
    view
}

fn heard(heard: methods::LaneHeard) -> wire::Event {
    wire::Event::Response {
        id: 1,
        done: heard == methods::LaneHeard::Finished,
        result: Ok(methods::FollowLane::encode_reply(&heard)),
    }
}

fn refused_with(view: &View) -> String {
    match &drained(view, 1)[..] {
        [
            wire::Event::Response {
                id: 1,
                result: Err(refusal),
                done: true,
            },
        ] => refusal.code.clone(),
        other => panic!("{other:?}"),
    }
}

const CARRIES: [&str; 2] = [SESSION_FOLLOWS, SESSION_LANES];

#[test]
fn a_lane_is_asked_in_words_signed_for_it_alone_and_heard_until_its_far_end_finished() {
    let carrier = carrier(&CARRIES);
    let view = following(&carrier, OWN);
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Opened)]);
    let call = carrier.asked.recv().unwrap();
    assert_eq!((call.lane.as_str(), &call.node[..]), (OWN, &FAR[..]));
    let signer = carrier.node.signer();
    let words = statement(b"test-network", OWN, &FAR, ASK);
    let signature = handle().block_on(signer.sign(LANE_FOLLOW.as_bytes(), &words));
    let followed = Followed {
        ask: ASK.to_vec(),
        key: signer.public_key(),
        signature: signature.unwrap(),
    };
    assert_eq!(abi::decode::<Followed>(&call.body).unwrap(), followed);
    let tell = |told| carrier.tells.send(Some(told)).unwrap();
    tell(noded::Told::Body(b"said".to_vec()));
    let said = methods::LaneHeard::Bytes(b"said".to_vec());
    assert_eq!(drained(&view, 1), [heard(said)]);
    tell(noded::Told::Ended);
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Finished)]);
}

#[test]
fn a_stream_that_breaks_beyond_the_node_is_over_and_one_whose_session_went_opens_again() {
    let carrier = carrier(&CARRIES);
    let view = following(&carrier, OWN);
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Opened)]);
    let first = carrier.asked.recv().unwrap();
    carrier.tells.send(None).unwrap();
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Opened)]);
    assert_eq!(carrier.asked.recv().unwrap(), first);
    let cut = noded::Told::Cut("the far end is gone".into());
    carrier.tells.send(Some(cut)).unwrap();
    assert_eq!(refused_with(&view), refusal::LANE_BROKEN);
}

#[test]
fn a_lane_asked_while_no_node_is_reached_opens_once_any_client_is_answered_there() {
    let (carrier, missed) = carrier_up_once_its_status_was_missed(&CARRIES);
    let view = following(&carrier, OWN);
    let session = RpcClient::new(carrier.node.client.endpoint());
    handle().block_on(async {
        missed.await.expect("the lane asks whether its node is up");
        session.status().await.expect("the node is up");
    });
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Opened)]);
}

#[test]
fn a_reconnect_opens_the_stream_again_through_the_new_node() {
    let (old, new) = (carrier(&CARRIES), carrier(&CARRIES));
    let mut view = following(&old, OWN);
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Opened)]);
    let there = connection_to(&view, new.node.clone());
    view.reconnect(&there);
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Opened)]);
    assert_eq!(new.asked.recv().unwrap(), old.asked.recv().unwrap());
}

#[test]
fn a_node_that_carries_no_lane_on_its_session_is_asked_none() {
    for named in [&[][..], &[SESSION_FOLLOWS][..]] {
        let carrier = carrier(named);
        let view = following(&carrier, OWN);
        assert_eq!(refused_with(&view), refusal::UNKNOWN_REQUEST, "{named:?}");
        assert!(carrier.asked.try_recv().is_err());
    }
}

const CODE: abi::BlobId = abi::BlobId::Sha256([2; 32]);
const EARLIER: abi::BlobId = abi::BlobId::Sha256([1; 32]);

impl Carrier {
    fn lists_other(&self) {
        let listed = backend::views::Program {
            name: OTHER.into(),
            code: CODE,
            bare: false,
        };
        self.network.roster().list_for_test(listed);
    }

    /// `code` was read, whose view shares `lanes`, each with a comma after it; none has no view.
    fn reads_other(&self, code: abi::BlobId, lanes: Option<&str>) {
        let manifest = lanes.map(|lanes| {
            let level = view_wire::WIRE_LEVEL.to_string();
            let mut lines = [""; view_wire::manifest::LINES.len()];
            lines[..6].copy_from_slice(&[
                view_wire::manifest::LINES[0],
                "Other",
                "",
                "",
                "320",
                &level,
            ]);
            let mut named = view_wire::manifest::LINES.iter();
            let shared = named.position(|line| *line == "shared_lanes");
            lines[shared.unwrap()] = lanes;
            lines.join("\n")
        });
        let faces = &self.network.faces;
        faces.say(OTHER, "", Some((code, false)), manifest.as_deref());
    }
}

#[test]
fn another_programs_lane_is_followed_where_its_own_code_shares_it() {
    let carrier = carrier(&CARRIES);
    let view = following(&carrier, OTHERS);
    assert_eq!(refused_with(&view), refusal::NOT_SHARED, "it runs nowhere");
    carrier.lists_other();
    for lanes in [None, Some(""), Some("another,")] {
        carrier.reads_other(CODE, lanes);
        let view = following(&carrier, OTHERS);
        assert_eq!(refused_with(&view), refusal::NOT_SHARED, "{lanes:?}");
    }
    carrier.reads_other(CODE, Some("feed,"));
    let view = following(&carrier, OTHERS);
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Opened)]);
    assert_eq!(carrier.asked.recv().unwrap().lane, OTHERS);
}

#[test]
fn a_lane_waits_for_the_listed_code_to_be_read_whatever_an_earlier_one_said() {
    let carrier = carrier(&CARRIES);
    carrier.lists_other();
    let kept = vec![(OTHER.to_owned(), None)];
    carrier.network.faces.recall("", kept);
    let unread = following(&carrier, OTHERS);
    carrier.reads_other(EARLIER, Some(""));
    let newer = following(&carrier, OTHERS);
    carrier.reads_other(CODE, Some("feed,"));
    for view in [unread, newer] {
        assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Opened)]);
    }
}

#[test]
fn newer_code_that_says_the_same_ends_the_wait_for_it() {
    let carrier = carrier(&CARRIES);
    carrier.lists_other();
    carrier.reads_other(EARLIER, Some(""));
    let view = following(&carrier, OTHERS);
    carrier.reads_other(CODE, Some(""));
    assert_eq!(refused_with(&view), refusal::NOT_SHARED);
}

fn following_over_a_link_that_ends_after(carrier: &Carrier, said: Vec<LaneSaid>) -> View {
    let mut view = view();
    let node = carrier.node.clone();
    let ask = methods::LaneFollow {
        lane: OWN.into(),
        node: FAR.to_vec(),
        ask: ASK.to_vec(),
    };
    let said: Said = Box::pin(futures::stream::iter(said.into_iter().map(Ok)));
    let link = std::sync::Mutex::new(Some(said));
    let follows = Follow::Lane(ask.clone());
    spawn_subscription(&mut view, 1, follows, move |mut items| async move {
        let direct = |_| std::future::ready(link.lock().unwrap().take());
        let last = followed(&node, ask, direct, &mut items).await;
        items.end(last.expect("the view hears it to its end"));
    });
    view
}

#[test]
fn a_stream_whose_own_link_ended_opens_again_through_the_node() {
    let carrier = carrier(&CARRIES);
    let view =
        following_over_a_link_that_ends_after(&carrier, vec![LaneSaid::Bytes(b"sa".to_vec())]);
    let opened = || heard(methods::LaneHeard::Opened);
    let first = heard(methods::LaneHeard::Bytes(b"sa".to_vec()));
    assert_eq!(drained(&view, 3), [opened(), first, opened()]);
    assert_eq!(carrier.asked.recv().unwrap().lane, OWN);
    carrier.tells.send(Some(noded::Told::Ended)).unwrap();
    assert_eq!(drained(&view, 1), [heard(methods::LaneHeard::Finished)]);
}

#[test]
fn a_stream_finished_over_this_devices_own_link_is_over_with_its_node_never_asked() {
    let carrier = carrier(&CARRIES);
    let view = following_over_a_link_that_ends_after(&carrier, vec![LaneSaid::Finished]);
    let told = [methods::LaneHeard::Opened, methods::LaneHeard::Finished];
    assert_eq!(drained(&view, 2), told.map(heard));
    assert!(carrier.asked.try_recv().is_err());
}
