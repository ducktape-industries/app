//! What counts, from the view that asks for it to the frame that goes out: who is checked, when, and whose key signs.
use super::*;
use crate::backend::guard::{self, Whose};
use crate::contract::testing::TestPerson;
use crate::contract::{CheckChosen, CheckWay, Unchecked};
use crate::runtime::kernel::describe::tests::{
    HI, NOTHING, asking, list_marking, saying, serving_sections,
};
use crate::runtime::kernel::tests::{
    asked, awaited, outcome, own_network, press, refusal_code, view, waited,
};
use crate::runtime::{consent, props};
use abi::section::schema;
use identity::{Key, PageResponse};
use identity_contract::{Query, Reply};
use view_wire::methods::PersonCheck;

const ACCOUNT: u64 = 7;
const COUNTS: &str = "votes-that-count";
const PLAIN: &str = "notes-that-do-not";
const APPROVALS: &str = "asks-on-every-device";
const HERE: &str = "Phone (Face ID)";

struct Stand {
    view: View,
    everyday: Vec<u8>,
    asks: mpsc::UnboundedReceiver<Ask>,
    person: TestPerson,
    cached: std::path::PathBuf,
}

impl Drop for Stand {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.cached);
    }
}

/// What the program an op goes to says of it, as the card asks it for the account the op would go as.
fn worded(called: &program::implements::Called) -> confirming_trait::Reply {
    let confirming_trait::Query::Words(sending) = abi::decode(&called.asked).unwrap() else {
        panic!("expected a request for the words of the op");
    };
    assert_eq!((&*called.of, sending.by), ("confirming", Some(ACCOUNT)));
    let words = confirming_trait::Words {
        title: format!("Op {} counts", sending.op[0]),
        follows: Vec::new(),
        facts: Vec::new(),
        is_whole: true,
    };
    let language = "en".to_owned();
    confirming_trait::Reply::Words(vec![confirming_trait::Said { language, words }])
}

/// A node whose identity says that `everyday` is a key of the account, and that `guards` are its guards. One with no name
/// is the recovery words a network was founded with.
fn knowing(everyday: Vec<u8>, guards: Vec<Key>) -> Mode {
    Mode::Reads(Arc::new(move |body| {
        let query: noded::Query = abi::decode(&body).unwrap();
        let noded::Ask::Signed(frame) = query.ask else {
            panic!("asked signed")
        };
        let frame: noded::Frame = abi::decode(&frame).unwrap();
        if let Some(called) = program::implements::Called::read(&frame.body.payload) {
            return abi::encode(&abi::encode(&worded(&called)));
        }
        let reply = match abi::decode(&frame.body.payload).unwrap() {
            Query::Guards { account, .. } => {
                assert_eq!(account, ACCOUNT);
                Reply::Guards(PageResponse {
                    height: 7,
                    items: guards.clone(),
                    next: None,
                })
            }
            Query::Generation { .. } => Reply::Generation(3),
            Query::OfKey { key } => Reply::Number((key == everyday).then_some(ACCOUNT)),
            Query::RecoveryKeys { .. } => Reply::RecoveryKeys(PageResponse {
                height: 7,
                items: (guards.iter().filter(|guard| guard.label.is_none()))
                    .map(|guard| identity::RecoveryKey {
                        key: guard.key.clone(),
                        scheme: String::new(),
                        sealing_key: Vec::new(),
                        published_at: 0,
                    })
                    .collect(),
                next: None,
            }),
            Query::LinkPreviews(asked) => {
                let named = |path| (path, Some("ada".to_owned()));
                Reply::LinkPreviews(PageResponse {
                    height: 7,
                    items: asked.paths.into_iter().map(named).collect(),
                    next: None,
                })
            }
            other => panic!("{other:?}"),
        };
        abi::encode(&abi::encode(&reply))
    }))
}

impl Stand {
    /// Ada's device, whose security chip checks her face, on a network of its own: her account's guards are `others`
    /// and, where it is one, this device's.
    fn new(chain: &str, is_a_guard: bool, others: &[&str]) -> Self {
        let person = TestPerson::checked_by(CheckWay::Face);
        let chain = format!("checked-{chain}-0a1b2c3d");
        let mut guards: Vec<Key> = (others.iter().enumerate())
            .map(|(at, label)| Key {
                scheme: abi::Scheme::MlDsa65,
                key: vec![at as u8],
                label: (!label.is_empty()).then(|| (*label).into()),
                added_at: 1,
            })
            .collect();
        if is_a_guard {
            let whose = Whose {
                chain: &chain,
                account: ACCOUNT,
            };
            guards.push(waited(whose.made_for_test(HERE)));
        }
        let seat = backend::KeySeats::default().of(&chain, "checked");
        let everyday = handle().block_on(seated(&seat));
        let network = own_network();
        let counts = saying(::describe::Said {
            counts: true,
            ..Default::default()
        });
        list_marking(&network, COUNTS, 0xc2, false, Some(HI), Some(&counts));
        list_marking(&network, PLAIN, 0xc3, false, Some(HI), Some(NOTHING));
        let (sender, asks) = mpsc::unbounded_channel();
        *network.outbox.0.lock().unwrap() = Some(Asks(sender));
        let interface = schema::interface::<u8, Query, Reply>(&chain, &[], &[]);
        let knowing = knowing(everyday.clone(), guards);
        let (served, code, cached) = serving_sections(
            &[(schema::SECTION, &abi::encode(&interface)[..])],
            vec![(noded::route::QUERY, knowing)],
        );
        network
            .roster
            .list_for_test(crate::backend::views::Program {
                name: "identity".into(),
                code,
                bare: false,
            });
        let client = asking(&served, &network).client;
        client.heard(tip(7));
        client.heard_roles(&abi::Roles::from_iter([(abi::role::IDENTITY, "identity")]));
        let mut view = view();
        view.connection = {
            let mut connection = network.connection.lock().unwrap();
            connection.seat = Some(seat);
            connection.client = Some(client);
            connection.network = "checked".into();
            connection.chain = chain;
            connection.clone()
        };
        Self {
            view,
            everyday,
            asks,
            person,
            cached,
        }
    }

    fn asks<M: methods::Method>(&mut self, id: u64, asked: &M::Request) {
        let request = wire::Request {
            id,
            kind: M::KIND.into(),
            payload: M::encode_request(asked),
        };
        let session = props(true, "checked", "", Some(Some(ACCOUNT)), "");
        self.view.answer(request, &Some(session));
    }

    fn submits(&mut self, id: u64, target: &str) {
        press(&mut self.view);
        self.asks::<methods::NamedSubmit>(id, &op_to(target, 1));
    }

    /// The view's next `count` answers, a subscription's among them, by the request each answers.
    fn heard(&mut self, count: usize) -> Vec<(u64, Result<Vec<u8>, wire::Error>)> {
        let mut changes = self.view.replies.changes();
        let mut events = Vec::new();
        self.view.replies.drain_into(&mut events);
        while events.len() < count {
            waited(changes.changed()).expect("the view is still told");
            self.view.replies.drain_into(&mut events);
        }
        let said = |event| match event {
            wire::Event::Response { id, result, .. } => (id, result),
            other => panic!("{other:?}"),
        };
        events.into_iter().map(said).collect()
    }

    fn next_write(&mut self) -> Write {
        match waited(self.asks.recv()) {
            Some(Ask::Hold(_, write)) => *write,
            _ => panic!("no write is held"),
        }
    }

    /// The frames `count` writes go out as, in the order of their ops, each carried by a block that says what `ends`
    /// says of it.
    fn goes_out(&mut self, count: usize, ends: fn(&noded::Frame) -> abi::Outcome) -> Vec<Vec<u8>> {
        let mut writes: Vec<Write> = (0..count).map(|_| self.next_write()).collect();
        assert!(self.asks.try_recv().is_err(), "and nothing more");
        writes.sort_by(|one, other| one.call.body.cmp(&other.call.body));
        handle().block_on(async {
            let (client, chain) = chain(Answering::Pools);
            let mut outbox = Outbox::default();
            for write in writes {
                outbox.hold(write);
            }
            pass(&mut outbox, &client, 8).await;
            let sent = chain.sent();
            for frame in &sent {
                chain.carry(frame, ends(frame));
            }
            pass(&mut outbox, &client, 9).await;
            sent.into_iter().map(|frame| frame.body.signer).collect()
        })
    }

    fn holds_nothing(&mut self) -> bool {
        self.asks.try_recv().is_err()
    }
}

fn op_to(target: &str, byte: u8) -> methods::Call {
    methods::Call {
        target: target.into(),
        body: vec![byte],
    }
}

fn this_guard(chain: &str) -> Vec<u8> {
    let name = format!("host-secret:guard:checked-{chain}-0a1b2c3d:{ACCOUNT}");
    let kept = crate::contract::testing::secrets_kept();
    let keys: Vec<crate::contract::PersonKey> = abi::decode(&kept[&name]).unwrap();
    keys.last().unwrap().public.clone()
}

/// The card where the chip did not find its person, and the ways on it.
fn other_ways() -> (u64, Vec<String>) {
    let (ask, card) = asked();
    let ways = card.ways.iter().map(|way| way.name.to_string());
    (ask, ways.collect())
}

#[test]
fn what_counts_is_signed_by_the_key_that_checks_its_person_once_they_said_yes() {
    let mut stand = Stand::new("here", true, &["Recovery key"]);
    stand.submits(1, COUNTS);
    let (ask, card) = asked();
    assert_eq!(card.head, "Op 1 counts", "in the words of the program");
    assert_eq!(card.verb, "Confirm with Face ID");
    assert!(stand.person.asked().is_empty(), "the card comes first");
    assert!(!consent::answer(ask, true));
    let signers = stand.goes_out(1, |_| applied(vec![5]));
    assert_eq!(signers, [this_guard("here")]);
    assert_eq!(stand.person.asked(), ["confirm this as ada"], "once");
    assert_eq!(outcome(&mut stand.view), (1, None));
}

#[test]
fn what_does_not_count_goes_unasked_by_the_everyday_key() {
    let mut stand = Stand::new("plain", true, &[]);
    stand.submits(1, PLAIN);
    let signers = stand.goes_out(1, |_| applied(Vec::new()));
    assert_eq!(signers, [stand.everyday.clone()]);
    assert!(stand.person.asked().is_empty());
    assert!(consent::front().is_none());
}

#[test]
fn on_an_account_without_a_guard_what_counts_goes_as_ever() {
    let mut stand = Stand::new("unguarded", false, &[]);
    stand.submits(1, COUNTS);
    let signers = stand.goes_out(1, |_| applied(Vec::new()));
    assert_eq!(signers, [stand.everyday.clone()]);
    assert!(stand.person.asked().is_empty());
    assert!(consent::front().is_none());
}

#[test]
fn nothing_is_signed_for_somebody_else() {
    let mut stand = Stand::new("somebody-else", true, &[]);
    for (id, why) in [
        (1, Unchecked::Refused),
        (2, Unchecked::LockedOut),
        (3, Unchecked::Failed("the sensor is wet".into())),
    ] {
        stand.person.ends(Err(why));
        stand.submits(id, COUNTS);
        let (ask, _) = asked();
        assert!(!consent::answer(ask, true));
        let (ask, ways) = other_ways();
        assert_eq!(ways[0], "Enter the iPhone passcode");
        assert!(!consent::answer(ask, false));
        let told = Some(refusal::NO_CHECK.to_owned());
        assert_eq!(outcome(&mut stand.view), (id, told));
        assert!(stand.holds_nothing());
    }
    stand.submits(4, COUNTS);
    let (ask, _) = asked();
    assert!(!consent::answer(ask, false));
    let refused = Some(refusal::CONSENT_REFUSED.to_owned());
    assert_eq!(outcome(&mut stand.view), (4, refused));
    assert_eq!(stand.person.asked().len(), 3, "a no asks for no face");
}

#[test]
fn a_face_that_is_not_known_goes_on_by_the_passcode_to_the_same_op() {
    let mut stand = Stand::new("passcode", true, &[]);
    stand.person.ends_first([Err(Unchecked::Refused)]);
    stand.submits(1, COUNTS);
    let (ask, _) = asked();
    assert!(!consent::answer(ask, true));
    let (ask, ways) = other_ways();
    assert_eq!(ways, ["Enter the iPhone passcode", "Try Face ID again"]);
    assert!(!consent::answer(ask, consent::Answer::Way(0)));
    let signers = stand.goes_out(1, |_| applied(Vec::new()));
    assert_eq!(signers, [this_guard("passcode")]);
    let by_passcode = (stand.person.questions().iter())
        .map(|asked| asked.by_passcode)
        .collect::<Vec<_>>();
    assert_eq!(by_passcode, [false, true]);
}

#[test]
fn a_face_that_is_not_known_hands_the_op_to_another_device() {
    let mut stand = Stand::new("hands-on", true, &["MacBook Pro", "Recovery key"]);
    let roles = abi::Roles::from_iter([(abi::role::APPROVALS, APPROVALS)]);
    own_network().roster.bind(Some(roles));
    stand.person.ends(Err(Unchecked::Refused));
    stand.submits(1, COUNTS);
    let (ask, _) = asked();
    assert!(!consent::answer(ask, true));
    let (ask, ways) = other_ways();
    assert_eq!(ways[2..], ["Approve on MacBook Pro"]);
    assert!(!consent::answer(ask, consent::Answer::Way(2)));
    let write = stand.next_write();
    assert_eq!(write.call.target, APPROVALS);
    let landed = methods::Submitted::Applied {
        frame: [0; 32],
        until: 9,
        output: Vec::new(),
    };
    let told = write.answer.unwrap().send(Ok(wire::encode(&landed)));
    assert!(told.is_ok());
    let waits_there = Some(refusal::ASKED_ELSEWHERE.to_owned());
    assert_eq!(outcome(&mut stand.view), (1, waits_there));
    own_network().roster.bind(None);
}

#[test]
fn one_check_stands_for_the_next_op_whose_card_still_comes_first() {
    let mut stand = Stand::new("stands", true, &[]);
    for id in [1, 2] {
        stand.submits(id, COUNTS);
        let (ask, _) = asked();
        assert!(!consent::answer(ask, true));
        let signers = stand.goes_out(1, |_| applied(Vec::new()));
        assert_eq!(signers, [this_guard("stands")]);
        assert_eq!(outcome(&mut stand.view), (id, None));
    }
    assert_eq!(stand.person.asked().len(), 1);
    assert_eq!(stand.person.questions()[0].stands, guard::STANDS);
}

#[test]
fn a_key_from_before_the_passcode_signs_still_and_asks_for_a_face_alone() {
    let mut stand = Stand::new("before", true, &[]);
    let name = format!("host-secret:guard:checked-before-0a1b2c3d:{ACCOUNT}");
    let guard = this_guard("before");
    let before = abi::encode(&(abi::Scheme::Ed25519, guard.clone(), guard.clone()));
    waited(crate::secrets::keep(&name, Some(before))).unwrap();
    stand.person.ends_first([Err(Unchecked::Refused)]);
    stand.submits(1, COUNTS);
    let (ask, _) = asked();
    assert!(!consent::answer(ask, true));
    let (ask, ways) = other_ways();
    assert_eq!(
        ways,
        ["Try Face ID again"],
        "the passcode opens no such key"
    );
    assert!(!consent::answer(ask, consent::Answer::Way(0)));
    assert_eq!(stand.goes_out(1, |_| applied(Vec::new())), [guard]);
}

#[test]
fn a_key_of_the_other_kind_takes_its_place_beside_the_one_that_signs() {
    let mut stand = Stand::new("swap", true, &[]);
    let before = this_guard("swap");
    stand.person.chose(CheckChosen {
        way: CheckWay::Face,
        passcode_approves: false,
        at_open: Some(true),
    });
    press(&mut stand.view);
    stand.asks::<methods::NewGuard>(1, &Vec::new());
    assert_eq!(outcome(&mut stand.view), (1, None));
    let after = this_guard("swap");
    assert_ne!(before, after);
    let whose = Whose {
        chain: "checked-swap-0a1b2c3d",
        account: ACCOUNT,
    };
    let here = waited(guard::here(Some(whose)));
    let keys: Vec<_> = (here.keys.into_iter())
        .map(|own| (own.key, own.by_passcode))
        .collect();
    assert_eq!(keys, [(before.clone(), true), (after, false)]);
    stand.submits(3, COUNTS);
    let (ask, _) = asked();
    assert!(!consent::answer(ask, true));
    let signers = stand.goes_out(1, |_| applied(Vec::new()));
    assert_eq!(signers, [before], "the account knows the one before alone");
}

#[test]
fn a_key_the_chip_gives_up_no_more_is_this_devices_guard_no_more() {
    let mut stand = Stand::new("gone", true, &[]);
    let check = Some(PersonCheck::Face);
    let here = |key| Ok(wire::encode(&methods::GuardHere { check, key }));
    stand.asks::<methods::WatchGuard>(1, &());
    assert_eq!(stand.heard(1), [(1, here(Some(this_guard("gone"))))]);
    stand.person.ends(Err(Unchecked::Gone));
    stand.submits(2, COUNTS);
    let (ask, _) = asked();
    assert!(!consent::answer(ask, true));
    let mut heard = stand.heard(2);
    heard.sort_by_key(|(id, _)| *id);
    assert_eq!(heard[0], (1, here(None)));
    let (id, refused) = &heard[1];
    let refused = refused.as_ref().map_err(|refused| &*refused.code);
    assert_eq!((*id, refused.err()), (2, Some(refusal::NO_CHECK)));
    stand.person.ends(Ok(()));
    stand.submits(3, COUNTS);
    let elsewhere = Some(refusal::GUARD_ELSEWHERE.to_owned());
    assert_eq!(outcome(&mut stand.view), (3, elsewhere));
}

#[test]
fn a_face_enrolled_while_the_app_was_away_is_told_once_as_its_person_is_back() {
    let mut stand = Stand::new("enrolled", false, &[]);
    let here = |check| Ok(wire::encode(&methods::GuardHere { check, key: None }));
    stand.person.enrolls(None);
    stand.asks::<methods::WatchGuard>(1, &());
    assert_eq!(stand.heard(1), [(1, here(None))]);
    guard::look_again();
    stand.person.enrolls(Some(CheckWay::Face));
    guard::look_again();
    assert_eq!(stand.heard(1), [(1, here(Some(PersonCheck::Face)))]);
}

#[test]
fn where_only_another_device_checks_the_person_the_yes_asks_for_it_there() {
    let mut stand = Stand::new("elsewhere", false, &["My iPhone (Face ID)"]);
    stand.submits(1, COUNTS);
    let elsewhere = Some(refusal::GUARD_ELSEWHERE.to_owned());
    assert_eq!(outcome(&mut stand.view), (1, elsewhere));
    assert!(consent::front().is_none(), "nothing here could ask there");
    let roles = abi::Roles::from_iter([(abi::role::APPROVALS, APPROVALS)]);
    own_network().roster.bind(Some(roles));
    let tails: [(&str, &[&str]); 3] = [
        ("", &[]),
        ("people/7", &["people", "7"]),
        ("people//7", &[]),
    ];
    for (id, (showing, tail)) in (2..).zip(tails) {
        stand.view.showing = Some(showing.into());
        stand.submits(id, COUNTS);
        let (ask, card) = asked();
        assert_eq!(card.verb, "Ask on My iPhone (Face ID)");
        assert!(!consent::answer(ask, true));
        let write = stand.next_write();
        assert_eq!(write.call.target, APPROVALS);
        let read = program::implements::Called::opened::<approvals_trait::Op, _>;
        let Some(approvals_trait::Op::AskToSign(asked)) = read(&write.call.body) else {
            panic!("not asked to sign by the trait")
        };
        let presses = approvals_trait::Target::Op {
            program: COUNTS.into(),
            op: vec![1],
        };
        assert_eq!((asked.target, asked.signers), (presses, vec![ACCOUNT]));
        assert_eq!(asked.why, "Op 1 counts");
        let from = ducklink::Link::parse(&asked.from).unwrap();
        assert_eq!(from.tail, tail, "{showing:?} is where it came from");
        let landed = methods::Submitted::Applied {
            frame: [0; 32],
            until: 9,
            output: Vec::new(),
        };
        let told = write.answer.unwrap().send(Ok(wire::encode(&landed)));
        assert!(told.is_ok());
        let waits_there = Some(refusal::ASKED_ELSEWHERE.to_owned());
        assert_eq!(outcome(&mut stand.view), (id, waits_there));
    }
    assert!(stand.person.asked().is_empty());
    own_network().roster.bind(None);
}

/// A key a face alone opens, once the system has no face to look for, and once it has no passcode either. Beside it are
/// the words the network was founded with.
#[test]
fn neither_a_key_nothing_here_opens_any_more_nor_the_words_are_named_as_one_to_ask() {
    for (chain, has) in [("shut", Some(CheckWay::Passcode)), ("bare", None)] {
        let mut stand = Stand::new(chain, true, &["My iPhone (Face ID)", ""]);
        let name = format!("host-secret:guard:checked-{chain}-0a1b2c3d:{ACCOUNT}");
        let guard = this_guard(chain);
        let of_a_face_alone = abi::encode(&(abi::Scheme::Ed25519, guard.clone(), guard));
        waited(crate::secrets::keep(&name, Some(of_a_face_alone))).unwrap();
        stand.person.enrolls(has);
        let roles = abi::Roles::from_iter([(abi::role::APPROVALS, APPROVALS)]);
        own_network().roster.bind(Some(roles));
        stand.submits(1, COUNTS);
        let (ask, card) = asked();
        assert_eq!(card.verb, "Ask on My iPhone (Face ID)", "{has:?}");
        assert!(!consent::answer(ask, false));
        let refused = Some(refusal::CONSENT_REFUSED.to_owned());
        assert_eq!(outcome(&mut stand.view), (1, refused));
        own_network().roster.bind(None);
    }
}

#[test]
fn several_acts_take_one_yes_and_one_check_and_one_that_is_refused_leaves_the_others() {
    let mut stand = Stand::new("each", true, &[]);
    let act = |byte| {
        let call = op_to(COUNTS, byte);
        vec![methods::BulkStep {
            target: call.target,
            body: call.body,
            fills: Vec::new(),
        }]
    };
    press(&mut stand.view);
    stand.asks::<methods::OpSubmitEach>(1, &vec![act(1), act(2), act(3)]);
    let (ask, card) = asked();
    let rows: Vec<String> = (card.facts.iter().take(3))
        .map(|fact| fact.label.to_string())
        .collect();
    assert_eq!(rows, ["1", "2", "3"]);
    assert!(!consent::answer(ask, true));
    let signers = stand.goes_out(3, |frame| match frame.body.payload == [2] {
        true => abi::Outcome::Rejected(abi::Refusal::new(abi::reason::NOT_FOUND, "it is over")),
        false => applied(Vec::new()),
    });
    let guard = this_guard("each");
    assert_eq!(signers, [guard.clone(), guard.clone(), guard]);
    assert_eq!(stand.person.asked().len(), 1);
    let Some(wire::Event::Response { result, .. }) = awaited(&mut stand.view) else {
        panic!("the view is answered")
    };
    let answers = methods::OpSubmitEach::decode_reply(&result.unwrap()).unwrap();
    let applied =
        |end: &methods::EachEnd| matches!(end.answer, Some(Ok(methods::Bulked::Applied { .. })));
    assert_eq!(
        answers.iter().map(applied).collect::<Vec<_>>(),
        [true, false, true]
    );
    let Some(Ok(methods::Bulked::Refused { refusal, .. })) = &answers[1].answer else {
        panic!("{:?}", answers[1])
    };
    assert_eq!(refusal.message, "it is over");
}

#[test]
fn a_bulk_with_one_step_that_counts_is_signed_by_the_guard() {
    let mut stand = Stand::new("bulk", true, &[]);
    let step = |target| {
        let call = op_to(target, 1);
        methods::BulkStep {
            target: call.target,
            body: call.body,
            fills: Vec::new(),
        }
    };
    press(&mut stand.view);
    stand.asks::<methods::OpBulk>(1, &vec![step(PLAIN), step(COUNTS)]);
    let (ask, card) = asked();
    assert_eq!(card.verb, "Confirm with Face ID");
    assert!(!consent::answer(ask, true));
    let signers = stand.goes_out(1, |_| applied(abi::encode(&vec![Vec::<u8>::new(); 2])));
    assert_eq!(signers, [this_guard("bulk")]);
}

/// Approve sends the answer and, behind it, that what was asked for ran.
#[test]
fn an_answer_to_a_request_goes_on_where_the_request_waits_too() {
    let mut stand = Stand::new("answers", true, &["MacBook Pro"]);
    let roles = abi::Roles::from_iter([(abi::role::APPROVALS, COUNTS)]);
    own_network().roster.bind(Some(roles));
    stand.person.ends(Err(Unchecked::Refused));
    let act = |targets: &[&str]| -> Vec<methods::BulkStep> {
        let calls = targets.iter().map(|target| op_to(target, 1));
        let steps = calls.map(|call| methods::BulkStep {
            target: call.target,
            body: call.body,
            fills: Vec::new(),
        });
        steps.collect()
    };
    let here = ["Enter the iPhone passcode", "Try Face ID again"];

    press(&mut stand.view);
    stand.asks::<methods::OpBulk>(1, &act(&[COUNTS, PLAIN]));
    let (ask, _) = asked();
    assert!(!consent::answer(ask, true));
    let (ask, ways) = other_ways();
    assert_eq!(ways, [&here[..], &["Approve on MacBook Pro"]].concat());
    assert!(!consent::answer(ask, consent::Answer::Way(2)));
    let waits_there = Some(refusal::ASKED_ELSEWHERE.to_owned());
    assert_eq!(outcome(&mut stand.view), (1, waits_there));

    press(&mut stand.view);
    let and_one_more = vec![act(&[COUNTS, PLAIN]), act(&[PLAIN])];
    stand.asks::<methods::OpSubmitEach>(2, &and_one_more);
    let (ask, _) = asked();
    assert!(!consent::answer(ask, true));
    let (ask, ways) = other_ways();
    assert_eq!(ways, here, "nobody was asked for the other one");
    assert!(!consent::answer(ask, false));
    assert!(stand.holds_nothing());
    own_network().roster.bind(None);
}

/// A farewell goes once the view is gone, when nobody is there to be checked.
#[test]
fn a_farewell_that_counts_is_refused_as_it_is_left() {
    let refused = Some(refusal::NOT_ASKED.to_owned());
    for (chain, is_a_guard, ends) in [
        ("farewell-guarded", true, refused),
        ("farewell-unguarded", false, None),
    ] {
        let mut stand = Stand::new(chain, is_a_guard, &[]);
        stand.asks::<methods::OpFarewell>(1, &Some(op_to(COUNTS, 1)));
        assert_eq!(outcome(&mut stand.view), (1, ends), "{chain}");
    }
}

#[test]
fn this_device_makes_its_guard_at_a_press_that_still_stands_for_the_op_that_names_it() {
    let mut stand = Stand::new("made", false, &[]);
    let beside = vec![vec![0x0d]];
    stand.asks::<methods::NewGuard>(1, &beside);
    let unpressed = Some(refusal::NEEDS_GESTURE.to_owned());
    assert_eq!(refusal_code(&mut stand.view), unpressed);
    press(&mut stand.view);
    stand.asks::<methods::NewGuard>(2, &beside);
    let Some(wire::Event::Response { result, .. }) = awaited(&mut stand.view) else {
        panic!("the view is answered")
    };
    let op = methods::NewGuard::decode_reply(&result.unwrap()).unwrap();
    let identity::Op::AddGuard {
        scheme,
        label,
        consent,
        beside: named,
    } = abi::decode(&op).unwrap()
    else {
        panic!("no guard is added")
    };
    assert_eq!(named, beside);
    assert_eq!(
        label.as_deref(),
        Some("iPhone"),
        "the passcode opens it too"
    );
    let admission = identity::Admission {
        network: b"checked".to_vec(),
        scheme,
        generation: 3,
        key: this_guard("made"),
        account: ACCOUNT,
        expires_at: u64::MAX,
    };
    assert_eq!(consent.key, admission.key);
    assert_eq!((consent.account, consent.expires_at), (ACCOUNT, u64::MAX));
    let signed = [identity::CONSENT_NAMESPACE, &admission.preimage()].concat();
    assert_eq!(consent.proof, signed);
    let again = stand.view.activation.as_ref();
    assert!(again.is_some_and(|press| press.fresh()));
    stand.person.ends(Err(Unchecked::Refused));
    press(&mut stand.view);
    stand.asks::<methods::NewGuard>(3, &beside);
    let refused = Some(refusal::NO_CHECK.to_owned());
    assert_eq!(outcome(&mut stand.view), (3, refused));
    let spent = stand.view.activation.as_ref();
    assert!(!spent.is_some_and(|press| press.fresh()));
}

#[test]
fn a_kept_key_that_does_not_read_is_not_taken_for_none() {
    let mut stand = Stand::new("unread", true, &["My iPhone (Face ID)"]);
    let name = &format!("host-secret:guard:checked-unread-0a1b2c3d:{ACCOUNT}");
    let unread = b"another app's".to_vec();
    waited(crate::secrets::keep(name, Some(unread.clone()))).unwrap();
    stand.submits(1, COUNTS);
    let refused = Some(refusal::NO_CHECK.to_owned());
    assert_eq!(outcome(&mut stand.view), (1, refused.clone()));
    press(&mut stand.view);
    stand.asks::<methods::NewGuard>(2, &Vec::new());
    assert_eq!(outcome(&mut stand.view), (2, refused));
    let kept = waited(crate::secrets::read(name)).unwrap();
    assert_eq!(kept, Some(unread), "a new key took its place");
    assert!(stand.person.asked().is_empty());
}

#[cfg(feature = "recovery")]
#[test]
fn words_are_turned_down_by_their_persons_no_alone_and_ask_for_them_at_a_press_alone() {
    let stand = Stand::new("words", true, &[]);
    let connection = &stand.view.connection;
    let (client, seat) = (connection.client.as_ref(), connection.seat.as_ref());
    let add = |pressed| {
        let words = zeroize::Zeroizing::new(backend::recovery::new_recovery_phrase());
        let (client, seat) = (client.unwrap(), seat.unwrap());
        waited(backend::recovery::add_shown(
            client,
            seat,
            ACCOUNT,
            Some(words),
            pressed,
        ))
    };
    stand.person.ends(Err(Unchecked::Refused));
    let became = add(true);
    assert!(matches!(became.settled.as_slice(), [(_, Err(_))]));
    assert!(became.waits.is_none() & became.for_a_press.is_none());
    for no_answer in [
        Unchecked::CutShort,
        Unchecked::LockedOut,
        Unchecked::Failed("the sensor is wet".into()),
    ] {
        stand.person.ends(Err(no_answer));
        let became = add(true);
        assert!(became.settled.is_empty() & became.waits.is_none());
        assert!(became.for_a_press.is_some());
    }
    let became = add(false);
    assert!(became.settled.is_empty() & became.waits.is_none());
    assert!(became.for_a_press.is_some());
    let asked = stand.person.asked();
    assert_eq!(asked, ["add your recovery words"; 4], "once at each press");
}
