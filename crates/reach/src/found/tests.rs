//! A device that holds a network's link alone, the introducer that knows the network, and the network's computers.

use std::collections::HashSet;
use std::pin::Pin;
use std::sync::Mutex;

use finding::testkit::{self, FIRST, SECOND, founded_by, signed};
use finding::{Answer, Ask, GoesBy};
use futures::FutureExt as _;
use halo::Verdict;
use halo::nat::{Internet, Kind, Router};
use noded_client::ways::Opener as _;

use super::*;
use crate::tests::{AWAY, HALO, HOME, answered, answers, behind, introducer, linked, meeting};

const PHONE: u64 = 21;
const FIRST_COMPUTER: u64 = 2;
const OTHER_COMPUTER: u64 = 3;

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

/// A computer of the network, whose card the introducer keeps while it is up.
async fn computer(
    context: &runtime::Context,
    internet: &Internet,
    seed: u64,
    held: &Held,
) -> Computer {
    let config = halo::Config {
        egress_bytes_per_sec: None,
        udp: behind(Kind::Cone, HOME, internet),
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
    let identity = PrivateKey::from_seed(seed);
    let introducers = seats(&[listed()]);
    let meeting = introducers[0].key.clone();
    assert_ne!(identity.public_key(), meeting, "it would link with itself");
    let halo = Halo::start(&context.child("home"), identity, config).unwrap();
    let Ok(asked) = halo.plane().streams_taking_introduced(halo_lane::LANE) else {
        panic!("the lane is bound once");
    };
    answers(asked);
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
        computer: None,
        let_in: false,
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
    known: watch::Receiver<Option<Known>>,
}

impl Phone {
    async fn comes_to(&mut self, now: Reaching) {
        let reported = self.reported.wait_for(|reported| *reported == now);
        reported.await.unwrap();
    }

    fn named(&self) -> Vec<u8> {
        self.known.borrow().as_ref().unwrap().card.computer.clone()
    }
}

fn away(internet: &Internet) -> impl Fn() -> io::Result<Sockets> + Clone + Send + 'static + use<> {
    let router = Router::new(Kind::Cone, AWAY, internet);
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
    let (opens, opened) = mpsc::unbounded_channel();
    let (learned, known) = watch::channel(network);
    let (found, shown) = watch::channel(None);
    let (report, reported) = watch::channel(Reaching::Seeking);
    let again: Arc<Notify> = Arc::default();
    let bound = Bound {
        known,
        opened,
        again: again.clone(),
        found,
    };
    let context = context.child("phone");
    let identity = PrivateKey::from_seed(PHONE);
    tokio::spawn(kept(context, identity, bound, away(internet), report));
    let opener = Ways {
        opens,
        reported: reported.clone(),
    };
    Phone {
        opener,
        learned,
        again,
        reported,
        known: shown,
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
            &mut known,
        )
        .await;
        let too_old = unreached(&[(introducer, Unfound::Unasked(Unasked::Older))]);
        let mut waits = std::pin::pin!(way.waits(nowhere, &too_old, &mut known));
        assert!(waits.as_mut().now_or_never().is_none());
        halo.coordinate(Vec::new());
        waits.await;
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
        assert!(phone.known.borrow().is_none());
    });
}
