use std::os::unix::fs::PermissionsExt as _;
use std::pin::Pin;

use halo::Verdict;
use halo::nat::{Internet, Kind, Router};
use node_seal::reach::{Pass, Proof};
use noded_client::ways::Opener as _;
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

#[tokio::test]
async fn a_way_opened_carries_the_stream_its_reach_answers_with() {
    let (opens, mut opened) = mpsc::unbounded_channel::<Opening>();
    let opening = Ways(opens).open();
    let (near, mut far) = tokio::io::duplex(64);
    let answer = opened.recv().await.unwrap();
    assert!(answer.send(Ok(near)).is_ok());
    let Ok(mut way) = opening.await else {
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
    let Err(stopped) = Ways(opens).open().await else {
        panic!("a stopped reach opened a way");
    };
    assert_eq!(stopped.to_string(), "this device's reach has stopped");
}

const HALO: u16 = 9100;
const MEETING: Ipv4Addr = Ipv4Addr::new(203, 0, 113, 1);
const HOME: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 7);
const AWAY: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 9);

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

fn behind(kind: Kind, public: Ipv4Addr, internet: &Internet) -> Udp {
    let router = Router::new(kind, public, internet);
    Udp::Abstract(router.behind(HALO).unwrap())
}

fn bytes(key: &PrivateKey) -> [u8; 32] {
    key.public_key().as_ref().try_into().unwrap()
}

#[test]
fn a_question_crosses_to_a_node_behind_a_router_with_nothing_but_its_invite() {
    runtime::Runner::default().start(|context| async move {
        let [meeting, node, device] = [1, 2, 3].map(PrivateKey::from_seed);
        let internet = Internet::default();
        let _coordinator = halo::Coordinator::start(
            &context.child("meeting"),
            meeting.clone(),
            behind(Kind::Open, MEETING, &internet),
        )
        .unwrap();
        let access = Access {
            node: bytes(&node),
            chain: "home-1".to_owned(),
            coordinators: vec![Coordinator {
                key: bytes(&meeting),
                at: format!("{MEETING}:{HALO}"),
            }],
            sequence: 1,
        };
        let pass = Pass::inviting(access.sign(&node));
        let config = halo::Config {
            chain: "home-1".to_owned(),
            egress_bytes_per_sec: None,
            udp: behind(Kind::Cone, HOME, &internet),
            reach: halo::Https::shared(),
            queues: halo::Queues::default(),
            admission: Some(Arc::new(Inviting {
                node: node.public_key(),
                invite: pass.invite_key().unwrap(),
            })),
        };
        let member = Halo::start(&context.child("node"), node.clone(), config).unwrap();
        member.plane().lanes(vec![Lane { id: 3, ..lane() }]);
        let Ok(asked) = member.plane().streams(halo_lane::LANE, 1) else {
            panic!("the lane is bound once");
        };
        let answering = tokio::spawn(async move {
            let mut stream = Box::pin(asked.accept().await.unwrap().stream);
            let mut question = [0; 5];
            stream.read_exact(&mut question).await.unwrap();
            assert_eq!(&question, b"asked");
            stream.write_all(b"answer").await.unwrap();
            stream.shutdown().await.unwrap();
            stream.read_to_end(&mut Vec::new()).await.unwrap();
        });
        member.coordinate(seats(&pass.signed.access.coordinators));
        member.linked(&meeting.public_key()).await;

        let shown = Pass::read(&pass.write()).unwrap();
        let (opens, opened) = mpsc::unbounded_channel();
        let opener: Arc<dyn ways::Opener> = Arc::new(Ways(opens));
        let base = "https://home.invalid".to_owned();
        let bound = Bound {
            node: Node {
                base: base.clone(),
                proof: shown.invited(&bytes(&device)).map(|proof| proof.write()),
                access: shown.signed.access,
            },
            named: 1,
            opened,
            held: Held {
                base,
                opener: opener.clone(),
                tasks: Vec::new(),
            },
        };
        let (report, _reported) = watch::channel(Reaching::Seeking);
        let udp = behind(Kind::Cone, AWAY, &internet);
        let _held = reached(&context.child("device"), &device, bound, udp, report).unwrap();
        let mut way = match opener.open().await {
            Ok(way) => way,
            Err(error) => panic!("no question crosses the link: {error}"),
        };
        way.write_all(b"asked").await.unwrap();
        let mut answer = [0; 6];
        way.read_exact(&mut answer).await.unwrap();
        assert_eq!(&answer, b"answer");
        drop(way);
        answering.await.unwrap();
    });
}
