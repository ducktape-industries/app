//! A view's farewell, from the request that leaves it to the write its network's outbox is asked to hold.
use super::*;
use crate::runtime::kernel::describe::tests::{HI, list_known_later, list_marking};
use crate::runtime::kernel::tests::{awaited, fake_node, own_network, view, waited, waiting};
use commonware_cryptography::Signer as _;

const CHAIN: &str = "farewell#1";

struct Stand {
    view: View,
    seat: backend::NetworkSeat,
    asked: mpsc::UnboundedReceiver<Ask>,
}

impl Stand {
    fn new() -> Self {
        Self::on(own_network())
    }

    fn on(network: Arc<Network>) -> Self {
        let seat = backend::KeySeats::default().of(CHAIN, "farewell");
        seat_key(&seat, 41);
        list_marking(&network, "calls", 0xb1, false, None, None);
        let (sender, asked) = mpsc::unbounded_channel();
        *network.outbox.0.lock().unwrap() = Some(Asks(sender));
        let mut view = view();
        view.connection = {
            let mut connection = network.connection.lock().unwrap();
            connection.seat = Some(seat.clone());
            connection.client = Some(fake_node(Vec::new()).node.client);
            connection.network = "farewell".into();
            connection.chain = CHAIN.into();
            connection.clone()
        };
        Self { view, seat, asked }
    }

    fn asks(&mut self, left: Option<methods::Call>) {
        let request = wire::Request {
            id: 1,
            kind: "op.farewell".into(),
            payload: wire::encode(&left),
        };
        self.view.answer(request, &None);
    }

    fn leaves(&mut self, left: Option<methods::Call>) -> Answer {
        self.asks(left);
        let answered = self.view.pending.pop();
        match answered.or_else(|| awaited(&mut self.view)) {
            Some(wire::Event::Response { result, .. }) => result,
            other => panic!("{other:?}"),
        }
    }

    fn code_replaced(self) -> Self {
        let Self {
            view: old,
            seat,
            asked,
        } = self;
        let alive = old.alive.clone();
        let mut fresh = view();
        fresh.connection = old.connection.clone();
        let mut slot = crate::runtime::Slot::Ready(Box::new(old));
        let fresh = crate::runtime::seat::swapped(&mut slot, Box::new(fresh), &alive);
        let Ok(view) = fresh else {
            panic!("the new code takes the seat");
        };
        let view = *view;
        Self { view, seat, asked }
    }

    fn sent_once_gone(self) -> Vec<methods::Call> {
        let Self { view, asked, .. } = self;
        drop(view);
        every(asked)
    }
}

fn seat_key(seat: &backend::NetworkSeat, seed: u64) {
    let key = commonware_cryptography::ed25519::PrivateKey::from_seed(seed);
    handle().block_on(seat.seat_key(std::sync::Arc::new(key)));
}

fn every(mut asked: mpsc::UnboundedReceiver<Ask>) -> Vec<methods::Call> {
    *own_network().outbox.0.lock().unwrap() = None;
    let mut calls = Vec::new();
    handle().block_on(async {
        while let Some(ask) = asked.recv().await {
            if let Ask::Hold(_, write) = ask {
                calls.push(write.call);
            }
        }
    });
    calls
}

fn op(body: &[u8]) -> methods::Call {
    op_to("calls", body)
}

fn op_to(target: &str, body: &[u8]) -> methods::Call {
    methods::Call {
        target: target.into(),
        body: body.to_vec(),
    }
}

#[test]
fn a_farewell_is_sent_once_as_its_view_goes_and_the_newest_is_the_one() {
    let mut stand = Stand::new();
    stand.leaves(Some(op(&[1]))).unwrap();
    stand.leaves(Some(op(&[2]))).unwrap();
    assert!(stand.asked.try_recv().is_err(), "nothing while it runs");
    assert_eq!(stand.sent_once_gone(), [op(&[2])]);
}

#[test]
fn a_farewell_taken_back_is_not_sent() {
    let mut stand = Stand::new();
    stand.leaves(Some(op(&[1]))).unwrap();
    stand.leaves(None).unwrap();
    assert!(stand.sent_once_gone().is_empty());
}

#[test]
fn a_view_stopped_by_its_own_fault_says_farewell_and_not_again_as_it_goes() {
    let mut stand = Stand::new();
    stand.leaves(Some(op(&[1]))).unwrap();
    stand.view.end("it trapped".into());
    assert_eq!(stand.sent_once_gone(), [op(&[1])]);
}

#[test]
fn code_that_replaces_a_views_takes_its_farewell_over() {
    let mut left_alone = Stand::new();
    left_alone.leaves(Some(op(&[1]))).unwrap();
    assert_eq!(left_alone.code_replaced().sent_once_gone(), [op(&[1])]);
    let mut taken_back = Stand::new();
    taken_back.leaves(Some(op(&[1]))).unwrap();
    let mut taken_back = taken_back.code_replaced();
    taken_back.leaves(None).unwrap();
    assert!(taken_back.sent_once_gone().is_empty());
}

#[test]
fn a_farewell_goes_out_when_its_network_let_go_of_its_node_or_went_first() {
    let mut left = Stand::new();
    left.leaves(Some(op(&[1]))).unwrap();
    own_network().disconnected();
    assert_eq!(left.sent_once_gone(), [op(&[1])]);
    let network = Network::new();
    let mut gone = Stand::on(network.clone());
    gone.leaves(Some(op(&[2]))).unwrap();
    futures::executor::block_on(network.let_go());
    assert!(gone.view.connection.on.get().is_none(), "nothing holds it");
    assert_eq!(gone.sent_once_gone(), [op(&[2])]);
}

#[test]
fn an_op_the_person_confirms_is_no_farewell_and_the_one_before_it_is_gone() {
    let network = Network::new();
    let votes = abi::Roles::from_iter([(abi::role::VALIDATORS, "votes")]);
    network.roster.bind(Some(votes));
    list_marking(&network, "takes-away", 0xb2, false, None, Some(HI));
    for target in ["votes", "takes-away"] {
        let mut stand = Stand::on(network.clone());
        stand.leaves(Some(op(&[1]))).unwrap();
        let refused = stand.leaves(Some(op_to(target, &[2]))).unwrap_err();
        assert_eq!(refused.code, refusal::NOT_ASKED, "{target}");
        *network.outbox.0.lock().unwrap() = None;
        assert!(stand.sent_once_gone().is_empty(), "{target}");
    }
}

#[test]
fn a_view_that_goes_before_its_farewell_is_judged_still_says_it() {
    let mut stand = Stand::new();
    let judge = list_known_later(&own_network(), "judged-later", 0xb3);
    let left = op_to("judged-later", &[1]);
    stand.asks(Some(left.clone()));
    let Stand { view, asked, .. } = stand;
    drop(view);
    judge.send(()).unwrap();
    assert_eq!(every(asked), [left]);
}

#[test]
fn a_farewell_goes_out_only_under_the_key_it_was_left_under() {
    let mut locked = Stand::new();
    locked.leaves(Some(op(&[1]))).unwrap();
    locked.seat.seats().lock_signer();
    assert!(locked.sent_once_gone().is_empty(), "no key is seated");
    let mut another = Stand::new();
    another.leaves(Some(op(&[1]))).unwrap();
    seat_key(&another.seat, 42);
    assert!(another.sent_once_gone().is_empty(), "another's is");
}

fn left_there(path: &std::path::Path) -> Vec<methods::Call> {
    let left = handle().block_on(kept::read(path));
    left.into_values().map(|(_, _, call)| call).collect()
}

fn left_by_an_earlier_run(stand: &Stand, path: &std::path::Path, call: &methods::Call) {
    let key = signer_of(&stand.seat).unwrap().public_key();
    let kept = Kept::new(path.to_owned()).going();
    handle().block_on(kept.write(key, "request-test", call.clone()));
}

#[track_caller]
fn held(asked: &mut mpsc::UnboundedReceiver<Ask>) -> Write {
    match waited(asked.recv()) {
        Some(Ask::Hold(_, write)) => *write,
        _ => panic!("a farewell is held"),
    }
}

#[test]
fn a_farewell_is_kept_on_the_device_until_it_is_taken_back() {
    let mut stand = Stand::new();
    stand.view.connection.chain = format!("kept#{:x}", rand::random::<u32>());
    let path = kept::path(&stand.view.connection.chain);
    stand.leaves(Some(op(&[1]))).unwrap();
    assert_eq!(left_there(&path), [op(&[1])]);
    stand.leaves(Some(op(&[2]))).unwrap();
    assert_eq!(left_there(&path), [op(&[2])], "the newest is the one");
    stand.leaves(None).unwrap();
    assert!(left_there(&path).is_empty());
}

#[test]
fn a_farewell_its_app_never_said_is_said_by_the_next_under_the_key_it_was_left_under() {
    let mut stand = Stand::new();
    let network = own_network();
    let mut connection = stand.view.connection.clone();
    connection.chain = format!("unsaid#{:x}", rand::random::<u32>());
    let path = kept::path(&connection.chain);
    left_by_an_earlier_run(&stand, &path, &op(&[1]));
    seat_key(&stand.seat, 42);
    left_by_an_earlier_run(&stand, &path, &op(&[2]));

    say_kept(&network, &connection);
    let mut write = held(&mut stand.asked);
    assert_eq!(write.call, op(&[2]), "the seated key's");
    assert_eq!(left_there(&path).len(), 2, "it stands until it was said");
    let said = write.answer.take().unwrap();
    said.send(Ok(Vec::new())).unwrap();
    waited(async {
        while kept::read(&path).await.len() > 1 {
            tokio::task::yield_now().await;
        }
    });
    assert_eq!(left_there(&path), [op(&[1])]);

    seat_key(&stand.seat, 41);
    network.set_key(vec![1]);
    assert_eq!(held(&mut stand.asked).call, op(&[1]), "once its key is");
}

#[test]
fn a_farewell_an_earlier_run_left_is_not_said_on_a_network_the_device_has_left_since() {
    let stand = Stand::new();
    let chain = format!("left#{:x}", rand::random::<u32>());
    let path = kept::path(&chain);
    left_by_an_earlier_run(&stand, &path, &op(&[1]));
    let left = crate::runtime::forget_writes(&chain);
    handle().block_on(left).unwrap();
    assert!(left_there(&path).is_empty());
}

#[test]
fn quitting_holds_no_seat_it_has_not_come_to() {
    let mut stand = Stand::new();
    stand.leaves(Some(op(&[1]))).unwrap();
    let Stand {
        view, mut asked, ..
    } = stand;
    let network = own_network();
    let as_walked: Vec<_> = {
        let mut seats = crate::runtime::lock(&network.seats);
        seats.extend([0, 1].map(|n| (("walked-test", n), crate::runtime::Mounted::seat())));
        seats.values().cloned().collect()
    };
    let [first, next] = &as_walked[..] else {
        panic!("two seats");
    };
    crate::runtime::lock(first).slot = crate::runtime::Slot::Ready(Box::new(view));
    let at_work = crate::runtime::lock(next);
    let quit = std::thread::spawn({
        let network = network.clone();
        move || farewells(&[network])
    });
    let Some(Ask::Hold(_, write)) = handle().block_on(asked.recv()) else {
        panic!("the first seat's farewell is held");
    };
    let holders = Arc::strong_count(next);
    drop(at_work);
    drop(write);
    handle().block_on(quit.join().unwrap());
    crate::runtime::lock(&network.seats).clear();
    assert_eq!(holders, 2, "the network and this test alone");
}

#[test]
fn quitting_waits_for_the_farewells_of_its_own_networks_alone() {
    let mut stand = Stand::new();
    stand.leaves(Some(op(&[1]))).unwrap();
    let Stand {
        view, mut asked, ..
    } = stand;
    drop(view);
    let write = held(&mut asked);
    let mut another = std::pin::pin!(farewells(&[Network::new()]));
    assert!(!waiting(another.as_mut()), "none is of that network");
    let mut quit = std::pin::pin!(farewells(&[own_network()]));
    assert!(waiting(quit.as_mut()), "until a block carries it");
    drop(write);
    handle().block_on(quit);
}

#[test]
fn quitting_sends_every_farewell_and_waits_for_it() {
    let mut stand = Stand::new();
    stand.leaves(Some(op(&[1]))).unwrap();
    let Stand {
        view, mut asked, ..
    } = stand;
    let seat = crate::runtime::Mounted::seat();
    crate::runtime::lock(&seat).slot = crate::runtime::Slot::Ready(Box::new(view));
    let network = own_network();
    crate::runtime::lock(&network.seats).insert(("request-test", 0), seat);
    let mut quit = std::pin::pin!(farewells(std::slice::from_ref(&network)));
    let held = handle().block_on(asked.recv());
    let Some(Ask::Hold(_, write)) = held else {
        panic!("the farewell is held");
    };
    assert_eq!(write.call, op(&[1]));
    assert!(waiting(quit.as_mut()), "until a block carries it");
    drop(write);
    handle().block_on(quit);
    crate::runtime::lock(&network.seats).clear();
    assert!(every(asked).is_empty(), "it went once");
}
