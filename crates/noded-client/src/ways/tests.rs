use std::io;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};

use futures::{SinkExt as _, StreamExt as _};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{Notify, watch};
use tokio_tungstenite::tungstenite::Message;

use super::{At, Carried, Links, Opened, Opener, Route, answers_at, hold, let_go, of, release};
use crate::endpoint::{address_now, host_of, port_now};
use crate::wire::Status;
use crate::words::Told;
use crate::{Client, Error};
use ducktape_locale::Tongue;

pub(crate) const NODE: [u8; 32] = [7; 32];
const ANSWER: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\nconnection: close\r\n\r\nway";

pub(crate) fn unanswered() -> String {
    static NEXT: AtomicU16 = AtomicU16::new(1);
    let port = NEXT.fetch_add(1, Ordering::Relaxed);
    assert!(port < 7, "port {port} has a service of its own");
    format!("http://127.0.0.1:{port}")
}

/// What an opener that says nothing of its link answers.
fn untold() -> Links {
    Box::pin(std::future::pending())
}

/// A link that stands while the test says so, each stream over it a connection to `at`.
pub(crate) struct Linking {
    at: Mutex<String>,
    pub(crate) stands: watch::Sender<bool>,
}

impl Linking {
    pub(crate) fn to(base: &str) -> Arc<Linking> {
        Arc::new(Linking {
            at: Mutex::new(host_of(base).to_owned()),
            stands: watch::Sender::new(false),
        })
    }

    /// Each stream opened from here on is a connection to `base`.
    fn moves_to(&self, base: &str) {
        *self.at.lock().unwrap() = host_of(base).to_owned();
    }
}

impl Opener for Linking {
    fn open(&self) -> Opened {
        let stands = *self.stands.borrow();
        let at = stands.then(|| self.at.lock().unwrap().clone());
        Box::pin(async move {
            let at = at.ok_or_else(|| io::Error::other("no link stands"))?;
            let stream = tokio::net::TcpStream::connect(at).await?;
            Ok(Box::new(stream) as Box<dyn Carried>)
        })
    }

    fn links(&self, stands: bool) -> Links {
        let mut told = self.stands.subscribe();
        let stood = *told.borrow_and_update();
        Box::pin(async move {
            match stands {
                true => {
                    let _ = told.wait_for(|now| *now).await;
                }
                false if stood => {
                    let _ = told.changed().await;
                }
                false => {}
            }
        })
    }
}

/// `base` as the address of another computer: it leads here, and is none of the names this one goes by.
pub(crate) fn elsewhere(base: &str) -> String {
    base.replace("127.0.0.1", "0.0.0.0")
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

    fn links(&self, _: bool) -> Links {
        untold()
    }
}

struct Unopened;

impl Opener for Unopened {
    fn open(&self) -> Opened {
        Box::pin(async { Err(io::Error::other("no stream opens")) })
    }

    fn links(&self, _: bool) -> Links {
        untold()
    }
}

struct Stopped;

impl Opener for Stopped {
    fn open(&self) -> Opened {
        let said = crate::sentences::node_closed_session;
        Box::pin(async move { Err(io::Error::other(Told(said))) })
    }

    fn links(&self, _: bool) -> Links {
        untold()
    }
}

#[tokio::test]
async fn why_the_app_opened_no_way_is_said_in_both_languages() {
    let base = unanswered();
    let opener: Arc<dyn Opener> = Arc::new(Stopped);
    hold(&base, opener.clone(), At::Node(NODE));
    of(&base).unwrap().took(Route::Way);
    let client = Client::new(base.clone());
    let missed = client.http().get(&format!("{base}/v1/status")).await;
    let said = missed.err().expect("no way opened").said();
    let korean = said.said(Tongue::brought("ko"));
    assert!(korean.ends_with("컴퓨터가 연결을 닫았습니다"), "{korean}");
    release(&base, &opener);
}

#[tokio::test]
async fn a_base_the_shell_holds_a_way_for_is_read_over_it_when_its_address_takes_nothing() {
    let base = unanswered();
    let base = base.as_str();
    let client = Client::new(base);
    let opener: Arc<dyn Opener> = Arc::new(Answering);
    hold(base, opener.clone(), At::Node(NODE));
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
    hold(base, opener.clone(), At::Node(NODE));
    let client = Client::new(base);
    let missed = client.http().get(&format!("{base}/v1/status")).await;
    let why = missed.err().expect("no way opened").why();
    assert_eq!(
        why.said(Tongue::brought("ko")).to_string(),
        "컴퓨터가 연결을 닫았습니다"
    );
    release(base, &opener);
}

#[test]
fn an_older_way_let_go_leaves_the_newer_way_of_its_base() {
    let base = "http://older-way.invalid";
    let older: Arc<dyn Opener> = Arc::new(Unopened);
    let newer: Arc<dyn Opener> = Arc::new(Unopened);
    hold(base, older.clone(), At::Node(NODE));
    hold(base, newer.clone(), At::Node(NODE));
    release(base, &older);
    assert!(Arc::ptr_eq(&of(base).unwrap().opener, &newer));
    release(base, &newer);
    assert!(of(base).is_none());
}

pub(crate) fn status_of(node: [u8; 32]) -> Vec<u8> {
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
        hold(&base, opener.clone(), At::Node(NODE));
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
    hold(&base, opener.clone(), At::Node(NODE));
    let status = Client::new(base.clone()).status().await.unwrap();
    assert_eq!(status.identity, NODE);
    assert_eq!(of(&base).unwrap().route(), Route::Address);
    release(&base, &opener);
}

#[tokio::test]
async fn a_node_read_at_its_address_is_read_over_its_way_from_when_the_link_stands_until_it_falls()
{
    let base = elsewhere(&address_answering("200 OK", status_of(NODE)).await);
    let linking = Linking::to(&address_answering("200 OK", b"way".to_vec()).await);
    let opener: Arc<dyn Opener> = linking.clone();
    hold(&base, opener.clone(), At::Node(NODE));
    let way = of(&base).unwrap();
    let client = Client::new(base.clone());
    let tip = format!("{base}/v1/tip");
    let read = || async {
        let answer = client.http().get(&tip).await.unwrap();
        answer.bytes().await.unwrap()
    };
    assert_eq!(read().await.as_ref(), status_of(NODE));
    assert_eq!(way.route(), Route::Address);

    linking.stands.send_replace(true);
    way.taken(Route::Way).await;
    assert_eq!(read().await.as_ref(), b"way");

    way.took(Route::Address);
    way.taken(Route::Way).await;

    linking.stands.send_replace(false);
    way.taken(Route::Undecided).await;
    assert_eq!(read().await.as_ref(), status_of(NODE));
    release(&base, &opener);
}

/// The address of a node that says `status`, where it says any, and holds whatever else it is asked, telling each.
async fn holding(status: Option<Vec<u8>>) -> (String, Arc<Notify>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let holds = Arc::new(Notify::new());
    let told = holds.clone();
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut asked = [0; 12];
            if stream.read_exact(&mut asked).await.is_err() {
                continue;
            }
            let is_said = asked.as_slice() == b"GET /v1/stat";
            match status.as_deref().filter(|_| is_said) {
                Some(status) => answered(stream, "200 OK", status).await,
                None => {
                    held.push(stream);
                    told.notify_one();
                }
            }
        }
    });
    (base, holds)
}

async fn is_held<T>(asked: &mut (impl Future<Output = T> + Unpin), holds: &Notify) {
    tokio::select! {
        _ = asked => panic!("nothing is answered there"),
        () = holds.notified() => {}
    }
}

async fn heard(asked: impl Future<Output = crate::Result<crate::net::Answer>>) -> Vec<u8> {
    let answer = asked.await.unwrap();
    answer.bytes().await.unwrap().to_vec()
}

#[tokio::test]
async fn a_read_held_at_the_address_is_asked_over_the_way_once_its_link_stands_and_a_write_is_not()
{
    let (address, holds) = holding(Some(status_of(NODE))).await;
    let base = elsewhere(&address);
    let linking = Linking::to(&address_answering("200 OK", b"way".to_vec()).await);
    let opener: Arc<dyn Opener> = linking.clone();
    hold(&base, opener.clone(), At::Node(NODE));
    let client = Client::new(base.clone());
    let url = format!("{base}/v1/asked");
    let mut read = Box::pin(client.http().read_with(&url, &[], b"ask".to_vec()));
    is_held(&mut read, &holds).await;
    let mut write = Box::pin(client.http().post(&url, b"op".to_vec()));
    is_held(&mut write, &holds).await;
    linking.stands.send_replace(true);
    assert_eq!(heard(read).await, b"way");
    assert!(
        futures::poll!(&mut write).is_pending(),
        "it may have been done"
    );
    release(&base, &opener);
}

#[tokio::test]
async fn a_read_waits_for_no_status_the_address_holds_once_the_link_stands() {
    let (address, holds) = holding(None).await;
    let base = elsewhere(&address);
    let linking = Linking::to(&address_answering("200 OK", b"way".to_vec()).await);
    let opener: Arc<dyn Opener> = linking.clone();
    hold(&base, opener.clone(), At::Node(NODE));
    let client = Client::new(base.clone());
    let url = format!("{base}/v1/tip");
    let mut read = Box::pin(client.http().get(&url));
    is_held(&mut read, &holds).await;
    linking.stands.send_replace(true);
    assert_eq!(heard(read).await, b"way");
    release(&base, &opener);
}

/// A device back from sleep asks the node over a link that is dead by then, and another takes its place with nothing
/// seen in between. The node is asked over that one too: without it the base stays at its address for as long as the new
/// link stands.
#[tokio::test]
async fn a_node_is_asked_again_over_a_link_that_replaced_one_nobody_saw_fall() {
    let (dead, asked_there) = holding(None).await;
    let base = elsewhere(&unanswered());
    let linking = Linking::to(&dead);
    let opener: Arc<dyn Opener> = linking.clone();
    hold(&base, opener.clone(), At::Node(NODE));
    linking.stands.send_replace(true);
    asked_there.notified().await;

    linking.moves_to(&address_answering("200 OK", status_of(NODE)).await);
    linking.stands.send_replace(false);
    linking.stands.send_replace(true);
    of(&base).unwrap().taken(Route::Way).await;
    release(&base, &opener);
}

#[tokio::test]
async fn a_read_over_a_way_whose_link_falls_is_asked_at_the_address() {
    let (far, holds) = holding(Some(status_of(NODE))).await;
    let base = elsewhere(&address_answering("200 OK", status_of(NODE)).await);
    let linking = Linking::to(&far);
    let opener: Arc<dyn Opener> = linking.clone();
    hold(&base, opener.clone(), At::Node(NODE));
    linking.stands.send_replace(true);
    of(&base).unwrap().taken(Route::Way).await;
    let client = Client::new(base.clone());
    let url = format!("{base}/v1/tip");
    let mut read = Box::pin(client.http().get(&url));
    is_held(&mut read, &holds).await;
    linking.stands.send_replace(false);
    assert_eq!(heard(read).await, status_of(NODE));
    release(&base, &opener);
}

#[tokio::test]
async fn a_node_neither_at_its_address_nor_over_its_way_is_away_not_refusing() {
    let page = address_answering("404 Not Found", b"<html>".to_vec()).await;
    let another_node = address_answering("200 OK", status_of([8; 32])).await;
    for base in [page, another_node] {
        let opener: Arc<dyn Opener> = Arc::new(Unopened);
        hold(&base, opener.clone(), At::Node(NODE));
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
    hold(&base, opener, At::Node(NODE));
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
        hold(&base, opener.clone(), At::Node(NODE));
        let held = of(&base).unwrap();
        let client = Client::new(base.clone());
        client.heard_capabilities(Default::default());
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
        hold(base, opener.clone(), At::Node(HOME));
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
    hold(&base, opener.clone(), At::Node(HOME));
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
    hold(&base, opener.clone(), At::Node(HOME));
    let (address, served) = node_with_heads(HOME, true).await;
    answers_at(HOME, address);
    let client = Client::new(base.clone());
    client.heard_capabilities(Default::default());
    let mut heads = client.heads_kept().await.unwrap();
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

    fn links(&self, _: bool) -> Links {
        untold()
    }
}

#[tokio::test]
async fn a_live_session_opens_over_the_way_its_node_is_read_over() {
    let base = unanswered();
    let base = base.as_str();
    let opener: Arc<dyn Opener> = Arc::new(ServingLive(Default::default()));
    hold(base, opener.clone(), At::Node(NODE));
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
    hold(&base, opener.clone(), At::Node(NODE));
    of(&base).unwrap().took(Route::Address);
    let missed = Client::new(base.clone()).heads_kept().await.err().unwrap();
    assert!(matches!(missed, Error::Unreachable(_)), "{missed:?}");
    assert!(!missed.refused_by_the_node());
    release(&base, &opener);
}
