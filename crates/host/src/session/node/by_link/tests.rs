//! A network opened by its link, whose introducer and computers are played by how far this device's reach says it came.

use std::cell::Cell;
use std::sync::{Arc, mpsc};

use abi::role::halo::Coordinator;
use ducklink::{Lets, NetworkLink};
use ducktape_reach::ItsCard;
use finding::testkit::{self, FIRST, SECOND, founded_by};
use finding::{Card, Known};
use futures::FutureExt as _;
use gpui_kit::TestAppContext;
use noded_client::identity::WaysThere;
use noded_client::wire::Whereabouts;
use tokio::sync::watch;

use super::*;
use crate::backend::by_link::{note_found, note_let_in, open_link, told};
use crate::backend::{
    Holder, LeadBy, RecentEndpoint, link_of_a_device, networks, note_account, note_endpoint,
    open_access,
};
use crate::runtime::{Network, ProgramList};
use crate::session::node_tests::{access_to, watched, written};
use crate::session::tests::{session, source, status};
use crate::session::{AccountState, AccountStep, Brings};

/// One no test's device reaches.
fn introducer() -> Coordinator {
    Coordinator {
        key: vec![7; 32],
        at: "127.0.0.1:1".to_owned(),
    }
}

fn card(anyone_joins: bool) -> Card {
    let mut card = testkit::card(&founded_by(FIRST), 1, FIRST, 1);
    card.coordinators.list = vec![introducer()];
    Card {
        anyone_joins,
        ..card
    }
}

fn link(lets: Lets) -> NetworkLink {
    card(false).link(lets, Vec::new()).unwrap()
}

/// The network's link alone, as somebody types it.
fn typed() -> NetworkLink {
    NetworkLink {
        brings: None,
        ..link(Lets::OwnDevice)
    }
}

fn found(card: Card) {
    let seated = card.seated.clone();
    let name = typed().network.authority();
    let its_card = ItsCard {
        known: Known { card, seated },
        is_introduced: true,
    };
    note_found(&name, &its_card);
}

struct Device {
    session: Entity<Session>,
    reach: watch::Sender<Reaching>,
    asked: mpsc::Receiver<String>,
}

impl Device {
    fn opens(url: &str, cx: &mut TestAppContext) -> Device {
        cx.executor().allow_parking();
        let reach = reach::played(url);
        let session = cx.update(session);
        let (tell, asked) = mpsc::channel();
        session.update(cx, |session, cx| {
            session.client_through(move |seat, origin| {
                let tell = tell.clone();
                let asks = move |url: &str| _ = tell.send(url.to_owned());
                seat.client(origin).unanswered(asks)
            });
            session.connect(url.to_owned(), cx);
        });
        cx.run_until_parked();
        Device {
            session,
            reach,
            asked,
        }
    }

    fn comes_to(&self, now: Reaching, cx: &mut TestAppContext) -> SessionState {
        self.reach.send_replace(now);
        cx.run_until_parked();
        self.state(cx)
    }

    fn state(&self, cx: &mut TestAppContext) -> SessionState {
        self.session
            .read_with(cx, |session, _| session.get().clone())
    }

    /// The person's Try again, which this device's reach, played here, answers only as the test moves it.
    fn tries_again(&self, cx: &mut TestAppContext) {
        self.session.update(cx, |session, cx| {
            assert!(!session.reads_from_its_node(cx), "it is outside");
            session.poll_now(cx);
        });
        cx.run_until_parked();
    }

    fn network(&self, cx: &mut TestAppContext) -> Arc<Network> {
        self.session
            .read_with(cx, |session, _| session.network().clone())
    }

    fn account(&self, cx: &mut TestAppContext) -> (AccountState, Screen) {
        let (_, account, screen) = self.session.read_with(cx, |session, _| session.parts());
        let account = account.read_with(cx, |account, _| account.get().clone());
        (account, screen.read_with(cx, |screen, _| *screen.get()))
    }

    /// How often an account is asked to hold the key this device links by; none answers.
    fn counts_who_lets_it_in(&self, cx: &mut TestAppContext) -> Rc<Cell<usize>> {
        let asked = Rc::new(Cell::new(0));
        let count = asked.clone();
        self.session.update(cx, |session, _| {
            session.let_in_through(move || {
                count.set(count.get() + 1);
                std::future::pending().boxed_local()
            })
        });
        asked
    }

    fn was_asked(&self) -> bool {
        self.asked.try_iter().count() > 0
    }
}

const NAMES_ITSELF: Screen = Screen::Account {
    step: AccountStep::Name,
};
const SHOWS_A_CODE: Screen = Screen::Account {
    step: AccountStep::Link,
};

#[gpui_kit::test]
fn a_network_of_the_invited_alone_hears_nothing_until_the_person_says_how_they_come_in(
    cx: &mut TestAppContext,
) {
    let url = open_link(&typed()).unwrap();
    found(card(false));
    let device = Device::opens(&url, cx);
    let state = device.state(cx);
    assert!(state.connected && !state.connecting);
    assert_eq!(state.network, founded_by(FIRST).network);
    let (account, screen) = device.account(cx);
    assert_eq!((account.coming_in, screen), (ComingIn::Waits, NAMES_ITSELF));
    assert!(account.uninvited);
    assert!(!device.was_asked());

    let (_, account, _) = device.session.read_with(cx, |session, _| session.parts());
    account.update(cx, |account, cx| account.link_start(cx));
    cx.run_until_parked();
    assert_eq!(device.account(cx).0.coming_in, ComingIn::Asks);
    assert!(device.was_asked());
}

#[gpui_kit::test]
fn an_invite_brought_after_the_name_lets_the_account_ask_the_network(cx: &mut TestAppContext) {
    let url = open_link(&typed()).unwrap();
    found(card(false));
    let device = Device::opens(&url, cx);
    let (_, account, _) = device.session.read_with(cx, |session, _| session.parts());
    let come_to = |link: NetworkLink, cx: &mut TestAppContext| {
        let brought = backend::brought(&link.to_string()).unwrap().unwrap();
        assert_eq!(brought.opened().unwrap(), url);
        let here = device.state(cx).answers_at(&url);
        account.update(cx, |account, cx| account.come_to(here, cx));
        cx.run_until_parked();
    };
    come_to(typed(), cx);
    assert_eq!(device.account(cx).0.coming_in, ComingIn::Waits);
    assert!(!device.was_asked());
    come_to(link(Lets::Invited([5; 32])), cx);
    assert_eq!(device.account(cx).0.coming_in, ComingIn::Asks);
    assert!(device.was_asked());
}

#[gpui_kit::test]
fn a_network_link_turned_down_is_said_by_what_it_brought(cx: &mut TestAppContext) {
    let invited = (link(Lets::Invited([5; 32])), "That invite didn't let this");
    let alone = (typed(), "This computer isn't signed in to this workspace.");
    for (pasted, starts) in [invited, alone] {
        let brought = backend::brought(&pasted.to_string()).expect("a network's link");
        let url = brought.and_then(backend::Brought::opened).unwrap();
        found(card(false));
        let device = Device::opens(&url, cx);
        device.comes_to(Reaching::Named, cx);
        let declined = vec![(introducer().at, Unmet::Declined)];
        let why = match device.comes_to(Reaching::Unmet(declined), cx).link {
            Link::Unled(why) => why.english().to_string(),
            other => panic!("nothing says why: {other:?}"),
        };
        assert!(why.starts_with(starts), "{why}");
    }
}

#[gpui_kit::test]
fn a_link_is_looked_up_first_and_says_what_became_of_that(cx: &mut TestAppContext) {
    let url = open_link(&link(Lets::Invited([5; 32]))).unwrap();
    let device = Device::opens(&url, cx);
    assert!(device.state(cx).connecting, "nothing is known of it yet");
    let nobody = device.comes_to(Reaching::Nowhere(Nowhere::Unknown), cx);
    assert!(!nobody.connected && !nobody.connecting);
    assert_eq!(nobody.error, phrase!(no_network_was_found_for));

    found(card(false));
    let named = device.comes_to(Reaching::Named, cx);
    assert!(named.connected, "the attempt waited for it");
    assert_eq!(device.account(cx).0.coming_in, ComingIn::Asks);

    let asleep = device.comes_to(Reaching::Nowhere(Nowhere::Away), cx);
    let said = asleep.unreached.english().to_string();
    assert!(said.contains("computer is asleep"), "{said}");
    assert_eq!(asleep.link, Link::Unled(asleep.unreached));
    let back = device.comes_to(Reaching::Named, cx);
    assert_eq!(
        (back.link, back.unreached),
        (Link::Connected, Phrase::default())
    );
}

#[gpui_kit::test]
fn a_name_that_no_network_goes_by_leaves_no_record(cx: &mut TestAppContext) {
    let url = open_link(&typed()).unwrap();
    let device = Device::opens(&url, cx);
    let nobody = device.comes_to(Reaching::Nowhere(Nowhere::Unknown), cx);
    assert!(!nobody.connected && !nobody.connecting);
    assert_eq!(nobody.error, phrase!(no_network_was_found_for));
    assert!(networks().is_empty());
}

#[gpui_kit::test]
fn a_network_whose_computer_is_asleep_is_kept_to_come_back_to(cx: &mut TestAppContext) {
    let url = open_link(&typed()).unwrap();
    let device = Device::opens(&url, cx);
    device.comes_to(Reaching::Nowhere(Nowhere::Away), cx);
    assert_eq!(networks().len(), 1);
}

#[gpui_kit::test]
fn a_link_that_adds_a_device_shows_its_code_and_back_from_there_stays_back(
    cx: &mut TestAppContext,
) {
    let url = open_link(&link(Lets::OwnDevice)).unwrap();
    found(card(false));
    let device = Device::opens(&url, cx);
    let key = device.account(cx).0.signer_key().to_owned();
    let (_, account, _) = device.session.read_with(cx, |session, _| session.parts());
    let nobody_holds_it = |cx: &mut TestAppContext| {
        account.update(cx, |account, cx| account.resolved(&url, &key, None, cx));
        device.account(cx).1
    };
    assert_eq!(nobody_holds_it(cx), SHOWS_A_CODE);

    account.update(cx, |account, cx| account.link_cancel(cx));
    assert_eq!(nobody_holds_it(cx), NAMES_ITSELF);
}

/// The computers of a network turn down a device that no account holds and no invite vouches for, so what a node says of
/// itself brings none.
#[gpui_kit::test]
fn another_device_is_brought_by_an_address_that_opens_on_it_and_never_by_access_info(
    cx: &mut TestAppContext,
) {
    const HERE: &str = "http://127.0.0.1:1";
    const ON_THE_WIFI: &str = "http://192.168.0.7:8080";
    let session = cx.update(session);
    let by_access = open_access(access_to(7));
    let mut brings = |url: &str| {
        session.update(cx, |session, cx| {
            let reached = SessionState {
                connected: true,
                connected_rpc: url.to_owned(),
                direct: Some(Direct::Open),
                ..SessionState::default()
            };
            session.seed(reached, cx);
            session.pass = Some(access_to(7));
            session.brings_a_device()
        })
    };
    for opens_nowhere_else in [HERE, by_access.as_str()] {
        assert_eq!(brings(opens_nowhere_else), None, "{opens_nowhere_else}");
    }
    let address = Brings {
        opens: ON_THE_WIFI.to_owned(),
        by: LeadBy::Address,
    };
    assert_eq!(brings(ON_THE_WIFI), Some(address));
}

#[gpui_kit::test]
fn the_account_step_says_that_nothing_leads_there_until_something_does(cx: &mut TestAppContext) {
    let url = open_link(&link(Lets::Invited([5; 32]))).unwrap();
    found(card(false));
    let device = Device::opens(&url, cx);
    let told = |cx: &mut TestAppContext| {
        let account = device.account(cx).0;
        device.state(cx).told_at_the_account_step(&account)
    };
    device.comes_to(Reaching::Named, cx);
    assert_eq!(told(cx), Phrase::default());

    let asleep = device.comes_to(Reaching::Nowhere(Nowhere::Away), cx);
    assert_eq!(told(cx), asleep.unreached);
    device.comes_to(Reaching::Named, cx);
    assert_eq!(told(cx), Phrase::default());
}

#[gpui_kit::test]
fn a_link_that_leads_to_another_network_than_it_names_opens_none(cx: &mut TestAppContext) {
    let url = open_link(&link(Lets::OwnDevice)).unwrap();
    let device = Device::opens(&url, cx);
    let state = device.comes_to(Reaching::Named, cx);
    assert!(!state.connected);
    let network = founded_by(FIRST).network;
    let device = crate::contract::os().facts().device_noun;
    assert_eq!(
        state.error,
        phrase!(this_link_now_leads_to, network, device)
    );
}

#[gpui_kit::test]
fn a_device_is_inside_once_it_is_let_in_and_linked_and_asks_from_outside_once_it_is_turned_out(
    cx: &mut TestAppContext,
) {
    let url = open_link(&link(Lets::OwnDevice)).unwrap();
    found(card(false));
    let device = Device::opens(&url, cx);
    device.comes_to(Reaching::Carried, cx);
    let (answers, polled) = source(|_| {
        Ok(backend::NodeStatus {
            network: founded_by(FIRST).network,
            genesis: founded_by(FIRST).genesis(),
            ..status(7)
        })
    });
    let key = device.account(cx).0.signer_key().to_owned();
    let holder = Holder {
        key: key.clone(),
        name: "ada".into(),
    };
    note_account(&url, Some((18, holder)));
    note_let_in(&device.state(cx).chain, &key);
    device.session.update(cx, |session, cx| {
        session.apart_from_runtime();
        session.status_through(answers);
        session.known().update(cx, |known, cx| known.reread(cx));
    });
    let network = device.network(cx);
    let programs = || network.roster().list();
    let on_its_way = device.comes_to(Reaching::Seeking, cx);
    assert_eq!(on_its_way.link, Link::Unheard, "nothing links with it yet");
    assert_eq!(programs(), ProgramList::Coming);
    let barred = vec![(introducer().at, Unmet::Undialed { inside: false })];
    let barred = device.comes_to(Reaching::Unmet(barred), cx);
    assert_eq!(barred.link, Link::Away(Silence::Barred));
    assert_eq!(barred.direct, Some(Direct::Barred));
    assert_eq!(programs(), ProgramList::Unreached, "its why is said there");
    let tried_again = device.comes_to(Reaching::Seeking, cx);
    assert_eq!(tried_again.link, Link::Away(Silence::Barred), "why stands");
    assert_eq!(programs(), ProgramList::Unreached);
    device.tries_again(cx);
    assert_eq!(programs(), ProgramList::AskedAgain, "a person asked");
    let offline = device.comes_to(Reaching::Offline, cx);
    assert_eq!(offline.link, Link::Away(Silence::Offline));
    assert_eq!(programs(), ProgramList::Unreached);
    let device_noun = crate::contract::os().facts().device_noun;
    let turned_down = Link::Unled(phrase!(
        this_device_is_not_signed_in_there,
        device = device_noun
    ));
    let declined = Reaching::Unmet(vec![(introducer().at, Unmet::Declined)]);
    let why = Phrase::as_is("no socket");
    let never_began = Reaching::Unstarted(why.clone());
    let no_socket = phrase!(this_device_could_not_start, why);
    for (now, why) in [
        (Reaching::Named, turned_down.clone()),
        (declined, turned_down),
        (never_began, Link::Unled(no_socket)),
    ] {
        device.comes_to(Reaching::Seeking, cx);
        device.tries_again(cx);
        assert_eq!(programs(), ProgramList::AskedAgain);
        assert_eq!(device.comes_to(now, cx).link, why);
        assert_eq!(programs(), ProgramList::Unreached, "its why is said there");
        device.tries_again(cx);
        assert_eq!(programs(), ProgramList::Unreached, "nothing sets out anew");
    }
    device.comes_to(Reaching::Seeking, cx);
    assert_eq!(polled.get(), 0);
    let inside = device.comes_to(Reaching::Linked, cx);
    assert_eq!(device.account(cx).0.coming_in, ComingIn::Done);
    assert_eq!(inside.direct, Some(Direct::Open));
    assert_eq!(programs(), ProgramList::Coming);
    assert!(polled.get() > 0, "its node is followed");

    let out = device.comes_to(Reaching::Named, cx);
    assert!(out.connected);
    assert_eq!(device.account(cx).0.coming_in, ComingIn::Asks);
    assert_eq!(networks()[0].by_link.let_in_by, None);
}

#[gpui_kit::test]
fn a_new_invite_to_a_network_whose_computers_were_all_replaced_says_to_forget_it_first(
    cx: &mut TestAppContext,
) {
    let url = open_link(&link(Lets::OwnDevice)).unwrap();
    found(card(false));
    let holder = Holder {
        key: "ab".into(),
        name: "ada".into(),
    };
    note_account(&url, Some((18, holder)));
    let mut replaced = link(Lets::Invited([5; 32]));
    replaced.brings.as_mut().unwrap().set = testkit::seated(1, SECOND).set();
    assert_eq!(open_link(&replaced), Ok(url.clone()));
    let device = Device::opens(&url, cx);
    let state = device.comes_to(Reaching::Nowhere(Nowhere::Another), cx);
    let network = Phrase::as_is(founded_by(FIRST).network);
    let device = crate::contract::os().facts().device_noun;
    assert_eq!(
        state.unreached,
        phrase!(other_computers_run_than_ones, network, device)
    );
}

#[gpui_kit::test]
fn a_node_that_shows_another_networks_card_says_nothing_of_who_runs_that_one(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let founding = founded_by(FIRST);
    let known = RecentEndpoint {
        url: "http://127.0.0.1:41".to_owned(),
        network: founding.network.clone(),
        founded: founding.time,
        genesis: Some(founding.genesis()),
        signed_in: false,
    };
    note_endpoint(known, None);
    let session = cx.update(session);
    let (answers, _) = source(|_| Ok(status(7)));
    session.update(cx, |session, cx| {
        session.card_through(|| std::future::ready(Some(card(true))).boxed_local());
        session.connect_through("http://127.0.0.1:42".to_owned(), answers, cx);
    });
    cx.run_until_parked();
    assert!(session.read_with(cx, |session, _| session.get().connected));
    let records = networks();
    assert_eq!(records.len(), 2);
    assert!(records.iter().all(|record| record.seated.is_none()));
}

#[gpui_kit::test]
fn an_account_made_from_outside_lets_the_device_in_and_opens_the_network_the_next_time(
    cx: &mut TestAppContext,
) {
    let url = open_link(&link(Lets::Invited([5; 32]))).unwrap();
    found(card(false));
    let device = Device::opens(&url, cx);
    let lets_in = device.counts_who_lets_it_in(cx);
    device.comes_to(Reaching::Carried, cx);
    assert_eq!(lets_in.get(), 0, "there is no account to ask");

    backend::spend_invite(&url);
    let (_, account, _) = device.session.read_with(cx, |session, _| session.parts());
    account.update(cx, |account, cx| {
        account.account_created(Ok((18, "ada".into())), cx)
    });
    cx.run_until_parked();
    assert_eq!(lets_in.get(), 1);
    assert_eq!(networks()[0].account, Some(18));
    assert_eq!(told(&url), Some(Told::Open), "it needs no invite again");
}

const URL: &str = "http://127.0.0.1:43";

/// A session on an account of the network at an address of it, whose node gives `card`, and how often that account was
/// asked to hold the key this device links by.
fn at_its_address(
    card: Card,
    plays: impl FnOnce(&mut Session),
    cx: &mut TestAppContext,
) -> (Entity<Session>, Rc<Cell<usize>>) {
    let founding = founded_by(FIRST);
    let (network, genesis) = (founding.network.clone(), founding.genesis());
    let known = RecentEndpoint {
        url: URL.to_owned(),
        network,
        founded: founding.time,
        genesis: Some(genesis),
        signed_in: false,
    };
    note_endpoint(known, None);
    let session = cx.update(session);
    let (_, account, _) = session.read_with(cx, |session, _| session.parts());
    let lets_in = Rc::new(Cell::new(0));
    let count = lets_in.clone();
    let (answers, _) = source(|_| {
        Ok(backend::NodeStatus {
            network: founded_by(FIRST).network,
            genesis: founded_by(FIRST).genesis(),
            roles: abi::Roles::from_iter([
                (abi::role::VALIDATORS, "valset"),
                (abi::role::HALO, "halo"),
            ]),
            ..status(7)
        })
    });
    session.update(cx, |session, cx| {
        session.card_through(move || std::future::ready(Some(card.clone())).boxed_local());
        session.let_in_through(move || {
            count.set(count.get() + 1);
            std::future::pending().boxed_local()
        });
        plays(session);
        session.watching_with(backend::rpc_client(URL), watched);
        session.connect_through(URL.to_owned(), answers, cx);
    });
    cx.run_until_parked();
    account.update(cx, |account, cx| {
        let key = account.get().signer_key().to_owned();
        account.resolved(URL, &key, Some((18, "ada".into())), cx)
    });
    cx.run_until_parked();
    (session, lets_in)
}

#[gpui_kit::test]
fn a_device_asks_to_be_let_in_by_the_link_as_its_network_comes_to_be_found_by_it(
    cx: &mut TestAppContext,
) {
    let is_found = Rc::new(Cell::new(false));
    let says = is_found.clone();
    let plays = |session: &mut Session| {
        session.ways_through(move || {
            let ways = WaysThere {
                by_link: says.get(),
                ..WaysThere::default()
            };
            std::future::ready(Some(ways)).boxed_local()
        });
    };
    let (_session, lets_in) = at_its_address(card(false), plays, cx);
    let writes_a_link = || link_of_a_device(URL).is_some();
    let founding = founded_by(FIRST);
    let chain = crate::runtime::chain_named(&founding.network, &founding.genesis());
    assert_eq!(networks()[0].chain(), Some(chain));
    assert!(!writes_a_link());
    assert_eq!(lets_in.get(), 0, "no introducer finds it");

    is_found.set(true);
    written("valset");
    cx.run_until_parked();
    assert!(writes_a_link());
    assert_eq!(lets_in.get(), 1);

    is_found.set(false);
    written("halo");
    cx.run_until_parked();
    assert!(!writes_a_link(), "the network took it back");
}

/// Has the node say where its computer is, which one tells no key but its network's own, and counts how often it is
/// asked.
fn says_where_it_is(asked: &Rc<Cell<usize>>) -> impl FnOnce(&mut Session) + use<> {
    let said = Whereabouts {
        computer: testkit::computer(1),
        inside: vec!["192.168.1.5:9000".to_owned()],
        outside: vec!["203.0.113.7:9000".to_owned()],
    };
    let count = asked.clone();
    move |session| {
        session.ways_through(|| std::future::ready(None).boxed_local());
        let nobody = crate::contract::os().reader().public_key();
        session.whereabouts_through(move |client| {
            count.set(count.get() + 1);
            let is_known = client.reads_as(URL).is_some_and(|key| key != nobody);
            std::future::ready(is_known.then(|| said.clone())).boxed_local()
        });
    }
}

#[gpui_kit::test]
fn a_device_asks_where_the_computer_is_that_an_introducer_leads_to_as_often_as_a_link_there_came_up_or_did_not(
    cx: &mut TestAppContext,
) {
    let way = reach::played(URL);
    let asked = Rc::new(Cell::new(0));
    let (_session, lets_in) = at_its_address(card(false), says_where_it_is(&asked), cx);
    assert_eq!(asked.get(), 1);
    let computers = &networks()[0].by_link.computers;
    assert_eq!(computers[0].outside, ["203.0.113.7:9000"]);
    assert_eq!(lets_in.get(), 0, "it goes on by what leads it there now");
    for came_to in [
        Reaching::Unmet(Vec::new()),
        Reaching::Seeking,
        Reaching::Linked,
    ] {
        way.send_replace(came_to);
        cx.run_until_parked();
    }
    assert_eq!(asked.get(), 3);
}

#[gpui_kit::test]
fn a_device_asks_where_the_computer_is_of_a_network_that_lists_nobody_and_is_let_in_to_go_there(
    cx: &mut TestAppContext,
) {
    let asked = Rc::new(Cell::new(0));
    let plays = says_where_it_is(&asked);
    let lists_nobody = testkit::card(&founded_by(FIRST), 1, FIRST, 1);
    let (_session, lets_in) = at_its_address(lists_nobody, plays, cx);
    assert_eq!(asked.get(), 1);
    assert_eq!(lets_in.get(), 1);
    assert!(link_of_a_device(URL).is_some());
}
