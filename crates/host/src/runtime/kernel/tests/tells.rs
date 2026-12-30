//! What a node tells by a name, as a view asks it and as one built before `chain.ask` came still does:
//! each asked through the frame a view hands its requests in.
use super::*;
use noded_client::capabilities::{Capabilities, TELLS};
use noded_client::wire as noded;
use view_wire::methods::Method as _;
use view_wire::methods::former::{self, catalog};

fn serving(node: &node::Node, capabilities: &[&str]) {
    let named = capabilities.iter().map(|name| (*name).to_owned());
    let capabilities = Capabilities::named(named.collect());
    node.client.heard_capabilities(capabilities);
}

async fn asked(node: &node::Node, level: u32, kind: &str, payload: Vec<u8>) -> Answer {
    let network = crate::runtime::roster::Network::new();
    let seat = crate::backend::KeySeats::default().of("tells-test", &node.network);
    let mut view = view();
    view.connection = network.take(&node.client, &seat, false);
    view.listing.wire = level.to_string();
    let mut changed = view.replies.changes();
    view.frame.requests = vec![wire::Request {
        id: 7,
        kind: kind.into(),
        payload,
    }];
    view.finish_redraw(&None);
    loop {
        view.replies.drain_into(&mut view.pending);
        let mut events = std::mem::take(&mut view.pending);
        view.older.answered(&mut events);
        for event in events {
            if let wire::Event::Response { id: 7, result, .. } = event {
                return result;
            }
        }
        changed.changed().await.unwrap();
    }
}

fn call(name: &str, body: &[u8]) -> Vec<u8> {
    wire::encode(&methods::Call {
        target: name.into(),
        body: body.to_vec(),
    })
}

#[tokio::test]
async fn a_view_reads_what_its_node_learnt_to_tell_after_this_app_was_built() {
    let told = vec![9, 0, 255, 7];
    let (node, server) = node_methods::node_server(
        "POST /v1/tells/told_later HTTP/1.1",
        vec![
            ("200 OK", told.clone()),
            ("404 Not Found", Vec::new()),
            ("403 Forbidden", Vec::new()),
            ("503 Service Unavailable", Vec::new()),
        ],
    );
    serving(&node, &[TELLS]);
    let ask = async || {
        let payload = call("told_later", &[3, 1]);
        asked(&node, wire::WIRE_LEVEL, methods::CHAIN_ASK.name, payload).await
    };
    assert_eq!(ask().await.unwrap(), told);
    let without = ask().await.unwrap_err();
    assert_eq!(without.code, refusal::UNKNOWN_REQUEST);
    assert!(!node::transport_failed(&without), "the node's word");
    let kept_back = ask().await.unwrap_err();
    assert_eq!(kept_back.code, abi::reason::UNAUTHORIZED);
    assert!(!node::transport_failed(&kept_back), "the address's word");
    assert_eq!(ask().await.unwrap_err().code, refusal::NODE_FAILED);
    assert_eq!(server.join().unwrap(), vec![vec![3, 1]; 4]);
}

#[tokio::test]
async fn an_ask_that_names_no_tell_reaches_no_node() {
    let held = fake_node(Vec::new());
    for serves in [&[TELLS][..], &[]] {
        serving(&held.node, serves);
        for name in ["", "../submit", "storage/../../submit", "health?since=0"] {
            let told = node::told(held.node.clone(), call(name, &[])).await;
            assert_eq!(told.unwrap_err().code, refusal::UNKNOWN_REQUEST, "{name:?}");
        }
        let unread = node::told(held.node.clone(), vec![0xc1]).await;
        assert_eq!(unread.unwrap_err().code, refusal::MALFORMED_REQUEST);
    }
    let accepted = held.accepted.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(accepted, 0);
}

#[tokio::test]
async fn a_view_from_before_the_one_ask_reads_in_its_own_words_from_a_node_of_either_age() {
    let page = noded::CatalogPage {
        offered: Vec::new(),
        next: Some("town".into()),
    };
    let to_node = noded::CatalogAsk {
        after: Some("sessions".into()),
        limit: 2,
    };
    let of_the_view = catalog::CatalogAsk {
        after: Some("sessions".into()),
        limit: 2,
    };
    for (serves, line) in [
        (&[TELLS][..], "POST /v1/tells/catalog HTTP/1.1"),
        (&[], "POST /v1/catalog HTTP/1.1"),
    ] {
        let (node, server) = node_methods::node_server(line, vec![("200 OK", abi::encode(&page))]);
        serving(&node, serves);
        let payload = former::ChainCatalog::encode_request(&of_the_view);
        let level = former::ChainCatalog::SINCE.max(wire::BODIES_LEVEL);
        let answer = asked(&node, level, former::ChainCatalog::KIND, payload).await;
        let read = former::ChainCatalog::decode_reply(&answer.unwrap()).unwrap();
        assert_eq!(read.next.as_deref(), Some("town"));
        assert_eq!(server.join().unwrap(), [abi::encode(&to_node)]);
    }
}
