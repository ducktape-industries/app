use super::*;
use crate::runtime::kernel::tests::{FakeNode, Mode, fake_node, read_request, respond};
use commonware_cryptography::Signer as _;

mod checked;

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

fn here(program: &'static str) -> Asker {
    Asker {
        program,
        visiting: None,
    }
}

const THERE: abi::NetworkId = [3; 32];

fn there(program: &'static str) -> Asker {
    Asker {
        program,
        visiting: Some(THERE),
    }
}

fn write(
    seat: &backend::NetworkSeat,
    program: &'static str,
    body: &[u8],
) -> (Write, oneshot::Receiver<Answer>) {
    let signer = seat.seated_signer().expect("a key is seated");
    let (answer, answered) = oneshot::channel();
    let going = Going {
        landing: Landing::new(seat.network().as_bytes(), "chat", body.to_vec()),
        signer,
        packet: None,
    };
    let write = Write {
        answer: Some(answer),
        ..Write::new(By::View(here(program)), call(body), going)
    };
    (write, answered)
}

const LINK: LinkId = 3;

fn guest_write(
    home: &backend::NetworkSeat,
    client: &RpcClient,
) -> (Write, oneshot::Receiver<Answer>) {
    knows_its_crosspond(client);
    let (write, answered) = write(home, "chat", &[1]);
    let packet = Packet {
        home: home.clone(),
        link: LINK,
        sent: None,
    };
    let going = write.at_rest.expect("no step of it is under way");
    let going = Going {
        packet: Some(packet),
        ..going
    };
    let write = Write {
        by: By::View(there("chat")),
        at_rest: Some(going),
        ..write
    };
    (write, answered)
}

fn knows_its_crosspond(client: &RpcClient) {
    client.heard(tip(7));
    client.heard_roles(&abi::Roles::from_iter([(
        abi::role::CROSSPOND,
        "crosspond",
    )]));
}

async fn pass(outbox: &mut Outbox, client: &RpcClient, height: u64) {
    outbox.client = Some(client.clone());
    outbox.tip = Some(tip(height));
    every_step(outbox).await;
}

async fn every_step(outbox: &mut Outbox) {
    let mut steps = FuturesUnordered::new();
    loop {
        while let Some(step) = outbox.set_off() {
            steps.push(step);
        }
        outbox.keep_those_at_rest();
        match steps.next().await {
            Some(stepped) => outbox.stepped(stepped).await,
            None => return,
        }
    }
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

/// A node on a local socket that keeps every frame sent to it and finds the ones a test carried.
#[derive(Clone)]
struct Chain {
    answering: std::sync::Arc<std::sync::Mutex<Answering>>,
    lookup_waits: std::sync::Arc<std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>>,
    covers: noded::Covers,
    packet: std::sync::Arc<std::sync::Mutex<Option<crosspond_role::Status>>>,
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
            noded::route::TX_FIND => {
                let waits = self.lookup_waits.lock().unwrap().take();
                if let Some(waits) = waits {
                    let _ = waits.recv();
                }
                let ask: noded::TxFind = abi::decode(body).unwrap();
                let id = ask.hash;
                let carried = self.carried.lock().unwrap().clone();
                let found = carried
                    .into_iter()
                    .find(|(carried, _)| *carried == id)
                    .map(|(_, outcome)| located(id, outcome));
                let found = noded::TxFound {
                    located: found,
                    covers: Some(self.covers),
                };
                ("200 OK", abi::encode(&found))
            }
            noded::route::QUERY => {
                let query: noded::Query = abi::decode(body).unwrap();
                let noded::Ask::Signed(frame) = query.ask else {
                    panic!("asked signed")
                };
                let frame: noded::Frame = abi::decode(&frame).unwrap();
                let asked = crosspond_role::Query::Status { to: LINK, seq: 9 };
                assert_eq!(frame.body.payload, abi::encode(&asked));
                let status = self.packet.lock().unwrap().clone();
                let reply = abi::encode(&crosspond_role::Reply::Status(status));
                ("200 OK", abi::encode(&reply))
            }
            noded::route::SUBMIT => {
                let submit: noded::Submit = abi::decode(body).unwrap();
                let frame = abi::decode(&submit.frame).unwrap();
                self.sent.lock().unwrap().push(frame);
                match &*self.answering.lock().unwrap() {
                    Answering::Pools => {
                        let pooled = noded::Submitted::Preconfirmed(receipt(applied(Vec::new())));
                        ("200 OK", abi::encode(&pooled))
                    }
                    Answering::Loses => ("502 Bad Gateway", b"upstream went away".to_vec()),
                    Answering::Refuses(refusal) => ("400 Bad Request", abi::encode(refusal)),
                }
            }
            noded::route::CAPABILITIES => ("200 OK", abi::encode(&vec!["tx_find".to_owned()])),
            noded::route::SESSION => ("404 Not Found", Vec::new()),
            noded::route::STATUS | noded::route::HEADS => ("503 Service Unavailable", Vec::new()),
            other => panic!("{other}"),
        }
    }
}

fn chain(answering: Answering) -> (RpcClient, Chain) {
    let every_block = noded::Covers {
        from: 0,
        through: u64::MAX,
    };
    chain_covering(answering, every_block)
}

fn chain_covering(answering: Answering, covers: noded::Covers) -> (RpcClient, Chain) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let client = RpcClient::new(format!("http://{}", listener.local_addr().unwrap()));
    let chain = Chain {
        answering: std::sync::Arc::new(std::sync::Mutex::new(answering)),
        lookup_waits: Default::default(),
        covers,
        packet: Default::default(),
        sent: Default::default(),
        carried: Default::default(),
    };
    let served = chain.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let served = served.clone();
            std::thread::spawn(move || {
                let (line, body) = read_request(&mut stream);
                let route = line.split(' ').nth(1).unwrap().to_owned();
                let (status, answer) = served.answer(&route, &body);
                respond(&mut stream, status, &answer);
            });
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
    wire::decode(&answer.expect("a carried write answers")).unwrap()
}

#[tokio::test]
async fn a_write_is_signed_on_the_head_heard_and_answers_once_a_block_carries_it() {
    let network = network("carried");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (write, mut answered) = write(&network, "chat", &[1]);
    outbox.hold(write);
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
    outbox.hold(write);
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
    outbox.hold(write);
    pass(&mut outbox, &client, 7).await;
    pass(&mut outbox, &client, 7 + 256).await;
    pass(&mut outbox, &client, 7 + 257).await;
    let sent = chain.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], sent[1], "sent again inside its window");
    assert_eq!(sent[2].body.anchor, tip(7 + 257), "signed anew past it");
    assert_ne!(sent[2].body.id(), sent[0].body.id());
}

/// A write signed as its person was checked goes out as that frame. No later one has their key: what counts is refused
/// from the one that is seated.
#[tokio::test]
async fn a_frame_signed_before_it_was_held_is_the_one_sent_and_past_its_window_the_seated_key_signs()
 {
    let network = network("signed-already");
    let everyday = seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    client.heard(tip(7));
    let checked = commonware_cryptography::ed25519::PrivateKey::from_seed(42);
    let (mut write, _answered) = write(&network, "chat", &[1]);
    let going = write.at_rest.take().expect("no step of it is under way");
    let landing = going.landing.signed_by(&client, &checked).await;
    let landing = landing.expect("the node said its newest block");
    write.at_rest = Some(Going { landing, ..going });
    let mut outbox = Outbox::default();
    outbox.hold(write);
    pass(&mut outbox, &client, 8).await;
    pass(&mut outbox, &client, 7 + 257).await;
    let sent = chain.sent();
    assert_eq!(sent.len(), 2);
    let guard = noded_client::Signer::public_key(&checked);
    assert_eq!(
        (sent[0].body.anchor, &sent[0].body.signer),
        (tip(7), &guard)
    );
    assert_eq!(sent[1].body.signer, everyday);
}

#[tokio::test]
async fn the_program_refusing_a_carried_write_is_its_answer() {
    let network = network("rejected");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (write, answered) = write(&network, "chat", &[1]);
    outbox.hold(write);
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
        outbox.hold(write(&network, "chat", &[1]).0);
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
    outbox.hold(write);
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
        outbox.hold(write(&network, "chat", &body).0);
    }
    pass(&mut outbox, &client, 7).await;
    let sent = chain.sent();
    assert_eq!(bodies(&chain), [[1], [2], [2]]);
    assert_ne!(sent[1].body.id(), sent[2].body.id(), "each its own salt");
}

fn bodies(chain: &Chain) -> Vec<Vec<u8>> {
    let sent = chain.sent().into_iter();
    sent.map(|frame| frame.body.payload).collect()
}

#[tokio::test]
async fn a_write_held_between_heads_goes_out_on_the_last_one_heard() {
    let network = network("between");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    outbox.hold(write(&network, "chat", &[1]).0);
    pass(&mut outbox, &client, 7).await;
    outbox.hold(write(&network, "chat", &[2]).0);
    every_step(&mut outbox).await;
    assert_eq!(bodies(&chain), [[1], [2]]);
    assert_eq!(chain.sent()[1].body.anchor, tip(7), "no next head is due");
}

#[tokio::test]
async fn a_write_goes_out_while_the_node_is_asked_what_became_of_another() {
    let network = network("beside");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    for body in [[1], [2]] {
        outbox.hold(write(&network, "chat", &body).0);
    }
    pass(&mut outbox, &client, 7).await;
    let mut steps = FuturesUnordered::new();
    let (unanswered, waits) = std::sync::mpsc::channel();
    *chain.lookup_waits.lock().unwrap() = Some(waits);
    outbox.tip = Some(tip(8));
    steps.push(outbox.set_off().expect("the first is looked up"));
    assert!(outbox.set_off().is_none(), "one lookup at a time");
    outbox.hold(write(&network, "chat", &[3]).0);
    steps.push(outbox.set_off().expect("the third is sent beside it"));
    let sent = steps.next().await.unwrap();
    outbox.stepped(sent).await;
    assert_eq!(bodies(&chain), [[1], [2], [3]]);
    assert_eq!(chain.sent()[2].body.anchor, tip(8));
    drop(unanswered);
    let looked_up = steps.next().await.unwrap();
    outbox.stepped(looked_up).await;
    assert_eq!(outbox.writes.len(), 3, "each is held until a block has it");
}

#[tokio::test]
async fn a_write_no_node_took_is_sent_again_before_one_held_after_it() {
    let network = network("untaken");
    seated(&network).await;
    let unknown_there = abi::Refusal::new(abi::reason::ANCHOR, "the node is behind");
    let (client, chain) = chain(Answering::Refuses(unknown_there));
    let mut outbox = Outbox::default();
    outbox.hold(write(&network, "chat", &[1]).0);
    pass(&mut outbox, &client, 7).await;
    *chain.answering.lock().unwrap() = Answering::Pools;
    outbox.tip = Some(tip(8));
    outbox.hold(write(&network, "chat", &[2]).0);
    every_step(&mut outbox).await;
    assert_eq!(bodies(&chain), [[1], [1], [2]]);
}

#[tokio::test]
async fn what_waits_for_a_network_that_is_away_lands_in_the_order_it_was_written() {
    let network = network("in-order");
    seated(&network).await;
    for (is_another_run, a_head_comes_during_the_step) in
        [(false, false), (false, true), (true, false)]
    {
        let (client, chain) = chain(Answering::Loses);
        let mut outbox = a_run_on(&network).await;
        outbox.client = Some(client.clone());
        outbox.tip = Some(tip(7));
        outbox.hold(write(&network, "chat", &[1]).0);
        let lost = outbox.set_off().expect("the first is sent");
        outbox.hold(write(&network, "chat", &[2]).0);
        assert!(outbox.set_off().is_none(), "one after another");
        let lost = lost.await;
        if a_head_comes_during_the_step {
            outbox.tip = Some(tip(8));
        }
        outbox.stepped(lost).await;
        if is_another_run {
            is_cut_off(outbox);
            outbox = a_run_on(&network).await;
            outbox.client = Some(client.clone());
        }
        if !a_head_comes_during_the_step {
            assert!(
                outbox.set_off().is_none(),
                "the second goes on the same head"
            );
        }
        *chain.answering.lock().unwrap() = Answering::Pools;
        outbox.tip = Some(tip(8));
        let first = outbox.set_off().expect("the first is looked up");
        assert!(outbox.set_off().is_none(), "the second overtakes it");
        outbox.stepped(first.await).await;
        every_step(&mut outbox).await;
        assert_eq!(bodies(&chain), [[1], [1], [2]]);
        let sent = chain.sent();
        assert_eq!(sent[0], sent[1], "the same frame: it can land once");
        for frame in &sent[1..] {
            chain.carry(frame, applied(Vec::new()));
        }
        pass(&mut outbox, &client, 9).await;
        assert!(outbox.writes.is_empty());
        is_cut_off(outbox);
    }
}

#[tokio::test]
async fn a_write_that_alone_gets_no_answer_holds_up_no_other() {
    let network = network("alone");
    seated(&network).await;
    let (client, chain) = chain(Answering::Loses);
    let mut outbox = Outbox::default();
    for body in [[1], [2]] {
        outbox.hold(write(&network, "chat", &body).0);
    }
    pass(&mut outbox, &client, 7).await;
    assert_eq!(bodies(&chain), [[1]], "nothing says that a node is there");
    pass(&mut outbox, &client, 8).await;
    assert_eq!(bodies(&chain), [[1], [1], [2]], "the look-up was answered");
    pass(&mut outbox, &client, 9).await;
    assert_eq!(bodies(&chain), [[1], [1], [2], [2], [1]]);
}

#[tokio::test]
async fn every_write_has_its_turn_though_a_head_comes_during_each_step() {
    let network = network("turns");
    seated(&network).await;
    let unknown_there = abi::Refusal::new(abi::reason::ANCHOR, "the node is behind");
    for answering in [Answering::Pools, Answering::Refuses(unknown_there)] {
        let (client, _chain) = chain(answering);
        let mut outbox = Outbox::default();
        for body in [[1], [2], [3]] {
            outbox.hold(write(&network, "chat", &body).0);
        }
        pass(&mut outbox, &client, 7).await;
        let mut turns = Vec::new();
        for height in 8..14 {
            outbox.tip = Some(tip(height));
            let step = outbox.set_off().expect("each head finds one due");
            let gone = |write: &&Write| write.at_rest.is_none();
            turns.push(outbox.writes.iter().find(gone).unwrap().number);
            outbox.stepped(step.await).await;
        }
        assert_eq!(turns, [1, 2, 3, 1, 2, 3]);
    }
}

#[tokio::test]
async fn the_heads_feed_ending_ends_every_held_write_with_its_refusal() {
    let network = network("unfollowed");
    seated(&network).await;
    let mut outbox = Outbox::default();
    let (first, first_answered) = write(&network, "chat", &[1]);
    let (second, second_answered) = write(&network, "chat", &[2]);
    outbox.hold(first);
    outbox.hold(second);
    let ended = wire::Error::new(refusal::RPC_CLIENT, "the node refused its heads");
    outbox.heads_ended(ended);
    assert!(outbox.writes.is_empty());
    for answered in [first_answered, second_answered] {
        let answer = answered.await.unwrap().unwrap_err();
        assert_eq!(answer.code, refusal::RPC_CLIENT);
    }
}

#[tokio::test]
async fn a_node_that_no_longer_covers_the_window_never_causes_a_second_signing() {
    let network = network("forgotten");
    seated(&network).await;
    let newest_blocks = noded::Covers {
        from: 5000 - 1024,
        through: 5000,
    };
    let (client, chain) = chain_covering(Answering::Pools, newest_blocks);
    let mut outbox = Outbox::default();
    let (write, answered) = write(&network, "chat", &[1]);
    outbox.hold(write);
    pass(&mut outbox, &client, 7).await;
    pass(&mut outbox, &client, 5000).await;
    let sent = chain.sent();
    assert_eq!(sent.len(), 1, "signed and sent once");
    assert_eq!(
        submitted(answered.await.unwrap()),
        methods::Submitted::InDoubt {
            frame: sent[0].body.id(),
            until: 7 + 256,
        }
    );
}

#[tokio::test]
async fn the_heads_feed_ending_leaves_a_write_already_sent_in_doubt() {
    let network = network("cut");
    seated(&network).await;
    let (client, chain) = chain(Answering::Loses);
    let mut outbox = Outbox::default();
    let (write, answered) = write(&network, "chat", &[1]);
    outbox.hold(write);
    pass(&mut outbox, &client, 7).await;
    let ended = wire::Error::new(refusal::NODE_FAILED, "the node refused its heads");
    outbox.heads_ended(ended);
    assert_eq!(
        submitted(answered.await.unwrap()),
        methods::Submitted::InDoubt {
            frame: chain.sent()[0].body.id(),
            until: 7 + 256,
        }
    );
}

async fn guest_answer(status: crosspond_role::Status) -> methods::Submitted {
    let network = network("guest");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (write, mut answered) = guest_write(&network, &client);
    outbox.hold(write);
    pass(&mut outbox, &client, 7).await;
    chain.carry(&chain.sent()[0], applied(abi::encode(&9u64)));
    pass(&mut outbox, &client, 8).await;
    let behind_the_block_that_sent_it = None;
    let sent_with_no_result = Some(crosspond_role::Status::Pending);
    for no_outcome in [behind_the_block_that_sent_it, sent_with_no_result] {
        *chain.packet.lock().unwrap() = no_outcome;
        pass(&mut outbox, &client, 9).await;
        assert!(
            answered.try_recv().is_err(),
            "carried at home is no outcome there"
        );
    }
    *chain.packet.lock().unwrap() = Some(status);
    pass(&mut outbox, &client, 10).await;
    assert_eq!(chain.sent().len(), 1, "sent once");
    submitted(answered.await.unwrap())
}

#[tokio::test]
async fn a_guests_write_ends_as_the_linked_networks_program_ended_it() {
    use crosspond_role::Status;
    let applied = guest_answer(Status::Done(Ok(vec![5]))).await;
    assert!(
        matches!(&applied, methods::Submitted::Applied { output, until: 0, .. } if output == &[5]),
        "{applied:?}"
    );
    let taken = abi::Refusal::new(abi::reason::ALREADY_EXISTS, "that name is taken");
    let refused = guest_answer(Status::Done(Err(taken))).await;
    assert!(
        matches!(&refused, methods::Submitted::Refused { refusal, until: 0, .. }
            if refusal.code == abi::reason::ALREADY_EXISTS),
        "{refused:?}"
    );
    let closed = guest_answer(Status::Closed).await;
    assert!(
        matches!(closed, methods::Submitted::InDoubt { until: 0, .. }),
        "{closed:?}"
    );
}

fn visited_node() -> FakeNode {
    let status = noded::Status {
        network: "there".into(),
        time: 1,
        block_time_ms: 1000,
        epoch_length: 3,
        height: 9,
        tip: [5; 32],
        root: abi::Root([6; 32]),
        epoch: 7,
        identity: vec![8],
        contract: noded::NODE_CONTRACT,
        genesis: [9; 32],
        roles: abi::Roles::from_iter([("talk", "chat")]),
    };
    fake_node(vec![(
        noded::route::STATUS,
        Mode::Answer(abi::encode(&status)),
    )])
}

fn guest_of(home: &backend::NetworkSeat) -> Guest {
    Guest {
        home_seat: home.clone(),
        to: THERE,
        link: LINK,
        peer: 4,
        account: 21,
    }
}

#[tokio::test]
async fn a_guests_write_is_the_packet_its_home_network_sends() {
    let home = network("packet");
    seated(&home).await;
    let visited = visited_node();
    let (client, _chain) = chain(Answering::Pools);
    knows_its_crosspond(&client);
    let guest = guest_of(&home);
    let (landing, packet) =
        packet_from_the_home_network(&visited.node, &client, guest, &call(&[1]))
            .await
            .map_err(|refusal| refusal.message)
            .unwrap();
    let send = crosspond_role::Op::Send {
        to: LINK,
        port: "talk".into(),
        op: vec![1],
        deadline: None,
    };
    let home_name = home.network().as_bytes();
    assert_eq!(
        landing,
        Landing::new(home_name, "crosspond", abi::encode(&send))
    );
    assert_eq!(packet.link, LINK);
    assert!(packet.sent.is_none());
}

#[tokio::test]
async fn a_guests_write_to_a_program_that_fills_no_role_is_refused_and_nothing_is_sent() {
    let home = network("unfilled");
    seated(&home).await;
    let visited = visited_node();
    let (client, chain) = chain(Answering::Pools);
    knows_its_crosspond(&client);
    let to_pages = methods::Call {
        target: "pages".into(),
        body: vec![1],
    };
    let sent = packet_from_the_home_network(&visited.node, &client, guest_of(&home), &to_pages);
    let refused = sent.await.err().expect("pages fills no role there");
    assert_eq!(refused.code, abi::reason::UNAUTHORIZED);
    assert!(chain.sent().is_empty());
}

fn asked_of(network: &Network) -> mpsc::UnboundedReceiver<Ask> {
    let (sender, asked) = mpsc::unbounded_channel();
    *network.outbox.0.lock().unwrap() = Some(Asks(sender));
    asked
}

async fn hears(outbox: &mut Outbox, height: u64) {
    outbox.tip = Some(tip(height));
    every_step(outbox).await;
    outbox.follow();
}

#[tokio::test]
async fn a_guests_write_outlives_the_visited_network_and_ends_from_the_node_its_home_moved_to() {
    let seat = network("moved");
    seated(&seat).await;
    let (gone, before) = chain(Answering::Pools);
    let (moved_to, after) = chain(Answering::Pools);
    knows_its_crosspond(&gone);
    knows_its_crosspond(&moved_to);
    let home = Network::new();
    home.bind_for_test(seat.chain());
    let mut asked = asked_of(&home);
    let mut outbox = Outbox::default();
    home.take(&gone, &seat, false);
    outbox.take(asked.recv().await.unwrap()).await;
    let visited = visited_node();
    let there = Network::new();
    there.host_as_guest(guest_of(&seat));
    let node = Node {
        on: crate::runtime::roster::On::of(&there),
        ..visited.node.clone()
    };
    let mut answered = tokio::spawn(hold(node, "chat", call(&[1]), None));
    outbox.take(asked.recv().await.unwrap()).await;
    hears(&mut outbox, 7).await;
    let frame = before.sent()[0].clone();
    before.carry(&frame, applied(abi::encode(&9u64)));
    hears(&mut outbox, 8).await;
    hears(&mut outbox, 9).await;
    assert!(futures::poll!(&mut answered).is_pending());
    drop(there);
    home.take(&moved_to, &seat, false);
    outbox.take(asked.recv().await.unwrap()).await;
    *after.packet.lock().unwrap() = Some(crosspond_role::Status::Done(Ok(vec![5])));
    hears(&mut outbox, 10).await;
    assert_eq!(
        submitted(answered.await.unwrap()),
        methods::Submitted::Applied {
            frame: frame.body.id(),
            until: 0,
            output: vec![5],
        }
    );
    assert!(after.sent().is_empty(), "sent once, through the first node");
}

#[tokio::test]
async fn a_guests_write_is_refused_while_the_app_holds_no_home_network() {
    let seat = network("homeless");
    seated(&seat).await;
    let there = Network::new();
    there.host_as_guest(guest_of(&seat));
    let node = Node {
        on: crate::runtime::roster::On::of(&there),
        ..visited_node().node.clone()
    };
    let refused = hold(node, "chat", call(&[1]), None).await.unwrap_err();
    assert_eq!(refused.code, refusal::NOT_CONNECTED);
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
    outbox.hold(write(&network, "chat", &[1]).0);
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
        unsealing: Default::default(),
    };
    let refused = hold(node, "chat", call(&[1]), None).await.unwrap_err();
    assert_eq!(refused.code, refusal::SESSION_LOCKED);
    assert!(chain.sent().is_empty());
}

#[tokio::test]
async fn a_write_whose_key_is_locked_before_it_is_signed_goes_out_once_that_key_is_open_again() {
    let network = network("relocked");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    let (write, mut answered) = write(&network, "chat", &[1]);
    outbox.hold(write);
    network.seats().lock_signer();
    pass(&mut outbox, &client, 7).await;
    assert!(answered.try_recv().is_err(), "it waits");
    assert!(chain.sent().is_empty());
    seated(&network).await;
    pass(&mut outbox, &client, 8).await;
    assert_eq!(bodies(&chain), [vec![1]]);
}

fn hearing(outbox: &mut Outbox, asker: Asker, key: Option<Vec<u8>>) -> (methods::Held, Vec<u64>) {
    let (tell, _told) = mpsc::unbounded_channel();
    let (now, mut first) = oneshot::channel();
    let hearer = Hearer { asker, key, tell };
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
    outbox.hold(gone);
    outbox.hold(write(&network, "pages", &[2]).0);
    pass(&mut outbox, &client, 7).await;
    chain.carry(&chain.sent()[0], applied(Vec::new()));
    pass(&mut outbox, &client, 8).await;
    outbox.hold(write(&network, "chat", &[3]).0);
    let (first, numbers) = hearing(&mut outbox, here("chat"), Some(key));
    let methods::Held::Now { holding, ended } = first else {
        panic!("the first item is Now")
    };
    assert_eq!(holding, [call(&[3])], "its own program's, in order");
    assert_eq!(ended.len(), 1);
    assert_eq!(ended[0].call, call(&[1]));
    let (first, _) = hearing(&mut outbox, here("chat"), Some(vec![9; 32]));
    let nothing = methods::Held::Now {
        holding: Vec::new(),
        ended: Vec::new(),
    };
    assert_eq!(first, nothing, "another key's view hears none of them");
    outbox.take(Ask::Heard(numbers)).await;
    assert!(outbox.ended.is_empty(), "heard once, kept no more");
}

#[tokio::test]
async fn a_guests_write_is_told_to_the_view_there_and_never_to_the_home_view_of_its_program() {
    let home = network("both");
    let key = seated(&home).await;
    let (client, _chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    outbox.hold(write(&home, "chat", &[2]).0);
    outbox.hold(guest_write(&home, &client).0);
    for (asker, asked) in [(here("chat"), 2), (there("chat"), 1)] {
        let (first, _) = hearing(&mut outbox, asker, Some(key.clone()));
        let its_own = methods::Held::Now {
            holding: vec![call(&[asked])],
            ended: Vec::new(),
        };
        assert_eq!(first, its_own);
    }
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
        asker: here("chat"),
        key: Some(key),
        tell,
    };
    outbox.hear(hearer, now);
    let (write, answered) = write(&network, "chat", &[1]);
    outbox.hold(write);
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

fn blobs_node(answering: Answering) -> (RpcClient, Chain) {
    let (client, chain) = chain(answering);
    client.heard_roles(&abi::Roles::from_iter([(abi::role::BLOBS, "blobs")]));
    (client, chain)
}

fn taken(frame: &noded::Frame) -> Vec<abi::BlobId> {
    assert_eq!(frame.body.target, "blobs");
    match abi::decode(&frame.body.payload).unwrap() {
        blob::contract::Op::Taken { blobs } => blobs,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn an_applied_write_ends_the_custody_of_the_uploads_it_names_and_no_view_hears_it() {
    let network = network("uploads");
    let key = seated(&network).await;
    let (client, chain) = blobs_node(Answering::Pools);
    let mut outbox = Outbox::default();
    outbox.take(Ask::Uploaded(vec![[7; 32], [8; 32]])).await;
    outbox.take(Ask::Uploaded(vec![[9; 32]])).await;
    let named = abi::encode(&("photos", [[9u8; 32], [7; 32]]));
    let (write, _answered) = write(&network, "chat", &named);
    outbox.hold(write);
    pass(&mut outbox, &client, 7).await;
    assert_eq!(chain.sent().len(), 1, "nothing ends before it applies");
    chain.carry(&chain.sent()[0], applied(Vec::new()));
    pass(&mut outbox, &client, 8).await;
    let sent = chain.sent();
    assert_eq!(sent.len(), 3, "one op for each upload it names");
    assert_eq!(taken(&sent[1]), vec![abi::BlobId::Sha256([7; 32])]);
    assert_eq!(taken(&sent[2]), vec![abi::BlobId::Sha256([9; 32])]);
    let (first, _) = hearing(&mut outbox, here("chat"), Some(key));
    assert_eq!(
        first,
        methods::Held::Now {
            holding: Vec::new(),
            ended: Vec::new(),
        }
    );
    let ended = wire::Error::new(refusal::RPC_CLIENT, "the node refused its heads");
    outbox.heads_ended(ended);
    assert_eq!(outbox.writes.len(), 2, "held for the next node");
    assert_eq!(
        outbox.uploads.len(),
        3,
        "custody stands until its end lands"
    );
    chain.carry(&sent[1], applied(abi::encode(&1u64)));
    chain.carry(&sent[2], applied(abi::encode(&1u64)));
    pass(&mut outbox, &client, 9).await;
    assert!(outbox.writes.is_empty());
    assert!(outbox.ended.is_empty());
    assert_eq!(
        outbox.uploads.keys().collect::<Vec<_>>(),
        vec![&[8u8; 32]],
        "one no write named waits for the write that does"
    );
}

#[tokio::test]
async fn a_refused_write_leaves_the_uploads_it_names_in_custody() {
    let network = network("refused-upload");
    seated(&network).await;
    let (client, chain) = blobs_node(Answering::Pools);
    let mut outbox = Outbox::default();
    outbox.take(Ask::Uploaded(vec![[7; 32]])).await;
    let (write, _answered) = write(&network, "chat", &[7; 32]);
    outbox.hold(write);
    pass(&mut outbox, &client, 7).await;
    let refusal = abi::Refusal::new(abi::reason::ALREADY_EXISTS, "that name is taken");
    chain.carry(&chain.sent()[0], abi::Outcome::Rejected(refusal));
    pass(&mut outbox, &client, 8).await;
    assert_eq!(chain.sent().len(), 1);
    assert!(
        outbox.uploads.contains_key(&[7; 32]),
        "a retry names it again"
    );
}

async fn names_and_applies(
    network: &backend::NetworkSeat,
    (client, chain): (&RpcClient, &Chain),
    outbox: &mut Outbox,
    height: u64,
) {
    let (write, _answered) = write(network, "chat", &[7; 32]);
    outbox.hold(write);
    pass(outbox, client, height).await;
    let mut sent = chain.sent().into_iter().rev();
    let named = sent.find(|frame| frame.body.target == "chat");
    chain.carry(&named.expect("the write went out"), applied(Vec::new()));
    pass(outbox, client, height + 1).await;
}

#[tokio::test]
async fn an_upload_whose_custody_did_not_end_is_ended_again_by_the_next_write_that_names_it() {
    let network = network("custody-refused");
    seated(&network).await;
    let (client, chain) = blobs_node(Answering::Pools);
    let mut outbox = Outbox::default();
    outbox.take(Ask::Uploaded(vec![[7; 32]])).await;
    names_and_applies(&network, (&client, &chain), &mut outbox, 7).await;
    let refusal = abi::Refusal::new(abi::reason::UNAUTHORIZED, "no account holds this key");
    chain.carry(&chain.sent()[1], abi::Outcome::Rejected(refusal));
    pass(&mut outbox, &client, 9).await;
    assert!(outbox.writes.is_empty(), "a refused end is not sent again");
    assert_eq!(outbox.uploads.len(), 1);
    names_and_applies(&network, (&client, &chain), &mut outbox, 10).await;
    let again = chain.sent();
    assert_eq!(taken(&again[3]), vec![abi::BlobId::Sha256([7; 32])]);
    chain.carry(&again[3], applied(abi::encode(&0u64)));
    pass(&mut outbox, &client, 12).await;
    assert_eq!(outbox.uploads.len(), 1, "no program holds the blob yet");
    names_and_applies(&network, (&client, &chain), &mut outbox, 13).await;
    names_and_applies(&network, (&client, &chain), &mut outbox, 15).await;
    assert_eq!(outbox.writes.len(), 1, "one end of a custody at a time");
    chain.carry(&chain.sent()[5], applied(abi::encode(&1u64)));
    pass(&mut outbox, &client, 17).await;
    assert!(outbox.writes.is_empty());
    assert!(outbox.uploads.is_empty());
}

#[tokio::test]
async fn a_blob_uploaded_again_while_its_custody_ends_stays_for_its_own_write() {
    let network = network("uploaded-again");
    seated(&network).await;
    let (client, chain) = blobs_node(Answering::Pools);
    let mut outbox = Outbox::default();
    outbox.take(Ask::Uploaded(vec![[7; 32]])).await;
    names_and_applies(&network, (&client, &chain), &mut outbox, 7).await;
    outbox.take(Ask::Uploaded(vec![[7; 32]])).await;
    chain.carry(&chain.sent()[1], applied(abi::encode(&1u64)));
    pass(&mut outbox, &client, 9).await;
    assert_eq!(outbox.uploads.get(&[7; 32]), Some(&2));
}

#[tokio::test]
async fn a_guests_write_ends_no_custody_at_home() {
    let network = network("guest-upload");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = Outbox::default();
    outbox.take(Ask::Uploaded(vec![[7; 32]])).await;
    let (mut write, _answered) = guest_write(&network, &client);
    write.call.body = vec![7; 32];
    client.heard_roles(&abi::Roles::from_iter([
        (abi::role::BLOBS, "blobs"),
        (abi::role::CROSSPOND, "crosspond"),
    ]));
    outbox.hold(write);
    pass(&mut outbox, &client, 7).await;
    chain.carry(&chain.sent()[0], applied(abi::encode(&9u64)));
    *chain.packet.lock().unwrap() = Some(crosspond_role::Status::Done(Ok(Vec::new())));
    pass(&mut outbox, &client, 8).await;
    pass(&mut outbox, &client, 9).await;
    assert!(outbox.writes.is_empty());
    assert!(
        outbox.uploads.contains_key(&[7; 32]),
        "the program that took it runs on the other network"
    );
}

/// The outbox of a run of the app that reaches the network, with what earlier ones left it.
async fn a_run_on(seat: &backend::NetworkSeat) -> Outbox {
    let mut outbox = Outbox::default();
    outbox.keep_at(Place::of(seat)).await;
    outbox
}

async fn once_it_has_the_turn(mut outbox: Outbox) -> Outbox {
    if matches!(outbox.keeps, Keeps::Next(..)) {
        let turn = outbox.keeps.turn().await;
        outbox.has_the_turn(turn).await;
    }
    outbox
}

fn is_cut_off(mut outbox: Outbox) {
    outbox.keep_those_at_rest();
}

fn is_held(outbox: &mut Outbox, key: &[u8]) -> Vec<methods::Call> {
    match hearing(outbox, here("chat"), Some(key.to_vec())).0 {
        methods::Held::Now { holding, ended } if ended.is_empty() => holding,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn writes_asked_while_the_network_is_away_go_out_once_each_from_the_next_run_of_the_app() {
    let network = network("next-run");
    let key = seated(&network).await;
    let mut first = a_run_on(&network).await;
    for body in [[1], [2]] {
        first.hold(write(&network, "chat", &body).0);
    }
    is_cut_off(first);
    let (client, chain) = chain(Answering::Pools);
    let mut next = a_run_on(&network).await;
    assert_eq!(is_held(&mut next, &key), [call(&[1]), call(&[2])]);
    pass(&mut next, &client, 7).await;
    assert_eq!(bodies(&chain), [[1], [2]]);
    for frame in chain.sent() {
        chain.carry(&frame, applied(Vec::new()));
    }
    pass(&mut next, &client, 8).await;
    assert_eq!(next.ended.len(), 2, "kept for the view that asked them");
    is_cut_off(next);
    let last = a_run_on(&network).await;
    assert!(last.writes.is_empty(), "none is left to go again");
}

#[tokio::test]
async fn a_write_a_node_may_hold_is_looked_up_by_the_next_run_and_not_signed_again() {
    let network = network("sent-before");
    seated(&network).await;
    let (client, chain) = chain(Answering::Loses);
    let mut first = a_run_on(&network).await;
    first.hold(write(&network, "chat", &[1]).0);
    pass(&mut first, &client, 7).await;
    is_cut_off(first);
    let sent = chain.sent();
    chain.carry(&sent[0], applied(vec![5]));
    let mut next = a_run_on(&network).await;
    pass(&mut next, &client, 8).await;
    assert_eq!(chain.sent().len(), 1);
    let applied = methods::Submitted::Applied {
        frame: sent[0].body.id(),
        until: 7 + 256,
        output: vec![5],
    };
    assert_eq!(next.ended[0].end.answer.as_ref().ok(), Some(&applied));
}

#[tokio::test]
async fn a_frame_is_told_as_one_a_node_may_hold_before_any_node_is_sent_it() {
    let network = network("told-first");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut going = (write(&network, "chat", &[1]).0.at_rest).expect("no step is under way");
    let told = std::cell::Cell::new(0);
    let signed = |landing: Landing| {
        assert!(chain.sent().is_empty());
        let is_sent = landing.unknown_if_a_node_may_hold_it().is_some();
        assert!(is_sent, "a run cut off now is to look it up");
        told.set(told.get() + 1);
        std::future::ready(true)
    };
    assert!(going.step(&client, tip(7), signed).await.is_none());
    assert_eq!((told.get(), chain.sent().len()), (1, 1));
}

#[tokio::test]
async fn a_write_left_by_another_key_waits_until_that_key_is_open() {
    let asked_in = network("another-key");
    seated(&asked_in).await;
    let mut first = a_run_on(&asked_in).await;
    first.hold(write(&asked_in, "chat", &[1]).0);
    is_cut_off(first);
    let (client, chain) = chain(Answering::Pools);
    let opened_in = network("another-key");
    let another = commonware_cryptography::ed25519::PrivateKey::from_seed(42);
    opened_in.seat_key(std::sync::Arc::new(another)).await;
    let mut next = a_run_on(&opened_in).await;
    pass(&mut next, &client, 7).await;
    assert!(chain.sent().is_empty());
    let its_own = seated(&opened_in).await;
    pass(&mut next, &client, 8).await;
    assert_eq!(bodies(&chain), [[1]]);
    assert_eq!(chain.sent()[0].body.signer, its_own);
}

#[tokio::test]
async fn a_network_this_device_leaves_is_sent_nothing_more_also_once_it_is_joined_again() {
    let network = network("left");
    seated(&network).await;
    for is_open in [true, false] {
        let mut first = a_run_on(&network).await;
        first.hold(write(&network, "chat", &[1]).0);
        first.keep_those_at_rest();
        if is_open {
            first.take(Ask::Forget).await;
        }
        is_cut_off(first);
        if !is_open {
            clear_kept(network.chain()).await;
        }
        let joined_again = a_run_on(&network).await;
        assert!(joined_again.writes.is_empty(), "open {is_open}");
    }
}

#[tokio::test]
async fn a_network_this_device_leaves_keeps_nothing_where_only_a_guests_view_of_it_is_open() {
    let seat = network("left-as-a-guest");
    seated(&seat).await;
    let mut first = a_run_on(&seat).await;
    first.hold(write(&seat, "chat", &[1]).0);
    is_cut_off(first);
    let guests = Network::new();
    guests.bind_for_test(seat.chain());
    crate::runtime::forget_writes(seat.chain()).await.unwrap();
    assert!(a_run_on(&seat).await.writes.is_empty());
}

#[tokio::test]
async fn a_farewell_said_as_the_device_leaves_a_network_still_goes_out() {
    let network = network("left-saying-so");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = a_run_on(&network).await;
    outbox.hold(Write {
        shelved: Shelved::ByItsFarewell,
        ..write(&network, "chat", &[1]).0
    });
    outbox.hold(write(&network, "chat", &[2]).0);
    outbox.take(Ask::Forget).await;
    pass(&mut outbox, &client, 7).await;
    assert_eq!(bodies(&chain), [[1]]);
}

#[tokio::test]
async fn a_write_taken_over_stays_on_the_device_while_its_step_is_under_way() {
    let network = network("taken-over");
    let key = seated(&network).await;
    let mut first = a_run_on(&network).await;
    for body in [[1], [2]] {
        first.hold(write(&network, "chat", &body).0);
    }
    is_cut_off(first);
    let (client, _chain) = chain(Answering::Pools);
    let mut next = a_run_on(&network).await;
    (next.client, next.tip) = (Some(client), Some(tip(7)));
    let under_way = next.set_off().expect("the first goes at once");
    next.hold(write(&network, "chat", &[3]).0);
    next.keep_those_at_rest();
    drop(under_way);
    is_cut_off(next);
    let mut last = a_run_on(&network).await;
    assert_eq!(
        is_held(&mut last, &key),
        [call(&[1]), call(&[2]), call(&[3])]
    );
}

#[tokio::test]
async fn writes_the_device_cannot_read_now_are_left_to_the_next_time_the_network_is_reached() {
    use std::os::unix::fs::PermissionsExt as _;
    let network = network("unreadable-now");
    let key = seated(&network).await;
    let mut first = a_run_on(&network).await;
    first.hold(write(&network, "chat", &[1]).0);
    is_cut_off(first);
    let path = shelf::kept_at(network.chain());
    settled(&path).await;
    if !backend::unreadable_for_test(&path) {
        return;
    }
    let mut next = a_run_on(&network).await;
    assert!(matches!(next.keeps, Keeps::Nowhere));
    next.hold(write(&network, "chat", &[2]).0);
    next.keep_those_at_rest();
    let of_the_user = std::fs::Permissions::from_mode(0o600);
    std::fs::set_permissions(&path, of_the_user).unwrap();
    next.keep_at(Place::of(&network)).await;
    assert_eq!(is_held(&mut next, &key), [call(&[2]), call(&[1])]);
}

#[tokio::test]
async fn a_frame_the_device_does_not_keep_is_not_sent_while_it_holds_that_write_unsigned() {
    use std::os::unix::fs::PermissionsExt as _;
    let network = network("refused-to-keep");
    seated(&network).await;
    let (client, chain) = chain(Answering::Pools);
    let mut outbox = a_run_on(&network).await;
    outbox.hold(write(&network, "chat", &[1]).0);
    outbox.keep_those_at_rest();
    let path = shelf::kept_at(network.chain());
    settled(&path).await;
    let folder = path.parent().unwrap();
    let mode = |mode| std::fs::set_permissions(folder, std::fs::Permissions::from_mode(mode));
    mode(0o500).unwrap();
    if std::fs::write(folder.join("refused"), []).is_ok() {
        eprintln!("skipping: this user writes a folder whatever its mode (root?)");
        return;
    }
    outbox.hold(write(&network, "chat", &[2]).0);
    pass(&mut outbox, &client, 7).await;
    assert_eq!(bodies(&chain), [[2]], "the device has nothing of this one");
    chain.carry(&chain.sent()[0], applied(Vec::new()));
    mode(0o700).unwrap();
    pass(&mut outbox, &client, 8).await;
    assert_eq!(bodies(&chain), [[2], [1]]);
}

async fn settled(path: &std::path::Path) {
    crate::disk::latest(path).await.unwrap();
}

#[tokio::test]
async fn a_second_instance_holds_no_write_of_the_first_until_that_is_gone() {
    let network = network("two-instances");
    seated(&network).await;
    let mut first = a_run_on(&network).await;
    first.hold(write(&network, "chat", &[1]).0);
    first.keep_those_at_rest();
    let mut second = a_run_on(&network).await;
    assert!(second.writes.is_empty(), "the first sends it");
    second.hold(write(&network, "chat", &[2]).0);
    drop(first);
    let second = once_it_has_the_turn(second).await;
    assert_eq!(second.writes.len(), 2);
    is_cut_off(second);
    let (client, chain) = chain(Answering::Pools);
    let mut last = a_run_on(&network).await;
    pass(&mut last, &client, 7).await;
    assert_eq!(bodies(&chain), [[2], [1]]);
}

#[tokio::test]
async fn an_upload_a_kept_write_names_leaves_custody_once_it_applies_whichever_run_sees_that() {
    let network = network("kept-upload");
    seated(&network).await;
    let (client, chain) = blobs_node(Answering::Pools);
    let mut first = a_run_on(&network).await;
    first.take(Ask::Uploaded(vec![[7; 32]])).await;
    first.hold(write(&network, "chat", &[7; 32]).0);
    is_cut_off(first);
    let mut next = a_run_on(&network).await;
    pass(&mut next, &client, 7).await;
    chain.carry(&chain.sent()[0], applied(Vec::new()));
    pass(&mut next, &client, 8).await;
    is_cut_off(next);
    let ending = chain.sent().remove(1);
    assert_eq!(taken(&ending), [abi::BlobId::Sha256([7; 32])]);
    chain.carry(&ending, applied(abi::encode(&1u64)));
    let mut last = a_run_on(&network).await;
    pass(&mut last, &client, 9).await;
    assert_eq!(chain.sent().len(), 2, "ended once");
    assert!(last.writes.is_empty());
    assert!(last.uploads.is_empty());
}

#[tokio::test]
async fn a_farewell_is_left_to_its_own_place_on_the_device() {
    let network = network("farewell-shelved");
    seated(&network).await;
    let (client, _chain) = chain(Answering::Pools);
    let mut first = a_run_on(&network).await;
    first.hold(Write {
        shelved: Shelved::ByItsFarewell,
        ..write(&network, "chat", &[1]).0
    });
    pass(&mut first, &client, 7).await;
    is_cut_off(first);
    assert!(a_run_on(&network).await.writes.is_empty());
}

#[tokio::test]
async fn a_network_the_app_lets_go_leaves_its_writes_to_whoever_reaches_it_next() {
    let seat = network("let-go");
    let key = seated(&seat).await;
    let away = RpcClient::new("http://127.0.0.1:1".to_owned());
    let network = Network::new();
    network.bind_for_test(seat.chain());
    network.take(&away, &seat, false);
    let node = Node {
        client: away,
        network: seat.network().into(),
        seat: Some(seat.clone()),
        on: crate::runtime::roster::On::of(&network),
        unsealing: Default::default(),
    };
    let mut asked = Box::pin(hold(node, "chat", call(&[1]), None));
    assert!(futures::poll!(&mut asked).is_pending());
    drop(network);
    assert_eq!(asked.await.unwrap_err().code, refusal::HOST_FAULT);
    let mut next = once_it_has_the_turn(a_run_on(&seat).await).await;
    assert_eq!(is_held(&mut next, &key), [call(&[1])]);
}
