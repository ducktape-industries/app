//! The standing table's promise to the views that hold a standing: its end, once told, stays
//! until the last holder lets go, so a view that joins after the end still hears it.
use super::*;

fn node(network: &Arc<crate::runtime::roster::Network>) -> Node {
    Node {
        client: RpcClient::new("http://127.0.0.1:1".to_owned()),
        network: "standing-network".into(),
        seat: Some(crate::backend::test_seat("standing-network")),
        on: crate::runtime::roster::On::of(network),
    }
}

fn refusal() -> wire::Error {
    wire::Error::new(abi::reason::UNSUPPORTED, "this node caps no query's fuel")
}

fn watching(held: Held, id: u64) -> (Joined, tokio::sync::oneshot::Receiver<()>) {
    let (ended, gone) = tokio::sync::oneshot::channel();
    let member = Member {
        key: id,
        id,
        claim: Claim::default(),
        kind: Kind::Watch { held, told: 0 },
        _ended: ended,
    };
    let joined = Joined {
        members: Mutex::new(vec![member]),
        poked: tokio::sync::Notify::new(),
    };
    (joined, gone)
}

#[test]
fn an_end_told_before_its_view_joins_still_reaches_that_view() {
    let network = crate::runtime::roster::Network::new();
    let standings = Arc::new(Standings::default());
    let held = standings.hold(b"refused", &node(&network));
    let told = lock(&standings.table).told(held.id, Watched::Ended(refusal()));
    assert!(told.is_some());
    let (joined, _gone) = watching(held, 2);
    let replies = Replies::default();
    let mut drained = replies.drains();
    assert!(joined.tell(&replies, &mut drained, Delivery::default()));
    let mut items = Vec::new();
    replies.drain_into(&mut items);
    let ended = wire::Event::Response {
        id: 2,
        result: Err(refusal()),
        done: true,
    };
    assert_eq!(items, [ended]);
    assert!(lock(&joined.members).is_empty());
}

#[test]
fn an_ended_standing_is_told_once_asked_no_more_and_gone_with_its_last_holder() {
    let network = crate::runtime::roster::Network::new();
    let node = node(&network);
    let standings = Arc::new(Standings::default());
    let held = standings.hold(b"refused", &node);
    let id = held.id;
    assert!(
        lock(&standings.table)
            .told(id, Watched::Ended(refusal()))
            .is_some()
    );
    let again = lock(&standings.table).told(id, Watched::Answered(b"late".to_vec()));
    assert!(again.is_none(), "an end is the standing's last word");
    let fresh = standings.hold(b"refused", &node);
    assert_ne!(fresh.id, id, "a new hold of an ended body asks afresh");
    drop(held);
    assert!(standings.last(id).is_none());
    assert!(standings.last(fresh.id).is_none());
}
