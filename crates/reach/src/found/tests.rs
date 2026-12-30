//! A device that holds a network's link alone, the introducer that knows the network, and the network's computers.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::pin::Pin;
use std::sync::Mutex;

use finding::testkit::{self, FIRST, SECOND, Set, founded_by, signed};
use finding::{Answer, Ask, GoesBy};
use futures::FutureExt as _;
use halo::Verdict;
use halo::nat::{Internet, Kind, Router};
use noded_client::ways::Opener as _;
use quinn::AsyncUdpSocket as _;
use quinn::udp::Transmit;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;
use crate::tests::{AWAY, HALO, HOME, answered, behind, introducer, linked, meeting};

const PHONE: u64 = 21;
const FIRST_COMPUTER: u64 = 2;
const OTHER_COMPUTER: u64 = 3;
/// Where a computer is that a link names beside the network's own.
const BESIDE: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 8);

/// The keys an account of the network holds.
#[derive(Clone, Default)]
struct Held(Arc<Mutex<HashSet<PublicKey>>>);

impl Held {
    fn take(&self, seed: u64) {
        let key = PrivateKey::from_seed(seed).public_key();
        self.0.lock().unwrap().insert(key);
    }
}

impl halo::Admission for Held {
    fn admits(
        &self,
        key: PublicKey,
        _: Option<Vec<u8>>,
    ) -> Pin<Box<dyn Future<Output = Verdict> + Send>> {
        let verdict = match self.0.lock().unwrap().contains(&key) {
            true => Verdict::Admitted,
            false => Verdict::Refused,
        };
        Box::pin(std::future::ready(verdict))
    }

    fn strangers(&self) -> bool {
        true
    }
}

struct Computer {
    halo: Halo,
    _card: halo::Asking,
}

/// A computer of the network that `runs` it, which answers every question put to it.
fn started(context: &runtime::Context, udp: halo::Udp, seed: u64, runs: Set, held: &Held) -> Halo {
    gives(context, udp, seed, Some(card_of(seed, runs)), held)
}

fn card_of(seed: u64, runs: Set) -> finding::Found {
    finding::Found {
        card: signed(&founded_by(runs), 1, runs, seed),
        since: testkit::seated(1, runs),
        steps: Vec::new(),
    }
}

/// A computer that gives `card` for its network's to whoever asks for that, and never says a word to them where it has
/// none.
fn gives(
    context: &runtime::Context,
    udp: halo::Udp,
    seed: u64,
    card: Option<finding::Found>,
    held: &Held,
) -> Halo {
    let config = halo::Config {
        egress_bytes_per_sec: None,
        udp,
        door: None,
        connections: Arc::default(),
        reach: halo::Https::shared(),
        queues: halo::Queues::default(),
        admission: Some(Arc::new(held.clone())),
        lanes: Some(vec![Lane {
            id: 3,
            ..lane_numbered_by_its_far_end(halo_lane::LANE)
        }]),
    };
    let context = context.child("home").with_attribute("computer", seed);
    let halo = Halo::start(&context, PrivateKey::from_seed(seed), config).unwrap();
    let Ok(asked) = halo.plane().streams_taking_introduced(halo_lane::LANE) else {
        panic!("the lane is bound once");
    };
    tokio::spawn(answers(asked, card.map(|card| abi::encode(&card))));
    halo
}

/// Answers each question of `asked`, and each request for the network's card with `card`.
async fn answers(asked: halo::Streams<Arc<halo::Links>>, card: Option<Vec<u8>>) {
    while let Some(asked) = asked.accept().await {
        let card = card.clone();
        tokio::spawn(async move {
            let mut stream = Box::pin(asked.stream);
            let mut begins = [0; 5];
            while stream.read_exact(&mut begins).await.is_ok() {
                if &begins == b"asked" {
                    stream.write_all(b"answer").await.unwrap();
                    continue;
                }
                let mut request = begins.to_vec();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(stream.read_u8().await.unwrap());
                }
                let Some(card) = &card else {
                    return pending().await;
                };
                let length = card.len();
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n");
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(card).await.unwrap();
            }
        });
    }
}

/// A computer of the network, whose card the introducer keeps while it is up.
async fn computer(
    context: &runtime::Context,
    internet: &Internet,
    seed: u64,
    held: &Held,
) -> Computer {
    let introducers = seats(&[listed()]);
    let meeting = introducers[0].key.clone();
    let key = PrivateKey::from_seed(seed).public_key();
    assert_ne!(key, meeting, "it would link with itself");
    let udp = behind(Kind::Cone, HOME, internet);
    let halo = started(context, udp, seed, FIRST, held);
    halo.coordinate(introducers);
    halo.linked(&meeting).await;
    let mut asking = halo.asking(&meeting).await.unwrap();
    let register = Ask::Register {
        card: signed(&founded_by(FIRST), 1, FIRST, seed),
        steps: Vec::new(),
    };
    assert_eq!(asking.ask(&register).await.unwrap(), Answer::Registered);
    Computer {
        halo,
        _card: asking,
    }
}

fn listed() -> Coordinator {
    let introducer = introducer();
    Coordinator {
        key: introducer.key.to_vec(),
        at: introducer.at,
    }
}

fn by_its_link() -> Network {
    Network {
        sought: Sought::Id(founded_by(FIRST).id().unwrap()),
        introducers: vec![listed()],
        computers: Vec::new(),
        computer: None,
        let_in: false,
    }
}

fn is_at(computer: u64, at: Ipv4Addr) -> ducklink::Computer {
    ducklink::Computer {
        key: testkit::computer(computer),
        at: vec![format!("{at}:{HALO}")],
    }
}

/// A network that lists nobody, as an invitation says where its computer is.
fn gone_to() -> Network {
    Network {
        introducers: Vec::new(),
        computers: vec![is_at(FIRST_COMPUTER, HOME)],
        computer: None,
        let_in: false,
        ..let_in_by(FIRST_COMPUTER)
    }
}

fn let_in_by(computer: u64) -> Network {
    Network {
        sought: Sought::Known(GoesBy {
            genesis: founded_by(FIRST).genesis(),
            set: testkit::seated(1, FIRST).set(),
        }),
        computer: Some(testkit::computer(computer).try_into().unwrap()),
        let_in: true,
        ..by_its_link()
    }
}

struct Phone {
    opener: Ways,
    learned: watch::Sender<Network>,
    again: Arc<Notify>,
    reported: watch::Receiver<Reaching>,
    card: watch::Receiver<Option<ItsCard>>,
}

impl Phone {
    async fn comes_to(&mut self, now: Reaching) {
        let reported = self.reported.wait_for(|reported| *reported == now);
        reported.await.unwrap();
    }

    fn named(&self) -> Vec<u8> {
        let card = self.card.borrow();
        card.as_ref().unwrap().known.card.computer.clone()
    }

    fn is_introduced(&self) -> bool {
        self.card.borrow().as_ref().unwrap().is_introduced
    }
}

fn away(internet: &Internet) -> impl Fn() -> io::Result<Sockets> + Clone + Send + 'static + use<> {
    leaves_by(Router::new(Kind::Cone, AWAY, internet))
}

/// Each socket at a port of its own, `HALO` the first.
fn leaves_by(router: Arc<Router>) -> impl Fn() -> io::Result<Sockets> + Clone + Send + 'static {
    let port = Arc::new(AtomicU64::new(HALO.into()));
    move || {
        let port = port.fetch_add(1, Ordering::Relaxed);
        Ok(Sockets {
            udp: router.behind(port.try_into().unwrap())?.into(),
            door: None,
        })
    }
}

fn phone(context: &runtime::Context, internet: &Internet, network: Network) -> Phone {
    phone_on(context, away(internet), network)
}

fn phone_on(
    context: &runtime::Context,
    sockets: impl Fn() -> io::Result<Sockets> + Clone + Send + 'static,
    network: Network,
) -> Phone {
    let (opens, opened) = mpsc::unbounded_channel();
    let (learned, known) = watch::channel(network);
    let (card, shown) = watch::channel(None);
    let (report, reported) = watch::channel(Reaching::Seeking);
    let again: Arc<Notify> = Arc::default();
    let bound = Bound {
        known,
        opened,
        again: again.clone(),
        card,
    };
    let context = context.child("phone");
    let identity = PrivateKey::from_seed(PHONE);
    tokio::spawn(kept(context, identity, bound, sockets, report));
    let opener = Ways {
        opens,
        reported: reported.clone(),
    };
    Phone {
        opener,
        learned,
        again,
        reported,
        card: shown,
    }
}

#[test]
fn a_network_hears_of_a_device_once_something_is_asked_and_links_with_it_once_an_account_holds_its_key()
 {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let held = Held::default();
        let home = computer(&context, &internet, FIRST_COMPUTER, &held).await;
        let mut phone = phone(&context, &internet, by_its_link());
        phone.comes_to(Reaching::Named).await;
        let device = PrivateKey::from_seed(PHONE).public_key();
        let heard_of = |home: &Halo| home.connected().iter().any(|linked| linked.key == device);
        assert!(!heard_of(&home.halo), "nothing was asked of it yet");
        assert_eq!(phone.named(), testkit::computer(FIRST_COMPUTER));
        assert!(phone.is_introduced());
        answered(&mut phone.opener.open().await.unwrap()).await;
        assert_eq!(*phone.reported.borrow(), Reaching::Carried);
        let of_its_own = phone.opener.links(true).now_or_never();
        assert!(of_its_own.is_none(), "an introducer carries that one");
        held.take(PHONE);
        phone.learned.send_replace(let_in_by(FIRST_COMPUTER));
        phone.opener.links(true).await;
        answered(&mut phone.opener.open().await.unwrap()).await;
    });
}

#[test]
fn a_device_let_in_by_one_computer_opens_the_network_by_another_that_runs_it_now() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let held = Held::default();
        held.take(PHONE);
        let _other = computer(&context, &internet, OTHER_COMPUTER, &held).await;
        let mut phone = phone(&context, &internet, let_in_by(FIRST_COMPUTER));
        answered(&mut phone.opener.open().await.unwrap()).await;
        phone.reported.wait_for(linked).await.unwrap();
        assert_eq!(phone.named(), testkit::computer(OTHER_COMPUTER));
    });
}

#[test]
fn a_phone_told_where_the_computer_is_sets_out_by_a_socket_that_computer_never_sent_to() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let knocks = Router::new(Kind::Open, HOME, &internet).behind(HALO);
        let knocks = knocks.unwrap();
        let carrier = Router::new(Kind::Carrier, AWAY, &internet);
        let let_in = let_in_by(FIRST_COMPUTER);
        let mut phone = phone_on(&context, leaves_by(carrier), let_in.clone());
        let nowhere = |now: &Reaching| matches!(now, Reaching::Nowhere(_));
        let was = phone.reported.wait_for(nowhere).await.unwrap().clone();
        let sent = knocks.try_send(&Transmit {
            destination: (AWAY, HALO).into(),
            ecn: None,
            contents: b"first",
            segment_size: None,
            src_ip: None,
        });
        sent.unwrap();
        let elsewhere = Router::new(Kind::Open, BESIDE, &internet);
        knocks.moves_behind(&elsewhere).unwrap();

        let held = Held::default();
        held.take(PHONE);
        let _home = computer(&context, &internet, FIRST_COMPUTER, &held).await;
        phone.learned.send_replace(Network {
            computers: vec![is_at(FIRST_COMPUTER, HOME)],
            ..let_in
        });
        let is_elsewhere = |now: &Reaching| *now != Reaching::Seeking && *now != was;
        let came_to = phone.reported.wait_for(is_elsewhere);
        assert_eq!(*came_to.await.unwrap(), Reaching::Linked);
        answered(&mut phone.opener.open().await.unwrap()).await;
    });
}

#[test]
fn a_device_turned_down_is_carried_as_a_new_one_is_once_it_knows_that_it_is_out() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let _home = computer(&context, &internet, FIRST_COMPUTER, &Held::default()).await;
        let let_in = let_in_by(FIRST_COMPUTER);
        let mut phone = phone(&context, &internet, let_in.clone());
        phone.comes_to(Reaching::Named).await;
        let opening = phone.opener.open();
        let asked = tokio::spawn(async move { opening.await.unwrap() });
        phone.learned.send_replace(Network {
            let_in: false,
            ..let_in
        });
        answered(&mut asked.await.unwrap()).await;
        assert_eq!(*phone.reported.borrow(), Reaching::Carried);
    });
}

#[test]
fn a_device_comes_in_where_an_invitation_says_a_computer_is_with_nobody_to_introduce_it() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let mut phone = phone(&context, &internet, gone_to());
        let not_there = |now: &Reaching| match now {
            Reaching::Nowhere(nowhere) => *nowhere == Nowhere::NotThere,
            now => *now == Reaching::Offline,
        };
        phone.reported.wait_for(not_there).await.unwrap();

        let held = Held::default();
        let udp = behind(Kind::Open, HOME, &internet);
        let _home = started(&context, udp, FIRST_COMPUTER, FIRST, &held);
        phone.again.notify_one();
        phone.comes_to(Reaching::Carried).await;
        assert_eq!(phone.named(), testkit::computer(FIRST_COMPUTER));
        assert!(!phone.is_introduced());
        answered(&mut phone.opener.open().await.unwrap()).await;

        held.take(PHONE);
        phone.learned.send_replace(Network {
            let_in: true,
            ..gone_to()
        });
        phone.opener.links(true).await;
        answered(&mut phone.opener.open().await.unwrap()).await;
    });
}

#[test]
fn a_computer_of_another_network_than_the_invitation_names_opens_nothing() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let udp = behind(Kind::Open, HOME, &internet);
        let _home = started(&context, udp, FIRST_COMPUTER, SECOND, &Held::default());
        let mut phone = phone(&context, &internet, gone_to());
        phone.comes_to(Reaching::Nowhere(Nowhere::Another)).await;
        assert!(phone.card.borrow().is_none());
        assert!(phone.opener.open().await.is_err());
    });
}

#[test]
fn a_device_let_in_passes_over_a_computer_that_hands_on_the_card_of_another() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let held = Held::default();
        held.take(PHONE);
        let handed_on = Some(card_of(FIRST_COMPUTER, FIRST));
        let udp = behind(Kind::Open, BESIDE, &internet);
        let _beside = gives(&context, udp, OTHER_COMPUTER, handed_on, &held);
        let named = |computers| Network {
            computers,
            let_in: true,
            ..gone_to()
        };
        let beside = is_at(OTHER_COMPUTER, BESIDE);
        let mut phone = phone(&context, &internet, named(vec![beside.clone()]));
        phone.comes_to(Reaching::Nowhere(Nowhere::Another)).await;
        assert!(phone.card.borrow().is_none());
        assert!(phone.opener.open().await.is_err());

        let udp = behind(Kind::Open, HOME, &internet);
        let _home = started(&context, udp, FIRST_COMPUTER, FIRST, &held);
        let home = is_at(FIRST_COMPUTER, HOME);
        phone.learned.send_replace(named(vec![beside, home]));
        phone.reported.wait_for(linked).await.unwrap();
        assert_eq!(phone.named(), testkit::computer(FIRST_COMPUTER));
        answered(&mut phone.opener.open().await.unwrap()).await;
    });
}

#[test]
fn a_computer_that_never_says_whose_it_is_keeps_a_device_from_no_other() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let held = Held::default();
        let udp = behind(Kind::Open, BESIDE, &internet);
        let beside = gives(&context, udp, OTHER_COMPUTER, None, &held);
        let device = PrivateKey::from_seed(PHONE);
        let sockets = Sockets {
            udp: behind(Kind::Open, AWAY, &internet),
            door: None,
        };
        let lanes = vec![lane_numbered_by_its_far_end(halo_lane::LANE)];
        let halo = halo_on(&context.child("phone"), &device, sockets, Some(lanes)).unwrap();
        let halo = Arc::new(halo);
        let network = Network {
            computers: vec![is_at(OTHER_COMPUTER, BESIDE), is_at(FIRST_COMPUTER, HOME)],
            ..gone_to()
        };
        let report = watch::Sender::new(Reaching::Seeking);
        let way = Way {
            halo: &halo,
            network: &network,
            introducers: Vec::new(),
            to: &To::default(),
            report: &report,
        };
        let home = PrivateKey::from_seed(FIRST_COMPUTER).public_key();
        let mut goes = std::pin::pin!(way.goes_itself());
        let away = tokio::select! {
            biased;
            _ = &mut goes => panic!("one is away and the other says nothing"),
            sought = halo.sought_directly(&home) => sought,
        };
        assert!(away.is_err());
        beside.linked(&device.public_key()).await;

        let udp = behind(Kind::Open, HOME, &internet);
        let computer = started(&context, udp, FIRST_COMPUTER, FIRST, &held);
        computer.peer_at(&device.public_key(), vec![format!("{AWAY}:{HALO}")]);
        let Ok((opened_at, Some(_))) = goes.await else {
            panic!("the network's own computer is there now");
        };
        assert_eq!(opened_at, home);
    });
}

#[test]
fn a_link_nobody_registered_leads_nowhere_until_it_is_tried_again() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let mut phone = phone(&context, &internet, by_its_link());
        phone.comes_to(Reaching::Nowhere(Nowhere::Unknown)).await;
        assert!(phone.opener.open().await.is_err());
        let _home = computer(&context, &internet, FIRST_COMPUTER, &Held::default()).await;
        phone.again.notify_one();
        phone.comes_to(Reaching::Named).await;
    });
}

#[test]
fn a_network_looked_for_with_no_way_out_says_nothing_of_who_would_lead_there() {
    let introducer = seats(&[listed()])[0].key.clone();
    let unanswered = halo::Error::Unreachable(introducer.clone());
    let unanswered = [(introducer.clone(), Unfound::Unasked(unanswered.into()))];
    let too_old = [(introducer, Unfound::Unasked(Unasked::Older))];
    let unasked = Reaching::Nowhere(Nowhere::Unasked);
    assert_eq!(led_to(&unanswered, true), Reaching::Offline);
    assert_eq!(led_to(&unanswered, false), unasked);
    assert_eq!(led_to(&too_old, true), unasked);
}

#[test]
fn an_introducer_that_had_its_say_is_asked_again_once_its_link_ended() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let network = by_its_link();
        let introducers = seats(&network.introducers);
        let introducer = introducers[0].key.clone();
        let identity = PrivateKey::from_seed(PHONE);
        let on = away(&internet)().unwrap();
        let halo = halo_on(&context.child("phone"), &identity, on, None).unwrap();
        let halo = Arc::new(halo);
        halo.coordinate(introducers.clone());
        halo.linked(&introducer).await;
        let (_learned, mut known) = watch::channel(network.clone());
        let to = To::default();
        let report = watch::Sender::new(Reaching::Seeking);
        let way = Way {
            halo: &halo,
            network: &network,
            introducers,
            to: &to,
            report: &report,
        };
        let nowhere = Reaching::Nowhere(Nowhere::Unasked);
        way.waits(
            nowhere.clone(),
            std::slice::from_ref(&introducer),
            &[],
            &mut known,
        )
        .await;
        let too_old = unreached(&[(introducer, Unfound::Unasked(Unasked::Older))]);
        let mut waits = std::pin::pin!(way.waits(nowhere, &too_old, &[], &mut known));
        assert!(waits.as_mut().now_or_never().is_none());
        halo.coordinate(Vec::new());
        waits.await;
    });
}

#[test]
fn a_link_an_introducer_carries_is_let_go_where_a_direct_one_is_waited_for() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let home = computer(&context, &internet, FIRST_COMPUTER, &Held::default()).await;
        let network = let_in_by(FIRST_COMPUTER);
        let introducers = seats(&network.introducers);
        let introducer = introducers[0].key.clone();
        let identity = PrivateKey::from_seed(PHONE);
        let on = away(&internet)().unwrap();
        let halo = halo_on(&context.child("phone"), &identity, on, None).unwrap();
        let halo = Arc::new(halo);
        halo.coordinate(introducers.clone());
        let computer = PrivateKey::from_seed(FIRST_COMPUTER).public_key();
        let genesis = founded_by(FIRST).genesis();
        let carried = halo.introduced_by(&introducer, genesis, &computer).await;
        carried.unwrap();
        assert_eq!(halo.path(&computer), Some(Path::Introduced));
        let (_learned, mut known) = watch::channel(network.clone());
        let to = To::default();
        let report = watch::Sender::new(Reaching::Seeking);
        let way = Way {
            halo: &halo,
            network: &network,
            introducers,
            to: &to,
            report: &report,
        };
        let barred = Unmet::Undialed { inside: false };
        let steps = vec![(introducer.clone(), barred)];
        let unmet = way.came_to(&steps);
        let astray = [(computer.clone(), Astray::Unlinked(steps))];
        let mut waits = std::pin::pin!(way.waits(unmet.clone(), &[], &astray, &mut known));
        assert!(waits.as_mut().now_or_never().is_none());
        let device = identity.public_key();
        tokio::join!(halo.unlinked(&computer), home.halo.unlinked(&device));
        assert!(waits.as_mut().now_or_never().is_none());
        assert_eq!(*report.borrow(), unmet);
    });
}

#[test]
fn whether_a_link_leads_anywhere_is_asked_as_often_as_somebody_wants_to_know() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let identity = PrivateKey::from_seed(PHONE);
        let (asked, heard) = mpsc::unbounded_channel();
        let reach = Reach {
            keys: PathBuf::new(),
            key: [0; 32],
            named: AtomicU64::new(0),
            asked,
        };
        let runs = context.child("device");
        tokio::spawn(reaching(runs, identity, heard, away(&internet)));
        assert_eq!(reach.looked_up(by_its_link()).await, None);
        let _home = computer(&context, &internet, FIRST_COMPUTER, &Held::default()).await;
        let known = reach.looked_up(by_its_link()).await.unwrap();
        assert_eq!(known.seated.set(), testkit::seated(1, FIRST).set());
        let mut others = by_its_link();
        others.sought = Sought::Known(GoesBy {
            genesis: founded_by(FIRST).genesis(),
            set: testkit::seated(1, SECOND).set(),
        });
        assert_eq!(reach.looked_up(others).await, None);
    });
}

#[test]
fn a_network_run_by_others_than_the_ones_a_device_knows_is_not_opened() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let _meeting = meeting(&context, &internet);
        let _home = computer(&context, &internet, FIRST_COMPUTER, &Held::default()).await;
        let mut network = by_its_link();
        network.sought = Sought::Known(GoesBy {
            genesis: founded_by(FIRST).genesis(),
            set: testkit::seated(1, SECOND).set(),
        });
        let mut phone = phone(&context, &internet, network);
        phone.comes_to(Reaching::Nowhere(Nowhere::Another)).await;
        assert!(phone.card.borrow().is_none());
    });
}
