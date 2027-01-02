//! The standing table's promise to the views that hold a standing: its end, once told, stays
//! until the last holder lets go, so a view that joins after the end still hears it.
use super::*;

fn node(network: &Arc<crate::runtime::roster::Network>) -> Node {
    Node {
        client: RpcClient::new("http://127.0.0.1:1".to_owned()),
        network: "standing-network".into(),
        seat: Some(crate::backend::test_seat("standing-network")),
        on: crate::runtime::roster::On::of(network),
        unsealing: Default::default(),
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
        kind: Kind::Watch {
            body: b"refused".to_vec(),
            held: Some(held),
            told: 0,
        },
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
    assert!(joined.tell(&replies, Delivery::default(), |_| true));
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

#[tokio::test]
async fn a_standing_refused_to_its_reader_tells_whose_key_that_was_and_is_heard_as_its_word() {
    let network = crate::runtime::roster::Network::new();
    let seat = crate::backend::test_seat("standing-network");
    let node = Node {
        client: seat.client("http://127.0.0.1:1"),
        ..node(&network)
    };
    let refusals = seat.seats().refusals();
    for (its_key_opens, heard) in [
        (false, abi::reason::UNAUTHORIZED),
        (true, refusal::SESSION_LOCKED),
    ] {
        let person = crate::backend::Asks::Person;
        let client = crate::backend::rpc_client("");
        let _opens = its_key_opens.then(|| seat.open_key(client, "", false, person));
        let standings = Arc::new(Standings::default());
        let followers = Arc::new(Mutex::new(Fanout::to(Vec::new())));
        let pushing = Pushing {
            client: &node.client,
            program: "chat",
            hears: Hears::NoKey,
            followers: &followers,
            standings: &standings,
        };
        let held = [b"asked", b"moved", b"heavy"].map(|body| standings.hold(body, &node));
        let refused = |reason: &str| Outcome::Refused(abi::Refusal::new(reason, "no"));
        let asked = Pushed::Answer {
            id: held[0].id,
            height: 1,
            outcome: refused(abi::reason::UNAUTHORIZED),
        };
        let moved = Pushed::Flushed {
            height: 2,
            writes: Vec::new(),
            answers: vec![
                (held[1].id, refused(abi::reason::UNAUTHORIZED)),
                (held[2].id, refused(abi::reason::UNSUPPORTED)),
            ],
        };
        let reader = crate::backend::RefusedReader {
            chain: seat.chain().to_owned(),
            key: node.signer().public_key(),
        };
        for pushed in [asked, moved] {
            let (mut follows, mut parked) = (Follows::default(), BTreeSet::new());
            pushing.heard(pushed, &mut follows, &mut parked).await;
            assert_eq!(refusals.try_recv(), Ok(reader.clone()));
            assert!(refusals.try_recv().is_err());
        }
        let codes = held.each_ref().map(|held| match standings.last(held.id) {
            Some((_, Watched::Refused(refused) | Watched::Ended(refused))) => refused.code,
            _ => panic!("no refusal"),
        });
        assert_eq!(codes, [heard, heard, abi::reason::UNSUPPORTED]);
    }
}
