//! The node methods against a fake node: what each hands the node and what
//! it makes of the answer.
use super::*;

fn call(target: &str, body: &[u8]) -> Vec<u8> {
    wire::encode(&methods::Call {
        target: target.into(),
        body: body.to_vec(),
    })
}

pub(super) fn node_server(
    expected_path: &'static str,
    responses: Vec<(&str, Vec<u8>)>,
) -> (node::Node, std::thread::JoinHandle<Vec<Vec<u8>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let node = node::Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
    };
    node.client
        .heard_capabilities(noded_client::capabilities::Capabilities::named(vec![
            noded_client::capabilities::FLUSHED.into(),
        ]));
    let responses: Vec<(String, Vec<u8>)> = responses
        .into_iter()
        .map(|(status, body)| (status.to_owned(), body))
        .collect();
    let server = std::thread::spawn(move || {
        let mut bodies = Vec::new();
        for (status, body) in responses {
            let (mut stream, _) = listener.accept().unwrap();
            let (line, received) = read_request(&mut stream);
            assert_eq!(line.trim(), expected_path);
            bodies.push(received);
            respond(&mut stream, &status, &body);
        }
        bodies
    });
    (node, server)
}

#[tokio::test]
async fn binary_queries_preserve_signed_payloads_raw_replies_and_node_refusals() {
    let payload = vec![0, 255, 128, 3];
    let (node, server) = node_server(
        "POST /v1/query HTTP/1.1",
        vec![
            ("200 OK", abi::encode(&vec![255u8, 0, 129])),
            (
                "400 Bad Request",
                abi::encode(&abi::Refusal::new("query_denied", "no read")),
            ),
        ],
    );
    let anchor = noded_client::wire::Tip {
        height: 1,
        id: [1; 32],
    };
    node.client.heard(anchor);
    let ask = call("programs", &payload);
    assert_eq!(
        query(node.clone(), ask.clone()).await.unwrap(),
        [255, 0, 129]
    );
    let refused = query(node.clone(), ask).await.unwrap_err();
    assert_eq!(refused.code, "query_denied");
    assert_eq!(refused.message, "no read");
    let bodies = server.join().unwrap();
    assert_eq!(bodies.len(), 2);
    for body in bodies {
        let query: noded_client::wire::Query = abi::decode(&body).unwrap();
        assert_eq!(query.layer, backend::Layer::Flushed);
        let noded_client::wire::Ask::Signed(frame) = query.ask else {
            panic!("an unsigned query");
        };
        let frame: noded_client::wire::Frame = abi::decode(&frame).unwrap();
        assert_eq!(frame.body.anchor, anchor);
        assert_eq!(frame.body.target, "programs");
        assert_eq!(frame.body.network, b"test-network");
        assert_eq!(frame.body.payload, payload);
        assert_eq!(frame.proof.len(), 64);
    }

    for ask in [
        b"programs".to_vec(),
        Vec::new(),
        call("", b""),
        call("../programs", b""),
    ] {
        assert_eq!(
            query(node.clone(), ask).await.unwrap_err().code,
            refusal::MALFORMED_REQUEST
        );
    }
}

async fn read_at_the_layer_its_node_names(named: (&'static str, Vec<u8>)) -> Vec<u8> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let node = node::Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
    };
    node.client.heard(noded_client::wire::Tip {
        height: 1,
        id: [0; 32],
    });
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let (line, _) = read_request(&mut stream);
        assert_eq!(line.trim(), "GET /v1/capabilities HTTP/1.1");
        respond(&mut stream, named.0, &named.1);
        let (mut stream, _) = listener.accept().unwrap();
        let (_, received) = read_request(&mut stream);
        let asked: noded_client::wire::Query = abi::decode(&received).unwrap();
        let state: &[u8] = match asked.layer {
            backend::Layer::Confirmed => b"the frame a block wrote",
            backend::Layer::Preconfirmed => b"a frame no block wrote",
            backend::Layer::Flushed => b"a flushing frame no block wrote yet",
        };
        respond(&mut stream, "200 OK", &abi::encode(&state.to_vec()));
    });
    let read = query(node, call("harness", b"frames")).await.unwrap();
    server.join().unwrap();
    read
}

#[tokio::test]
async fn a_view_query_reads_the_flushed_layer_where_its_node_names_it() {
    let named = abi::encode(&vec![noded_client::capabilities::FLUSHED.to_owned()]);
    assert_eq!(
        read_at_the_layer_its_node_names(("200 OK", named)).await,
        b"a flushing frame no block wrote yet"
    );
}

#[tokio::test]
async fn a_view_query_reads_the_preconfirmed_layer_on_a_node_that_names_no_flushing() {
    assert_eq!(
        read_at_the_layer_its_node_names(("404 Not Found", Vec::new())).await,
        b"a frame no block wrote"
    );
}

#[tokio::test]
async fn a_node_without_the_network_route_is_refused_at_once() {
    let (node, server) = node_server(
        "GET /v1/network HTTP/1.1",
        vec![("404 Not Found", Vec::new())],
    );
    let refused = network(node, Vec::new()).await.unwrap_err();
    server.join().unwrap();
    assert_eq!(refused.code, refusal::UNKNOWN_REQUEST);
    assert_eq!(
        refused.message,
        "This node doesn't report its validators' votes. Update the node."
    );
    assert!(!node::transport_failed(&refused), "the node's word");
}

#[tokio::test]
async fn system_status_preserves_borsh_and_refusals() {
    let expected = noded_client::wire::Status {
        network: "test-network".into(),
        time: 12,
        block_time_ms: 500,
        epoch_length: 100,
        height: 201,
        tip: [2; 32],
        root: abi::Root([3; 32]),
        epoch: 2,
        identity: vec![4; 32],
        contract: noded_client::wire::NODE_CONTRACT,
        genesis: [5; 32],
        roles: crate::backend::test_roles(),
    };
    let (node, server) = node_server(
        "GET /v1/status HTTP/1.1",
        vec![("200 OK", abi::encode(&expected))],
    );
    let answer = status(node.clone(), Vec::new()).await.unwrap();
    let decoded: methods::NodeStatus = wire::decode(&answer).unwrap();
    assert_eq!(
        (
            decoded.chain_id.as_str(),
            decoded.height,
            decoded.root,
            decoded.contract
        ),
        (
            "test-network",
            201,
            [3; 32],
            noded_client::wire::NODE_CONTRACT
        )
    );
    server.join().unwrap();
    assert_eq!(
        status(node, b"{}".to_vec()).await.unwrap_err().code,
        refusal::MALFORMED_REQUEST
    );
    let (node, server) = node_server(
        "GET /v1/status HTTP/1.1",
        vec![(
            "400 Bad Request",
            abi::encode(&abi::Refusal::new("status_denied", "private node")),
        )],
    );
    assert_eq!(
        status(node, Vec::new()).await.unwrap_err().code,
        "status_denied"
    );
    server.join().unwrap();
}

#[tokio::test]
async fn a_block_s_receipts_carry_refusals_as_errors() {
    let tx = |hash, receipt| noded_client::wire::Tx {
        hash: [hash; 32],
        signer: vec![5; 32],
        anchor: noded_client::wire::Tip {
            height: 8,
            id: [hash; 32],
        },
        target: "chat".into(),
        size: 1,
        payload: Some(vec![7]),
        receipt: Some(receipt),
    };
    let rejected = noded_client::wire::Receipt {
        program: "chat".into(),
        outcome: abi::Outcome::Rejected(abi::Refusal::new("not_member", "not in this room")),
        events: Vec::new(),
        nested: vec![noded_client::wire::Receipt {
            program: "identity".into(),
            outcome: abi::Outcome::Applied { output: vec![1] },
            events: vec![vec![2]],
            nested: Vec::new(),
        }],
    };
    let applied = noded_client::wire::Receipt {
        program: "chat".into(),
        outcome: abi::Outcome::Applied { output: vec![3] },
        events: vec![vec![4]],
        nested: Vec::new(),
    };
    let finalized = noded_client::wire::Finalized {
        height: 9,
        id: [1; 32],
        parent: [2; 32],
        time: 1_000,
        epoch: 0,
        proposer: None,
        txs: vec![tx(1, rejected), tx(2, applied)],
    };
    let (node, server) = node_server(
        "POST /v1/block HTTP/1.1",
        vec![("200 OK", abi::encode(&Some(finalized)))],
    );
    let ask = wire::encode(&methods::BlockAsk {
        by: methods::BlockRef::Height(9),
        most: u32::MAX,
    });
    let answer = block(node, ask).await.unwrap();
    server.join().unwrap();
    let block = wire::decode::<Option<methods::Block>>(&answer)
        .unwrap()
        .unwrap();
    let receipts: Vec<_> = block.txs.into_iter().map(|tx| tx.receipt).collect();
    assert_eq!(
        receipts,
        vec![
            Some(methods::Receipt {
                program: "chat".into(),
                outcome: methods::Outcome::Rejected(wire::Error::new(
                    "not_member",
                    "not in this room"
                )),
                events: Vec::new(),
                nested: vec![methods::Receipt {
                    program: "identity".into(),
                    outcome: methods::Outcome::Applied { output: vec![1] },
                    events: vec![vec![2]],
                    nested: Vec::new(),
                }],
            }),
            Some(methods::Receipt {
                program: "chat".into(),
                outcome: methods::Outcome::Applied { output: vec![3] },
                events: vec![vec![4]],
                nested: Vec::new(),
            }),
        ]
    );
}

fn listed_tx(payload: Option<Vec<u8>>) -> noded_client::wire::Tx {
    noded_client::wire::Tx {
        hash: [4; 32],
        signer: vec![5; 32],
        anchor: noded_client::wire::Tip {
            height: 6,
            id: [6; 32],
        },
        target: "chat".into(),
        size: 5_000,
        payload,
        receipt: None,
    }
}

fn method_tx(payload: Option<Vec<u8>>) -> methods::Tx {
    methods::Tx {
        hash: [4; 32],
        signer: vec![5; 32],
        anchor: methods::Tip {
            height: 6,
            id: [6; 32],
        },
        target: "chat".into(),
        size: 5_000,
        payload,
        receipt: None,
    }
}

#[tokio::test]
async fn block_methods_carry_the_archive_s_blocks_as_method_types() {
    let finalized = noded_client::wire::Finalized {
        height: 9,
        id: [1; 32],
        parent: [2; 32],
        time: 1_000,
        epoch: 0,
        proposer: Some(vec![3; 32]),
        txs: vec![listed_tx(None)],
    };
    let listed = noded_client::wire::Page {
        blocks: vec![finalized.clone()],
        listed_from: Some(4),
    };
    let (node, server) = node_server(
        "POST /v1/blocks HTTP/1.1",
        vec![("200 OK", abi::encode(&listed))],
    );
    let page = wire::encode(&methods::BlockPage {
        before: Some(10),
        limit: 1,
        most: 16,
    });
    let answer = blocks(node, page).await.unwrap();
    let decoded: methods::BlockList = wire::decode(&answer).unwrap();
    assert_eq!(
        decoded,
        methods::BlockList {
            blocks: vec![methods::Block {
                height: 9,
                id: [1; 32],
                parent: [2; 32],
                time: 1_000,
                epoch: 0,
                proposer: Some(vec![3; 32]),
                txs: vec![method_tx(None)],
            }],
            listed_from: Some(4),
        }
    );
    let asked = server.join().unwrap();
    let summaries = noded_client::wire::Blocks {
        before: Some(10),
        limit: 1,
        most: 16,
    };
    assert_eq!(asked, [abi::encode(&summaries)]);

    let located = noded_client::wire::Located {
        height: 9,
        position: 0,
        time: 1_000,
        tx: listed_tx(Some(vec![7; 5_000])),
    };
    let (node, server) = node_server(
        "POST /v1/tx HTTP/1.1",
        vec![("200 OK", abi::encode(&Some(located)))],
    );
    let ask = wire::encode(&methods::TxAsk {
        tx: methods::TxRef::At {
            height: 9,
            position: 0,
        },
        most: u32::MAX,
    });
    let answer = tx(node.clone(), ask).await.unwrap();
    assert_eq!(
        wire::decode::<Option<methods::Located>>(&answer).unwrap(),
        Some(methods::Located {
            height: 9,
            position: 0,
            time: 1_000,
            tx: method_tx(Some(vec![7; 5_000])),
        })
    );
    server.join().unwrap();
    assert_eq!(
        tx(node, b"x".to_vec()).await.unwrap_err().code,
        refusal::MALFORMED_REQUEST
    );

    let (node, server) = node_server(
        "POST /v1/block HTTP/1.1",
        vec![(
            "200 OK",
            abi::encode(&None::<noded_client::wire::Finalized>),
        )],
    );
    let answer = block(
        node.clone(),
        wire::encode(&methods::BlockAsk {
            by: methods::BlockRef::Id([8; 32]),
            most: 32,
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        wire::decode::<Option<methods::Block>>(&answer).unwrap(),
        None
    );
    let asked = server.join().unwrap();
    let summary = noded_client::wire::BlockAsk {
        by: noded_client::wire::BlockRef::Id([8; 32]),
        most: 32,
    };
    assert_eq!(asked, [abi::encode(&summary)]);
    assert_eq!(
        block(node, b"x".to_vec()).await.unwrap_err().code,
        refusal::MALFORMED_REQUEST
    );
}

#[tokio::test]
async fn range_methods_carry_facts_and_summaries_as_method_types() {
    let listed = noded_client::wire::FactsPage {
        blocks: vec![noded_client::wire::Facts {
            height: 9,
            id: [1; 32],
            parent: [2; 32],
            time: 1_000,
            epoch: 0,
            proposer: Some(vec![3; 32]),
            txs: 40_000,
        }],
        listed_from: Some(4),
    };
    let (node, server) = node_server(
        "POST /v1/blocks/facts HTTP/1.1",
        vec![("200 OK", abi::encode(&listed))],
    );
    let ask = wire::encode(&methods::FactsAsk {
        before: Some(10),
        limit: 1,
    });
    let answer = facts(node.clone(), ask).await.unwrap();
    assert_eq!(
        wire::decode::<methods::FactsPage>(&answer).unwrap(),
        methods::FactsPage {
            blocks: vec![methods::Facts {
                height: 9,
                id: [1; 32],
                parent: [2; 32],
                time: 1_000,
                epoch: 0,
                proposer: Some(vec![3; 32]),
                txs: 40_000,
            }],
            listed_from: Some(4),
        }
    );
    let asked = server.join().unwrap();
    let facts_ask = noded_client::wire::FactsAsk {
        before: Some(10),
        limit: 1,
    };
    assert_eq!(asked, [abi::encode(&facts_ask)]);
    assert_eq!(
        facts(node, b"x".to_vec()).await.unwrap_err().code,
        refusal::MALFORMED_REQUEST
    );

    let page = noded_client::wire::TxPage {
        txs: vec![noded_client::wire::TxSummary {
            height: 9,
            position: 39_998,
            time: 1_000,
            hash: [4; 32],
            signer: vec![5; 32],
            anchor: noded_client::wire::Tip {
                height: 6,
                id: [6; 32],
            },
            target: "chat".into(),
            size: 5_000,
            applied: Some(false),
        }],
        next: Some(noded_client::wire::TxPlace {
            height: 9,
            position: 39_998,
        }),
    };
    let (node, server) = node_server(
        "POST /v1/txs HTTP/1.1",
        vec![("200 OK", abi::encode(&page))],
    );
    let range = wire::encode(&methods::TxRange {
        before: Some(methods::TxPlace {
            height: 9,
            position: 39_999,
        }),
        oldest: 9,
        target: Some("chat".into()),
        limit: 1,
    });
    let answer = txs(node.clone(), range).await.unwrap();
    assert_eq!(
        wire::decode::<methods::TxPage>(&answer).unwrap(),
        methods::TxPage {
            txs: vec![methods::TxSummary {
                height: 9,
                position: 39_998,
                time: 1_000,
                hash: [4; 32],
                signer: vec![5; 32],
                anchor: methods::Tip {
                    height: 6,
                    id: [6; 32],
                },
                target: "chat".into(),
                size: 5_000,
                applied: Some(false),
            }],
            next: Some(methods::TxPlace {
                height: 9,
                position: 39_998,
            }),
        }
    );
    let asked = server.join().unwrap();
    let range_asked = noded_client::wire::TxRange {
        before: Some(noded_client::wire::TxPlace {
            height: 9,
            position: 39_999,
        }),
        oldest: 9,
        target: Some("chat".into()),
        limit: 1,
    };
    assert_eq!(asked, [abi::encode(&range_asked)]);
    assert_eq!(
        txs(node, b"x".to_vec()).await.unwrap_err().code,
        refusal::MALFORMED_REQUEST
    );
}

#[tokio::test]
async fn blob_get_reads_a_blob_from_the_node_once_and_from_disk_after() {
    use sha2::Digest as _;
    use std::sync::atomic::Ordering::SeqCst;
    let body = b"a picture blob.get reads once";
    let mut framed = format!("blob {}\0", body.len()).into_bytes();
    framed.extend_from_slice(body);
    let id = abi::BlobId::Sha256(sha2::Sha256::digest(&framed).into());
    let kept = crate::backend::blobs::kept_path(&id);
    let _ = std::fs::remove_file(&kept);
    let ask = |id: &abi::BlobId| {
        wire::encode(&format!(
            "sha256:{}",
            noded_client::hex::hex_encode(id.digest())
        ))
    };
    let held = fake_node(vec![(
        noded_client::wire::route::BLOB_GET,
        Mode::Answer(abi::encode(&Some(framed))),
    )]);
    for _ in 0..2 {
        let answer = blob_get(held.node.clone(), ask(&id)).await.unwrap();
        let decoded: Option<Vec<u8>> = wire::decode(&answer).unwrap();
        assert_eq!(decoded.as_deref(), Some(&body[..]));
    }
    assert_eq!(
        held.accepted.load(SeqCst),
        1,
        "the second ask read the disk"
    );
    assert!(kept.exists(), "the blob is kept under its id");
    let _ = std::fs::remove_file(&kept);
    let unheld = abi::BlobId::Sha256(sha2::Sha256::digest(b"blob 0\0held by no node").into());
    let absent = fake_node(vec![(
        noded_client::wire::route::BLOB_GET,
        Mode::Answer(abi::encode(&None::<Vec<u8>>)),
    )]);
    let answer = blob_get(absent.node.clone(), ask(&unheld)).await.unwrap();
    assert_eq!(wire::decode::<Option<Vec<u8>>>(&answer).unwrap(), None);
}

fn module(sections: &[(&str, &[u8])]) -> Vec<u8> {
    fn leb(mut n: usize, out: &mut Vec<u8>) {
        loop {
            let byte = (n & 0x7f) as u8;
            n >>= 7;
            if n == 0 {
                out.push(byte);
                return;
            }
            out.push(byte | 0x80);
        }
    }
    let mut bytes = b"\0asm\x01\0\0\0".to_vec();
    for (name, body) in sections {
        let mut section = Vec::new();
        leb(name.len(), &mut section);
        section.extend_from_slice(name.as_bytes());
        section.extend_from_slice(body);
        bytes.push(0);
        leb(section.len(), &mut bytes);
        bytes.extend_from_slice(&section);
    }
    bytes
}

#[tokio::test]
async fn blob_manifest_answers_what_the_view_in_a_blob_declares() {
    use sha2::Digest as _;
    use view_wire::manifest::{Manifest, Tint};
    let text =
        "ducktape.view.manifest\nChat\nRooms.\nchain,clipboard,\n480\n0123abcd\n\n\nblue\n1200";
    let view = module(&[("ducktape.view.manifest", text.as_bytes())]);
    let program = module(&[("ducktape.view", &view)]);
    let manifest = Manifest {
        wire_id: "0123abcd".into(),
        name: "Chat".into(),
        description: "Rooms.".into(),
        capabilities: vec![methods::Capability::Chain, methods::Capability::Clipboard],
        min_width: 480,
        targets: Vec::new(),
        icon: String::new(),
        tint: Tint::Blue,
        width: Some(1200),
    };
    let ask = |body: &[u8]| {
        let mut framed = format!("program {}\0", body.len()).into_bytes();
        framed.extend_from_slice(body);
        let id = sha2::Sha256::digest(&framed);
        let held = fake_node(vec![(
            noded_client::wire::route::BLOB_GET,
            Mode::Answer(abi::encode(&Some(framed))),
        )]);
        let ask = wire::encode(&format!("sha256:{}", noded_client::hex::hex_encode(&id)));
        async move {
            let answer = blob_manifest(held.node.clone(), ask).await.unwrap();
            wire::decode::<Option<methods::Manifested>>(&answer).unwrap()
        }
    };
    assert_eq!(
        ask(&program).await,
        Some(methods::Manifested {
            size: program.len() as u64,
            view: Some(methods::CarriedView {
                size: view.len() as u64,
                manifest: Some(manifest.clone()),
            }),
        })
    );
    assert_eq!(
        ask(&view).await,
        Some(methods::Manifested {
            size: view.len() as u64,
            view: Some(methods::CarriedView {
                size: view.len() as u64,
                manifest: Some(manifest),
            }),
        }),
        "a view-only blob is the view"
    );
    let bare = module(&[("ducktape.describe", b"not a view")]);
    assert_eq!(
        ask(&bare).await,
        Some(methods::Manifested {
            size: bare.len() as u64,
            view: None,
        }),
        "a program that draws nothing"
    );
    let unreadable = module(&[("ducktape.view.manifest", b"?")]);
    let unread = Some(methods::CarriedView {
        size: unreadable.len() as u64,
        manifest: None,
    });
    assert_eq!(
        ask(&module(&[("ducktape.view", &unreadable)]))
            .await
            .and_then(|blob| blob.view),
        unread,
        "a program's view whose manifest this host cannot read"
    );
    assert_eq!(
        ask(&unreadable).await.and_then(|blob| blob.view),
        unread,
        "a view-only blob this host cannot read is a view, not a program that draws nothing"
    );
    let absent = fake_node(vec![(
        noded_client::wire::route::BLOB_GET,
        Mode::Answer(abi::encode(&None::<Vec<u8>>)),
    )]);
    let ask = wire::encode(&format!("sha256:{}", "00".repeat(32)));
    let answer = blob_manifest(absent.node.clone(), ask).await.unwrap();
    assert_eq!(
        wire::decode::<Option<methods::Manifested>>(&answer).unwrap(),
        None
    );
}

#[tokio::test]
async fn blob_section_answers_the_named_section_of_a_blob() {
    use sha2::Digest as _;
    let program = module(&[
        ("ducktape.view", b"a view".as_slice()),
        ("ducktape.schema", b"the schema".as_slice()),
    ]);
    let mut framed = format!("program {}\0", program.len()).into_bytes();
    framed.extend_from_slice(&program);
    let id = format!(
        "sha256:{}",
        noded_client::hex::hex_encode(&sha2::Sha256::digest(&framed))
    );
    let ask = |name: &str| {
        wire::encode(&methods::SectionAsk {
            id: id.clone(),
            name: name.into(),
        })
    };
    let read = |answer: Vec<u8>| wire::decode::<Option<methods::Sectioned>>(&answer).unwrap();
    let held = fake_node(vec![(
        noded_client::wire::route::BLOB_GET,
        Mode::Answer(abi::encode(&Some(framed.clone()))),
    )]);
    let answer = blob_section(held.node.clone(), ask("ducktape.schema"))
        .await
        .unwrap();
    assert_eq!(
        read(answer),
        Some(methods::Sectioned {
            section: Some(b"the schema".to_vec()),
        })
    );
    let answer = blob_section(held.node.clone(), ask("ducktape.describe"))
        .await
        .unwrap();
    assert_eq!(
        read(answer),
        Some(methods::Sectioned { section: None }),
        "a blob with no section by that name"
    );
    let absent = fake_node(vec![(
        noded_client::wire::route::BLOB_GET,
        Mode::Answer(abi::encode(&None::<Vec<u8>>)),
    )]);
    let digest: [u8; 32] = sha2::Sha256::digest(&framed).into();
    let kept = crate::backend::blobs::kept_path(&abi::BlobId::Sha256(digest));
    let _ = std::fs::remove_file(kept);
    let answer = blob_section(absent.node.clone(), ask("ducktape.schema"))
        .await
        .unwrap();
    assert_eq!(read(answer), None, "a blob the node holds none of");
    let refusal = blob_section(held.node.clone(), wire::encode(&"sha256:00".to_string()))
        .await
        .unwrap_err();
    assert_eq!(refusal.code, refusal::MALFORMED_REQUEST);
}

#[tokio::test]
async fn a_program_the_index_places_is_read_in_parts_and_its_code_is_not_fetched() {
    use crate::runtime::seat::tests::{FakeNode, packed};
    use view_wire::manifest::read_manifest;
    let schema = b"the schema".as_slice();
    let program = packed("read-in-parts", "Parts", &[("ducktape.schema", schema)]);
    let code = program.entry.code;
    let body = program.code.clone();
    let fake = FakeNode::new(vec![program.entry], Vec::new(), vec![program.code]).by_section();
    let node = node::Node {
        client: fake.asked_of.client.clone().unwrap(),
        network: "fake-network".into(),
        seat: Some(crate::backend::test_seat("fake-network")),
        on: crate::runtime::roster::On::of(&fake.network),
    };
    let id = format!("sha256:{}", abi::hex(code.digest()));
    let view = crate::backend::views::section(&body, crate::backend::views::VIEW_SECTION).unwrap();
    let manifest = read_manifest(view);
    assert!(manifest.is_some());
    let said = Some(methods::Manifested {
        size: body.len() as u64,
        view: Some(methods::CarriedView {
            size: program.view,
            manifest,
        }),
    });
    for asked in ["of the node", "of this device"] {
        let answer = blob_manifest(node.clone(), wire::encode(&id))
            .await
            .unwrap();
        let answer: Option<methods::Manifested> = wire::decode(&answer).unwrap();
        assert_eq!(answer, said, "{asked}");
    }
    assert_eq!(fake.sizes_asked(), [code]);
    for (name, section) in [
        ("ducktape.schema", Some(schema.to_vec())),
        ("ducktape.absent", None),
    ] {
        let ask = methods::SectionAsk {
            id: id.clone(),
            name: name.into(),
        };
        let answer = blob_section(node.clone(), wire::encode(&ask))
            .await
            .unwrap();
        let answer: Option<methods::Sectioned> = wire::decode(&answer).unwrap();
        assert_eq!(answer, Some(methods::Sectioned { section }));
    }
    let read = [program.face, schema.len() as u64];
    assert_eq!(fake.lengths_read_of(&code), read);
    let whole = crate::backend::blobs::kept_path(&code);
    assert!(!whole.exists(), "the code was fetched whole");
}

#[tokio::test]
async fn blob_manifest_reads_any_blob_once_and_answers_it_from_disk_after() {
    use sha2::Digest as _;
    use std::sync::atomic::Ordering::SeqCst;
    let program = module(&[("ducktape.describe", b"named by nothing")]);
    let mut framed = format!("program {}\0", program.len()).into_bytes();
    framed.extend_from_slice(&program);
    let id = abi::BlobId::Sha256(sha2::Sha256::digest(&framed).into());
    let kept = crate::backend::blobs::kept_path(&id);
    let _ = std::fs::remove_file(&kept);
    let ask = wire::encode(&format!(
        "sha256:{}",
        noded_client::hex::hex_encode(id.digest())
    ));
    let size = |answer: Vec<u8>| {
        wire::decode::<Option<methods::Manifested>>(&answer)
            .unwrap()
            .map(|blob| blob.size)
    };
    let held = fake_node(vec![(
        noded_client::wire::route::BLOB_GET,
        Mode::Answer(abi::encode(&Some(framed.clone()))),
    )]);
    let answer = blob_manifest(held.node.clone(), ask.clone()).await.unwrap();
    assert_eq!(size(answer), Some(program.len() as u64));
    assert!(kept.exists(), "a blob no program runs is kept too");
    assert_eq!(held.accepted.load(SeqCst), 1);
    let empty = fake_node(Vec::new());
    let answer = blob_manifest(empty.node.clone(), ask).await;
    let _ = std::fs::remove_file(&kept);
    assert_eq!(
        answer.map(size),
        Ok(Some(program.len() as u64)),
        "answered off the disk"
    );
    assert_eq!(empty.accepted.load(SeqCst), 0);
}

#[tokio::test]
async fn blob_get_refuses_a_signed_hex_spelling() {
    let held = fake_node(vec![(
        noded_client::wire::route::BLOB_GET,
        Mode::Answer(abi::encode(&Some(b"sha256\0body".to_vec()))),
    )]);
    let ask = wire::encode(&format!("sha256:{}", "+f".repeat(32)));
    let refusal = blob_get(held.node.clone(), ask).await.unwrap_err();
    assert_eq!(refusal.code, refusal::MALFORMED_REQUEST);
    assert_eq!(held.accepted.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn invite_refuses_a_ttl_it_cannot_mint_before_asking_the_node() {
    let held = fake_node(Vec::new());
    let mint = |ttl_days| wire::encode(&methods::CreateInvite { ttl_days });
    for ask in [Vec::new(), mint(0), b"7".to_vec()] {
        assert_eq!(
            invite(held.node.clone(), ask).await.unwrap_err().code,
            refusal::MALFORMED_REQUEST
        );
    }
    assert_eq!(held.accepted.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn an_old_manifest_naming_targets_still_loads() {
    let text = "ducktape.view.manifest\nOld\nFrom before.\nop,program,\n480\n0123abcd\nchat,identity,\n\nteal\n";
    let view = module(&[("ducktape.view.manifest", text.as_bytes())]);
    assert_eq!(
        crate::runtime::manifest_of(&view),
        crate::runtime::Listing {
            name: "Old".into(),
            icon: String::new(),
            tint: view_wire::manifest::Tint::Teal,
            group: None,
            order: None,
            doorless: false,
            places: Vec::new(),
            description: "From before.".into(),
            min_width: 480,
            width: None,
            height: None,
            capabilities: vec![methods::Capability::Op, methods::Capability::Program],
            shortcuts: Vec::new(),
            wire: "0123abcd".into(),
        }
    );
}

#[test]
fn a_manifest_names_the_group_the_app_lists_it_in() {
    let text = "ducktape.view.manifest\nNodes\n\nchain,\n480\n20\n\nicons/server.svg\nblue\n\n\n13\nMonitor";
    let view = module(&[("ducktape.view.manifest", text.as_bytes())]);
    let listing = crate::runtime::manifest_of(&view);
    assert_eq!(listing.group.as_deref(), Some("Monitor"));
    let ungrouped = text.strip_suffix("\nMonitor").unwrap();
    let view = module(&[("ducktape.view.manifest", ungrouped.as_bytes())]);
    assert_eq!(crate::runtime::manifest_of(&view).group, None);
}

#[tokio::test]
async fn slow_blocks_read_the_existing_json_endpoint_and_preserve_observation_metadata() {
    let block = noded_client::wire::health::Slow {
        height: 9,
        total_ms: 150,
        behind_ms: 10,
        commands: 2,
        commands_ms: 20,
        executing_ms: 30,
        committing_ms: 40,
        verifying_ms: 5,
        publishing_ms: 6,
        recording_ms: 7,
        proposer_ms: 3,
        history_ms: 4,
        receipting_ms: 8,
        seating_ms: 9,
        snapshot_ms: 10,
        slowest: Some(noded_client::wire::health::Slowest {
            ms: 25,
            program: "chat".into(),
            position: 2,
            tx: "abcdef".into(),
        }),
        commit_step: Some(noded_client::wire::health::Step {
            step: "merkleize".into(),
            program: Some("chat".into()),
            ms: 35,
        }),
        ..Default::default()
    };
    let expected: methods::SlowBlock =
        serde_json::from_value(serde_json::to_value(&block).unwrap()).unwrap();
    let mut health = noded_client::wire::health::Health {
        now_ms: 2000,
        block_time_ms: 100,
        slow: vec![block],
        ..Default::default()
    };
    health.build.started_ms = 1000;
    health.build.started_at = 3;
    health.tip.height = 12;
    health.remembered.from = Some(4);
    let body = serde_json::to_vec(&health).unwrap();
    let (node, server) = node_server(
        "GET /v1/health?since=4 HTTP/1.1",
        vec![
            ("200 OK", body),
            (
                "400 Bad Request",
                br#"{"error":"the node keeps no block at 4"}"#.to_vec(),
            ),
        ],
    );
    let ask = wire::encode(&methods::SlowBlocksAsk {
        since: 4,
        before: Some(10),
        limit: 1,
    });
    let answer = node::slow_blocks(node.clone(), ask.clone()).await.unwrap();
    let page: methods::SlowBlocksPage = wire::decode(&answer).unwrap();
    assert_eq!(page.blocks, [expected]);
    assert_eq!(page.observed_at_ms, 2000);
    assert_eq!(page.node_started_at_ms, 1000);
    assert_eq!(page.node_started_at_height, 3);
    assert_eq!(page.tip_height, 12);
    assert_eq!(page.block_time_ms, 100);
    assert_eq!(page.oldest_remembered, Some(4));
    assert_eq!(page.next_before, None);
    let refused = node::slow_blocks(node.clone(), ask).await.unwrap_err();
    assert!(refused.message.contains("the node keeps no block at 4"));
    assert_eq!(
        node::slow_blocks(node, vec![1]).await.unwrap_err().code,
        refusal::MALFORMED_REQUEST
    );
    assert_eq!(server.join().unwrap(), [Vec::<u8>::new(), Vec::new()]);
}
