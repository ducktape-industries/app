use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};

use futures::{SinkExt as _, StreamExt as _};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio_tungstenite::tungstenite::Message;

use super::{Carried, Opened, Opener, Route, answers_at, hold, let_go, of, release};
use crate::endpoint::{address_now, port_now};
use crate::wire::Status;
use crate::words::Told;
use crate::{Client, Error};
use ducktape_locale::Tongue;

const NODE: [u8; 32] = [7; 32];
const ANSWER: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\nconnection: close\r\n\r\nway";

pub(crate) fn unanswered() -> String {
    static NEXT: AtomicU16 = AtomicU16::new(1);
    let port = NEXT.fetch_add(1, Ordering::Relaxed);
    assert!(port < 7, "port {port} has a service of its own");
    format!("http://127.0.0.1:{port}")
}

struct Answering;

impl Opener for Answering {
    fn open(&self) -> Opened {
        let (near, mut far) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let mut asked = [0; 1024];
            let _ = far.read(&mut asked).await;
            far.write_all(ANSWER).await.unwrap();
        });
        Box::pin(async move { Ok(Box::new(near) as Box<dyn Carried>) })
    }
}

struct Unopened;

impl Opener for Unopened {
    fn open(&self) -> Opened {
        Box::pin(async { Err(io::Error::other("no stream opens")) })
    }
}

struct Stopped;

impl Opener for Stopped {
    fn open(&self) -> Opened {
        let said = crate::sentences::node_closed_session;
        Box::pin(async move { Err(io::Error::other(Told(said))) })
    }
}

#[tokio::test]
async fn why_the_app_opened_no_way_is_said_in_both_languages() {
    let base = unanswered();
    let opener: Arc<dyn Opener> = Arc::new(Stopped);
    hold(&base, opener.clone(), NODE);
    of(&base).unwrap().took(Route::Way);
    let client = Client::new(base.clone());
    let missed = client.http().get(&format!("{base}/v1/status")).await;
    let said = missed.err().expect("no way opened").said();
    let korean = said.said(Tongue::brought("ko"));
    assert!(korean.ends_with("노드가 연결을 닫았습니다"), "{korean}");
    release(&base, &opener);
}

#[tokio::test]
async fn a_base_the_shell_holds_a_way_for_is_read_over_it_when_its_address_takes_nothing() {
    let base = unanswered();
    let base = base.as_str();
    let client = Client::new(base);
    let opener: Arc<dyn Opener> = Arc::new(Answering);
    hold(base, opener.clone(), NODE);
    let answer = client
        .http()
        .get(&format!("{base}/v1/status"))
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.bytes().await.unwrap().as_ref(), b"way");
    assert_eq!(of(base).unwrap().route(), Route::Way);
    let elsewhere = client.http().get("http://127.0.0.1:9/v1/status").await;
    assert!(elsewhere.is_err());
    assert_eq!(of(base).unwrap().route(), Route::Way);
    release(base, &opener);
    assert!(of(base).is_none());
}

#[tokio::test]
async fn a_base_with_no_address_is_asked_over_its_way_alone_and_says_why_that_failed() {
    let base = "https://no.address.invalid";
    let opener: Arc<dyn Opener> = Arc::new(Stopped);
    hold(base, opener.clone(), NODE);
    let client = Client::new(base);
    let missed = client.http().get(&format!("{base}/v1/status")).await;
    let why = missed.err().expect("no way opened").why();
    assert_eq!(
        why.said(Tongue::brought("ko")).to_string(),
        "노드가 연결을 닫았습니다"
    );
    release(base, &opener);
}

#[test]
fn an_older_way_let_go_leaves_the_newer_way_of_its_base() {
    let base = "http://older-way.invalid";
    let older: Arc<dyn Opener> = Arc::new(Unopened);
    let newer: Arc<dyn Opener> = Arc::new(Unopened);
    hold(base, older.clone(), NODE);
    hold(base, newer.clone(), NODE);
    release(base, &older);
    assert!(Arc::ptr_eq(&of(base).unwrap().opener, &newer));
    release(base, &newer);
    assert!(of(base).is_none());
}

fn status_of(node: [u8; 32]) -> Vec<u8> {
    abi::encode(&Status {
        network: "n".into(),
        time: 1,
        block_time_ms: 2,
        epoch_length: 3,
        height: 4,
        tip: [5; 32],
        root: abi::Root([6; 32]),
        epoch: 7,
        identity: node.to_vec(),
        contract: crate::wire::NODE_CONTRACT,
        genesis: [9; 32],
        roles: abi::Roles::from_iter([(abi::role::IDENTITY, "i")]),
    })
}

async fn answered(mut stream: tokio::net::TcpStream, status: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let mut asked = [0; 1024];
    let _ = stream.read(&mut asked).await;
    let _ = stream.write_all(&[head.as_bytes(), body].concat()).await;
}

async fn address_answering(status: &'static str, body: Vec<u8>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            answered(stream, status, &body).await;
        }
    });
    base
}

#[tokio::test]
async fn an_address_something_else_answers_at_leaves_the_base_to_its_way() {
    let page = address_answering("404 Not Found", b"<html>".to_vec()).await;
    let another_node = address_answering("200 OK", status_of([8; 32])).await;
    for base in [page, another_node] {
        let opener: Arc<dyn Opener> = Arc::new(Answering);
        hold(&base, opener.clone(), NODE);
        let answer = Client::new(base.clone())
            .http()
            .get(&format!("{base}/v1/tip"))
            .await
            .unwrap();
        assert_eq!(answer.bytes().await.unwrap().as_ref(), b"way");
        assert_eq!(of(&base).unwrap().route(), Route::Way);
        release(&base, &opener);
    }
}

#[tokio::test]
async fn an_address_the_node_answers_at_carries_the_base() {
    let base = address_answering("200 OK", status_of(NODE)).await;
    let opener: Arc<dyn Opener> = Arc::new(Unopened);
    hold(&base, opener.clone(), NODE);
    let status = Client::new(base.clone()).status().await.unwrap();
    assert_eq!(status.identity, NODE);
    assert_eq!(of(&base).unwrap().route(), Route::Address);
    release(&base, &opener);
}

#[tokio::test]
async fn a_node_neither_at_its_address_nor_over_its_way_is_away_not_refusing() {
    let page = address_answering("404 Not Found", b"<html>".to_vec()).await;
    let another_node = address_answering("200 OK", status_of([8; 32])).await;
    for base in [page, another_node] {
        let opener: Arc<dyn Opener> = Arc::new(Unopened);
        hold(&base, opener.clone(), NODE);
        let missed = Client::new(base.clone()).status().await.unwrap_err();
        assert!(matches!(missed, Error::Unreachable(_)), "{missed:?}");
        assert!(!missed.refused_by_the_node());
        assert_eq!(of(&base).unwrap().route(), Route::Undecided);
        release(&base, &opener);
    }
}

#[tokio::test]
async fn a_client_of_an_address_hears_whatever_answers_there_beside_a_way() {
    let base = address_answering("200 OK", status_of([8; 32])).await;
    let opener: Arc<dyn Opener> = Arc::new(Answering);
    hold(&base, opener, NODE);
    let status = Client::at(base.clone()).status().await.unwrap();
    assert_eq!(status.identity, [8; 32]);
    let_go(&base);
    let status = Client::new(base.clone()).status().await.unwrap();
    assert_eq!(status.identity, [8; 32]);
}

async fn node_with_heads(node: [u8; 32], ends: bool) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let served = tokio::spawn(async move {
        for (status, body) in [
            ("200 OK", status_of(node)),
            ("404 Not Found", Vec::new()),
            ("200 OK", status_of(node)),
        ] {
            let (stream, _) = listener.accept().await.unwrap();
            answered(stream, status, &body).await;
        }
        let (stream, _) = listener.accept().await.unwrap();
        let mut heads = tokio_tungstenite::accept_async(stream).await.unwrap();
        if !ends {
            while let Some(Ok(_)) = heads.next().await {}
        }
    });
    (base, served)
}

#[tokio::test]
async fn a_socket_that_ends_or_is_let_go_leaves_the_route_to_be_settled_again() {
    for ends in [true, false] {
        let (base, served) = node_with_heads(NODE, ends).await;
        let opener: Arc<dyn Opener> = Arc::new(Unopened);
        hold(&base, opener.clone(), NODE);
        let held = of(&base).unwrap();
        let client = Client::new(base.clone());
        let mut heads = client.heads_kept().await.unwrap();
        assert_eq!(held.route(), Route::Address);
        if ends {
            assert!(matches!(heads.next().await, Some(Err(_)) | None));
            assert_eq!(held.route(), Route::Undecided);
        }
        drop(heads);
        assert_eq!(held.route(), Route::Undecided);
        release(&base, &opener);
        served.await.unwrap();
    }
}

#[test]
fn a_node_of_this_computer_alone_is_elsewhere_than_the_address_it_is_known_by() {
    const HOME: [u8; 32] = [0x2a; 32];
    let (here, elsewhere) = ("https://localhost:9471", "http://192.0.2.7:9471");
    let opener: Arc<dyn Opener> = Arc::new(Unopened);
    let known = [here, elsewhere];
    for base in known {
        hold(base, opener.clone(), HOME);
    }
    assert_eq!(known.map(address_now), known);
    assert_eq!(known.map(port_now), [Some(9471), None]);
    answers_at(HOME, "http://127.0.0.1:9472".to_owned());
    assert_eq!(known.map(address_now), ["http://127.0.0.1:9472", elsewhere]);
    assert_eq!(known.map(port_now), [Some(9472), None]);
    for base in known {
        release(base, &opener);
    }
    assert_eq!(
        known.map(address_now),
        known,
        "no way says which node it is"
    );
}

#[tokio::test]
async fn a_node_is_asked_at_each_port_its_home_says_while_another_program_has_its_own() {
    const HOME: [u8; 32] = [0x2b; 32];
    let base = address_answering("404 Not Found", b"<html>".to_vec()).await;
    let opener: Arc<dyn Opener> = Arc::new(Unopened);
    hold(&base, opener.clone(), HOME);
    let client = Client::new(base.clone());
    let missed = client.status().await.unwrap_err();
    assert!(matches!(missed, Error::Unreachable(_)), "{missed:?}");
    answers_at(HOME, address_answering("200 OK", status_of(HOME)).await);
    assert_eq!(client.status().await.unwrap().identity, HOME);
    assert_eq!(of(&base).unwrap().route(), Route::Address);
    answers_at(HOME, address_answering("200 OK", b"next".to_vec()).await);
    let asked = client.http().get(&format!("{base}/v1/tip")).await.unwrap();
    assert_eq!(asked.bytes().await.unwrap().as_ref(), b"next");
    release(&base, &opener);
}

#[tokio::test]
async fn a_socket_opens_at_the_port_its_nodes_home_says() {
    const HOME: [u8; 32] = [0x2c; 32];
    let base = address_answering("404 Not Found", b"<html>".to_vec()).await;
    let opener: Arc<dyn Opener> = Arc::new(Unopened);
    hold(&base, opener.clone(), HOME);
    let (address, served) = node_with_heads(HOME, true).await;
    answers_at(HOME, address);
    let mut heads = Client::new(base.clone()).heads_kept().await.unwrap();
    assert!(matches!(heads.next().await, Some(Err(_)) | None));
    release(&base, &opener);
    served.await.unwrap();
}

struct ServingLive(std::sync::atomic::AtomicBool);

impl Opener for ServingLive {
    fn open(&self) -> Opened {
        let (near, mut far) = tokio::io::duplex(4096);
        let raced = self.0.swap(true, std::sync::atomic::Ordering::Relaxed);
        tokio::spawn(async move {
            if !raced {
                let mut asked = [0; 1024];
                let _ = far.read(&mut asked).await;
                return far.write_all(ANSWER).await.unwrap();
            }
            let mut session = tokio_tungstenite::accept_async(far).await.unwrap();
            let word = Message::Binary(b"live".to_vec());
            session.send(word).await.unwrap();
            while let Some(Ok(_)) = session.next().await {}
        });
        Box::pin(async move { Ok(Box::new(near) as Box<dyn Carried>) })
    }
}

#[tokio::test]
async fn a_live_session_opens_over_the_way_its_node_is_read_over() {
    let base = unanswered();
    let base = base.as_str();
    let opener: Arc<dyn Opener> = Arc::new(ServingLive(Default::default()));
    hold(base, opener.clone(), NODE);
    let held = of(base).unwrap();
    let (mut session, route) = Client::new(base).live_line(4096).await.unwrap();
    let word = session.next().await.unwrap().unwrap();
    assert_eq!(word, Message::Binary(b"live".to_vec()));
    assert_eq!(held.route(), Route::Way);
    drop(route);
    assert_eq!(
        held.route(),
        Route::Undecided,
        "the next session races anew"
    );
    release(base, &opener);
}

#[tokio::test]
async fn a_socket_opened_where_the_address_moved_to_something_else_is_not_refused() {
    let base = address_answering("404 Not Found", b"<html>".to_vec()).await;
    let opener: Arc<dyn Opener> = Arc::new(Unopened);
    hold(&base, opener.clone(), NODE);
    of(&base).unwrap().took(Route::Address);
    let missed = Client::new(base.clone()).heads_kept().await.err().unwrap();
    assert!(matches!(missed, Error::Unreachable(_)), "{missed:?}");
    assert!(!missed.refused_by_the_node());
    release(&base, &opener);
}
