//! What is asked of which network and when, against a device whose answers the test sets, and what a
//! network this test plays (`played`) keeps of it.
use super::*;
use crate::enroll::{
    ELSEWHERE, KEY_MOVED, NO_KEY, UNOPENED, digest, made_for, signer, stands, unasked, unreached,
};
use conversations::{Block as Paragraph, SealedPost, group_id};
use ducktape_host::backend::RecentEndpoint;
use ducktape_host::locale::{Phrase, Tongue};
use ducktape_host::runtime::notify::{Opened, row_opens};
use ducktape_host::session::{AccountState, Chain, KnownState, SessionState, known_networks};
use futures::executor::block_on;
use gpui_kit::TestAppContext;
use mls_keys::mls_member::Member;
use noded_client::hex::hex_encode;
use push_role::{Registration, Routed};
use std::cell::RefCell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use wake::Sealing;

mod cards;
mod logos;
mod played;

const HOME: &str = "home#0a0a0a0a";
const AWAY: &str = "away#0b0b0b0b";
const FAR: &str = "far#0c0c0c0c";

fn phone_locked() -> Phrase {
    Phrase::as_is("the phone is locked")
}

#[derive(Default)]
struct Store {
    kept: Mutex<BTreeMap<String, Vec<u8>>>,
    reads: Mutex<Option<Phrase>>,
    writes: Mutex<Option<Phrase>>,
}

impl wake::Store for Store {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
        match self.reads.lock().unwrap().clone() {
            Some(refusal) => Err(refusal),
            None => Ok(self.kept.lock().unwrap().get(name).cloned()),
        }
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
        if let Some(refusal) = self.writes.lock().unwrap().clone() {
            return Err(refusal);
        }
        self.kept.lock().unwrap().insert(name.into(), value.into());
        Ok(())
    }
}

struct Handset {
    kind: Mutex<Kind>,
    address: Mutex<Option<Address>>,
    allowed: Mutex<Allowed>,
    asked: Arc<AtomicUsize>,
    moved: (async_channel::Sender<()>, async_channel::Receiver<()>),
    items: Arc<wake::OneByOne<Store>>,
    keeps_items: bool,
    reads_unwoken: bool,
    cards: Option<cards::Shelf>,
}

impl Default for Handset {
    fn default() -> Self {
        Self {
            kind: Mutex::new(Kind::Phone),
            address: Mutex::new(Some(apple("a1"))),
            allowed: Mutex::new(Allowed::Yes),
            asked: Arc::default(),
            moved: async_channel::bounded(1),
            items: Arc::default(),
            keeps_items: true,
            reads_unwoken: false,
            cards: None,
        }
    }
}

impl Device for Handset {
    fn kind(&self) -> Kind {
        *self.kind.lock().unwrap()
    }

    fn address(&self, _: RelayAt) -> rt::Fut<'static, Option<Address>> {
        Box::pin(std::future::ready(self.address.lock().unwrap().clone()))
    }

    fn allowed(&self) -> Allowed {
        *self.allowed.lock().unwrap()
    }

    fn moved(&self) -> async_channel::Receiver<()> {
        self.moved.1.clone()
    }

    fn items(&self) -> Option<Kept> {
        self.keeps_items.then(|| self.items.clone() as Kept)
    }

    fn reads_unwoken(&self) -> bool {
        self.reads_unwoken
    }

    fn shows_unread(&self) -> bool {
        true
    }

    fn shows_logos(&self) -> bool {
        true
    }

    fn cards(&self) -> Option<&dyn Cards> {
        Some(self.cards.as_ref()?)
    }

    fn show(&self, _: Woken) {}

    fn allow(&self) -> Option<Box<dyn Fn()>> {
        let asked = self.asked.clone();
        Some(Box::new(move || {
            asked.fetch_add(1, Ordering::Relaxed);
        }))
    }
}

fn apple(token: &str) -> Address {
    Address::Apple {
        token: token.into(),
        sandbox: false,
        voip: Some("v1".into()),
    }
}

fn node(url: &str, chain: Option<&str>) -> Listed {
    Listed {
        url: url.into(),
        chain: chain.map(str::to_owned),
        account: None,
    }
}

fn on(chain: &str, account: Option<u64>, key: &str) -> Reached {
    Reached {
        chain: chain.into(),
        account,
        key: key.into(),
        keyring: format!("{key}-ring"),
    }
}

fn want(chain: &str, account: u64, key: &str) -> Want {
    Want {
        chain: chain.into(),
        account,
        key: key.into(),
        keyring: format!("{key}-ring"),
        leaves: false,
    }
}

fn row(chain: &str, account: u64, key: &str) -> wake::Network {
    wake::Network {
        chain: chain.into(),
        network: chain.split('#').next().unwrap_or_default().into(),
        url: "http://127.0.0.1:9".into(),
        account,
        key: key.into(),
        keyring: format!("{key}-ring"),
        generation: 2,
        letters: [5; 32],
        reader: [6; 32],
        sealed: None,
    }
}

fn answered(reached: Reached) -> Node {
    Node {
        reached: Some(reached),
        ..Node::default()
    }
}

fn reached<const N: usize>(rows: [(&str, Reached); N]) -> BTreeMap<String, Node> {
    rows.map(|(url, reached)| (url.to_owned(), answered(reached)))
        .into()
}

#[test]
fn every_listed_network_this_device_has_an_account_on_is_asked_once() {
    let heard = reached([
        ("http://a", on(HOME, Some(15), "aa")),
        ("http://b", on(AWAY, Some(3), "bb")),
        ("http://b2", on(AWAY, Some(4), "b2")),
    ]);
    let listed = [
        node("http://a", Some(HOME)),
        node("http://b", Some(AWAY)),
        node("http://b2", None),
        node("http://c", Some(FAR)),
    ];
    let asked = wants(&listed, &heard, &[]);
    assert_eq!(asked, [want(HOME, 15, "aa"), want(AWAY, 3, "bb")]);
    for idle in [on(HOME, Some(15), ""), on(HOME, None, "ab")] {
        let heard = reached([("http://a", idle)]);
        let kept = [row(HOME, 15, "ab")];
        assert_eq!(wants(&listed[..1], &heard, &kept), []);
    }
}

#[test]
fn a_network_off_the_list_is_left_once_every_listed_node_said_its_chain() {
    let kept = [row(HOME, 15, "aa"), row(AWAY, 3, "bb")];
    let leaves = Want {
        leaves: true,
        ..want(AWAY, 3, "bb")
    };
    let unnamed = [node("http://a", Some(HOME)), node("http://b2", None)];
    assert_eq!(wants(&unnamed[..1], &reached([]), &kept), [leaves]);
    assert_eq!(wants(&unnamed, &reached([]), &kept), []);
    let its_own = reached([("http://b2", on(AWAY, None, ""))]);
    assert_eq!(wants(&unnamed, &its_own, &kept), []);
}

#[test]
fn an_account_is_no_longer_here_once_another_is_or_its_network_left_the_list() {
    let listed = [node("http://a", Some(HOME)), node("http://b2", None)];
    let gone = |listed: &[Listed], nodes: &BTreeMap<String, Node>| {
        let here = Here::of(listed, nodes);
        [(HOME, 15), (HOME, 16), (AWAY, 3)]
            .map(|(chain, account)| here.is_no_longer(chain, account))
    };
    let none = [false, false, false];
    assert_eq!(gone(&listed, &reached([])), none, "no node said anything");
    assert_eq!(gone(&listed[..1], &reached([])), [false, false, true]);
    let now = |account| reached([("http://a", on(HOME, account, "aa"))]);
    assert_eq!(gone(&listed, &now(Some(15))), [false, true, false]);
    assert_eq!(gone(&listed, &now(None)), none, "its enrollment stands too");
}

#[test]
fn a_node_that_missed_is_asked_again_only_once_something_moved() {
    let listed = [
        node("http://a", Some(HOME)),
        node("http://c", Some(FAR)),
        node("http://d", None),
    ];
    let mut nodes = reached([("http://a", on(HOME, Some(15), "aa"))]);
    let then = Moves { device: 1, list: 1 };
    assert_eq!(unheard(&listed, &nodes, then), ["http://c", "http://d"]);
    let missed = Node {
        after: then,
        ..Node::default()
    };
    nodes.insert("http://c".into(), missed);
    let asking = Node {
        asking: Some(Task::ready(())),
        ..Node::default()
    };
    nodes.insert("http://d".into(), asking);
    assert_eq!(unheard(&listed, &nodes, then), [""; 0]);
    for moved in [Moves { device: 2, ..then }, Moves { list: 2, ..then }] {
        assert_eq!(unheard(&listed, &nodes, moved), ["http://c"]);
    }
}

#[test]
fn a_node_that_knew_no_account_is_asked_again_once_a_window_found_one_there() {
    let none = Node {
        after: Moves::default(),
        ..answered(on(HOME, None, "aa"))
    };
    let nodes = BTreeMap::from([("http://a".to_owned(), none)]);
    let moved = Moves { device: 0, list: 1 };
    let mut listed = [node("http://a", Some(HOME))];
    assert_eq!(unheard(&listed, &nodes, moved), [""; 0], "it has none yet");
    listed[0].account = Some(15);
    assert_eq!(unheard(&listed, &nodes, moved), ["http://a"]);
    assert_eq!(unheard(&listed, &nodes, Moves::default()), [""; 0]);
}

#[test]
fn an_enrollment_stands_only_as_this_device_sealed_it_and_for_what() {
    let route = Routed {
        link: None,
        key: [7; 32],
        relay: RelayAt {
            at: "https://relay.example".into(),
            key: [8; 32],
            web: None,
        },
    };
    let address = apple("a1");
    let plain = row(HOME, 15, "aa");
    let sealed_for = made_for(&route, b"home", &address, &plain);
    let row = wake::Network {
        sealed: Some(Sealing {
            digest: digest(b"sealed"),
            made_for: sealed_for.clone(),
        }),
        ..plain.clone()
    };
    let held = |sealed: &[u8]| Registration {
        generation: 2,
        sender: [7; 32],
        order: 9,
        sealed: sealed.to_vec(),
    };
    assert!(stands(Some(&held(b"sealed")), &row, &sealed_for));
    assert!(!stands(None, &row, &sealed_for), "a retired one stood");
    assert!(
        !stands(Some(&held(b"another")), &row, &sealed_for),
        "one another device sealed stood"
    );
    assert!(
        !stands(Some(&held(b"sealed")), &plain, &sealed_for),
        "one this device keeps nothing of stood"
    );

    let another_relay = RelayAt {
        key: [9; 32],
        ..route.relay.clone()
    };
    let moved = [
        made_for(&route, b"home", &apple("a2"), &row),
        made_for(&route, b"hub", &address, &row),
        made_for(
            &Routed {
                key: [9; 32],
                ..route.clone()
            },
            b"home",
            &address,
            &row,
        ),
        made_for(
            &Routed {
                relay: another_relay,
                ..route.clone()
            },
            b"home",
            &address,
            &row,
        ),
        made_for(
            &route,
            b"home",
            &address,
            &wake::Network {
                generation: 3,
                ..plain.clone()
            },
        ),
        made_for(
            &route,
            b"home",
            &address,
            &wake::Network {
                letters: [4; 32],
                ..plain.clone()
            },
        ),
    ];
    for moved in moved {
        assert!(
            !stands(Some(&held(b"sealed")), &row, &moved),
            "one sealed for another token, relay, sender, network, generation or reader stood"
        );
    }
}

#[test]
fn an_enrollment_is_signed_with_the_kept_key_it_names_or_not_at_all() {
    let os = ducktape_host::contract::os();
    let named = |keyring: &str, key: &str| {
        let want = Want {
            keyring: keyring.into(),
            ..want(HOME, 15, key)
        };
        block_on(signer(&want)).map(|key| hex_encode(&key.public_key()))
    };
    let classical = ducktape_host::contract::testing::keep_classical_key_for_test("push-signer");
    let classical = hex_encode(&classical.public_key());
    assert_eq!(named("push-signer", &classical), Ok(classical.clone()));
    let moved = block_on(os.make_device_key("push-signer")).unwrap();
    let moved = hex_encode(&moved.public_key());
    for key in [&classical, &moved] {
        assert_eq!(named("push-signer", key).as_ref(), Ok(key));
    }
    let stopped = |why: Phrase| Err(Failed::Stopped(why));
    assert_eq!(named("push-signer", "ab"), stopped(KEY_MOVED));
    assert_eq!(named("push-no-key", "ab"), stopped(NO_KEY));
}

#[test]
fn a_refusal_stops_a_node_not_reached_is_missed_and_a_key_that_will_not_sign_is_the_device_s() {
    let refusal = abi::Refusal::new(abi::reason::UNAUTHORIZED, "no");
    let refused = noded_client::Error::Refused(refusal);
    assert!(matches!(unreached(refused), Failed::Stopped(_)));
    let another_page = noded_client::Error::NotANode { status: 403 };
    assert!(matches!(unreached(another_page), Failed::Missed(_)));
    let away = noded_client::Error::Unreachable(noded_client::words::own("no route"));
    let said = away.said();
    assert_eq!(unreached(away), Failed::Missed(said));
    let locked = noded_client::SignError(phone_locked());
    let locked = unasked(noded_client::Asked::Unsigned(locked));
    assert_eq!(locked, Failed::Device(phone_locked()));
}

#[tokio::test]
async fn a_network_keeps_one_reader_key_of_this_device_and_none_once_it_is_left() {
    let os = ducktape_host::contract::os();
    let key = os.make_device_key("push-settles").await;
    let asked = Want {
        keyring: "push-settles".into(),
        ..want(
            &played::chain(),
            15,
            &hex_encode(&key.unwrap().public_key()),
        )
    };
    let (url, network) = played::started();
    let device = Handset::default();
    let rows = Rows::new(device.items.clone());
    let settle = async |want: &Want| {
        let (url, tongue) = (Some(url.clone()), Tongue::ENGLISH);
        enroll::settle(&device, &rows, want, url, tongue).await
    };
    let took = || std::mem::take(&mut network.lock().unwrap().took);

    network.lock().unwrap().refuses = true;
    for _ in 0..2 {
        assert!(matches!(settle(&asked).await, Err(Failed::Stopped(_))));
    }
    assert_eq!(took(), ["add reader"], "a refused look left its key behind");

    network.lock().unwrap().refuses = false;
    assert_eq!(settle(&asked).await, Ok(Enrolled::On));
    assert_eq!(settle(&asked).await, Ok(Enrolled::On));
    assert_eq!(took(), ["enroll"]);

    network.lock().unwrap().routed = false;
    assert_eq!(settle(&asked).await, Ok(Enrolled::Off(Off::NoPush)));
    network.lock().unwrap().routed = true;
    assert_eq!(settle(&asked).await, Ok(Enrolled::On));
    assert_eq!(took(), [""; 0], "a route gone and back enrolled anew");

    let address = device.address.lock().unwrap().take();
    assert_eq!(settle(&asked).await, Ok(Enrolled::Off(Off::NoAddress)));
    *device.address.lock().unwrap() = address;
    assert_eq!(settle(&asked).await, Ok(Enrolled::On));
    assert_eq!(took(), ["unregister", "enroll"]);
    assert_eq!(network.lock().unwrap().readers.len(), 1);

    let leaves = Want {
        leaves: true,
        ..asked
    };
    let left = Ok(Enrolled::Off(Off::NoAccount));
    assert_eq!(settle(&leaves).await, left);
    assert_eq!(took(), ["unregister", "remove reader"]);
    assert_eq!(rows.all().await, Ok(Vec::new()));
    assert_eq!(settle(&leaves).await, left);
    assert_eq!(took(), [""; 0]);
}

#[tokio::test]
async fn a_network_that_answers_its_own_alone_is_asked_with_the_key_this_device_keeps() {
    let os = ducktape_host::contract::os();
    let key = os.make_device_key("push-inside").await.unwrap();
    let asked = Want {
        keyring: "push-inside".into(),
        ..want(&played::chain(), 15, &hex_encode(&key.public_key()))
    };
    let (url, network) = played::started();
    network.lock().unwrap().answers_alone = Some(key.public_key());
    let device = Handset::default();
    let rows = Rows::new(device.items.clone());
    let settle = async |want: &Want| {
        let (url, tongue) = (Some(url.clone()), Tongue::ENGLISH);
        enroll::settle(&device, &rows, want, url, tongue).await
    };
    assert_eq!(settle(&asked).await, Ok(Enrolled::On));
    assert_eq!(network.lock().unwrap().took, ["add reader", "enroll"]);

    let gone = Want {
        key: "ab".into(),
        leaves: true,
        ..asked
    };
    assert!(matches!(settle(&gone).await, Err(Failed::Stopped(_))));
    assert_eq!(
        rows.all().await,
        Ok(Vec::new()),
        "it stands where no key does"
    );
}

#[tokio::test]
async fn a_device_that_reads_unwoken_keeps_its_reader_key_where_no_push_reaches_it() {
    let os = ducktape_host::contract::os();
    let key = os.make_device_key("push-unwoken").await;
    let asked = Want {
        keyring: "push-unwoken".into(),
        ..want(
            &played::chain(),
            15,
            &hex_encode(&key.unwrap().public_key()),
        )
    };
    for reads_unwoken in [false, true] {
        let (url, network) = played::started();
        let device = Handset {
            reads_unwoken,
            ..Handset::default()
        };
        let rows = Rows::new(device.items.clone());
        let settle = async || {
            let (url, tongue) = (Some(url.clone()), Tongue::ENGLISH);
            enroll::settle(&device, &rows, &asked, url, tongue).await
        };
        let kept = async || rows.all().await.map(|rows| rows.len());
        let reads = usize::from(reads_unwoken);

        network.lock().unwrap().routed = false;
        assert_eq!(settle().await, Ok(Enrolled::Off(Off::NoPush)));
        assert_eq!(kept().await, Ok(reads));
        network.lock().unwrap().routed = true;
        let address = device.address.lock().unwrap().take();
        assert_eq!(settle().await, Ok(Enrolled::Off(Off::NoAddress)));
        assert_eq!(kept().await, Ok(reads));
        assert_eq!(network.lock().unwrap().readers.len(), reads);
        *device.address.lock().unwrap() = address;
        assert_eq!(settle().await, Ok(Enrolled::On));
        let took = std::mem::take(&mut network.lock().unwrap().took);
        assert_eq!(took, ["add reader", "enroll"]);
    }
}

#[tokio::test]
async fn a_key_that_waits_for_the_person_is_waited_for_and_never_asked_for() {
    use ducktape_host::contract::testing::{each_key_asks_for_test, keys_asked_for_test};
    let os = ducktape_host::contract::os();
    let key = os.make_device_key("push-asks").await;
    let asked = Want {
        keyring: "push-asks".into(),
        ..want(
            &played::chain(),
            15,
            &hex_encode(&key.unwrap().public_key()),
        )
    };
    let (url, network) = played::started();
    let device = Handset::default();
    let rows = Rows::new(device.items.clone());
    let settle = async || {
        let (url, tongue) = (Some(url.clone()), Tongue::ENGLISH);
        enroll::settle(&device, &rows, &asked, url, tongue).await
    };

    each_key_asks_for_test(true);
    let waits = Failed::Missed(UNOPENED);
    assert_eq!(settle().await.as_ref(), Err(&waits));
    assert_eq!(enroll::reach(url.clone()).await.as_ref(), Err(&waits));
    assert_eq!(rows.all().await, Ok(Vec::new()));
    assert_eq!(network.lock().unwrap().took, [""; 0]);
    each_key_asks_for_test(false);
    assert_eq!(settle().await, Ok(Enrolled::On), "the person answered");
    assert_eq!(keys_asked_for_test(), [""; 0], "a push asked the person");
}

/// A device enrolled with the played network by a key it keeps as `name`.
async fn on_the_played(name: &str) -> (Handset, wake::Network, Arc<Mutex<played::Played>>) {
    let key = ducktape_host::contract::os().make_device_key(name).await;
    let (url, network) = played::started();
    let device = Handset::default();
    let chain = played::chain();
    let kept = wake::Network {
        url,
        keyring: name.into(),
        network: "home".into(),
        ..row(&chain, 15, &hex_encode(&key.unwrap().public_key()))
    };
    let made = kept.clone();
    let rows = Rows::new(device.items.clone());
    rows.keep(&chain, |_| made).await.unwrap();
    (device, kept, network)
}

#[tokio::test]
async fn what_is_typed_on_a_notice_is_sent_as_this_account_to_the_program_that_gave_it() {
    let (device, kept, network) = on_the_played("push-answers").await;
    let chain = kept.chain.clone();
    let answer = async |chain: &str| {
        let items = device.items.clone();
        answer(&*items, &format!("{chain}/43"), "on my way").await
    };

    network.lock().unwrap().told = Some(played::told(Some(vec![7, 1])));
    assert_eq!(answer(&chain).await, Ok(()));
    let typed = [vec![7, 1], abi::encode(&"on my way".to_owned())].concat();
    let said = std::mem::take(&mut network.lock().unwrap().said);
    assert_eq!(said, [typed]);

    network.lock().unwrap().told = Some(played::told(None));
    assert!(answer(&chain).await.is_err(), "it was answered already");
    assert!(answer(AWAY).await.is_err(), "a network this device left");
    let elsewhere = wake::Network {
        chain: FAR.into(),
        ..kept
    };
    let rows = Rows::new(device.items.clone());
    rows.keep(FAR, |_| elsewhere).await.unwrap();
    network.lock().unwrap().told = Some(played::told(Some(vec![7, 1])));
    assert!(answer(FAR).await.is_err(), "its node serves another");
    assert!(network.lock().unwrap().said.is_empty());
}

#[tokio::test]
async fn a_press_sends_its_op_as_this_account_to_the_program_that_showed_it() {
    let (device, kept, network) = on_the_played("push-presses").await;
    let press = async |chain: &str, op: &str| {
        let items = device.items.clone();
        press(&*items, chain, "org/talk", op).await
    };
    assert_eq!(press(&kept.chain, "0701").await, Ok(()));
    let said = std::mem::take(&mut network.lock().unwrap().said);
    assert_eq!(said, [vec![7, 1]]);
    assert!(press(&kept.chain, "no op").await.is_err());
    assert!(
        press(AWAY, "0701").await.is_err(),
        "a network this device left"
    );
    assert!(network.lock().unwrap().said.is_empty());
}

#[tokio::test]
async fn a_network_whose_node_cannot_be_reached_is_left_once_it_can() {
    let device = Handset::default();
    let rows = Rows::new(device.items.clone());
    let kept = row(HOME, 15, "aa");
    let row = kept.clone();
    rows.keep(HOME, |_| row).await.unwrap();
    let leaves = Want {
        leaves: true,
        ..want(HOME, 15, "aa")
    };
    let missed = enroll::settle(&device, &rows, &leaves, None, Tongue::ENGLISH).await;
    assert!(matches!(missed, Err(Failed::Missed(_))), "{missed:?}");
    assert_eq!(rows.all().await, Ok(vec![kept]));
}

#[tokio::test]
async fn a_store_that_refuses_is_what_failed_and_the_network_hears_of_no_key_it_did_not_keep() {
    let os = ducktape_host::contract::os();
    let key = os.make_device_key("push-refused").await;
    let asked = Want {
        keyring: "push-refused".into(),
        ..want(
            &played::chain(),
            15,
            &hex_encode(&key.unwrap().public_key()),
        )
    };
    let (url, network) = played::started();
    let device = Handset::default();
    let rows = Rows::new(device.items.clone());
    let settle = async || {
        let (url, tongue) = (Some(url.clone()), Tongue::ENGLISH);
        enroll::settle(&device, &rows, &asked, url, tongue).await
    };
    let refused = Err(Failed::Device(phone_locked()));

    *device.items.store.writes.lock().unwrap() = Some(phone_locked());
    assert_eq!(settle().await, refused);
    *device.items.store.reads.lock().unwrap() = Some(phone_locked());
    assert_eq!(settle().await, refused);
    assert_eq!(network.lock().unwrap().took, [""; 0]);

    *device.items.store.reads.lock().unwrap() = None;
    *device.items.store.writes.lock().unwrap() = None;
    assert_eq!(settle().await, Ok(Enrolled::On));
}

fn endpoint(url: &str) -> RecentEndpoint {
    RecentEndpoint {
        url: url.into(),
        network: "away".into(),
        genesis: Some([11; 32]),
        ..Default::default()
    }
}

/// A registrar that keeps nothing and has started what is due for a list of `nodes`, the first one's
/// network, and its device. No look lands but as the test says.
fn registrar(
    nodes: Vec<RecentEndpoint>,
    cx: &mut TestAppContext,
) -> (Entity<Registrar>, KnownNetwork, Arc<Handset>) {
    registrar_of(Handset::default(), nodes, cx)
}

fn registrar_of(
    device: Handset,
    nodes: Vec<RecentEndpoint>,
    cx: &mut TestAppContext,
) -> (Entity<Registrar>, KnownNetwork, Arc<Handset>) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let shared = cx.update(|cx| Shared::for_test(Default::default(), Default::default(), cx));
    let known = KnownState::reached(nodes);
    let network = known_networks(&known.networks).remove(0);
    shared.known.update(cx, |entity, cx| entity.seed(known, cx));
    let device = Arc::new(device);
    let handed = device.clone();
    let registrar = cx.update(|cx| Registrar::start(shared, handed, cx));
    registrar.update(cx, |this, cx| this.start_due(&[], cx));
    (registrar, network, device)
}

const NODE: &str = "http://127.0.0.1:1";
const IN_HAND: &str = "http://127.0.0.1:2";

#[gpui_kit::test]
fn a_refusal_stands_until_something_it_was_asked_for_moves(cx: &mut TestAppContext) {
    let (registrar, network, _) = registrar(vec![endpoint(NODE)], cx);
    let refused = want(&network.chain().unwrap(), 3, "bb");
    registrar.update(cx, |this, cx| {
        this.settle(refused.clone(), cx);
        assert_eq!(this.notices(&network), Notices::Setting);
        this.settled(
            &refused.chain,
            Err(Failed::Stopped(Phrase::as_is("no"))),
            cx,
        );
        let said = Notices::Off(Off::Refused(Phrase::as_is("no")));
        assert_eq!(this.notices(&network), said);
        assert!(!this.is_due(&refused));
        let another_key = want(&refused.chain, 3, "cc");
        assert!(this.is_due(&another_key), "another key and it stood");
        this.inputs = None;
        this.sync(cx);
        assert!(this.is_due(&refused), "the list moved and it stood");
    });
}

#[gpui_kit::test]
fn an_enrollment_stands_until_the_device_moves(cx: &mut TestAppContext) {
    let (registrar, network, _) = registrar(vec![endpoint(NODE)], cx);
    let asked = want(&network.chain().unwrap(), 3, "bb");
    registrar.update(cx, |this, cx| {
        this.settle(asked.clone(), cx);
        this.settled(&asked.chain, Ok(Enrolled::On), cx);
        assert_eq!(this.notices(&network), Notices::On);
        this.inputs = None;
        this.sync(cx);
        assert!(!this.is_due(&asked), "the list moved and it was due");
        this.look_again(cx);
        assert!(this.is_due(&asked), "looked again and it was not due");
    });
}

#[gpui_kit::test]
fn a_route_chosen_while_the_app_is_open_is_looked_at_then_and_one_chosen_behind_in_front(
    cx: &mut TestAppContext,
) {
    let (registrar, _, device) = registrar(vec![endpoint(NODE)], cx);
    *device.items.store.reads.lock().unwrap() = Some(phone_locked());
    let answering = Rc::new(RefCell::new(None));
    let asked = answering.clone();
    let follow = move || {
        let (tell, answers) = StandingAnswer::played();
        *asked.borrow_mut() = Some(answers);
        tell
    };
    let routes = follow();
    let shared = registrar.update(cx, |this, _| {
        this.answering = Rc::new(move |_, program| {
            assert_eq!(program, "org/push");
            answering.borrow_mut().take()
        });
        this.shared.clone()
    });
    shared.session.update(cx, |session, cx| {
        let in_hand = SessionState {
            connected: true,
            connected_rpc: IN_HAND.into(),
            chain: HOME.into(),
            ..SessionState::default()
        };
        session.seed(in_hand, cx);
    });
    registrar.update(cx, |this, _| {
        let here = answered(on(HOME, Some(15), "aa"));
        this.nodes.insert(IN_HAND.into(), here);
    });
    shared.chain.update(cx, |chain, cx| {
        let node = Some(played::status());
        chain.set(
            Chain {
                node,
                ..Chain::default()
            },
            cx,
        );
    });

    let home = want(HOME, 15, "aa");
    let looked = |cx: &mut TestAppContext| {
        registrar.update(cx, |this, cx| {
            this.settle(home.clone(), cx);
            this.settled(HOME, Ok(Enrolled::Off(Off::NoPush)), cx);
            assert!(!this.is_due(&home), "nothing moved and it was due");
        });
    };
    let due = |cx: &mut TestAppContext| {
        cx.run_until_parked();
        registrar.read_with(cx, |this, _| this.is_due(&home))
    };
    looked(cx);
    let none = Some(b"none".to_vec());
    routes.send_replace(none.clone());
    assert!(due(cx), "a route chosen before it was heard was missed");
    looked(cx);
    routes.send_replace(none.clone());
    assert!(!due(cx), "the same answer was looked at again");
    let chosen = Some(b"chosen".to_vec());
    for moved in [chosen.clone(), None, chosen.clone()] {
        routes.send_replace(moved);
        assert!(due(cx), "a moved route was not looked at");
        looked(cx);
    }

    cx.update(|cx| cx.set_global(Backgrounded(true)));
    cx.run_until_parked();
    assert!(routes.is_closed(), "a route was heard behind");
    let routes = follow();
    cx.update(|cx| cx.set_global(Backgrounded(false)));
    assert!(due(cx), "one chosen behind was not looked at in front");
    looked(cx);
    routes.send_replace(chosen);
    assert!(!due(cx), "what the look in front read was looked at again");
    routes.send_replace(none);
    assert!(due(cx), "a route taken back was not looked at");
}

#[gpui_kit::test]
async fn a_push_that_comes_with_the_app_closed_speaks_the_language_chosen_in_it(
    cx: &mut TestAppContext,
) {
    let (registrar, _, device) = registrar(vec![endpoint(NODE)], cx);
    for (chosen, elsewhere) in [("ko", "en"), ("en", "ko")] {
        cx.update(|cx| ducktape_host::locale::choose(Some(chosen), cx));
        cx.run_until_parked();
        let kept = registrar.update(cx, |this, _| {
            std::mem::replace(&mut this.speaking, Task::ready(()))
        });
        kept.await;
        let spoken = wake::opened(&*device.items, "a letter", elsewhere).await;
        let unspoken = wake::OneByOne::<Store>::default();
        let chosen = wake::opened(&unspoken, "a letter", chosen).await;
        assert_eq!(spoken.body, chosen.body);
    }
}

#[gpui_kit::test]
async fn what_was_lent_to_the_account_before_goes_at_the_first_look_the_store_lets_it(
    cx: &mut TestAppContext,
) {
    let (registrar, network, device) = registrar(vec![endpoint(NODE)], cx);
    let chain = network.chain().unwrap();
    for account in [3, 4] {
        let lent = wake::lend(&*device.items, &chain, account, &[7], Some(vec![1]));
        lent.await.unwrap();
    }
    let store = &device.items.store;
    let lent = || {
        let kept = store.kept.lock().unwrap();
        [3, 4].map(|account| kept[&format!("push-lent:{chain}:{account}:07")] == [1])
    };
    let looked = |this: &mut Registrar| std::mem::replace(&mut this.reading, Task::ready(()));
    *store.writes.lock().unwrap() = Some(phone_locked());
    let look = registrar.update(cx, |this, cx| {
        this.heard(NODE, Ok(on(&chain, Some(4), "bb")), cx);
        looked(this)
    });
    look.await;
    assert_eq!(lent(), [true, true]);
    *store.writes.lock().unwrap() = None;
    let look = registrar.update(cx, |this, cx| {
        this.look_again(cx);
        looked(this)
    });
    look.await;
    assert_eq!(lent(), [false, true]);
}

#[test]
fn what_a_view_lent_opens_what_is_said_to_its_account_on_its_network_until_it_is_taken_back() {
    const ROOM: &str = "dm-3-4";
    let member = |account| Member::new(b"home", account, group_id).unwrap();
    let (mut ada, mut here) = (member(3), member(4));
    ada.found(ROOM).unwrap();
    let package = here.key_package(false).unwrap();
    let (_, welcome) = ada.propose(ROOM, &[package], &[]).unwrap();
    ada.settle(ROOM, true).unwrap();
    here.join(ROOM, &welcome.unwrap()).unwrap();
    let post = SealedPost {
        message_id: "lunch-1".into(),
        said: vec![Paragraph::paragraph("is this ready?")].into(),
    };
    let said = SealedNotice {
        account: 4,
        form: SealedPost::FORM.into(),
        message: ada.say(ROOM, &borsh::to_vec(&post).unwrap()).unwrap(),
        by: Some(3),
        item: "lunch-1".into(),
    };

    let lending = LentIn::while_it_runs();
    let lend = |reader| {
        block_on(lending.lend(Lent {
            chain: HOME.into(),
            account: 4,
            group: group_id(b"home", ROOM),
            reader,
        }))
    };
    let opened = |chain: &str, account| {
        let said = SealedNotice {
            account,
            ..said.clone()
        };
        block_on(lending.open(chain.into(), said)).map(|opened| (opened.by, opened.text))
    };
    assert_eq!(opened(HOME, 4), None, "nothing was lent");
    lend(Some(here.reader(ROOM).unwrap())).unwrap();
    let words = (None, "is this ready?".to_owned());
    assert_eq!(opened(HOME, 4), Some(words));
    assert_eq!([opened(HOME, 5), opened(AWAY, 4)], [None, None]);
    lend(None).unwrap();
    assert_eq!(opened(HOME, 4), None);
}

#[gpui_kit::test]
async fn a_push_that_comes_with_the_app_closed_names_its_network_as_the_app_does(
    cx: &mut TestAppContext,
) {
    let (registrar, network, device) = registrar(vec![endpoint(NODE)], cx);
    let kept = async |cx: &mut TestAppContext| -> BTreeMap<String, String> {
        cx.run_until_parked();
        let speaking = registrar.update(cx, |this, _| {
            std::mem::replace(&mut this.speaking, Task::ready(()))
        });
        speaking.await;
        let names = device.items.get("push-names").await.unwrap().unwrap();
        serde_json::from_slice(&names).unwrap()
    };
    assert_eq!(kept(cx).await, BTreeMap::new());
    let another = RecentEndpoint {
        genesis: Some([12; 32]),
        ..endpoint("http://127.0.0.1:2")
    };
    for (nodes, name) in [
        (vec![endpoint(NODE), another], Some(AWAY)),
        (vec![endpoint(NODE)], None),
    ] {
        registrar.update(cx, |this, cx| {
            let known = KnownState::reached(nodes);
            this.shared
                .known
                .update(cx, |entity, cx| entity.seed(known, cx));
        });
        let names = kept(cx).await;
        let named = names.get(&network.chain().unwrap()).map(String::as_str);
        assert_eq!(named, name);
    }
}

#[gpui_kit::test]
async fn what_shows_a_network_with_the_app_closed_is_drawn_in_the_highlight_chosen_in_it(
    cx: &mut TestAppContext,
) {
    use design::look::Highlight;
    let (registrar, _, device) = registrar(vec![endpoint(NODE)], cx);
    let kept = async |cx: &mut TestAppContext| {
        cx.run_until_parked();
        let speaking = registrar.update(cx, |this, _| {
            std::mem::replace(&mut this.speaking, Task::ready(()))
        });
        speaking.await;
        wake::highlight(&*device.items).await.unwrap()
    };
    let usual = Own {
        light: 0x285BF5,
        dark: 0x86A4FF,
    };
    assert_eq!(kept(cx).await, usual, "PanelView.swift falls back to it");
    for (highlight, is_usual) in [(Highlight::Pink, false), (Highlight::Blue, true)] {
        registrar.update(cx, |this, cx| {
            this.shared.prefs.update(cx, |prefs, cx| {
                let look = prefs.get().look;
                prefs.set_look(design::Look { highlight, ..look }, cx);
            });
        });
        assert_eq!(kept(cx).await == usual, is_usual, "{highlight:?}");
    }
}

#[gpui_kit::test]
async fn what_is_unread_stands_for_a_network_kept_after_its_last_notice(cx: &mut TestAppContext) {
    center().lock().hold(AWAY);
    let (registrar, _, device) = registrar(vec![endpoint(NODE)], cx);
    let stood = async |cx: &mut TestAppContext| {
        let taken = |task: &mut Task<()>| std::mem::replace(task, Task::ready(()));
        let look = registrar.update(cx, |this, _| taken(&mut this.reading));
        look.await;
        let standing = registrar.update(cx, |this, _| taken(&mut this.standing));
        standing.await;
        let stood = device.items.get(&format!("talks-standing:{AWAY}")).await;
        stood.unwrap().is_some()
    };
    assert!(!stood(cx).await, "it stands for a network not kept here");
    let rows = Rows::new(device.items.clone());
    rows.keep(AWAY, |_| row(AWAY, 15, "aa")).await.unwrap();
    registrar.update(cx, |this, cx| {
        this.settled(AWAY, Ok(Enrolled::On), cx);
    });
    assert!(stood(cx).await, "it waits for the next notice");
}

#[gpui_kit::test]
fn what_moves_during_a_look_is_looked_at_once_it_lands(cx: &mut TestAppContext) {
    let (registrar, network, _) = registrar(vec![endpoint(NODE)], cx);
    let asked = want(&network.chain().unwrap(), 3, "bb");
    registrar.update(cx, |this, cx| {
        let nodes = |this: &Registrar| {
            let (listed, _) = this.inputs.clone().unwrap();
            unheard(&listed, &this.nodes, this.moved)
        };
        this.settle(asked.clone(), cx);
        this.look_again(cx);
        assert!(!this.is_due(&asked), "two looks at one network at once");
        assert_eq!(nodes(this), [""; 0], "one node asked twice at once");
        this.settled(&asked.chain, Ok(Enrolled::On), cx);
        assert!(this.is_due(&asked), "what moved meanwhile was forgotten");
        this.heard(NODE, Err(Failed::Missed(Phrase::as_is("no route"))), cx);
        assert_eq!(nodes(this), [NODE], "what moved meanwhile was forgotten");
        this.reach(NODE.into(), cx);
        this.heard(NODE, Err(Failed::Missed(Phrase::as_is("no route"))), cx);
        assert_eq!(nodes(this), [""; 0]);
    });
}

#[gpui_kit::test]
fn a_network_that_does_not_answer_holds_up_no_other(cx: &mut TestAppContext) {
    const OTHER: &str = "http://127.0.0.1:2";
    let other = RecentEndpoint {
        network: "far".into(),
        genesis: Some([12; 32]),
        ..endpoint(OTHER)
    };
    let (registrar, _, _) = registrar(vec![endpoint(NODE), other], cx);
    let kept = [row(HOME, 15, "aa"), row(AWAY, 3, "bb")];
    registrar.update(cx, |this, cx| {
        for url in [NODE, OTHER] {
            assert!(this.nodes[url].asking.is_some(), "{url} waits its turn");
        }
        for url in [NODE, OTHER] {
            this.heard(url, Ok(on(url, None, "")), cx);
        }
        this.start_due(&kept, cx);
        for chain in [HOME, AWAY] {
            assert!(this.looks.contains_key(chain), "{chain} waits its turn");
        }
        this.settled(AWAY, Ok(Enrolled::Off(Off::NoAccount)), cx);
        assert!(this.looks.contains_key(HOME));
        assert!(!this.looks.contains_key(AWAY));
    });
}

#[gpui_kit::test]
fn a_person_reads_what_the_phone_refuses_once_and_of_a_network_only_what_is_its_own(
    cx: &mut TestAppContext,
) {
    let (registrar, network, device) = registrar(vec![endpoint(NODE)], cx);
    let asked = want(&network.chain().unwrap(), 3, "bb");
    let settled = |notices: Notices| Held {
        want: asked.clone(),
        notices,
        after: Moves::default(),
        rerouted: false,
    };
    let refused = |this: &Registrar| -> Vec<_> {
        let refused = this.refused(Tongue::brought("ko")).into_iter();
        let press = |refused: &Refused| Some(refused.press.as_ref()?.0.to_string());
        let said = refused.map(|refused| (refused.title.to_string(), press(&refused)));
        said.collect()
    };
    registrar.update(cx, |this, _| {
        assert_eq!(this.own(&network), Some(Notices::Setting));
        this.nodes.insert(NODE.into(), Node::default());
        assert_eq!(this.own(&network), Some(Notices::Waiting));
        this.nodes
            .insert(NODE.into(), answered(on(&asked.chain, None, "bb")));
        let no_account = Some(Notices::Off(Off::NoAccount));
        assert_eq!(this.own(&network), no_account);
        this.held.insert(asked.chain.clone(), settled(Notices::On));
        assert_eq!(this.own(&network), Some(Notices::On));
        assert!(refused(this).is_empty());
        for (allowed, title, press) in [
            (
                Allowed::No,
                "이 휴대폰에서 Ducktape 알림이 꺼져 있습니다",
                "휴대폰 설정 열기",
            ),
            (
                Allowed::Unasked,
                "이 휴대폰이 아직 Ducktape 알림을 허용하지 않았습니다",
                "허용",
            ),
        ] {
            *device.allowed.lock().unwrap() = allowed;
            assert_eq!(refused(this), [(title.to_owned(), Some(press.to_owned()))]);
            for untrue in [
                Notices::On,
                Notices::Setting,
                Notices::Waiting,
                Notices::Off(Off::NoAddress),
            ] {
                this.held
                    .insert(asked.chain.clone(), settled(untrue.clone()));
                assert_eq!(
                    this.own(&network),
                    None,
                    "{untrue:?} said of a network this phone hears nothing of"
                );
            }
            let no_push = Notices::Off(Off::NoPush);
            this.held
                .insert(asked.chain.clone(), settled(no_push.clone()));
            assert_eq!(this.own(&network), Some(no_push));
            let refused = this.refused(Tongue::ENGLISH);
            let promised = refused[0].body.to_string();
            assert!(!promised.contains("closed"), "{promised}");
        }
    });
}

fn has_an_account(shared: &Shared, cx: &mut TestAppContext) {
    shared.account.update(cx, |account, cx| {
        let found = AccountState {
            account: Some(Some((3, "ada".into()))),
            ..AccountState::default()
        };
        account.seed(found, None, None, cx);
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_phone_asks_whether_notices_show_once_the_person_has_an_account_and_not_before(
    cx: &mut TestAppContext,
) {
    let (registrar, _, device) = registrar(vec![endpoint(NODE)], cx);
    let shared = registrar.read_with(cx, |this, _| this.shared.clone());
    let looks_again =
        |cx: &mut TestAppContext| registrar.update(cx, |this, cx| this.look_again(cx));
    *device.allowed.lock().unwrap() = Allowed::Unasked;
    looks_again(cx);
    let asked = || device.asked.load(Ordering::Relaxed);
    assert_eq!(asked(), 0, "asked one with no account");
    has_an_account(&shared, cx);
    assert_eq!(asked(), 1);
    looks_again(cx);
    assert_eq!(asked(), 1, "asked over a question that stands");
    let offers = shared.notifications.read_with(cx, |notifications, _| {
        notifications.rows_where(|entry| entry.tag == UNASKED)
    });
    assert!(offers.is_empty(), "a notice offers what was asked");
}

#[gpui_kit::test]
fn a_mac_with_no_store_of_its_widgets_asks_too_and_says_of_itself_alone_what_it_refuses(
    cx: &mut TestAppContext,
) {
    let mac = Handset {
        kind: Mutex::new(Kind::Mac),
        allowed: Mutex::new(Allowed::Unasked),
        keeps_items: false,
        ..Handset::default()
    };
    let (registrar, network, device) = registrar_of(mac, vec![endpoint(NODE)], cx);
    let shared = registrar.read_with(cx, |this, _| this.shared.clone());
    let asked = || device.asked.load(Ordering::Relaxed);
    assert_eq!(asked(), 0, "asked one with no account");
    has_an_account(&shared, cx);
    assert_eq!(asked(), 1, "the first call would meet the question");
    for (allowed, title, press) in [
        (Allowed::Yes, None, None),
        (
            Allowed::No,
            Some("Ducktape notifications are off on this Mac"),
            Some("Open System Settings"),
        ),
        (
            Allowed::Unasked,
            Some("This Mac has not allowed Ducktape notifications yet"),
            Some("Allow"),
        ),
    ] {
        *device.allowed.lock().unwrap() = allowed;
        registrar.update(cx, |this, cx| {
            this.look_again(cx);
            let refused = this.refused(Tongue::ENGLISH);
            let first = refused.first();
            let said = first.map(|refused| refused.title.to_string());
            assert_eq!(said.as_deref(), title);
            let said = first.and_then(|refused| Some(refused.press.as_ref()?.0.to_string()));
            assert_eq!(said.as_deref(), press);
            assert!(refused.len() < 2 && this.said(cx).is_empty());
            assert_eq!(this.own(&network), None, "no network's come to a Mac");
        });
    }
    assert_eq!(asked(), 1, "asked over a question that stands");
}

#[gpui_kit::test]
fn a_person_with_an_account_is_offered_notices_nobody_asked_them_about_until_they_answer(
    cx: &mut TestAppContext,
) {
    let (registrar, _, device) = registrar(vec![endpoint(NODE)], cx);
    *device.kind.lock().unwrap() = Kind::Browser;
    let shared = registrar.read_with(cx, |this, _| this.shared.clone());
    let offers = |cx: &mut TestAppContext| -> Vec<_> {
        shared.notifications.read_with(cx, |notifications, _| {
            let rows = notifications.rows_where(|entry| entry.tag == UNASKED);
            rows.iter().map(|row| (row.id, row.read)).collect()
        })
    };
    let looks_again =
        |cx: &mut TestAppContext| registrar.update(cx, |this, cx| this.look_again(cx));
    let answers = |allowed: Allowed, cx: &mut TestAppContext| {
        *device.allowed.lock().unwrap() = allowed;
        looks_again(cx);
    };
    answers(Allowed::Unasked, cx);
    assert!(offers(cx).is_empty(), "offered to one with no account");
    has_an_account(&shared, cx);
    let [(row, false)] = offers(cx)[..] else {
        panic!("not one unread offer: {:?}", offers(cx));
    };
    assert_eq!(device.asked.load(Ordering::Relaxed), 0, "asked unpressed");

    let opened = shared
        .notifications
        .update(cx, |notifications, cx| notifications.open(row, cx));
    let opens = row_opens(HOME.into(), opened.unwrap(), None);
    assert!(matches!(opens, Some(Opened::WhetherNoticesShow)));
    registrar.update(cx, |this, cx| this.allow(cx));
    assert_eq!(device.asked.load(Ordering::Relaxed), 1);
    looks_again(cx);
    assert_eq!(
        offers(cx),
        [(row, true)],
        "one closed unanswered goes or is new"
    );

    let center = shared
        .notifications
        .read_with(cx, |it, _| it.center().clone());
    center.lock().withdraw_host(UNASKED);
    looks_again(cx);
    assert!(offers(cx).is_empty(), "one the person cleared came back");

    for answer in [Allowed::Yes, Allowed::No] {
        let [title, body] = notices::offered();
        center.lock().post_host(title, body, UNASKED, 1);
        answers(answer, cx);
        assert!(offers(cx).is_empty(), "still offered after {answer:?}");
    }
}

#[test]
fn a_list_says_in_a_word_what_keeps_an_accounts_notices_from_coming_and_nothing_while_all_is_well()
{
    for (notices, brief) in [
        (Notices::On, None),
        (Notices::Setting, None),
        (Notices::Waiting, Some("응답하지 않습니다")),
        (Notices::Off(Off::NoPush), Some("알림이 오지 않습니다")),
        (Notices::Off(Off::NoAccount), None),
    ] {
        assert_eq!(notices.brief(Tongue::brought("ko")).as_deref(), brief);
    }
}

#[gpui_kit::test]
fn a_store_that_refuses_is_said_once_of_this_phone_and_never_as_a_network_that_is_silent(
    cx: &mut TestAppContext,
) {
    let (registrar, network, device) = registrar(vec![endpoint(NODE)], cx);
    let asked = want(&network.chain().unwrap(), 3, "bb");
    let locked = || Failed::Device(phone_locked());
    let says = |this: &Registrar| -> Vec<_> {
        let refused = this.refused(Tongue::ENGLISH).into_iter();
        let said = refused.map(|said| (said.title.to_string(), said.body.to_string()));
        said.collect()
    };
    let alone = [(
        "Notifications could not be set up on this phone".to_owned(),
        format!(
            "Ducktape asks this device's secure storage again each time you open it. What it said: {}",
            phone_locked().english()
        ),
    )];
    registrar.update(cx, |this, cx| {
        this.read(Err(phone_locked()), cx);
        assert_eq!((says(this), this.own(&network)), (alone.to_vec(), None));
        this.read(Ok(Vec::new()), cx);
        assert!(says(this).is_empty(), "said after the store answered");

        this.heard(NODE, Err(locked()), cx);
        assert_eq!((says(this), this.own(&network)), (alone.to_vec(), None));
        this.heard(NODE, Err(Failed::Missed(Phrase::as_is("no route"))), cx);
        assert!(says(this).is_empty());
        assert_eq!(this.own(&network), Some(Notices::Waiting));

        this.settle(asked.clone(), cx);
        this.settled(&asked.chain, Err(locked()), cx);
        assert_eq!((says(this), this.own(&network)), (alone.to_vec(), None));
        *device.allowed.lock().unwrap() = Allowed::No;
        assert_eq!(says(this).len(), 2, "one refusal hid the other");
        assert!(!this.is_due(&asked));
        this.look_again(cx);
        assert!(this.is_due(&asked), "the app came in front and it stood");

        this.settle(asked.clone(), cx);
        this.settled(&asked.chain, Ok(Enrolled::On), cx);
        assert_eq!(says(this).len(), 1);
    });
}

#[gpui_kit::test]
fn what_was_said_of_a_network_goes_with_what_is_asked_of_it(cx: &mut TestAppContext) {
    let (registrar, network, _) = registrar(vec![endpoint(NODE)], cx);
    let chain = network.chain().unwrap();
    let asked = want(&chain, 3, "bb");
    let refusals = |this: &Registrar| this.refused(Tongue::ENGLISH).len();
    registrar.update(cx, |this, cx| {
        let listed = this.inputs.clone();
        let locked = || Err(Failed::Device(phone_locked()));
        this.heard(NODE, Ok(on(&chain, Some(3), "bb")), cx);
        this.settle(asked.clone(), cx);
        this.settled(&chain, locked(), cx);
        this.start_due(&[], cx);
        assert_eq!(refusals(this), 1, "a listed network's went");
        this.inputs = Some((Vec::new(), None));
        this.start_due(&[], cx);
        assert_eq!(refusals(this), 0, "a network that was left still says it");

        this.inputs = listed;
        this.settle(asked.clone(), cx);
        this.inputs = Some((Vec::new(), None));
        this.start_due(&[row(&chain, 3, "bb")], cx);
        assert!(this.held.contains_key(&chain), "one still to be left went");
        this.start_due(&[], cx);
        assert!(!this.is_due(&asked), "two looks at one network at once");
        this.settled(&chain, locked(), cx);
        assert_eq!(refusals(this), 0, "a look nothing asks for was heard");
        assert!(this.is_due(&asked));
    });
}

#[gpui_kit::test]
fn a_network_this_device_lost_its_account_on_says_so(cx: &mut TestAppContext) {
    let (registrar, network, _) = registrar(vec![endpoint(NODE)], cx);
    let chain = network.chain().unwrap();
    let on_again = |this: &mut Registrar, cx: &mut Context<Registrar>| {
        this.heard(NODE, Ok(on(&chain, Some(3), "bb")), cx);
        this.settle(want(&chain, 3, "bb"), cx);
        this.settled(&chain, Ok(Enrolled::On), cx);
        assert_eq!(this.own(&network), Some(Notices::On));
        this.heard(NODE, Ok(on(&chain, None, "bb")), cx);
    };
    registrar.update(cx, |this, cx| {
        on_again(this, cx);
        this.read(Ok(Vec::new()), cx);
        assert_eq!(this.own(&network), Some(Notices::Off(Off::NoAccount)));
        on_again(this, cx);
        this.read(Err(phone_locked()), cx);
        assert_eq!(
            this.own(&network),
            None,
            "a store not read kept the old line"
        );
    });
}

#[gpui_kit::test]
fn an_account_not_read_yet_takes_nothing_from_what_the_node_said(cx: &mut TestAppContext) {
    let (registrar, network, _) = registrar(vec![endpoint(NODE)], cx);
    let here = on(&network.chain().unwrap(), Some(3), "bb");
    let shared = registrar.update(cx, |this, cx| {
        this.heard(NODE, Ok(here.clone()), cx);
        this.shared.clone()
    });
    shared.session.update(cx, |session, cx| {
        let in_hand = SessionState {
            connected: true,
            connected_rpc: NODE.into(),
            chain: here.chain.clone(),
            ..SessionState::default()
        };
        session.seed(in_hand, cx);
    });
    let said = |cx: &mut TestAppContext| {
        registrar.read_with(cx, |this, _| this.nodes[NODE].reached.clone())
    };
    assert_eq!(said(cx), Some(here));
    shared.account.update(cx, |account, cx| {
        let none = AccountState {
            account: Some(None),
            ..AccountState::default()
        };
        account.seed(none, None, None, cx);
    });
    assert_eq!(said(cx).map(|reached| reached.account), Some(None));
}

#[gpui_kit::test]
fn a_tap_switches_to_a_node_that_answered(cx: &mut TestAppContext) {
    let urls = [
        "http://127.0.0.1:1",
        "http://127.0.0.1:2",
        "http://127.0.0.1:3",
    ];
    let listed = urls.iter().map(|url| endpoint(url)).collect();
    let (registrar, network, _) = registrar(listed, cx);
    let chain = network.chain().unwrap();
    registrar.update(cx, |this, _| {
        let likeliest =
            |this: &Registrar| this.likeliest_to_answer(&chain, urls.map(String::from).to_vec());
        this.nodes = reached([(urls[2], on(&chain, Some(4), "b3"))]);
        this.nodes.insert(urls[0].into(), Node::default());
        assert_eq!(likeliest(this).as_deref(), Some(urls[2]));
        this.nodes
            .insert(urls[2].into(), answered(on(HOME, Some(4), "b3")));
        assert_eq!(likeliest(this).as_deref(), Some(urls[1]));
        this.nodes.remove(urls[2]);
        assert_eq!(likeliest(this).as_deref(), Some(urls[1]));
        assert_eq!(this.likeliest_to_answer(&chain, Vec::new()), None);
    });
}

#[gpui_kit::test]
fn the_device_moves_back_in_front_and_when_the_os_says_so(cx: &mut TestAppContext) {
    let (registrar, _, device) = registrar(vec![endpoint(NODE)], cx);
    let moves = |cx: &mut TestAppContext| registrar.read_with(cx, |this, _| this.moved.device);
    let before = moves(cx);
    cx.update(|cx| cx.set_global(Backgrounded(true)));
    assert_eq!(moves(cx), before, "looked again behind");
    cx.update(|cx| cx.set_global(Backgrounded(false)));
    assert_eq!(moves(cx), before + 1, "not looked again back in front");
    device.moved.0.try_send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(moves(cx), before + 2, "a moved address was not looked at");
}
