//! A connection to a node is kept however long nothing is asked over it, one for every client of that node;
//! one nothing comes back on is given up, and so is one this process was told may have ended.
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};

use super::super::*;
use crate::Client;
use crate::tests::stopped_clock;
use crate::wire::capabilities;

const AN_HOUR: Duration = Duration::from_secs(3600);
const TO_SETTLE: Duration = Duration::from_secs(5);

/// How long Cloudflare, in front of a node, keeps an HTTP/2 connection it hears nothing on.
const AN_EDGE_WAITS: Duration = Duration::from_secs(400);

/// Moves the stopped clock on a second at a time, so what falls due on the way is done on the way.
async fn passes(time: Duration) {
    for _ in 0..time.as_secs() {
        tokio::time::advance(Duration::from_secs(1)).await;
    }
}

async fn listening() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    (listener, base)
}

/// Reads one request's head; whether one came.
async fn asked(stream: &mut (impl AsyncRead + Unpin)) -> bool {
    let (mut head, mut byte) = (Vec::new(), [0; 1]);
    while !head.ends_with(b"\r\n\r\n") {
        if !matches!(stream.read(&mut byte).await, Ok(1)) {
            return false;
        }
        head.push(byte[0]);
    }
    true
}

/// Has `each` serve every connection made to an address of its own, and counts them.
async fn serving<F: Future<Output = ()> + Send + 'static>(
    each: impl Fn(TcpStream) -> F + Send + 'static,
) -> (String, Arc<AtomicUsize>) {
    let (listener, base) = listening().await;
    let opened = Arc::<AtomicUsize>::default();
    let counted = opened.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(each(stream));
        }
    });
    (base, opened)
}

/// A node that closes no connection, and names nothing it serves beyond the contract.
async fn node(mut stream: impl AsyncRead + AsyncWrite + Unpin) {
    while asked(&mut stream).await {
        let none = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        stream.write_all(none).await.unwrap();
    }
}

const HEADERS: u8 = 1;
const SETTINGS: u8 = 4;
const PING: u8 = 6;
const ACK: u8 = 1;
const END_STREAM_AND_HEADERS: u8 = 1 | 4;
const STATUS_200: &[u8] = &[0x88];
const NO_STREAM: [u8; 4] = [0; 4];

fn frame(kind: u8, flags: u8, stream: [u8; 4], payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap().to_be_bytes();
    [&length[1..], &[kind, flags], &stream, payload].concat()
}

/// What stands before a node and speaks HTTP/2: every request is answered 200, every ping by its own, and a
/// connection it hears nothing on for `AN_EDGE_WAITS` is over.
async fn edge(stream: &mut TcpStream) {
    let mut preface = [0; b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".len()];
    stream.read_exact(&mut preface).await.unwrap();
    let settings = frame(SETTINGS, 0, NO_STREAM, &[]);
    stream.write_all(&settings).await.unwrap();
    loop {
        let mut head = [0; 9];
        let heard = tokio::time::timeout(AN_EDGE_WAITS, stream.read_exact(&mut head)).await;
        if !matches!(heard, Ok(Ok(_))) {
            return;
        }
        let [high, middle, low, kind, flags, stream_id @ ..] = head;
        let length = u32::from_be_bytes([0, high, middle, low]);
        let mut payload = vec![0; usize::try_from(length).unwrap()];
        stream.read_exact(&mut payload).await.unwrap();
        let answer = match (kind, flags & ACK) {
            (SETTINGS, 0) => frame(SETTINGS, ACK, NO_STREAM, &[]),
            (PING, 0) => frame(PING, ACK, NO_STREAM, &payload),
            (HEADERS, _) => frame(HEADERS, END_STREAM_AND_HEADERS, stream_id, STATUS_200),
            _ => continue,
        };
        stream.write_all(&answer).await.unwrap();
    }
}

fn speaking_http2() -> reqwest::Client {
    client(reqwest::Client::builder().http2_prior_knowledge(), None)
}

/// The connection `asks` is answered over once, and which nothing answers on from then on, without a word.
async fn gone_silent(listener: &TcpListener, asks: &reqwest::Client, base: &str) -> TcpStream {
    let mut answer = std::pin::pin!(asks.get(base).send());
    let mut stream = tokio::select! {
        _ = &mut answer => panic!("answered by no one"),
        opened = listener.accept() => opened.unwrap().0,
    };
    tokio::select! {
        answer = answer => assert_eq!(answer.unwrap().status(), 200),
        () = edge(&mut stream) => panic!("the edge ended it"),
    }
    stream
}

async fn asked_over_a_new_one(listener: &TcpListener, asks: &reqwest::Client, base: &str) {
    tokio::select! {
        answer = asks.get(base).send() => panic!("answered by no one: {answer:?}"),
        opened = listener.accept() => drop(opened.unwrap()),
        () = passes(IDLE) => panic!("asked over the one that is gone"),
    }
}

#[tokio::test]
async fn a_node_asked_again_after_an_hour_is_asked_over_the_connection_it_had() {
    let _stopped = stopped_clock();
    let (base, opened) = serving(node).await;
    let client = Client::new(base);
    for _ in ["at first", "an hour on"] {
        client.capabilities().await.unwrap();
        passes(AN_HOUR).await;
    }
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_edge_that_ends_what_rests_does_not_end_the_connection_through_it() {
    let _stopped = stopped_clock();
    let before = |mut stream: TcpStream| async move { edge(&mut stream).await };
    let (base, opened) = serving(before).await;
    let asks = speaking_http2();
    for _ in ["at first", "an hour on"] {
        assert_eq!(asks.get(&base).send().await.unwrap().status(), 200);
        passes(AN_HOUR).await;
    }
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_connection_that_went_silent_at_rest_is_given_up_before_a_node_is_asked_again() {
    let _stopped = stopped_clock();
    let (listener, base) = listening().await;
    let asks = speaking_http2();
    let _silent = gone_silent(&listener, &asks, &base).await;
    passes(KEEP_ALIVE + IDLE).await;
    asked_over_a_new_one(&listener, &asks, &base).await;
}

#[tokio::test]
async fn what_waits_on_a_connection_that_went_silent_ends_with_it() {
    let _stopped = stopped_clock();
    let (listener, base) = listening().await;
    let asks = speaking_http2();
    let _silent = gone_silent(&listener, &asks, &base).await;
    tokio::select! {
        answer = asks.get(&base).send() => assert!(answer.is_err(), "{answer:?}"),
        () = passes(KEEP_ALIVE + IDLE) => panic!("it is waited on still"),
    }
    asked_over_a_new_one(&listener, &asks, &base).await;
}

#[tokio::test]
async fn a_node_is_offered_http2() {
    let (listener, base) = listening().await;
    let client = Client::new(base.replace("http://", "https://"));
    let hello = async {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut hello = vec![0; 1 << 14];
        let read = stream.read(&mut hello).await.unwrap();
        hello.truncate(read);
        hello
    };
    let (refused, hello) = tokio::join!(client.capabilities(), hello);
    assert!(refused.is_err());
    assert!(hello.windows(3).any(|name| name == b"\x02h2"));
}

#[tokio::test]
async fn every_client_of_a_node_asks_over_the_one_connection_until_it_is_let_go() {
    let _stopped = stopped_clock();
    let (base, opened) = serving(node).await;
    let clients = [Client::new(&base), Client::new(&base)];
    for so_far in 1..=2 {
        for client in &clients {
            client.capabilities().await.unwrap();
            passes(TO_SETTLE).await;
        }
        assert_eq!(opened.load(Ordering::SeqCst), so_far);
        clients[0].connects_anew();
    }
}

struct Opened(Arc<AtomicUsize>);

impl Opener for Opened {
    fn open(&self) -> crate::ways::Opened {
        self.0.fetch_add(1, Ordering::SeqCst);
        let (near, far) = tokio::io::duplex(4096);
        tokio::spawn(node(far));
        Box::pin(async move { Ok(Box::new(near) as Box<dyn Carried>) })
    }

    fn links(&self, _: bool) -> crate::ways::Links {
        Box::pin(std::future::pending())
    }
}

#[tokio::test]
async fn a_client_asks_over_the_one_stream_of_a_way_until_it_is_let_go() {
    const BASE: &str = "https://kept.invalid";
    let _stopped = stopped_clock();
    let opened = Arc::<AtomicUsize>::default();
    let opener: Arc<dyn Opener> = Arc::new(Opened(opened.clone()));
    crate::ways::hold(BASE, opener.clone(), At::Nowhere);
    let client = Client::new(BASE);
    for so_far in 1..=2 {
        for _ in 0..2 {
            client.capabilities().await.unwrap();
            passes(TO_SETTLE).await;
        }
        assert_eq!(opened.load(Ordering::SeqCst), so_far);
        client.connects_anew();
    }
    crate::ways::release(BASE, &opener);
}

#[tokio::test]
async fn a_session_whose_way_is_gone_takes_the_connections_beside_it_along() {
    let (listener, base) = listening().await;
    let client = Client::new(base);
    client.heard_capabilities(Default::default());
    let node = async {
        let (mut kept, _) = listener.accept().await.unwrap();
        assert!(asked(&mut kept).await);
        let served = abi::encode(&capabilities::served());
        let length = served.len();
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
        let answer = [head.into_bytes(), served].concat();
        kept.write_all(&answer).await.unwrap();
        let (stream, _) = listener.accept().await.unwrap();
        let session = tokio_tungstenite::accept_async(stream).await.unwrap();
        (kept, session)
    };
    let (heads, (mut kept, session)) = tokio::join!(client.heads_kept(), node);
    let mut heads = heads.unwrap();
    drop(session);
    let lost = heads.next().await.map(|head| head.map(|head| head.height));
    assert!(matches!(lost, Some(Err(Error::Transport(_)))), "{lost:?}");
    tokio::select! {
        _ = client.capabilities() => panic!("answered by no one"),
        true = asked(&mut kept) => panic!("asked over the connection from before"),
        _ = listener.accept() => {}
    }
}
