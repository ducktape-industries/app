use super::*;
use crate::runtime::kernel::tests::{Mode, fake_node, read_request, respond};
use commonware_cryptography::Signer as _;

fn tip(height: u64) -> noded::Tip {
    noded::Tip {
        height,
        id: [height as u8; 32],
    }
}

fn network(name: &str) -> backend::NetworkSeat {
    let network = format!("outbox-{name}");
    backend::KeySeats::default().of(&network, &network)
}

async fn seated(seat: &backend::NetworkSeat) -> Vec<u8> {
    let key = commonware_cryptography::ed25519::PrivateKey::from_seed(41);
    let public = noded_client::Signer::public_key(&key);
    seat.seat_key(std::sync::Arc::new(key)).await;
    public
}

fn call(body: &[u8]) -> methods::Call {
    methods::Call {
        target: "chat".into(),
        body: body.to_vec(),
    }
}

fn write(
    seat: &backend::NetworkSeat,
    program: &'static str,
    body: &[u8],
) -> (Write, oneshot::Receiver<Answer>) {
    let signer = seat.seated_signer().expect("a key is seated");
    let (answer, answered) = oneshot::channel();
    let write = Write {
        program,
        key: signer.public_key(),
        call: call(body),
        landing: Landing::new(seat.network().as_bytes(), "chat", body.to_vec()),
        signer,
        answer: Some(answer),
        bulk: false,
    };
    (write, answered)
}

async fn pass(outbox: &mut Outbox, client: &RpcClient, height: u64) {
    outbox.pass(client, tip(height)).await;
}

/// How a fake chain's node answers a frame sent to it.
#[derive(Clone)]
enum Answering {
    /// It pools the frame.
    Pools,
    /// The answer goes missing on the way back.
    Loses,
    /// It refuses the frame outright.
    Refuses(abi::Refusal),
}

/// A node on a local socket that keeps every frame sent to it and finds each one a test carried.
#[derive(Clone)]
struct Chain {
    answering: Answering,
    sent: std::sync::Arc<std::sync::Mutex<Vec<noded::Frame>>>,
    carried: Carried,
}

/// The frame ids a test carried, each with its outcome.
type Carried = std::sync::Arc<std::sync::Mutex<Vec<([u8; 32], abi::Outcome)>>>;

impl Chain {
    fn sent(&self) -> Vec<noded::Frame> {
        self.sent.lock().unwrap().clone()
    }

    fn carry(&self, frame: &noded::Frame, outcome: abi::Outcome) {
        self.carried
            .lock()
            .unwrap()
            .push((frame.body.id(), outcome));
    }

    fn answer(&self, route: &str, body: &[u8]) -> (&'static str, Vec<u8>) {
        match route {
            noded::route::TX => {
                let ask: noded::TxAsk = abi::decode(body).unwrap();
                let noded::TxRef::Hash(id) = ask.tx else {
                    panic!("looked up by hash")
                };
                let carried = self.carried.lock().unwrap().clone();
                let found = carried
                    .into_iter()
                    .find(|(carried, _)| *carried == id)
                    .map(|(_, outcome)| located(id, outcome));
                ("200 OK", abi::encode(&found))
            }
            noded::route::SUBMIT => {
                let submit: noded::Submit = abi::decode(body).unwrap();
                let frame = abi::decode(&submit.frame).unwrap();
                self.sent.lock().unwrap().push(frame);
                match &self.answering {
                    Answering::Pools => {
                        let pooled = noded::Submitted::Preconfirmed(receipt(applied(Vec::new())));
                        ("200 OK", abi::encode(&pooled))
                    }
                    Answering::Loses => ("502 Bad Gateway", b"upstream went away".to_vec()),
                    Answering::Refuses(refusal) => ("400 Bad Request", abi::encode(refusal)),
                }
            }
            other => panic!("{other}"),
        }
    }
}

fn chain(answering: Answering) -> (RpcClient, Chain) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = RpcClient::new(format!("http://{}", listener.local_addr().unwrap()));
    let chain = Chain {
        answering,
        sent: Default::default(),
        carried: Default::default(),
    };
    let served = chain.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (line, body) = read_request(&mut stream);
            let route = line.split(' ').nth(1).unwrap().to_owned();
            let (status, answer) = served.answer(&route, &body);
            respond(&mut stream, status, &answer);
        }
    });
    (client, chain)
}

fn applied(output: Vec<u8>) -> abi::Outcome {
    abi::Outcome::Applied { output }
}

fn receipt(outcome: abi::Outcome) -> noded::Receipt {
    noded::Receipt {
        program: "chat".into(),
        outcome,
        events: Vec::new(),
        nested: Vec::new(),
    }
}

fn located(id: [u8; 32], outcome: abi::Outcome) -> noded::Located {
    noded::Located {
        height: 8,
        position: 0,
        time: 0,
        tx: noded::Tx {
            hash: id,
            signer: Vec::new(),
            anchor: tip(7),
            target: "chat".into(),
            size: 0,
            payload: None,
            receipt: Some(receipt(outcome)),
        },
    }
}

fn submitted(answer: Answer) -> methods::Submitted {
    methods::decode(&answer.expect("a carried write answers")).unwrap()
}

#[tokio::test]
async fn a_write_is_signed_on_the_head_heard_and_answers_once_a_block_carries_it() {
    let network = network("carried");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (write, mut answered) = write(&network, "chat", &[1]);
    outbox.writes.push(write);
    pass(&mut outbox, &client, 7).await;
    let sent = chain.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].body.anchor, tip(7), "anchored on the head heard");
    assert!(
        answered.try_recv().is_err(),
        "a pooled frame is no answer yet"
    );
    chain.carry(&sent[0], applied(vec![5]));
    pass(&mut outbox, &client, 8).await;
    assert_eq!(
        submitted(answered.await.unwrap()),
        methods::Submitted::Applied {
            frame: sent[0].body.id(),
            until: 7 + 256,
            output: vec![5],
        }
    );
    assert!(outbox.writes.is_empty());
    assert_eq!(chain.sent().len(), 1, "sent once");
}

#[tokio::test]
async fn a_send_whose_answer_was_lost_sends_the_same_frame_on_the_next_head() {
    let network = network("lost");
    seated(&network).await;
    let (client, chain) = chain(Answering::Loses);
    let mut outbox = Outbox::default();
    let (write, _answered) = write(&network, "chat", &[1]);
    outbox.writes.push(write);
    pass(&mut outbox, &client, 7).await;
    pass(&mut outbox, &client, 7).await;
    assert_eq!(chain.sent().len(), 1, "nothing more on the same head");
    pass(&mut outbox, &client, 8).await;
    let sent = chain.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1], "the same frame: it can land once");
    assert_eq!(outbox.writes.len(), 1, "held until a block carries it");
}

#[tokio::test]
async fn a_frame_no_block_carried_by_its_window_is_signed_anew_on_the_head_heard() {
    let network = network("lapsed");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (write, _answered) = write(&network, "chat", &[1]);
    outbox.writes.push(write);
    pass(&mut outbox, &client, 7).await;
    pass(&mut outbox, &client, 7 + 256).await;
    pass(&mut outbox, &client, 7 + 257).await;
    let sent = chain.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], sent[1], "sent again inside its window");
    assert_eq!(sent[2].body.anchor, tip(7 + 257), "signed anew past it");
    assert_ne!(sent[2].body.id(), sent[0].body.id());
}

#[tokio::test]
async fn the_program_refusing_a_carried_write_is_its_answer() {
    let network = network("rejected");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (write, answered) = write(&network, "chat", &[1]);
    outbox.writes.push(write);
    pass(&mut outbox, &client, 7).await;
    let refusal = abi::Refusal::new(abi::reason::ALREADY_EXISTS, "that name is taken");
    chain.carry(&chain.sent()[0], abi::Outcome::Rejected(refusal));
    pass(&mut outbox, &client, 8).await;
    match submitted(answered.await.unwrap()) {
        methods::Submitted::Refused { refusal, until, .. } => {
            assert_eq!(until, 7 + 256);
            assert_eq!(
                (refusal.code.as_str(), refusal.message.as_str()),
                (abi::reason::ALREADY_EXISTS, "that name is taken")
            );
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_node_refusing_a_frame_ends_the_write_unless_it_names_the_anchor_or_a_duplicate() {
    let network = network("refused");
    seated(&network).await;
    for kept in [abi::reason::ANCHOR, abi::reason::DUPLICATE] {
        let refusal = abi::Refusal::new(kept, "said by the node");
        let (client, _chain) = chain(Answering::Refuses(refusal));
        let mut outbox = Outbox::default();
        outbox.writes.push(write(&network, "chat", &[1]).0);
        pass(&mut outbox, &client, 7).await;
        assert_eq!(
            outbox.writes.len(),
            1,
            "{kept} is looked up on the next head"
        );
    }
    let refusal = abi::Refusal::new(abi::reason::UNAUTHORIZED, "the signature does not verify");
    let (client, _chain) = chain(Answering::Refuses(refusal));
    let mut outbox = Outbox::default();
    let (write, answered) = write(&network, "chat", &[1]);
    outbox.writes.push(write);
    pass(&mut outbox, &client, 7).await;
    let refused = answered.await.unwrap().unwrap_err();
    assert_eq!(refused.code, abi::reason::UNAUTHORIZED);
    assert!(outbox.writes.is_empty());
}

#[tokio::test]
async fn writes_go_out_in_the_order_they_were_held_and_two_alike_are_two_frames() {
    let network = network("order");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    for body in [[1], [2], [2]] {
        outbox.writes.push(write(&network, "chat", &body).0);
    }
    pass(&mut outbox, &client, 7).await;
    let sent = chain.sent();
    let bodies: Vec<Vec<u8>> = sent
        .iter()
        .map(|frame| frame.body.payload.clone())
        .collect();
    assert_eq!(bodies, [vec![1], vec![2], vec![2]]);
    assert_ne!(sent[1].body.id(), sent[2].body.id(), "each its own salt");
}

#[tokio::test]
async fn the_heads_feed_ending_ends_every_held_write_with_its_refusal() {
    let network = network("unfollowed");
    seated(&network).await;
    let mut outbox = Outbox::default();
    let (first, first_answered) = write(&network, "chat", &[1]);
    let (second, second_answered) = write(&network, "chat", &[2]);
    outbox.writes.push(first);
    outbox.writes.push(second);
    let ended = wire::Error::new(refusal::RPC_CLIENT, "the node refused its heads");
    outbox.heard(Err(ended)).await;
    assert!(outbox.writes.is_empty());
    for answered in [first_answered, second_answered] {
        let answer = answered.await.unwrap().unwrap_err();
        assert_eq!(answer.code, refusal::RPC_CLIENT);
    }
}

#[tokio::test]
async fn a_redirected_send_goes_nowhere_else_and_waits_for_the_next_head() {
    let network = network("redirect");
    seated(&network).await;
    let elsewhere = fake_node(vec![(noded::route::SUBMIT, Mode::Answer(Vec::new()))]);
    let to = format!(
        "{}{}",
        elsewhere.node.client.endpoint(),
        noded::route::SUBMIT
    );
    let node = fake_node(vec![(noded::route::SUBMIT, Mode::Redirect(to))]);
    let mut outbox = Outbox::default();
    outbox.writes.push(write(&network, "chat", &[1]).0);
    pass(&mut outbox, &node.node.client, 7).await;
    let reached = elsewhere.accepted.load(std::sync::atomic::Ordering::SeqCst);
    assert_eq!(reached, 0);
    assert_eq!(outbox.writes.len(), 1);
}

#[tokio::test]
async fn a_write_with_no_key_open_is_refused_locked() {
    let (client, chain) = chain(Answering::Pools);
    let node = Node {
        client,
        network: "outbox-locked".into(),
        seat: Some(network("locked")),
        on: crate::runtime::roster::On::none(),
    };
    let queue = WriteQueue::default();
    let refused = hold(queue.asks(), node, "chat", call(&[1]))
        .await
        .unwrap_err();
    assert_eq!(refused.code, refusal::SESSION_LOCKED);
    assert!(chain.sent().is_empty());
}

#[tokio::test]
async fn a_key_locked_before_its_write_is_signed_ends_it_locked() {
    let network = network("relocked");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (write, answered) = write(&network, "chat", &[1]);
    outbox.writes.push(write);
    network.seats().lock_signer();
    pass(&mut outbox, &client, 7).await;
    assert_eq!(
        answered.await.unwrap().unwrap_err().code,
        refusal::SESSION_LOCKED
    );
    assert!(chain.sent().is_empty());
}

fn hearing(outbox: &mut Outbox, key: Option<Vec<u8>>) -> (methods::Held, Vec<u64>) {
    let (tell, _told) = mpsc::unbounded_channel();
    let (now, mut first) = oneshot::channel();
    let hearer = Hearer {
        program: "chat",
        key,
        tell,
    };
    outbox.hear(hearer, now);
    first.try_recv().unwrap()
}

#[tokio::test]
async fn a_view_hears_its_programs_held_writes_and_the_ends_its_asker_was_gone_for() {
    let network = network("heard");
    let key = seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (gone, answered) = write(&network, "chat", &[1]);
    drop(answered);
    outbox.writes.push(gone);
    outbox.writes.push(write(&network, "pages", &[2]).0);
    pass(&mut outbox, &client, 7).await;
    chain.carry(&chain.sent()[0], applied(Vec::new()));
    pass(&mut outbox, &client, 8).await;
    outbox.writes.push(write(&network, "chat", &[3]).0);
    let (first, numbers) = hearing(&mut outbox, Some(key));
    let methods::Held::Now { holding, ended } = first else {
        panic!("the first item is Now")
    };
    assert_eq!(holding, [call(&[3])], "its own program's, in order");
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].call, call(&[1]));
    let (first, _) = hearing(&mut outbox, Some(vec![9; 32]));
    let nothing = methods::Held::Now {
        holding: Vec::new(),
        ended: Vec::new(),
    };
    assert_eq!(first, nothing, "another key's view hears none of them");
    outbox.take(Ask::Heard(numbers));
    assert!(outbox.ended.is_empty(), "heard once, kept no more");
}

#[tokio::test]
async fn an_end_its_asker_took_is_told_to_hearers_and_not_kept() {
    let network = network("told");
    let key = seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (tell, mut told) = mpsc::unbounded_channel();
    let (now, _first) = oneshot::channel();
    let hearer = Hearer {
        program: "chat",
        key: Some(key),
        tell,
    };
    outbox.hear(hearer, now);
    let (write, answered) = write(&network, "chat", &[1]);
    outbox.writes.push(write);
    pass(&mut outbox, &client, 7).await;
    chain.carry(&chain.sent()[0], applied(Vec::new()));
    pass(&mut outbox, &client, 8).await;
    assert!(answered.await.unwrap().is_ok());
    let (_, end) = told.try_recv().unwrap();
    assert_eq!(end.call, call(&[1]));
    assert!(outbox.ended.is_empty());
}

#[tokio::test]
async fn a_networks_outbox_ends_with_its_network_and_lets_its_writes_go() {
    let network = network("dropped");
    seated(&network).await;
    let queue = WriteQueue::default();
    let (write, answered) = write(&network, "chat", &[1]);
    let client = RpcClient::new("http://127.0.0.1:1".to_owned());
    let held = queue.asks().0.send(Ask::Hold(client, Box::new(write)));
    assert!(held.is_ok());
    drop(queue);
    assert!(
        !matches!(answered.await, Ok(Ok(_))),
        "its write let go with the network"
    );
}

#[test]
fn a_bulk_receipt_names_the_step_it_was_refused_at_and_a_frame_refused_before_any_step_is_its_own()
{
    let refusal = wire::Error::new("refused", "no");
    let refused = methods::Submitted::Refused {
        frame: [1; 32],
        until: 9,
        refusal: refusal.clone(),
    };
    assert_eq!(
        bulked(refused.clone(), 3),
        Ok(methods::Bulked::Refused {
            frame: [1; 32],
            until: 9,
            step: 2,
            refusal: refusal.clone(),
        })
    );
    assert_eq!(bulked(refused, 0), Err(refusal));
    let applied = methods::Submitted::Applied {
        frame: [1; 32],
        until: 9,
        output: abi::encode(&vec![vec![7u8], Vec::new()]),
    };
    assert_eq!(
        bulked(applied, 2),
        Ok(methods::Bulked::Applied {
            frame: [1; 32],
            until: 9,
            outputs: vec![vec![7], Vec::new()],
        })
    );
}
