use std::io::IoSliceMut;
use std::os::unix::fs::PermissionsExt as _;
use std::pin::Pin;
use std::task::{Context, Poll};

use halo::Verdict;
use halo::nat::{Host, Internet, Kind, Router};
use node_seal::reach::{Pass, Proof};
use noded_client::ways::Opener as _;
use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, UdpPoller};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;

#[test]
fn the_halo_key_is_made_once_and_read_back_after() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("keys").join(KEY);
    let made = identity(&path).unwrap();
    let read = identity(&path).unwrap();
    assert_eq!(made.public_key(), read.public_key());
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_halo_key_cut_off_as_it_was_written_is_made_again() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(KEY);
    for cut_off in [&[][..], &[7; KEY_BYTES - 1]] {
        std::fs::write(&path, cut_off).unwrap();
        let made = identity(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap().len(), KEY_BYTES);
        assert_eq!(identity(&path).unwrap().public_key(), made.public_key());
    }
}

#[test]
fn a_look_up_nothing_answered_while_the_device_had_no_way_out_says_so_and_no_more() {
    let of = |steps: &[Unmet]| -> Vec<(String, Unmet)> {
        let at = |step: &Unmet| ("meet.example:9100".to_owned(), *step);
        steps.iter().map(at).collect()
    };
    let unanswered = of(&[Unmet::Unreached, Unmet::Unreached]);
    let some_answered = of(&[Unmet::Unreached, Unmet::Unlinked]);
    assert_eq!(came_to(unanswered.clone(), true), Reaching::Offline);
    assert_eq!(
        came_to(unanswered.clone(), false),
        Reaching::Unmet(unanswered)
    );
    assert_eq!(
        came_to(some_answered.clone(), true),
        Reaching::Unmet(some_answered)
    );
    assert_eq!(came_to(Vec::new(), true), Reaching::Unmet(Vec::new()));
}

#[tokio::test]
async fn a_connection_crosses_to_the_opened_stream_both_ways() {
    let (local, mut asker) = tokio::io::duplex(64);
    let (node, mut far) = tokio::io::duplex(64);
    tokio::spawn(piped(local, node));
    asker.write_all(b"asked").await.unwrap();
    let mut asked = [0; 5];
    far.read_exact(&mut asked).await.unwrap();
    assert_eq!(&asked, b"asked");
    far.write_all(b"answer").await.unwrap();
    drop(far);
    let mut answer = Vec::new();
    asker.read_to_end(&mut answer).await.unwrap();
    assert_eq!(answer, b"answer");
}

fn over(opens: mpsc::UnboundedSender<Opening>) -> Ways {
    let (_, reported) = watch::channel(Reaching::Seeking);
    Ways { opens, reported }
}

#[tokio::test]
async fn a_way_opened_carries_the_stream_its_reach_answers_with() {
    let (opens, mut opened) = mpsc::unbounded_channel::<Opening>();
    let opening = tokio::spawn(over(opens).open());
    let (near, mut far) = tokio::io::duplex(64);
    let answer = opened.recv().await.unwrap();
    assert!(answer.send(Ok(near)).is_ok());
    let Ok(Ok(mut way)) = opening.await else {
        panic!("the way did not open");
    };
    way.write_all(b"asked").await.unwrap();
    let mut asked = [0; 5];
    far.read_exact(&mut asked).await.unwrap();
    assert_eq!(&asked, b"asked");
}

#[tokio::test]
async fn a_way_whose_reach_has_stopped_opens_nothing() {
    let (opens, opened) = mpsc::unbounded_channel::<Opening>();
    drop(opened);
    let Err(stopped) = over(opens).open().await else {
        panic!("a stopped reach opened a way");
    };
    assert_eq!(stopped.to_string(), "this device's reach has stopped");
}

#[tokio::test]
async fn a_link_that_another_replaces_before_anybody_looks_has_fallen() {
    let report = watch::Sender::new(Reaching::Linked);
    let way = Ways {
        opens: mpsc::unbounded_channel().0,
        reported: report.subscribe(),
    };
    let mut fell = way.links(false);
    assert!(futures::poll!(&mut fell).is_pending(), "it stands");
    report.send_replace(Reaching::Seeking);
    report.send_replace(Reaching::Linked);
    assert!(futures::poll!(&mut fell).is_ready());
    let mut next_fell = way.links(false);
    assert!(futures::poll!(&mut next_fell).is_pending(), "the next one");
}

pub(crate) const HALO: u16 = 9100;
const MEETING: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 1);
pub(crate) const HOME: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 7);
pub(crate) const AWAY: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 9);
const SILENT: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
const ELSEWHERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 11);

struct Inviting {
    node: PublicKey,
    invite: [u8; 32],
}

impl halo::Admission for Inviting {
    fn admits(
        &self,
        key: PublicKey,
        proof: Option<Vec<u8>>,
    ) -> Pin<Box<dyn Future<Output = Verdict> + Send>> {
        let proven = proof.as_deref().and_then(Proof::read);
        let invite = proven.and_then(|proof| proof.invite(self.node.as_ref(), key.as_ref()));
        let verdict = match invite == Some(self.invite) {
            true => Verdict::Admitted,
            false => Verdict::Refused,
        };
        Box::pin(std::future::ready(verdict))
    }

    fn strangers(&self) -> bool {
        true
    }
}

pub(crate) fn behind(kind: Kind, public: Ipv4Addr, internet: &Internet) -> Udp {
    let router = Router::new(kind, public, internet);
    router.behind(HALO).unwrap().into()
}

pub(crate) fn bytes(key: &PrivateKey) -> [u8; 32] {
    key.public_key().as_ref().try_into().unwrap()
}

/// A node behind its router, linked to its coordinator, that answers every question put to it.
pub(crate) struct Home {
    invite: String,
    pub(crate) member: Halo,
    _coordinator: halo::Coordinator,
}

const NODE: u64 = 2;
const MET_BY: u64 = 1;
const CARRIES: halo::Carries = halo::Carries {
    at_once: 8,
    bytes_each: 8 << 20,
    bytes_a_day: u64::MAX,
};

pub(crate) fn meeting(context: &runtime::Context, internet: &Internet) -> halo::Coordinator {
    halo::Coordinator::start(
        &context.child("meeting"),
        PrivateKey::from_seed(MET_BY),
        behind(Kind::Open, MEETING, internet),
        halo::Introducer::unkept(CARRIES),
    )
    .unwrap()
}

/// Where `meeting` is found.
pub(crate) fn introducer() -> Coordinator {
    Coordinator {
        key: bytes(&PrivateKey::from_seed(MET_BY)),
        at: format!("{MEETING}:{HALO}"),
    }
}

pub(crate) async fn home(context: &runtime::Context, internet: &Internet) -> Home {
    let node = PrivateKey::from_seed(NODE);
    let coordinator = meeting(context, internet);
    let access = Access {
        node: bytes(&node),
        chain: "home-1".to_owned(),
        coordinators: vec![introducer()],
        sequence: 1,
    };
    let pass = Pass::inviting(access.sign(&node));
    Home {
        invite: pass.write(),
        member: member(&context.child("node"), internet, &pass).await,
        _coordinator: coordinator,
    }
}

impl Home {
    pub(crate) async fn restarts_its_node(
        &mut self,
        context: &runtime::Context,
        internet: &Internet,
    ) {
        self.member.hang_up().await;
        let pass = Pass::read(&self.invite).unwrap();
        self.member = member(&context.child("restarted"), internet, &pass).await;
    }
}

async fn member(context: &runtime::Context, internet: &Internet, pass: &Pass) -> Halo {
    let member = quiet_member(context, internet, pass).await;
    member.plane().lanes(vec![served()]);
    member
}

fn served() -> Lane {
    Lane {
        id: 3,
        ..lane_numbered_by_its_far_end(halo_lane::LANE)
    }
}

/// A node that has yet to say which lanes it serves, so whoever opens a stream to it waits.
async fn quiet_member(context: &runtime::Context, internet: &Internet, pass: &Pass) -> Halo {
    let node = PrivateKey::from_seed(NODE);
    let config = halo::Config {
        egress_bytes_per_sec: None,
        udp: behind(Kind::Cone, HOME, internet),
        door: None,
        connections: Arc::default(),
        reach: halo::Https::shared(),
        queues: halo::Queues::default(),
        admission: Some(Arc::new(Inviting {
            node: node.public_key(),
            invite: pass.invite_key().unwrap(),
        })),
        lanes: None,
    };
    let member = Halo::start(context, node, config).unwrap();
    let Ok(asked) = member.plane().streams(halo_lane::LANE, WAITING) else {
        panic!("the lane is bound once");
    };
    answers(asked);
    let coordinators = seats(&pass.signed.access.coordinators);
    let meeting = coordinators[0].key.clone();
    member.coordinate(coordinators);
    member.linked(&meeting).await;
    held(&member, &meeting).await;
    member
}

fn answers(asked: halo::Streams<Arc<halo::Links>>) {
    tokio::spawn(async move {
        while let Some(asked) = asked.accept().await {
            tokio::spawn(async move {
                let mut stream = Box::pin(asked.stream);
                let mut question = [0; 5];
                while stream.read_exact(&mut question).await.is_ok() {
                    assert_eq!(&question, b"asked");
                    stream.write_all(b"answer").await.unwrap();
                }
            });
        }
    });
}

/// Returns once `meeting` holds its end of `member`'s link: it has answered what `member` asked over
/// it, for a key linked to nobody. Until then it tells a device that no such node is linked.
async fn held(member: &Halo, meeting: &PublicKey) {
    let absent = PrivateKey::from_seed(ABSENT).public_key();
    member.peer([reached_where_coordinators_say(absent.clone())]);
    let answered = member.sought(&absent).await;
    assert_eq!(answered, Err(vec![(meeting.clone(), Unmet::Unlinked)]));
}

/// A device that holds nothing of the node but the text of its invite.
struct Away {
    opener: Ways,
    learned: watch::Sender<Node>,
    again: Arc<Notify>,
    reported: watch::Receiver<Reaching>,
}

pub(crate) fn linked(now: &Reaching) -> bool {
    *now == Reaching::Linked
}

pub(crate) fn invited(home: &Home) -> Node {
    let device = &PrivateKey::from_seed(DEVICE);
    let shown = Pass::read(&home.invite).unwrap();
    Node {
        base: "https://home.invalid".to_owned(),
        at: Vec::new(),
        proofs: Vec::from([shown.invited(&bytes(device)).unwrap().write()]),
        access: shown.signed.access,
    }
}

pub(crate) const DEVICE: u64 = 3;
const ABSENT: u64 = 4;

/// How many streams a node's own halo lane keeps waiting unless its owner says otherwise.
pub(crate) const WAITING: usize = 64;

fn away(
    context: &runtime::Context,
    node: Node,
    socket: impl Fn() -> io::Result<Udp> + Send + 'static,
) -> Away {
    let device = PrivateKey::from_seed(DEVICE);
    let (learned, known) = watch::channel(node);
    let (opens, opened) = mpsc::unbounded_channel();
    let (report, reported) = watch::channel(Reaching::Seeking);
    let context = context.child("device");
    let again: Arc<Notify> = Arc::default();
    let leaves = again.clone();
    let sockets = move || {
        let udp = socket()?;
        Ok(Sockets { udp, door: None })
    };
    let kept = kept(context, device, known, opened, leaves, sockets, report);
    tokio::spawn(kept);
    Away {
        opener: Ways {
            opens,
            reported: reported.clone(),
        },
        learned,
        again,
        reported,
    }
}

async fn streamed(halo: &Halo, node: &PublicKey) -> impl AsyncRead + AsyncWrite + Unpin {
    let plane = halo.plane();
    let stream = plane.open(halo_lane::LANE, node, Class::Client, &[]);
    match stream.await {
        Ok(stream) => Box::pin(stream),
        Err(error) => panic!("no stream opens over the link: {error}"),
    }
}

pub(crate) async fn answered(way: &mut (impl AsyncRead + AsyncWrite + Unpin)) {
    asked(way).await.unwrap();
}

async fn asked(way: &mut (impl AsyncRead + AsyncWrite + Unpin)) -> io::Result<()> {
    way.write_all(b"asked").await?;
    let mut answer = [0; 6];
    way.read_exact(&mut answer).await?;
    assert_eq!(&answer, b"answer");
    Ok(())
}

fn lost(ended: &io::Error) -> Option<&quinn::ConnectionError> {
    std::error::Error::source(ended)?.downcast_ref()
}

#[test]
fn a_question_crosses_to_a_node_behind_a_router_with_nothing_but_its_invite() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let socket = move || Ok(behind(Kind::Cone, AWAY, &internet));
        let away = away(&context, invited(&home), socket);
        let mut way = match away.opener.open().await {
            Ok(way) => way,
            Err(error) => panic!("no question crosses the link: {error}"),
        };
        answered(&mut way).await;
    });
}

#[test]
fn a_phone_whose_carrier_loses_its_answers_to_strangers_links_where_its_node_said_it_is() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let node = Node {
            at: vec![format!("{HOME}:{HALO}")],
            ..invited(&home)
        };
        let carried = move || Ok(behind(Kind::Carrier, AWAY, &internet));
        let mut away = away(&context, node, carried);
        let came_to = away.reported.wait_for(|now| *now != Reaching::Seeking);
        assert_eq!(*came_to.await.unwrap(), Reaching::Linked);
        answered(&mut away.opener.open().await.unwrap()).await;
    });
}

#[test]
fn what_is_learned_of_a_linked_node_leaves_its_link() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let socket = move || Ok(behind(Kind::Cone, AWAY, &internet));
        let mut away = away(&context, invited(&home), socket);
        let mut way = away.opener.open().await.unwrap();
        answered(&mut way).await;
        away.reported.wait_for(linked).await.unwrap();
        let spent = Node {
            proofs: Vec::new(),
            ..invited(&home)
        };
        away.learned.send_replace(spent);
        answered(&mut way).await;
        answered(&mut away.opener.open().await.unwrap()).await;
        assert!(!away.reported.has_changed().unwrap(), "the link was let go");
    });
}

#[test]
fn a_device_turned_down_by_one_proof_is_let_in_by_the_next_it_holds() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let router = Router::new(Kind::Cone, AWAY, &internet);
        let port = AtomicU64::new(HALO.into());
        let socket = move || {
            let port = port.fetch_add(1, Ordering::Relaxed);
            Ok(router.behind(port.try_into().unwrap())?.into())
        };
        let mut node = invited(&home);
        node.proofs.insert(0, b"spent".to_vec());
        let away = away(&context, node, socket);
        let mut way = away.opener.open().await.unwrap();
        answered(&mut way).await;
    });
}

#[test]
fn a_device_back_from_sleep_reaches_its_node_by_a_new_halo() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let (asks, mut asked) = mpsc::unbounded_channel();
        let silent = Router::new(Kind::Firewalled, SILENT, &internet);
        let away = away(&context, invited(&home), move || {
            let host = Router::new(Kind::Cone, AWAY, &internet).behind(HALO)?;
            asks.send(host.clone()).unwrap();
            Ok(host.into())
        });
        let first = asked.recv().await.unwrap();
        let mut before = away.opener.open().await.unwrap();
        answered(&mut before).await;
        first.moves_behind(&silent).unwrap();
        let device = PrivateKey::from_seed(DEVICE).public_key();
        home.member.unlink(&device);
        home.member.unlinked(&device).await;
        away.again.notify_one();
        asked.recv().await.unwrap();
        assert_eq!(before.read(&mut [0]).await.unwrap(), 0);
        answered(&mut away.opener.open().await.unwrap()).await;
    });
}

#[test]
fn a_device_that_moved_to_another_network_is_linked_from_there_before_its_old_link_ends() {
    is_linked_anew_before_its_old_link_ends(|host, _, internet| {
        host.moves_behind(&Router::new(Kind::Cone, ELSEWHERE, internet))
    });
}

#[test]
fn a_device_whose_router_started_again_untold_is_linked_anew_before_its_old_link_ends() {
    is_linked_anew_before_its_old_link_ends(|host, router, _| {
        host.moves_untold(&router.started_again(ELSEWHERE))
    });
}

fn is_linked_anew_before_its_old_link_ends(
    moves: impl FnOnce(&Host, &Router, &Internet) -> io::Result<()>,
) {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let router = Router::new(Kind::Cone, AWAY, &internet);
        let host = router.behind(HALO).unwrap();
        let on = Sockets {
            udp: host.clone().into(),
            door: None,
        };
        let device = PrivateKey::from_seed(DEVICE);
        let known = invited(&home);
        let (halo, node) = started(&context.child("device"), &device, &known, on).unwrap();
        let (_learned, mut known) = watch::channel(known);
        let (report, mut reported) = watch::channel(Reaching::Seeking);
        let moved = async {
            reported.wait_for(linked).await.unwrap();
            let mut way = streamed(&halo, &node).await;
            answered(&mut way).await;
            moves(&host, &router, &internet).unwrap();
            let went_along = asked(&mut way).await;
            let Err(ended) = went_along else {
                return;
            };
            let died = matches!(lost(&ended), None | Some(quinn::ConnectionError::TimedOut));
            assert!(!died, "no other link took its place: {ended}");
            reported.wait_for(linked).await.unwrap();
            answered(&mut streamed(&halo, &node).await).await;
        };
        let mut nth = 0;
        tokio::select! {
            () = tended(&halo, &node, &mut known, &mut nth, &report) => {
                panic!("the node turned this device down");
            }
            () = moved => {}
        }
    });
}

#[test]
fn a_device_that_moved_seeks_its_node_while_its_old_link_still_counts() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let host = Router::new(Kind::Cone, AWAY, &internet)
            .behind(HALO)
            .unwrap();
        let nowhere = Router::new(Kind::Cone, ELSEWHERE, &Internet::default());
        let moving = host.clone();
        let away = away(&context, invited(&home), move || Ok(host.clone().into()));
        let mut way = away.opener.open().await.unwrap();
        answered(&mut way).await;
        away.opener.links(true).await;
        moving.moves_behind(&nowhere).unwrap();
        away.opener.links(false).await;
        assert_eq!(*away.reported.borrow(), Reaching::Seeking);
        let mut read = [0];
        let ended = tokio::select! {
            biased;
            _ = way.read(&mut read) => true,
            () = std::future::ready(()) => false,
        };
        assert!(!ended, "it was said to be linked until that link ended");
    });
}

#[test]
fn a_link_that_outlived_the_background_keeps_its_streams() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let (asks, mut asked) = mpsc::unbounded_channel();
        let mut away = away(&context, invited(&home), move || {
            asks.send(()).unwrap();
            Ok(behind(Kind::Cone, AWAY, &internet))
        });
        asked.recv().await.unwrap();
        let mut way = away.opener.open().await.unwrap();
        answered(&mut way).await;
        away.reported.wait_for(linked).await.unwrap();
        away.again.notify_one();
        asked.recv().await.unwrap();
        answered(&mut way).await;
        answered(&mut away.opener.open().await.unwrap()).await;
        assert!(!away.reported.has_changed().unwrap(), "the link was let go");
    });
}

#[test]
fn a_link_that_stands_is_kept_until_its_node_answers_though_another_halo_links_first() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let mut home = home(&context, &internet).await;
        home.member.hang_up().await;
        let pass = Pass::read(&home.invite).unwrap();
        home.member = quiet_member(&context.child("quiet"), &internet, &pass).await;
        let node = invited(&home);
        let device = PrivateKey::from_seed(DEVICE);
        let start = |turn: u64| {
            let context = context.child("device").with_attribute("turn", turn);
            let udp = behind(Kind::Cone, AWAY, &internet);
            started(&context, &device, &node, Sockets { udp, door: None })
        };
        let (halo, key) = start(0).unwrap();
        asking(&halo, &key, &node, 0);
        halo.linked(&key).await;
        let (_learned, known) = watch::channel(invited(&home));
        let report = watch::Sender::new(Reaching::Linked);
        let again = Notify::new();
        again.notify_one();
        let (begins, mut begun) = mpsc::unbounded_channel();
        let mut another = || -> io::Result<Started> {
            let (next, key) = start(1)?;
            begins.send(next.clone()).unwrap();
            Ok((next, key))
        };
        let answered_after_all = async {
            let next = begun.recv().await.unwrap();
            next.linked(&key).await;
            home.member.plane().lanes(vec![served()]);
            assert!(carries(&halo, &key).await);
        };
        tokio::select! {
            biased;
            _ = followed(&again, &halo, &key, &known, &report, &mut another) => {
                panic!("the link was let go");
            }
            () = answered_after_all => {}
        }
    });
}

#[test]
fn a_link_that_outlived_the_background_stays_though_no_other_halo_can_be_introduced() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let (asks, mut asked) = mpsc::unbounded_channel();
        let mut away = away(&context, invited(&home), move || {
            asks.send(()).unwrap();
            Ok(behind(Kind::Cone, AWAY, &internet))
        });
        asked.recv().await.unwrap();
        let mut way = away.opener.open().await.unwrap();
        answered(&mut way).await;
        away.reported.wait_for(linked).await.unwrap();
        let mut cut_off = invited(&home);
        cut_off.access.coordinators[0].at = "nowhere".to_owned();
        away.learned.send_replace(cut_off);
        away.again.notify_one();
        asked.recv().await.unwrap();
        answered(&mut way).await;
        answered(&mut away.opener.open().await.unwrap()).await;
        assert!(!away.reported.has_changed().unwrap(), "the link was let go");
    });
}

/// A socket the system took back while the app slept: what it is given to send is lost with no word of
/// it, as quinn-udp has it for every socket of a system, and reading it says that it is gone.
#[derive(Debug)]
struct TakenBack;

impl UdpPoller for TakenBack {
    fn poll_writable(self: Pin<&mut Self>, _: &mut Context) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

impl AsyncUdpSocket for TakenBack {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(TakenBack)
    }

    fn try_send(&self, _: &Transmit) -> io::Result<()> {
        Ok(())
    }

    fn poll_recv(
        &self,
        _: &mut Context,
        _: &mut [IoSliceMut<'_>],
        _: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        Poll::Ready(Err(io::ErrorKind::NotConnected.into()))
    }

    fn local_addr(&self) -> io::Result<std::net::SocketAddr> {
        Ok((Ipv4Addr::LOCALHOST, HALO).into())
    }
}

#[test]
fn a_device_whose_socket_was_taken_back_reaches_its_node_by_another() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let (asks, mut asked) = mpsc::unbounded_channel();
        let turns = AtomicU64::new(0);
        let away = away(&context, invited(&home), move || {
            asks.send(()).unwrap();
            Ok(match turns.fetch_add(1, Ordering::Relaxed) {
                0 => {
                    let routes = Router::new(Kind::Cone, SILENT, &internet).behind(HALO)?;
                    Udp::Abstract(Arc::new(TakenBack), routes)
                }
                _ => behind(Kind::Cone, AWAY, &internet),
            })
        });
        let mut way = away.opener.open().await.unwrap();
        answered(&mut way).await;
        asked.recv().await.unwrap();
        asked.recv().await.unwrap();
    });
}
