use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use futures::SinkExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use crate::wire::{
    Change, Outcome, SessionAsk, SessionAsked, SessionTold, Told, Watch, Writes, capabilities,
};

const FOLLOWED: usize = 12;

#[derive(Default)]
struct Node {
    away: AtomicBool,
    asked: AtomicUsize,
    sessions: AtomicUsize,
    others: AtomicUsize,
    drops: tokio::sync::Notify,
}

async fn serving() -> (String, Arc<Node>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let node = Arc::new(Node::default());
    let serving = node.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(answering(stream, serving.clone()));
        }
    });
    (base, node)
}

async fn asked(stream: &TcpStream) -> String {
    let mut peeked = [0; 512];
    loop {
        stream.readable().await.unwrap();
        let read = stream.peek(&mut peeked).await.unwrap();
        let head = String::from_utf8_lossy(&peeked[..read]).into_owned();
        if let Some((line, _)) = head.split_once("\r\n") {
            return line.to_owned();
        }
    }
}

async fn answering(mut stream: TcpStream, node: Arc<Node>) {
    let line = asked(&stream).await;
    if line.starts_with("GET /v1/capabilities ") {
        node.asked.fetch_add(1, Ordering::SeqCst);
        if node.away.swap(false, Ordering::SeqCst) {
            return;
        }
        let served = abi::encode(&capabilities::served());
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            served.len()
        );
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(&served).await.unwrap();
        return;
    }
    if !line.starts_with("GET /v1/session ") {
        node.others.fetch_add(1, Ordering::SeqCst);
        return;
    }
    node.sessions.fetch_add(1, Ordering::SeqCst);
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    loop {
        let message = tokio::select! {
            message = socket.next() => message,
            () = node.drops.notified() => return,
        };
        let Some(Ok(Message::Binary(ask))) = message else {
            return;
        };
        let SessionAsk { id, asked, .. } = abi::decode(&ask).unwrap();
        let told = match asked {
            SessionAsked::Heads => vec![(id, Told::Status(200)), (id, body(&head(7)))],
            SessionAsked::Follow(follow) => match follow.program.as_str() {
                "unreadable" => vec![
                    (id, Told::Status(404)),
                    (id, Told::Body(b"no such program".to_vec())),
                    (id, Told::Ended),
                ],
                "blobs" => {
                    let value = (!follow.keys).then(|| b"value".to_vec());
                    let block = Pushed::Block {
                        height: 8,
                        root: abi::Root([0; 32]),
                        writes: vec![(b"key".to_vec(), value)],
                        answers: Vec::new(),
                    };
                    vec![(id, Told::Status(200)), (id, body(&block))]
                }
                _ => vec![(id, Told::Status(200))],
            },
            SessionAsked::Watch {
                follow,
                watch: Watch::Ask { id, frame },
            } => {
                let outcome = Outcome::Answered(frame);
                vec![(
                    follow,
                    body(&Pushed::Answer {
                        id,
                        height: 7,
                        outcome,
                    }),
                )]
            }
            _ => Vec::new(),
        };
        for (id, told) in told {
            let told = abi::encode(&SessionTold { id, told });
            socket.send(Message::Binary(told)).await.unwrap();
        }
    }
}

fn body(said: &impl borsh::BorshSerialize) -> Told {
    Told::Body(abi::encode(said))
}

fn head(height: u64) -> Head {
    Head {
        height,
        id: [0; 32],
        time: 0,
    }
}

#[tokio::test]
async fn every_follow_and_the_heads_of_every_client_of_a_node_share_one_socket_and_its_loss_ends_them_all()
 {
    let (base, node) = serving().await;
    let mut heads = Client::new(&base).heads_kept().await.unwrap();
    assert_eq!(heads.next().await.unwrap().unwrap(), head(7));
    let mut follows = Vec::new();
    for asked in 0..FOLLOWED {
        let program = format!("program{asked}");
        let follow = Client::new(&base)
            .watch(&program, Writes::Every)
            .await
            .unwrap();
        follows.push(follow);
    }
    for (asked, (watching, pushed)) in follows.iter_mut().enumerate() {
        let frame = vec![asked as u8];
        assert!(watching.send(Watch::Ask {
            id: 1,
            frame: frame.clone(),
        }));
        let answer = Pushed::Answer {
            id: 1,
            height: 7,
            outcome: Outcome::Answered(frame),
        };
        assert_eq!(pushed.next().await.unwrap().unwrap(), answer);
    }
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(node.others.load(Ordering::SeqCst), 0);
    node.drops.notify_one();
    for (_, pushed) in &mut follows {
        let lost = pushed.next().await;
        assert!(matches!(lost, Some(Err(Error::Transport(_)))), "{lost:?}");
        assert!(pushed.next().await.is_none());
    }
    assert!(matches!(heads.next().await, Some(Err(Error::Transport(_)))));
    let mut again = Client::new(&base).heads_kept().await.unwrap();
    assert_eq!(again.next().await.unwrap().unwrap(), head(7));
    assert_eq!(node.sessions.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_follow_the_node_refuses_is_refused_as_its_route_refuses_and_the_heads_stand() {
    let (base, node) = serving().await;
    let client = Client::new(&base);
    let mut heads = client.heads_kept().await.unwrap();
    let refused = client.watch("unreadable", Writes::Every).await.err();
    assert!(
        matches!(&refused, Some(Error::Failed { status: 404, sentence }) if sentence == "no such program"),
        "{refused:?}"
    );
    assert_eq!(heads.next().await.unwrap().unwrap(), head(7));
    assert!(client.watch("chat", Writes::Every).await.is_ok());
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_programs_changes_are_told_on_the_session_with_their_values_or_their_keys_alone() {
    let (base, node) = serving().await;
    let client = Client::new(&base);
    let mut changes = client.changes("blobs").await.unwrap();
    let mut keys = client.changed_keys("blobs").await.unwrap();
    let told = |value: Option<&[u8]>| Change {
        height: 8,
        root: abi::Root([0; 32]),
        writes: vec![(b"key".to_vec(), value.map(<[u8]>::to_vec))],
    };
    assert_eq!(changes.next().await.unwrap().unwrap(), told(Some(b"value")));
    assert_eq!(keys.next().await.unwrap().unwrap(), told(None));
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(node.others.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_follow_whose_client_is_gone_keeps_the_session_the_next_client_joins_without_asking() {
    let (base, node) = serving().await;
    let (_, alone) = Client::new(&base)
        .watch("chat", Writes::Every)
        .await
        .unwrap();
    let joining = Client::new(&base);
    let joined = joining.watch("forge", Writes::Every).await.unwrap();
    let known = joining.known_capabilities().await.unwrap();
    assert!(known.serves(SESSION_FOLLOWS));
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(node.asked.load(Ordering::SeqCst), 1);
    drop((alone, joined));
}

#[tokio::test]
async fn a_node_that_does_not_say_what_it_serves_leaves_no_follow_on_a_socket_of_its_own() {
    let (base, node) = serving().await;
    let client = Client::new(&base);
    node.away.store(true, Ordering::SeqCst);
    let away = client.watch("chat", Writes::Every).await.err().unwrap();
    assert!(!away.refused_by_the_node(), "{away}");
    assert!(client.watch("chat", Writes::Every).await.is_ok());
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(node.others.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_lost_session_says_why_in_both_languages_and_a_nodes_own_words_stay_as_they_came() {
    async fn read(ends: impl FnOnce(&Follows, &Loss)) -> Phrase {
        let (follows, loss) = (Follows::default(), Loss::default());
        let reading = follows.heads().unwrap();
        let mut reading = Box::pin(heads(Arc::default(), reading, loss.clone()));
        ends(&follows, &loss);
        match reading.next().await {
            Some(Err(Error::Transport(why))) => why,
            other => panic!("{other:?}"),
        }
    }
    let closed = read(|follows, loss| loss.told(follows, CLOSED.into())).await;
    assert_eq!(closed, Phrase::from(CLOSED));
    let stopped = |follows: &Follows, loss: &Loss| {
        follows.lost("the node stopped");
        loss.told(follows, CLOSED.into());
    };
    assert_eq!(read(stopped).await, own("the node stopped"));
}
