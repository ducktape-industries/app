use super::*;
use view_wire::methods::Method as _;

mod fixture;

#[tokio::test]
async fn traffic_dispatch_preserves_independent_pages_and_observations() {
    for detailed in [false, true] {
        let expected = fixture::page(detailed);
        let native: noded_client::wire::traffic::Page =
            abi::decode(&methods::encode(&expected)).unwrap();
        native_fields(&native);
        let (node, server) = node_methods::node_server(
            "POST /v1/traffic HTTP/1.1",
            vec![("200 OK", abi::encode(&native))],
        );
        let network = crate::runtime::roster::Network::new();
        let mut view = view();
        view.connection = network.take(
            &node.client,
            &crate::backend::KeySeats::default().of("traffic-test", &node.network),
            false,
        );
        let ask = methods::traffic::Ask {
            halo_after: detailed.then(|| methods::traffic::HaloKey {
                lane: "blocks".into(),
                peer: vec![1],
            }),
            halo_limit: if detailed { 2 } else { 0 },
            peer_after: detailed.then(|| vec![1]),
            peer_limit: if detailed { 3 } else { 0 },
            egress_after: detailed.then(|| "alpha".into()),
            egress_limit: if detailed { 4 } else { 0 },
        };
        let to_node = methods::encode(&ask);
        let payload = methods::ChainTraffic::encode_request(&ask);
        let mut changed = view.replies.changes();
        view.answer(
            wire::Request {
                id: 7,
                kind: methods::ChainTraffic::KIND.into(),
                payload,
            },
            &None,
        );
        let result = 'answer: loop {
            view.replies.drain_into(&mut view.pending);
            while let Some(event) = view.pending.pop() {
                if let wire::Event::Response { id, result, .. } = event {
                    assert_eq!(id, 7);
                    break 'answer result.unwrap();
                }
            }
            changed.changed().await.unwrap();
        };
        assert_eq!(
            methods::ChainTraffic::decode_reply(&result).unwrap(),
            expected
        );
        assert_eq!(server.join().unwrap(), vec![to_node]);
    }
}

fn native_fields(page: &noded_client::wire::traffic::Page) {
    assert_eq!(page.node_key, vec![2]);
    assert_eq!(
        (
            page.observed_at_ms,
            page.node_started_at_ms,
            page.node_started_at_height,
            page.tip_height
        ),
        (1000, 100, 1, 9)
    );
    assert_eq!(page.peers.total, 4);
    native_counters(page);
    if page.halo.rows.is_empty() {
        assert!(page.halo.next.is_none());
        assert!(page.peers.rows.is_empty());
        assert!(page.peers.next.is_none());
        assert!(page.egress.rows.is_empty());
        assert!(page.egress.next.is_none());
        return;
    }
    let keys: Vec<_> = page
        .halo
        .rows
        .iter()
        .map(|row| (row.key.lane.as_str(), row.key.peer.as_slice()))
        .collect();
    assert_eq!(keys, vec![("blocks", &[3][..]), ("blocks", &[4][..])]);
    assert_eq!(page.halo.next.as_ref().unwrap(), &page.halo.rows[1].key);
    use noded_client::wire::traffic::PeerPath::{Direct, Relayed};
    let peers: Vec<_> = page
        .peers
        .rows
        .iter()
        .map(|peer| {
            (
                peer.status.key.clone(),
                peer.status.signed,
                peer.local,
                peer.paths.clone(),
            )
        })
        .collect();
    assert_eq!(
        peers,
        vec![
            (vec![2], None, true, Some(vec![])),
            (vec![3], Some(8), false, Some(vec![Direct, Relayed])),
            (vec![4], None, false, None),
        ]
    );
    assert_eq!(page.peers.next, Some(vec![4]));
    let services: Vec<_> = page
        .egress
        .rows
        .iter()
        .map(|row| row.service.as_str())
        .collect();
    assert_eq!(services, vec!["beta", "gamma", "node", "other"]);
    assert_eq!(page.egress.next.as_deref(), Some("other"));
}

fn native_counters(page: &noded_client::wire::traffic::Page) {
    macro_rules! fields {
        ($value:expr; $($field:ident),+ $(,)?) => {{
            let actual = [$(($value).$field),+];
            assert_eq!(actual.to_vec(), (1..=actual.len() as u64).collect::<Vec<_>>());
        }};
    }
    for counts in
        std::iter::once(&page.halo.total).chain(page.halo.rows.iter().map(|row| &row.counts))
    {
        fields!(counts; bytes_received, bytes_sent, streams_opened, streams_active,
            datagrams_received, datagrams_sent, open_failures, read_failures,
            write_failures, datagram_failures, datagrams_dropped);
    }
    for counts in [&page.blobs.fetching, &page.blobs.serving] {
        fields!(counts; started, in_flight, completed, unserved, failed, superseded, cancelled);
    }
    fields!(&page.http; requests, in_flight, response_heads, client_errors,
        server_errors, completed, body_errors, cancelled);
    for counts in
        std::iter::once(&page.egress.total).chain(page.egress.rows.iter().map(|row| &row.counts))
    {
        fields!(counts; requests, in_flight, response_heads, completed, failed,
            cancelled, client_errors, server_errors, bytes_sent, bytes_received);
    }
}

#[tokio::test]
async fn traffic_unavailability_and_bad_replies_remain_errors() {
    let asked = methods::traffic::Ask::default();
    let ask = methods::ChainTraffic::encode_request(&asked);
    for (status, body, code) in [
        ("404 Not Found", vec![], refusal::UNKNOWN_REQUEST),
        ("503 Service Unavailable", vec![], refusal::NODE_FAILED),
        ("200 OK", vec![255], wire::code::UNEXPECTED_REPLY),
    ] {
        let (node, server) =
            node_methods::node_server("POST /v1/traffic HTTP/1.1", vec![(status, body)]);
        assert_eq!(
            node::traffic(node, ask.clone()).await.unwrap_err().code,
            code
        );
        assert_eq!(server.join().unwrap(), vec![methods::encode(&asked)]);
    }
    let node = node::Node {
        client: RpcClient::new("http://127.0.0.1:1"),
        network: "no-request".into(),
        seat: Some(crate::backend::test_seat("no-request")),
        on: crate::runtime::roster::On::none(),
    };
    assert_eq!(
        node::traffic(node, vec![255]).await.unwrap_err().code,
        refusal::MALFORMED_REQUEST
    );
}
