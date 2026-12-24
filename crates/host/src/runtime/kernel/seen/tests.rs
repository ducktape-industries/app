use super::*;
use crate::runtime::kernel::tests::{Mode, fake_node};
use commonware_cryptography::{Signer as _, ed25519};
use noded_client::wire::{Tip, route};
use std::cell::RefCell;

const CHAIN: &str = "alerts-seen-net";

fn center_that_saw(alerts: u64) -> CenterHandle {
    let center = CenterHandle::of(CHAIN);
    for change in 1..=alerts {
        center.lock().alert_seen_for_test(CHAIN, change);
    }
    center
}

#[tokio::test]
async fn what_was_seen_is_told_a_page_at_a_time_until_none_is_left() {
    let center = center_that_saw(Saw::MOST as u64 + 1);
    let told = RefCell::new(Vec::new());
    let say = |saw: Saw| {
        told.borrow_mut().push(saw.changes.len());
        async { Ok(()) }
    };
    tell(&center, CHAIN, say).await;
    tell(&center, CHAIN, say).await;
    assert_eq!(told.into_inner(), [Saw::MOST, 1]);
}

#[tokio::test]
async fn what_the_network_never_heard_is_told_again_and_what_it_refused_is_let_go() {
    let left_after = async |code: &'static str| {
        let center = center_that_saw(1);
        let refuse = |_| async move { Err(wire::Error::new(code, "no")) };
        tell(&center, CHAIN, refuse).await;
        let left = center.lock().alerts_seen(CHAIN, Saw::MOST);
        left.len()
    };
    assert_eq!(left_after(refusal::RPC_CLIENT).await, 1);
    assert_eq!(left_after(refusal::NODE_FAILED).await, 1);
    assert_eq!(left_after(refusal::SESSION_LOCKED).await, 1);
    assert_eq!(left_after("unknown_role").await, 0);
}

#[tokio::test]
async fn nothing_is_written_where_no_other_device_would_be_woken() {
    let nobody = abi::encode(&abi::encode(&Reply::SeenTo(None)));
    let fake = fake_node(vec![(route::QUERY, Mode::Answer(nobody))]);
    let push = abi::Roles::from_iter([(ROLE, "a/push")]);
    fake.node.client.heard_roles(&push);
    fake.node.client.heard(Tip {
        height: 7,
        id: [3; 32],
    });
    let key = ed25519::PrivateKey::from_seed(41);
    let seat = fake.node.seat().unwrap();
    seat.seat_key(std::sync::Arc::new(key)).await;
    let saw = Saw { changes: vec![61] };
    assert_eq!(say(&fake.node, 7, saw).await, Ok(()));
    assert_eq!(fake.accepted.load(Ordering::SeqCst), 1);
}
