use super::*;
use crate::backend::RecentEndpoint;
use borsh_json::SECTION;
use commonware_codec::{Copying, DecodeExt as _};
use commonware_cryptography::{Signer as _, Verifier as _, ed25519};
use ducktape_host::backend::programs::Seat;
use ducktape_host::session::KnownState;
use noded_client::wire::{
    FRAME_NAMESPACE, Frame, Head, Layer, Located, Preconfirm, Receipt, Submit, Submitted, Tip, Tx,
    TxFind, TxFound, route,
};
use std::io::{BufRead as _, Read as _, Write as _};
use std::sync::mpsc;

const TIP: Tip = Tip {
    height: 7,
    id: [3; 32],
};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|arg| (*arg).to_owned()).collect()
}

fn recent(url: &str, network: &str, founded: u64) -> RecentEndpoint {
    RecentEndpoint {
        url: url.into(),
        network: network.into(),
        founded,
        genesis: Some([founded as u8; 32]),
        ..Default::default()
    }
}

fn status(network: &str, time: u64) -> Status {
    Status {
        network: network.into(),
        time,
        block_time_ms: 1_000,
        epoch_length: 100,
        height: TIP.height,
        tip: TIP.id,
        root: abi::Root([0; 32]),
        epoch: 0,
        identity: Vec::new(),
        contract: noded_client::wire::NODE_CONTRACT,
        genesis: [0; 32],
        roles: crate::backend::test_roles(),
    }
}

fn receipt(outcome: abi::Outcome) -> Receipt {
    Receipt {
        program: "identity".into(),
        outcome,
        events: Vec::new(),
        nested: Vec::new(),
    }
}

fn located(height: u64, outcome: abi::Outcome) -> Option<Located> {
    Some(Located {
        height,
        position: 0,
        time: 0,
        tx: Tx {
            hash: [0; 32],
            signer: Vec::new(),
            anchor: TIP,
            target: "identity".into(),
            size: 0,
            payload: None,
            receipt: Some(receipt(outcome)),
        },
    })
}

type Answer = Box<dyn Fn(&str, &[u8]) -> (&'static str, Vec<u8>) + Send + Sync>;

fn names_tx_find() -> (&'static str, Vec<u8>) {
    let named = vec![noded_client::capabilities::TX_FIND.to_owned()];
    ("200 OK", abi::encode(&named))
}

fn found(located: Option<Located>) -> (&'static str, Vec<u8>) {
    let found = TxFound {
        located,
        covers: None,
    };
    ("200 OK", abi::encode(&found))
}

fn unserved(path: &str) -> ! {
    let _ = writeln!(std::io::stderr(), "the fake node serves no {path}");
    std::process::abort()
}

/// A node from before sessions, which has no such route.
fn fake_node(answer: Answer) -> (String, mpsc::Receiver<(String, Vec<u8>)>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (heard, requests) = mpsc::channel();
    let answer = Arc::new(answer);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let (heard, answer) = (heard.clone(), answer.clone());
            std::thread::spawn(move || {
                if asks_for_heads(&stream) {
                    return heads_socket(stream);
                }
                let mut reader = std::io::BufReader::new(&stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let target = line.split_whitespace().nth(1).unwrap_or_default();
                let path = target.split('?').next().unwrap_or_default().to_owned();
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header == "\r\n" {
                        break;
                    }
                    if let Some(value) = header.to_ascii_lowercase().strip_prefix("content-length:")
                    {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let (status, reply) = match path.as_str() {
                    route::SESSION => ("404 Not Found", Vec::new()),
                    _ => answer(&path, &body),
                };
                let _ = heard.send((path, body));
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    reply.len()
                )
                .unwrap();
                stream.write_all(&reply).unwrap();
            });
        }
    });
    (url, requests)
}

fn asks_for_heads(stream: &std::net::TcpStream) -> bool {
    let wanted = format!("GET {} ", route::HEADS);
    let mut peeked = [0; 64];
    loop {
        let read = stream.peek(&mut peeked).unwrap_or(0);
        let line_ends = peeked[..read].contains(&b'\n');
        let as_far_as_it_reads = line_ends || read == 0 || read == peeked.len();
        if as_far_as_it_reads {
            return peeked[..read].starts_with(wanted.as_bytes());
        }
    }
}

fn heads_socket(stream: std::net::TcpStream) {
    use tokio_tungstenite::tungstenite::{Message, accept};
    let Ok(mut socket) = accept(stream) else {
        return;
    };
    let tip = Head {
        height: TIP.height,
        id: TIP.id,
        time: 1,
    };
    let next = Head {
        height: TIP.height + 1,
        id: [8; 32],
        time: 2,
    };
    for head in [tip, next] {
        if socket.send(Message::Binary(abi::encode(&head))).is_err() {
            return;
        }
    }
    while socket.read().is_ok() {}
}

fn node_running(
    network: &'static str,
    time: u64,
    preconfirmed: abi::Outcome,
    carried: Option<Located>,
) -> (String, mpsc::Receiver<(String, Vec<u8>)>) {
    fake_node(Box::new(move |path, _| match path {
        route::STATUS => ("200 OK", abi::encode(&status(network, time))),
        route::SUBMIT => (
            "200 OK",
            abi::encode(&Submitted::Preconfirmed(receipt(preconfirmed.clone()))),
        ),
        route::CAPABILITIES => names_tx_find(),
        route::TX_FIND => found(carried.clone()),
        other => unserved(other),
    }))
}

fn bound_key(key: &ed25519::PrivateKey) {
    use commonware_codec::Encode as _;
    let node = status("test-network", 1);
    let keyring = ducktape_host::backend::keyring_of(node.network, node.time, node.genesis);
    let keyring = futures::executor::block_on(keyring).unwrap();
    let seed = zeroize::Zeroizing::new(key.encode().as_ref().try_into().unwrap());
    crate::backend::device_key::save(&keyring, keystore::Kind::Ed25519, seed).unwrap();
}

fn heard(requests: &mpsc::Receiver<(String, Vec<u8>)>, route: &str) -> Vec<Vec<u8>> {
    requests
        .try_iter()
        .filter(|(path, _)| path == route)
        .map(|(_, body)| body)
        .collect()
}

#[test]
fn three_arguments_are_the_network_the_program_and_the_calls_bytes() {
    let ask = Ask::parse(&args(&["duckpond", "identity", "0b15ff"])).unwrap();
    assert_eq!(
        ask,
        Ask {
            network: "duckpond".into(),
            program: "identity".into(),
            call: Call::Bytes(vec![0x0b, 0x15, 0xff]),
        }
    );
    let empty = Ask::parse(&args(&["duckpond", "identity", ""])).unwrap();
    assert_eq!(empty.call, Call::Bytes(Vec::new()));
}

#[test]
fn any_other_count_is_the_usage_before_anything_starts() {
    for wrong in [
        args(&[]),
        args(&["duckpond", "identity"]),
        args(&["duckpond", "identity", "00", "extra"]),
    ] {
        assert_eq!(Ask::parse(&wrong), Err(Wrong::Count));
        let code = cli(&wrong, || panic!("nothing starts for wrong arguments"));
        assert_eq!(code, 2);
    }
}

#[test]
fn an_op_that_is_no_json_hex_or_base64_is_refused_before_anything_starts() {
    for (bad, unread) in [("zz", true), ("!!", true), ("{\"open\"", false)] {
        let wrong = args(&["duckpond", "identity", bad]);
        let parsed = Ask::parse(&wrong);
        match unread {
            true => assert_eq!(parsed, Err(Wrong::Unread), "{bad}"),
            false => assert!(matches!(parsed, Err(Wrong::Json(_))), "{bad}"),
        }
        let code = cli(&wrong, || panic!("nothing starts for wrong arguments"));
        assert_eq!(code, 2);
    }
}

#[test]
fn an_op_reads_as_json_hex_or_base64() {
    let read = |given: &str| Call::read(given).unwrap();
    assert_eq!(
        read(r#"{"set_name": {"account": 12, "name": "chat"}}"#),
        Call::Json(serde_json::json!({"set_name": {"account": 12, "name": "chat"}}))
    );
    assert_eq!(read(r#""pause""#), Call::Json(serde_json::json!("pause")));
    let bytes = Call::Bytes(vec![0x0b, 0x15, 0xff]);
    for given in ["0b15ff", "0B15FF", "0x0b15ff", " 0b15ff\n", "CxX/", "CxX_"] {
        assert_eq!(read(given), bytes, "{given}");
    }
    assert_eq!(read("Cw=="), Call::Bytes(vec![0x0b]));
    assert_eq!(read("Cw"), Call::Bytes(vec![0x0b]));
    assert_eq!(read(""), Call::Bytes(Vec::new()));
}

#[test]
fn hex_digits_of_even_length_read_as_hex_though_they_read_as_base64_too() {
    assert_eq!(Call::read("abcd").unwrap(), Call::Bytes(vec![0xab, 0xcd]));
    assert_eq!(Call::read("abc").unwrap(), Call::Bytes(vec![0x69, 0xb7]));
}

#[test]
fn the_bound_networks_are_one_per_chain_at_the_node_last_used_for_it() {
    let list = vec![
        recent("http://new", "duckpond", 30),
        recent("http://other", "testkit", 5),
        recent("http://older", "duckpond", 30),
        recent("http://old", "duckpond", 10),
    ];
    assert_eq!(
        bound(&KnownState::reached(list).networks),
        [
            Bound {
                network: "duckpond".into(),
                founded: 30,
                url: "http://new".into(),
            },
            Bound {
                network: "testkit".into(),
                founded: 5,
                url: "http://other".into(),
            },
            Bound {
                network: "duckpond".into(),
                founded: 10,
                url: "http://old".into(),
            },
        ]
    );
}

#[test]
fn a_bare_name_reaches_its_latest_node_and_a_full_name_its_own_chain() {
    let chains = bound(
        &KnownState::reached(vec![
            recent("http://new", "duckpond", 30),
            recent("http://old", "duckpond", 10),
        ])
        .networks,
    );
    assert_eq!(
        target(&chains, "duckpond"),
        Some(Target {
            network: "duckpond".into(),
            founded: None,
            url: "http://new".into(),
        })
    );
    assert_eq!(
        target(&chains, "duckpond+10"),
        Some(Target {
            network: "duckpond".into(),
            founded: Some(10),
            url: "http://old".into(),
        })
    );
    assert_eq!(target(&chains, "duckpond+11"), None);
    assert_eq!(target(&chains, "testkit"), None);
}

#[test]
fn an_unknown_network_is_refused_with_the_bound_ones_listed() {
    crate::backend::note_endpoint(recent("http://127.0.0.1:1", "duckpond", 30), None);
    crate::backend::note_endpoint(recent("http://127.0.0.1:2", "testkit", 5), None);
    let ask = Ask::parse(&args(&["elsewhere", "identity", "00"])).unwrap();
    let failure = send(&ask).unwrap_err();
    assert!(matches!(&failure, Failure::Unbound(asked) if asked == "elsewhere"));
    assert_eq!(failure.exit_code(), 2);
    assert!(failure.names_the_bound());
    let listed = BoundList(bound(&crate::backend::networks())).to_string();
    for chain in [
        "testkit+5  http://127.0.0.1:2",
        "duckpond+30  http://127.0.0.1:1",
    ] {
        assert!(listed.lines().any(|line| line.trim() == chain), "{listed}");
    }
}

#[test]
fn a_node_that_does_not_answer_is_named_with_the_bound_ones() {
    crate::backend::note_endpoint(recent("http://127.0.0.1:1", "duckpond", 30), None);
    let ask = Ask::parse(&args(&["duckpond", "identity", "00"])).unwrap();
    let failure = send(&ask).unwrap_err();
    assert!(
        matches!(&failure, Failure::Unreached { url, .. } if url == "http://127.0.0.1:1"),
        "{failure:?}"
    );
    assert!(failure.names_the_bound());
}

#[test]
fn a_bare_name_whose_node_runs_a_chain_this_device_has_no_key_for_mints_none() {
    let remotes = &crate::backend::dirs().remotes;
    let disk = &noded_client::fs::Native;
    let bound = noded_client::keyring::bind(disk, remotes, "test-network", 1, &[1; 32]);
    futures::executor::block_on(bound).unwrap();
    let (url, _) = node_running(
        "test-network",
        2,
        abi::Outcome::Applied { output: Vec::new() },
        None,
    );
    crate::backend::note_endpoint(recent(&url, "test-network", 1), None);
    let ask = Ask::parse(&args(&["test-network", "identity", "00"])).unwrap();
    let failure = send(&ask).unwrap_err();
    assert!(
        matches!(&failure, Failure::NoKey { chain, .. } if chain == "test-network+2"),
        "{failure:?}"
    );
    assert!(failure.names_the_bound());
    assert!(!remotes.join("test-network+2").join("device.key").exists());
}

#[test]
fn a_full_name_whose_node_now_runs_another_chain_is_refused() {
    let (url, requests) = node_running(
        "test-network",
        2,
        abi::Outcome::Applied { output: Vec::new() },
        None,
    );
    crate::backend::note_endpoint(recent(&url, "test-network", 1), None);
    let ask = Ask::parse(&args(&["test-network+1", "identity", "00"])).unwrap();
    let failure = send(&ask).unwrap_err();
    assert!(
        matches!(&failure, Failure::Elsewhere { runs, .. } if runs == "test-network+2"),
        "{failure:?}"
    );
    assert!(heard(&requests, route::SUBMIT).is_empty());
}

#[test]
fn a_send_signs_one_frame_with_the_bound_key_and_reads_its_block() {
    let key = ed25519::PrivateKey::from_seed(41);
    bound_key(&key);
    let output = vec![4, 2];
    let (url, requests) = node_running(
        "test-network",
        1,
        abi::Outcome::Applied {
            output: output.clone(),
        },
        located(
            9,
            abi::Outcome::Applied {
                output: output.clone(),
            },
        ),
    );
    crate::backend::note_endpoint(recent(&url, "test-network", 1), None);
    let call = vec![0x0b, 0x15, 0, 0, 0, 0, 0, 0, 0];
    let ask = Ask {
        network: "test-network".into(),
        program: "identity".into(),
        call: Call::Bytes(call.clone()),
    };
    let sent = send(&ask).unwrap();
    let submits = heard(&requests, route::SUBMIT);
    let [submit] = submits.as_slice() else {
        panic!("one frame is sent, not {}", submits.len());
    };
    let submit: Submit = abi::decode(submit).unwrap();
    assert_eq!(submit.preconfirm, Preconfirm::On);
    let frame: Frame = abi::decode(&submit.frame).unwrap();
    assert_eq!(frame.body.signer, key.public_key().as_ref());
    assert_eq!(frame.body.network, b"test-network");
    assert_eq!(frame.body.anchor, TIP);
    assert_eq!(frame.body.target, "identity");
    assert_eq!(frame.body.payload, call);
    let proof = ed25519::Signature::decode(Copying(frame.proof.as_slice())).unwrap();
    assert!(
        key.public_key()
            .verify(FRAME_NAMESPACE, &frame.body.preimage(), &proof)
    );
    let asked: Vec<TxFind> = heard(&requests, route::TX_FIND)
        .iter()
        .map(|body| abi::decode(body).unwrap())
        .collect();
    assert!(asked.iter().all(|ask| ask.hash == frame.body.id()));
    assert_eq!(
        sent,
        Sent {
            frame: frame.body.id(),
            height: Some(9),
            outcome: abi::Outcome::Applied { output },
        }
    );
    assert_eq!(sent.exit_code(), 0);
}

#[test]
fn a_write_the_program_refuses_is_its_refusal_once_a_block_carries_it() {
    let key = ed25519::PrivateKey::from_seed(42);
    bound_key(&key);
    let refusal = abi::Refusal::new("unauthorized", "this key manages no such account");
    let rejected = abi::Outcome::Rejected(refusal.clone());
    let (url, requests) = node_running("test-network", 1, rejected.clone(), located(9, rejected));
    crate::backend::note_endpoint(recent(&url, "test-network", 1), None);
    let ask = Ask::parse(&args(&["test-network", "identity", "00"])).unwrap();
    let sent = send(&ask).unwrap();
    assert_eq!(sent.height, Some(9));
    assert_eq!(sent.outcome, abi::Outcome::Rejected(refusal));
    assert_eq!(sent.exit_code(), 1);
    assert!(
        !heard(&requests, route::TX_FIND).is_empty(),
        "the block is read, not the prediction"
    );
}

fn applied() -> abi::Outcome {
    abi::Outcome::Applied { output: Vec::new() }
}

fn leb128(mut value: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let low = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            bytes.push(low);
            return bytes;
        }
        bytes.push(low | 0x80);
    }
}

pub(crate) fn identity_code() -> Vec<u8> {
    let schema = abi::encode(&::program::schema::interface::<identity_program::Identity>());
    let name = SECTION.as_bytes();
    let mut section = leb128(name.len());
    section.extend_from_slice(name);
    section.extend_from_slice(&schema);
    let mut module = b"\0asm\x01\0\0\0".to_vec();
    module.push(0);
    module.extend(leb128(section.len()));
    module.extend(section);
    module
}

fn node_running_identity(
    code: Vec<u8>,
    carried: abi::Outcome,
) -> (String, mpsc::Receiver<(String, Vec<u8>)>) {
    use sha2::Digest as _;
    let mut framed = format!("program {}\0", code.len()).into_bytes();
    framed.extend_from_slice(&code);
    let id = abi::BlobId::Sha256(sha2::Sha256::digest(&framed).into());
    fake_node(Box::new(move |path, _| match path {
        route::STATUS => ("200 OK", abi::encode(&status("test-network", 1))),
        route::QUERY => {
            let roster = ::programs::Reply::Roster {
                height: 1,
                programs: vec![::programs::Entry {
                    program: "identity".into(),
                    code: id,
                    params: Vec::new(),
                }],
                views: Vec::new(),
            };
            ("200 OK", abi::encode(&abi::encode(&roster)))
        }
        route::BLOB_GET => ("200 OK", abi::encode(&Some(framed.clone()))),
        route::SUBMIT => (
            "200 OK",
            abi::encode(&Submitted::Preconfirmed(receipt(applied()))),
        ),
        route::CAPABILITIES => names_tx_find(),
        route::TX_FIND => found(located(9, carried.clone())),
        other => unserved(other),
    }))
}

#[test]
fn a_json_op_is_encoded_through_the_programs_own_schema_and_sent_as_its_bytes() {
    let key = ed25519::PrivateKey::from_seed(43);
    bound_key(&key);
    let (url, requests) = node_running_identity(identity_code(), applied());
    crate::backend::note_endpoint(recent(&url, "test-network", 1), None);
    let op = r#"{"set_name": {"account": 12, "name": "chat"}}"#;
    let ask = Ask::parse(&args(&["test-network", "identity", op])).unwrap();
    let sent = send(&ask).unwrap();
    assert_eq!(sent.height, Some(9));
    let submits = heard(&requests, route::SUBMIT);
    let [submit] = submits.as_slice() else {
        panic!("one frame is sent, not {}", submits.len());
    };
    let submit: Submit = abi::decode(submit).unwrap();
    let frame: Frame = abi::decode(&submit.frame).unwrap();
    assert_eq!(frame.body.target, "identity");
    let encoded = abi::encode(&identity::Op::SetName {
        account: 12,
        name: "chat".into(),
    });
    assert!(
        frame.body.payload == encoded,
        "the frame carries identity's own bytes for the op"
    );
}

#[test]
fn a_json_op_for_a_program_the_network_does_not_run_sends_nothing() {
    let key = ed25519::PrivateKey::from_seed(44);
    bound_key(&key);
    let (url, requests) = node_running_identity(identity_code(), applied());
    crate::backend::note_endpoint(recent(&url, "test-network", 1), None);
    let ask = Ask::parse(&args(&["test-network", "chat", r#"{"post": {}}"#])).unwrap();
    let failure = send(&ask).unwrap_err();
    assert!(
        matches!(&failure, Failure::Unconverted(Unconverted::Unlisted(program)) if program == "chat"),
        "{failure:?}"
    );
    assert!(heard(&requests, route::SUBMIT).is_empty());
}

#[test]
fn a_seat_answers_what_a_block_holds_and_never_what_its_node_predicts() {
    let refusal = abi::Refusal::new("unauthorized", "this key manages no such account");
    let carried = abi::Outcome::Rejected(refusal.clone());
    let (url, requests) = node_running_identity(identity_code(), carried);
    let client = crate::backend::rpc_client(url);
    let key = Arc::new(ed25519::PrivateKey::from_seed(45));
    let seat = Seat::founder(client, "test-network", key);
    let host = seat.node().host;
    let runtime = rt::task::handle();
    let name = serde_json::json!({"set_name": {"account": 12, "name": "chat"}});
    let sent = runtime.block_on(host.send("identity", name));
    let refused = noded_client::programs::Unanswered::Refused(refusal);
    assert_eq!(sent, Err(refused), "the node predicted it applies");
    let of_key = serde_json::json!({"of_key": {"key": "07".repeat(32)}});
    let _ = runtime.block_on(host.ask("identity", of_key));
    let read_at = |body: &Vec<u8>| {
        let query: noded_client::wire::Query = abi::decode(body).unwrap();
        let noded_client::wire::Ask::Signed(signed) = &query.ask else {
            panic!("a seat signs what it asks");
        };
        let frame: Frame = abi::decode(signed).unwrap();
        (frame.body.target == "identity").then_some(query.layer)
    };
    let asked = heard(&requests, route::QUERY);
    let layers: Vec<Layer> = asked.iter().filter_map(read_at).collect();
    assert_eq!(layers, [Layer::Confirmed]);
}

#[test]
fn code_with_no_schema_says_to_send_bytes() {
    let failure = convert::interface_of("identity", b"\0asm\x01\0\0\0").unwrap_err();
    let failure = Failure::Unconverted(failure);
    assert!(failure.to_string().contains("hex or base64"), "{failure}");
}
