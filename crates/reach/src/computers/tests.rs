//! A device whose node is never met, and what it hears of a computer of its network over a link of
//! its own. The computer is the one node `crate::tests::home` starts.

use std::future::ready;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};

use commonware_cryptography::Signer as _;
use commonware_cryptography::ed25519::PrivateKey;
use commonware_runtime::{Runner as _, Supervisor as _, tokio as runtime};
use halo::nat::{Internet, Kind, Router};

use super::*;
use crate::tests::{AWAY, DEVICE, HALO, Home, WAITING, bytes, home, invited};
use crate::{Lane, Node, Reach, Sockets, reaching};

const BASE: &str = "https://unmet.invalid";
const FEED: &str = "owner/program/feed";
const ASK: &[u8] = b"which one";
const UNMET: u64 = 5;

/// Who listens on `FEED`, as its computer sees them: dropped, their stream is finished.
struct Listener {
    asked: Vec<u8>,
    relayed: bool,
    says: mpsc::UnboundedSender<&'static [u8]>,
}

fn feed(computer: &Halo) -> mpsc::UnboundedReceiver<Listener> {
    let plane = computer.plane();
    plane.lanes(vec![Lane {
        id: 5,
        ..lane_numbered_by_its_far_end(FEED)
    }]);
    let Ok(streams) = plane.streams_taking_relayed(FEED, WAITING) else {
        panic!("the lane is bound once");
    };
    let (tells, listeners) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Some(inbound) = streams.accept().await {
            let mut stream = Box::pin(inbound.stream);
            let mut asked = Vec::new();
            stream.read_to_end(&mut asked).await.unwrap();
            let (says, mut said) = mpsc::unbounded_channel::<&[u8]>();
            let listener = Listener {
                asked,
                relayed: inbound.relayed,
                says,
            };
            let _ = tells.send(listener);
            tokio::spawn(async move {
                while let Some(words) = said.recv().await {
                    stream.write_all(words).await.unwrap();
                }
                let _ = stream.shutdown().await;
            });
        }
    });
    listeners
}

fn unmet(home: &Home) -> Node {
    let mut node = invited(home);
    node.base = BASE.to_owned();
    node.access.node = bytes(&PrivateKey::from_seed(UNMET));
    node.proofs.clear();
    node
}

fn device(context: &runtime::Context, home: &Home, internet: &Internet) -> Reach {
    let identity = PrivateKey::from_seed(DEVICE);
    let router = Router::new(Kind::Cone, AWAY, internet);
    let port = Arc::new(AtomicU16::new(HALO));
    let sockets = move || {
        let host = router.behind(port.fetch_add(1, Ordering::Relaxed))?;
        Ok(Sockets {
            udp: host.into(),
            door: None,
        })
    };
    let (asked, heard) = mpsc::unbounded_channel();
    let device = Reach {
        keys: PathBuf::new(),
        key: bytes(&identity),
        named: AtomicU64::new(0),
        asked,
    };
    tokio::spawn(reaching(context.child("device"), identity, heard, sockets));
    device.reach(unmet(home));
    device
}

async fn asked(device: &Reach, home: &Home) -> Option<mpsc::Receiver<LaneSaid>> {
    let proof = invited(home).proofs.pop().map(Shown::Proof);
    asked_proving(device, home, Box::pin(ready(proof))).await
}

async fn asked_proving(
    device: &Reach,
    home: &Home,
    proving: Proving,
) -> Option<mpsc::Receiver<LaneSaid>> {
    let call = LaneCall {
        node: home.member.me().as_ref().to_vec(),
        lane: FEED.to_owned(),
        meta: Vec::new(),
        body: ASK.to_vec(),
    };
    device
        .lane_said_over_its_own_link(BASE, call, proving)
        .await
}

async fn asked_until_it_is_proven_with(device: &Reach, home: &Home, proof: Option<&[u8]>) {
    loop {
        let (tells, proven) = oneshot::channel();
        let shown = proof.map(|proof| Shown::Proof(proof.to_vec()));
        let proving = async move {
            let _ = tells.send(());
            shown
        };
        let _ = asked_proving(device, home, Box::pin(proving)).await;
        if proven.await.is_ok() {
            return;
        }
        tokio::task::yield_now().await;
    }
}

async fn asked_until_a_link_holds(device: &Reach, home: &Home) -> mpsc::Receiver<LaneSaid> {
    loop {
        if let Some(heard) = asked(device, home).await {
            return heard;
        }
        tokio::task::yield_now().await;
    }
}

fn bytes_said(words: &[u8]) -> Option<LaneSaid> {
    Some(LaneSaid::Bytes(words.to_vec()))
}

#[test]
fn a_lane_is_left_to_the_node_until_a_link_holds_and_heard_over_it_from_then() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let mut listeners = feed(&home.member);
        let device = device(&context, &home, &internet);
        let first = asked(&device, &home).await;
        assert!(first.is_none(), "what is asked waited for a link");
        let mut heard = asked_until_a_link_holds(&device, &home).await;
        let listener = listeners.recv().await.unwrap();
        assert_eq!(listener.asked, ASK);
        assert!(listener.relayed, "the computer is told who asks");
        listener.says.send(b"said").unwrap();
        assert_eq!(heard.recv().await, bytes_said(b"said"));
        drop(listener);
        assert_eq!(heard.recv().await, Some(LaneSaid::Finished));
        assert_eq!(heard.recv().await, None);
    });
}

#[test]
fn what_is_heard_goes_on_as_the_node_is_sought_anew_and_ends_unsaid_once_the_device_slept() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let mut listeners = feed(&home.member);
        let device = device(&context, &home, &internet);
        let mut heard = asked_until_a_link_holds(&device, &home).await;
        let listener = listeners.recv().await.unwrap();
        device.reach(unmet(&home));
        let still_linked = asked(&device, &home).await.is_some();
        assert!(still_linked, "the link went with an attempt at the node");
        listener.says.send(b"said").unwrap();
        assert_eq!(heard.recv().await, bytes_said(b"said"));
        device.links_may_have_ended();
        assert_eq!(heard.recv().await, None);
        asked_until_a_link_holds(&device, &home).await;
    });
}

#[test]
fn a_computer_that_restarted_is_proven_to_and_linked_anew() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let mut home = home(&context, &internet).await;
        let mut listeners = feed(&home.member);
        let device = device(&context, &home, &internet);
        let mut heard = asked_until_a_link_holds(&device, &home).await;
        let _listener = listeners.recv().await.unwrap();
        home.restarts_its_node(&context, &internet).await;
        assert_eq!(heard.recv().await, None, "its far end said it was over");
        let mut listeners = feed(&home.member);
        asked_until_it_is_proven_with(&device, &home, None).await;
        asked_until_a_link_holds(&device, &home).await;
        assert_eq!(listeners.recv().await.unwrap().asked, ASK);
    });
}

#[test]
fn a_link_ends_once_another_key_is_seated_and_the_next_is_proven_anew() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let mut listeners = feed(&home.member);
        let device = device(&context, &home, &internet);
        let mut heard = asked_until_a_link_holds(&device, &home).await;
        let _listener = listeners.recv().await.unwrap();
        let mut seated_anew = unmet(&home);
        seated_anew.proofs = vec![b"another account's".to_vec()];
        device.learn(seated_anew);
        assert_eq!(heard.recv().await, None);
        asked_until_it_is_proven_with(&device, &home, None).await;
        asked_until_a_link_holds(&device, &home).await;
    });
}

#[test]
fn a_computer_shown_no_proof_or_one_it_declines_is_shown_the_next() {
    runtime::Runner::default().start(|context| async move {
        let internet = Internet::default();
        let home = home(&context, &internet).await;
        let _listeners = feed(&home.member);
        let device = device(&context, &home, &internet);
        asked_until_it_is_proven_with(&device, &home, None).await;
        asked_until_it_is_proven_with(&device, &home, Some(b"nobody's")).await;
        asked_until_a_link_holds(&device, &home).await;
    });
}

#[test]
fn a_stream_its_far_end_broke_is_over_and_one_whose_link_ended_is_not() {
    let ended = |kind: io::ErrorKind| said_by_the_far_end(Err(kind.into()), Vec::new());
    let broken = ended(io::ErrorKind::ConnectionReset);
    assert!(matches!(broken, Some(LaneSaid::Broken(_))), "{broken:?}");
    assert_eq!(ended(io::ErrorKind::NotConnected), None);
}
