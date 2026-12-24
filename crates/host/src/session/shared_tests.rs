//! A `Shared` made on a network of its own: its session connects that
//! network and lets it go, and its seats seat there, never on another.
use super::tests::{source, status};
use super::{AccountState, KnownState, Shared};
use crate::backend::{KeySeat, NodeStatus, RecentEndpoint};
use crate::runtime::notify::{CenterHandle, Permission, Settings};
use crate::runtime::{Network, Placed, props};
use gpui_kit::TestAppContext;
use std::collections::BTreeMap;
use view_wire::methods::Notification;

const ORIGIN: &str = "http://127.0.0.1:1";
const NETWORK: &str = "shared-wiring";
const PROGRAM: &str = "shared-wiring-view";
const PANE: u64 = 4501;

#[gpui_kit::test]
fn a_shared_on_its_own_network_connects_seats_and_leaves_there(cx: &mut TestAppContext) {
    let _chain = crate::runtime::notifier::tests::serial();
    cx.executor().allow_parking();
    let network = Network::new();
    let other = Network::new();
    let shared = cx.update(|cx| {
        gpui_kit::init(cx);
        let changes = futures::channel::mpsc::unbounded().1;
        Shared::new(network.clone(), Default::default(), changes, cx)
    });
    shared.session.update(cx, |session, _| {
        session.heads_through(super::tests::quiet())
    });
    let (source, asked) = source(|_| {
        Ok(NodeStatus {
            network: NETWORK.into(),
            ..status(7)
        })
    });
    shared.session.update(cx, |session, cx| {
        session.connect_through(ORIGIN.into(), source, cx)
    });
    cx.run_until_parked();
    assert_eq!(asked.get(), 1, "the connect asked no status");
    let chain = shared
        .session
        .read_with(cx, |session, _| session.get().chain.clone());
    assert_eq!(
        network.reached(),
        Some((NETWORK.to_owned(), chain)),
        "the session's own network was not connected"
    );
    assert!(other.reached().is_none(), "another network was connected");

    let place = (PROGRAM, None, Placed::default());
    shared.seats.update(cx, |seats, cx| {
        seats.place(BTreeMap::from([(PANE, place)]), cx)
    });
    assert!(
        network.seated(PROGRAM, PANE),
        "the pane was not seated on its network"
    );
    assert!(
        !other.seated(PROGRAM, PANE),
        "the pane was seated on another network"
    );

    shared
        .session
        .update(cx, |session, cx| session.disconnect(cx));
    cx.run_until_parked();
    assert_eq!(network.reached(), None, "leaving kept its network's node");
}

#[gpui_kit::test]
fn a_banner_says_its_network_once_the_device_knows_another(cx: &mut TestAppContext) {
    let center = CenterHandle::of("home#01010101");
    let shared = cx.update(|cx| Shared::for_test(Default::default(), center.clone(), cx));
    let node = |network: &str, genesis: u8| RecentEndpoint {
        url: format!("http://{network}"),
        network: network.into(),
        founded: genesis.into(),
        genesis: Some([genesis; 32]),
        ..RecentEndpoint::default()
    };
    let settings = Settings {
        banners: true,
        in_front: true,
        views: BTreeMap::new(),
        other_network: Default::default(),
        unasked: Some(Permission::Allow),
    };
    let mut raised = |nodes: Vec<RecentEndpoint>| {
        shared
            .known
            .update(cx, |known, cx| known.seed(KnownState::reached(nodes), cx));
        cx.run_until_parked();
        let post = Notification {
            title: "ada".into(),
            ..Notification::default()
        };
        let mut center = center.lock();
        let (_, banner) = center.post("home#01010101", &settings, "chat", "Chat", post, 100);
        banner.expect("a banner").network
    };
    let home = node("home", 1);
    assert_eq!(raised(vec![home.clone()]), "");
    assert_eq!(raised(vec![home.clone(), node("away", 2)]), "home");
    assert_eq!(raised(vec![home]), "", "named with no other network left");
}

#[gpui_kit::test]
fn a_seat_is_handed_whether_a_node_said_which_account_the_key_holds(cx: &mut TestAppContext) {
    let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
    let on = (shared.session).read_with(cx, |session, _| session.get().clone());
    let told = [None, Some(None), Some(Some((20, "ada".to_owned())))];
    for account in told {
        let number = (account.as_ref()).map(|holds| holds.as_ref().map(|(number, _)| *number));
        let state = AccountState {
            key: KeySeat::Open("aa01".into()),
            account,
            ..AccountState::default()
        };
        (shared.account).update(cx, |held, cx| held.seed(state, None, None, cx));
        let handed = (shared.seats).read_with(cx, |seats, _| seats.props().clone());
        let expected = props(on.connected, &on.chain, "aa01", number, &on.connected_rpc);
        assert_eq!(handed, expected);
    }
}
