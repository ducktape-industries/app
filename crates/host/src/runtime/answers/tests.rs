//! What is asked of a program's code on this device: the asking view and the part that answers it, both played by the
//! test, and the part run out of code a fake node holds.
use super::super::kernel::tests::{view, waited};
use super::super::notifier::tests::{blob_carrying, listed, mention, notifier_posting};
use super::super::seat::tests::FakeNode;
use super::*;
use crate::locale::Tongue;
use methods::{
    AnswerDevice, AskDevice, ConfirmDevice, DeviceAnswer, DeviceAsk, DeviceConfirm, WaitDevice,
    WatchDeviceAsks,
};

const ASKS: &str = "answers-tests-asks";
const KEEPS: &str = "answers-tests-keeps";
const PANE: u64 = 7;

const BODY: [u8; 256] = [7; 256];

fn a_node(blobs: &[&Vec<u8>]) -> FakeNode {
    let blobs = blobs.iter().map(|blob| (*blob).clone()).collect();
    FakeNode::new(Vec::new(), Vec::new(), blobs)
}

fn asking(node: &FakeNode) -> View {
    let mut view = view();
    view.connection = node.asked_of.clone();
    view.program = ASKS;
    view.instance = PANE;
    view
}

fn answering(node: &FakeNode) -> View {
    let mut part = asking(node);
    part.program = KEEPS;
    part.instance = INSTANCE;
    part.entries = Entries::Answers;
    part
}

fn request<M: methods::Method>(id: u64, asked: &M::Request) -> wire::Request {
    wire::Request {
        id,
        kind: M::KIND.into(),
        payload: M::encode_request(asked),
    }
}

fn send<M: methods::Method>(view: &mut View, id: u64, asked: &M::Request) {
    view.answer(request::<M>(id, asked), &None);
}

fn asks_of(to: &str) -> DeviceAsk {
    DeviceAsk {
        to: to.into(),
        body: BODY.to_vec(),
    }
}

fn ask(view: &mut View, id: u64) {
    send::<AskDevice>(view, id, &asks_of(KEEPS));
}

fn answer_with(ask: u64, text: &str) -> DeviceAnswer {
    DeviceAnswer {
        ask,
        answer: Ok(text.into()),
    }
}

fn next(view: &mut View) -> (u64, Answer) {
    let mut changes = view.replies.changes();
    while view.pending.is_empty() {
        view.replies.drain_into(&mut view.pending);
        if view.pending.is_empty() {
            waited(changes.changed()).expect("the replies are alive");
        }
    }
    match view.pending.remove(0) {
        wire::Event::Response { id, result, .. } => (id, result),
        other => panic!("{other:?}"),
    }
}

fn refused(view: &mut View) -> (u64, String) {
    let (id, answer) = next(view);
    (id, answer.expect_err("a refusal").code)
}

fn said<M: methods::Method<Reply = Vec<u8>>>(view: &mut View) -> (u64, String) {
    let (id, answer) = next(view);
    let read = M::decode_reply(&answer.expect("an answer")).expect("reads");
    (id, String::from_utf8(read).expect("words"))
}

fn heard(part: &mut View) -> DeviceAsked {
    let (_, item) = next(part);
    WatchDeviceAsks::decode_reply(&item.expect("an ask")).expect("reads")
}

fn opened(ask: u64) -> DeviceAsked {
    DeviceAsked::Open {
        ask,
        from: ASKS.into(),
        body: BODY.to_vec(),
    }
}

fn code(name: &str, turns: &[Option<Vec<wire::Request>>]) -> Vec<u8> {
    let turn = |requests: &[wire::Request]| {
        wire::encode(&wire::notifier::Turn {
            requests: requests.to_vec(),
            cancels: Vec::new(),
            busy: false,
        })
    };
    let mut data = String::new();
    let mut kept = |at: usize, bytes: &[u8]| {
        let from = 65536 + 4096 * at as u32;
        let text: String = bytes.iter().map(|byte| format!("\\{byte:02x}")).collect();
        data += &format!("(data (i32.const {from}) \"{text}\")\n");
        wire::abi::pack(from, bytes.len() as u32)
    };
    let quiet = kept(turns.len(), &turn(&[]));
    let mut takes = String::new();
    for (at, requests) in turns.iter().enumerate() {
        let taken = match requests {
            Some(requests) => format!("(return (i64.const {}))", kept(at, &turn(requests))),
            None => "unreachable".to_owned(),
        };
        takes += &format!(
            "(if (i32.eq (global.get $turn) (i32.const {at}))
                (then (global.set $turn (i32.const {})) {taken}))\n",
            at + 1
        );
    }
    let manifest = |name: &str, capabilities: &str| {
        let level = wire::WIRE_LEVEL;
        format!(
            "ducktape.view.manifest\\n{name}\\n\\n{capabilities}\\n1\\n{level}\\nchat,\\n\\nnone"
        )
    };
    let module = format!(
        r#"(module
        (@custom "{}" "{}")
        (@custom "{}" "{}")
        (memory (export "memory") 2)
        (global $turn (mut i32) (i32.const 0))
        {data}
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        (func (export "init") unreachable)
        (func (export "tick") (param i32 i32) (result i64) unreachable)
        (func (export "snapshot") (result i64) unreachable)
        (func (export "restore") (param i32 i32) (result i64) unreachable)
        (func (export "answers_init"))
        (func (export "answers_tick") (param $at i32) (param $len i32) (result i64)
            (if (i32.and (i32.gt_u (global.get $turn) (i32.const 0))
                         (i32.lt_u (local.get $len) (i32.const {})))
                (then (return (i64.const {quiet}))))
            {takes}
            (i64.const {quiet})))"#,
        wire::manifest::MANIFEST_SECTION,
        manifest(&format!("{name} view"), "op,"),
        wire::manifest::ANSWERS_MANIFEST_SECTION,
        manifest(name, "device,"),
        BODY.len(),
    );
    blob_carrying(&wat::parse_str(module).unwrap())
}

fn follows() -> Option<Vec<wire::Request>> {
    Some(vec![request::<WatchDeviceAsks>(1, &())])
}

fn answers(ask: u64, text: &str) -> Option<Vec<wire::Request>> {
    Some(vec![request::<AnswerDevice>(2, &answer_with(ask, text))])
}

#[test]
fn a_program_hears_who_asks_it_and_its_answer_is_the_askers() {
    let node = a_node(&[]);
    node.network.roster.seat("answers-tests-role", KEEPS);
    let (mut asker, mut part) = (asking(&node), answering(&node));
    send::<AskDevice>(&mut asker, 1, &asks_of("answers-tests-role"));
    ask(&mut asker, 2);
    send::<WatchDeviceAsks>(&mut part, 1, &());
    assert_eq!(heard(&mut part), opened(0));
    assert_eq!(heard(&mut part), opened(1));

    send::<AnswerDevice>(&mut part, 2, &answer_with(0, "the letter"));
    assert_eq!(next(&mut part), (2, kernel::done()));
    assert_eq!(said::<AskDevice>(&mut asker), (1, "the letter".into()));
    let no = DeviceAnswer {
        ask: 1,
        answer: Err(wire::Error::new("not_yours", "this letter is Ada's")),
    };
    send::<AnswerDevice>(&mut part, 3, &no);
    assert_eq!(next(&mut asker), (2, no.answer));
}

#[test]
fn only_the_part_that_answers_follows_and_answers_asks() {
    let node = a_node(&[]);
    let mut notifier = answering(&node);
    notifier.instance = notifier::INSTANCE;
    notifier.entries = Entries::Notifier;
    let kinds = [
        WatchDeviceAsks::KIND,
        AnswerDevice::KIND,
        ConfirmDevice::KIND,
    ];
    for (mut view, answers) in [
        (asking(&node), false),
        (notifier, false),
        (answering(&node), true),
    ] {
        send::<methods::HostMethods>(&mut view, 1, &());
        let (_, hosted) = next(&mut view);
        let hosted = methods::HostMethods::decode_reply(&hosted.unwrap()).unwrap();
        for kind in kinds {
            let is_listed = hosted.has(kind);
            assert_eq!(is_listed, answers, "{kind}");
        }
        send::<WatchDeviceAsks>(&mut view, 2, &());
        let is_unknown = !view.pending.is_empty();
        assert_eq!(is_unknown, !answers);
    }
}

#[test]
fn an_ask_let_go_of_is_closed_to_the_part_that_heard_it() {
    let node = a_node(&[]);
    let (mut asker, mut part) = (asking(&node), answering(&node));
    ask(&mut asker, 1);
    ask(&mut asker, 2);
    send::<WatchDeviceAsks>(&mut part, 1, &());
    assert_eq!(heard(&mut part), opened(0));
    assert_eq!(heard(&mut part), opened(1));
    asker.frame.cancels = vec![1];
    asker.finish_redraw(&None);
    assert_eq!(heard(&mut part), DeviceAsked::Closed { ask: 0 });
    drop(asker);
    assert_eq!(heard(&mut part), DeviceAsked::Closed { ask: 1 });
}

#[test]
fn a_part_started_anew_answers_nothing_the_one_before_heard() {
    let node = a_node(&[]);
    let (mut asker, mut part, mut anew) = (asking(&node), answering(&node), answering(&node));
    ask(&mut asker, 1);
    send::<WatchDeviceAsks>(&mut part, 1, &());
    assert_eq!(heard(&mut part), opened(0));
    send::<WatchDeviceAsks>(&mut anew, 1, &());
    assert_eq!(refused(&mut asker), (1, refusal::REQUEST_CLOSED.into()));
    ask(&mut asker, 2);
    assert_eq!(heard(&mut anew), opened(1));
}

#[test]
fn a_wait_goes_on_over_a_new_connection_and_an_ask_ends_with_the_old_one() {
    let node = a_node(&[]);
    let (mut asker, mut part) = (asking(&node), answering(&node));
    ask(&mut asker, 1);
    send::<WaitDevice>(&mut asker, 2, &asks_of(KEEPS));
    send::<WatchDeviceAsks>(&mut part, 1, &());
    assert_eq!(heard(&mut part), opened(0));
    assert_eq!(heard(&mut part), opened(1));
    let mut connection = asker.connection.clone();
    connection.rev += 1;
    asker.reconnect(&connection);
    assert_eq!(refused(&mut asker), (1, refusal::STALE_CONNECTION.into()));
    assert_eq!(heard(&mut part), DeviceAsked::Closed { ask: 0 });
    send::<AnswerDevice>(&mut part, 2, &answer_with(1, "the key is here"));
    assert_eq!(
        said::<WaitDevice>(&mut asker),
        (2, "the key is here".into())
    );
}

fn confirms(part: &mut View, ask: u64) {
    let what = "the letter from Ada about Friday".into();
    send::<ConfirmDevice>(part, 100 + ask, &DeviceConfirm { ask, what });
}

fn confirmed(part: &mut View) -> bool {
    let (_, answer) = next(part);
    ConfirmDevice::decode_reply(&answer.unwrap()).unwrap()
}

#[test]
fn a_card_stands_on_the_press_its_ask_came_with() {
    let node = a_node(&[]);
    let (mut asker, mut part) = (asking(&node), answering(&node));
    for (at, yes) in [(0, true), (1, false)] {
        asker.activation = Some(Press::now());
        ask(&mut asker, at + 1);
        if at == 0 {
            send::<WatchDeviceAsks>(&mut part, 1, &());
        }
        assert_eq!(heard(&mut part), opened(at));
        confirms(&mut part, at);
        let (card, words) = consent::queued_front();
        let words = words.said(Tongue::ENGLISH);
        assert!(words.head.ends_with("the letter from Ada about Friday"));
        assert!(!consent::answer(card, yes));
        assert_eq!(confirmed(&mut part), yes);
        confirms(&mut part, at);
        assert!(!confirmed(&mut part), "the press was spent");
        assert!(consent::front().is_none());
    }
}

#[test]
fn without_a_press_or_a_pane_nobody_is_asked() {
    let node = a_node(&[]);
    let (mut unpressed, mut notifier) = (asking(&node), asking(&node));
    let mut part = answering(&node);
    notifier.instance = notifier::INSTANCE;
    notifier.entries = Entries::Notifier;
    notifier.activation = Some(Press::now());
    ask(&mut unpressed, 1);
    ask(&mut notifier, 1);
    send::<WatchDeviceAsks>(&mut part, 1, &());
    for at in [0, 1] {
        assert_eq!(heard(&mut part), opened(at));
    }
    for at in [0, 1] {
        confirms(&mut part, at);
        assert!(!confirmed(&mut part), "ask {at}");
        assert!(consent::front().is_none());
    }
}

#[test]
fn an_ask_left_open_is_answered_by_the_code_that_comes_next() {
    let first = code("First", &[follows(), answers(1, "first")]);
    let then = code("Then", &[follows(), answers(0, "then")]);
    let node = a_node(&[&first, &then]);
    let answerers = &node.network.answerers;
    let mut asker = asking(&node);
    ask(&mut asker, 1);
    ask(&mut asker, 2);
    assert!(
        answerers.running().is_empty(),
        "the programs are not read yet"
    );
    answerers.reconcile(&node.asked_of, &[listed(KEEPS, &first)]);
    assert_eq!(said::<AskDevice>(&mut asker), (2, "first".into()));
    answerers.reconcile(&node.asked_of, &[listed(KEEPS, &first)]);
    assert_eq!(answerers.running(), [KEEPS]);
    answerers.reconcile(&node.asked_of, &[listed(KEEPS, &then)]);
    assert_eq!(said::<AskDevice>(&mut asker), (1, "then".into()));
    ask(&mut asker, 3);
    answerers.reconcile(&node.asked_of, &[]);
    assert_eq!(refused(&mut asker), (3, refusal::UNHEARD.into()));
    assert!(answerers.running().is_empty());
}

#[test]
fn a_part_that_traps_refuses_its_asks_and_the_next_one_starts_it_again() {
    let traps = code("Traps", &[follows(), None]);
    let node = a_node(&[&traps]);
    node.network.roster.list_for_test(listed(KEEPS, &traps));
    let mut asker = asking(&node);
    for id in [1, 2] {
        ask(&mut asker, id);
        assert_eq!(refused(&mut asker), (id, refusal::REQUEST_CLOSED.into()));
        assert!(node.network.answerers.running().is_empty());
    }
}

#[test]
fn a_program_that_answers_nobody_is_unheard() {
    let notifies = blob_carrying(&notifier_posting("Notifies", "notify,", &mention()));
    let node = a_node(&[&notifies]);
    node.network.roster.list_for_test(listed(KEEPS, &notifies));
    let mut asker = asking(&node);
    for (id, to) in [(1, KEEPS), (2, "answers-tests-unlisted")] {
        send::<AskDevice>(&mut asker, id, &asks_of(to));
        assert_eq!(refused(&mut asker), (id, refusal::UNHEARD.into()));
    }
}

#[test]
fn an_ask_waits_for_the_programs_to_be_read() {
    let answering = code("Answers", &[follows(), answers(2, "here")]);
    let node = a_node(&[&answering]);
    let answerers = &node.network.answerers;
    let mut asker = asking(&node);
    ask(&mut asker, 1);
    answerers.unlisted(&Failure::NotHeld);
    assert_eq!(refused(&mut asker), (1, refusal::RPC_CLIENT.into()));
    ask(&mut asker, 2);
    answerers.leave();
    assert_eq!(refused(&mut asker), (2, refusal::NOT_CONNECTED.into()));
    ask(&mut asker, 3);
    answerers.stop_all();
    answerers.reconcile(&node.asked_of, &[listed(KEEPS, &answering)]);
    assert_eq!(said::<AskDevice>(&mut asker), (3, "here".into()));
}
