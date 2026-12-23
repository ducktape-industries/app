use super::*;
use view_wire::methods::Method as _;

fn page() -> methods::storage::StoragePage {
    methods::storage::StoragePage {
        node_key: vec![2],
        observed_at_ms: 1000,
        tip_height: 9,
        disk: Some(methods::storage::Disk {
            total_bytes: 900,
            free_bytes: 400,
            available_bytes: 300,
        }),
        workspace: vec![
            methods::storage::WorkspaceEntry {
                name: "blobs".into(),
                allocated_bytes: Some(120),
            },
            methods::storage::WorkspaceEntry {
                name: "state".into(),
                allocated_bytes: None,
            },
        ],
        blobs: methods::storage::BlobLog {
            segments: 1,
            segment_bytes: 2,
            live_bytes: 3,
            dead_bytes: 4,
            records: 5,
            framed_files: 6,
            framed_bytes: 7,
        },
        namespaces: methods::storage::NamespacePage {
            total: 7,
            rows: vec![methods::storage::Namespace {
                namespace: "chat".into(),
                programs: vec!["chat".into(), "chat-v2".into()],
                keys: 12,
                key_bytes: 96,
                value_bytes: 480,
            }],
            next: Some("chat".into()),
        },
    }
}

#[tokio::test]
async fn storage_dispatch_carries_the_cursor_and_every_observation_field() {
    let expected = page();
    let native: noded_client::wire::storage::Page =
        abi::decode(&methods::encode(&expected)).unwrap();
    assert_eq!(native.disk.as_ref().unwrap().available_bytes, 300);
    assert_eq!(native.workspace[1].allocated_bytes, None);
    assert_eq!(native.blobs.framed_bytes, 7);
    assert_eq!(native.namespaces.rows[0].programs[1], "chat-v2");
    let (node, server) = node_methods::node_server(
        "POST /v1/storage HTTP/1.1",
        vec![("200 OK", abi::encode(&native))],
    );
    let network = crate::runtime::roster::Network::new();
    let mut view = view();
    view.connection = network.take(
        &node.client,
        &crate::backend::KeySeats::default().of("storage-test", &node.network),
        false,
    );
    let ask = methods::storage::StorageAsk {
        namespace_after: Some("blobs".into()),
        namespace_limit: 2,
    };
    let to_node = methods::encode(&ask);
    let payload = methods::ChainStorage::encode_request(&ask);
    let mut changed = view.replies.changes();
    view.answer(
        wire::Request {
            id: 7,
            kind: methods::ChainStorage::KIND.into(),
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
        methods::ChainStorage::decode_reply(&result).unwrap(),
        expected
    );
    assert_eq!(server.join().unwrap(), vec![to_node]);
}

#[tokio::test]
async fn storage_unavailability_and_bad_replies_remain_errors() {
    let asked = methods::storage::StorageAsk::default();
    let ask = methods::ChainStorage::encode_request(&asked);
    for (status, body, code) in [
        ("404 Not Found", vec![], refusal::UNKNOWN_REQUEST),
        ("503 Service Unavailable", vec![], refusal::NODE_FAILED),
        ("200 OK", vec![255], wire::code::UNEXPECTED_REPLY),
    ] {
        let (node, server) =
            node_methods::node_server("POST /v1/storage HTTP/1.1", vec![(status, body)]);
        assert_eq!(
            node::storage(node, ask.clone()).await.unwrap_err().code,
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
        node::storage(node, vec![255]).await.unwrap_err().code,
        refusal::MALFORMED_REQUEST
    );
}
