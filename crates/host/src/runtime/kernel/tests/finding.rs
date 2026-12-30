//! What a network's finder is told of the text typed in Search and hands back, and the app's own pages.
use super::*;
use crate::locale::Tongue;
use futures::FutureExt as _;
use methods::{HostPages, Place, SlotFound, SlotFoundRow, SlotTyped};

fn ask(id: u64, kind: &str, payload: Vec<u8>) -> wire::Request {
    wire::Request {
        id,
        kind: kind.into(),
        payload,
    }
}

fn next<T: serde::de::DeserializeOwned>(view: &View) -> T {
    let mut changed = view.replies.changes();
    let mut items = Vec::new();
    futures::executor::block_on(async {
        while items.is_empty() {
            view.replies.drain_into(&mut items);
            if items.is_empty() {
                changed.changed().await.unwrap();
            }
        }
    });
    let [
        wire::Event::Response {
            result: Ok(said), ..
        },
    ] = &items[..]
    else {
        panic!("one item: {items:?}");
    };
    wire::decode(said).unwrap()
}

const SIDEBAR: &str = "finding-tests-sidebar";

fn sidebar_bound() -> (AclRoles, std::sync::MutexGuard<'static, ()>) {
    let serial = roles_serial();
    let network = own_network();
    let roles = acl_roles(&network);
    let bound = abi::Roles::from_iter([(slot::ROLE, SIDEBAR)]);
    network.roster.bind(Some(bound));
    network
        .roster
        .list_for_test(crate::backend::views::Program {
            name: SIDEBAR.into(),
            code: abi::BlobId::Sha256([0x51; 32]),
            bare: false,
        });
    (roles, serial)
}

fn listening(program: &'static str, chain: &str) -> View {
    let mut view = view();
    view.program = program;
    view.instance = crate::runtime::notifier::INSTANCE;
    view.connection.chain = chain.into();
    view.answer(ask(1, "slot.typed", wire::encode(&())), &None);
    view
}

fn hands(finder: &mut View, found: &SlotFound) {
    let handed = methods::SetSlotFound::encode_request(found);
    finder.answer(ask(2, "slot.found", handed), &None);
    assert_eq!(refusal_code(finder), None);
}

fn called(title: &str) -> Vec<SlotFoundRow> {
    vec![SlotFoundRow {
        title: title.into(),
        ..SlotFoundRow::default()
    }]
}

#[test]
fn the_sidebars_notifier_hears_what_is_typed_and_its_rows_go_as_it_ends() {
    let chain = "finding-tests-net";
    let _bound = sidebar_bound();

    let mut other = listening("finding-tests-other", chain);
    assert_eq!(
        refusal_code(&mut other).as_deref(),
        Some(refusal::UNKNOWN_REQUEST)
    );
    assert_eq!(slot::found(chain), None, "nobody finds there");

    let mut finder = listening(SIDEBAR, chain);
    assert_eq!(next::<SlotTyped>(&finder).text, "");
    assert_eq!(slot::found(chain), Some(SlotFound::default()));
    slot::publish_typed("plan");
    assert_eq!(next::<SlotTyped>(&finder).text, "plan");

    let mut moved = slot::follow_offers(chain);
    let found = SlotFound {
        text: "plan".into(),
        rows: called("Plans"),
        ..SlotFound::default()
    };
    hands(&mut finder, &found);
    assert!(moved.has_changed().unwrap());
    assert_eq!(slot::found(chain), Some(found));

    moved.mark_unchanged();
    drop(finder);
    futures::executor::block_on(moved.changed()).unwrap();
    assert_eq!(slot::found(chain), None);
    slot::publish_typed("");
}

#[test]
fn a_text_asked_beside_the_typed_one_is_answered_apart_from_it_and_by_nobody_who_ended() {
    let [here, ends, nobody] = [
        "finding-asks-here",
        "finding-asks-ends",
        "finding-asks-nobody",
    ];
    let _bound = sidebar_bound();
    let mut finder = listening(SIDEBAR, here);
    let ending = listening(SIDEBAR, ends);
    assert!(next::<SlotTyped>(&finder).asks.is_empty());

    let chains = [here, ends, nobody].map(str::to_owned);
    let mut looks = Box::pin(slot::find("plan", &chains));
    assert_eq!((&mut looks).now_or_never(), None);
    let typed = next::<SlotTyped>(&finder);
    let [asked] = &typed.asks[..] else {
        panic!("one ask: {typed:?}");
    };
    assert_eq!((typed.text.as_str(), asked.text.as_str()), ("", "plan"));

    let shown = slot::follow_offers(here);
    let answer = SlotFound {
        ask: Some(asked.id),
        text: "plan".into(),
        rows: called("Plans"),
        ..SlotFound::default()
    };
    hands(&mut finder, &answer);
    assert!(!shown.has_changed().unwrap(), "the person typed nothing");
    assert_eq!(slot::found(here), Some(SlotFound::default()));
    assert_eq!((&mut looks).now_or_never(), None, "the other looks still");
    drop(ending);
    let found = futures::executor::block_on(looks);
    assert_eq!(found, HashMap::from([(here.to_owned(), answer.clone())]));

    assert!(next::<SlotTyped>(&finder).asks.is_empty(), "nobody waits");
    hands(&mut finder, &answer);
    let mut again = Box::pin(slot::find("plan", &chains));
    assert_eq!((&mut again).now_or_never(), None, "each ask is its own");
}

#[test]
fn a_text_still_looked_for_is_not_woken_as_another_is_let_go() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Woken(AtomicBool);
    impl std::task::Wake for Woken {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let _serial = roles_serial();
    let here = ["finding-waits-here".to_owned()];
    let there = ["finding-waits-there".to_owned()];
    for chain in here.iter().chain(&there) {
        slot::find_for_test(chain, SlotFound::default());
    }
    let woken = Arc::new(Woken(AtomicBool::new(false)));
    let waker = std::task::Waker::from(woken.clone());
    let mut looks = Box::pin(slot::find("plan", &here));
    let polled = looks
        .as_mut()
        .poll(&mut std::task::Context::from_waker(&waker));
    assert!(polled.is_pending());
    let mut other = Box::pin(slot::find("plan", &there));
    assert_eq!((&mut other).now_or_never(), None);
    drop(other);
    assert!(!woken.0.load(Ordering::Relaxed));
}

#[test]
fn a_view_lists_the_apps_own_pages_and_a_press_shows_one_the_app_has() {
    pages::publish([pages::RECOVERY_WORDS], Tongue::brought("ko"));
    let mut view = view();
    let watches = methods::WatchHostPages::encode_request(&());
    view.answer(ask(1, "host.pages", watches), &None);
    let listed = next::<HostPages>(&view);
    let [page] = &listed.pages[..] else {
        panic!("one page: {listed:?}");
    };
    assert_eq!(
        (page.key.as_str(), page.name.as_str()),
        ("recovery-words", "복구 단어 만들기")
    );
    let shows = |id, key: &str| ask(id, "host.show", wire::encode(&Place::Page(key.to_owned())));
    view.answer(shows(2, &page.key), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::NEEDS_GESTURE)
    );
    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(shows(3, "a page of a later app"), &None);
    assert_eq!(
        refusal_code(&mut view).as_deref(),
        Some(refusal::UNKNOWN_REQUEST)
    );
    view.answer(shows(4, &page.key), &None);
    assert_eq!(refusal_code(&mut view), None);
    let shown = Place::Page("recovery-words".into());
    assert_eq!(view.intents, [Intent::Show(shown)]);

    view.activation = Some(crate::runtime::view::Press::now());
    view.answer(shows(5, pages::APPROVE_HERE), &None);
    assert_eq!(refusal_code(&mut view), None, "a page no list names");
    let shown = Place::Page("approve-here".into());
    assert_eq!(view.intents.last(), Some(&Intent::Show(shown)));
}
