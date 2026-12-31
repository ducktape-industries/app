use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use futures::SinkExt as _;
use futures::future::join_all;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use crate::ways::tests::{Linking, NODE, elsewhere, status_of};
use crate::ways::{At, Opener, hold, release};
use crate::wire::{
    Change, LaneCall, Outcome, SessionAsk, SessionAsked, SessionTold, Tip, Told, Watch, Writes,
    capabilities,
};
use crate::{FixedSigner, Heard, Readers, Signer};

const FOLLOWED: usize = 12;

#[derive(Default)]
struct Node {
    away: AtomicBool,
    older: AtomicBool,
    holds: AtomicBool,
    holds_sessions: AtomicBool,
    held: tokio::sync::Notify,
    lets_go: tokio::sync::Notify,
    asked: AtomicUsize,
    statuses: AtomicUsize,
    /// Whether the status waits for the session's socket.
    says_after_the_socket: AtomicBool,
    socket_came: tokio::sync::Notify,
    /// The sessions something was asked on.
    sessions: AtomicUsize,
    /// The sessions it was asked for while it serves none.
    futile: AtomicUsize,
    /// What the follows of "aged" were asked with, the first of them refused for its block.
    passes: std::sync::Mutex<Vec<Option<String>>>,
    others: AtomicUsize,
    drops: tokio::sync::Notify,
    left: tokio::sync::Notify,
}

impl Node {
    async fn held_by(&self, holds: &AtomicBool) {
        if holds.swap(false, Ordering::SeqCst) {
            self.held.notify_one();
            self.lets_go.notified().await;
        }
    }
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
        if read == 0 {
            return String::new();
        }
    }
}

/// Reads the request `stream` holds: a close with it unread resets the connection, and the answer with it.
async fn taken(stream: &mut TcpStream) {
    let (mut head, mut byte) = (Vec::new(), [0; 1]);
    while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte).await, Ok(1)) {
        head.push(byte[0]);
    }
}

async fn answered(mut stream: TcpStream, body: &[u8]) {
    let length = body.len();
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).await.unwrap();
    stream.write_all(body).await.unwrap();
}

async fn answering(mut stream: TcpStream, node: Arc<Node>) {
    let line = asked(&stream).await;
    if line.starts_with("GET /v1/capabilities ") {
        node.asked.fetch_add(1, Ordering::SeqCst);
        if node.away.swap(false, Ordering::SeqCst) {
            return;
        }
        node.held_by(&node.holds).await;
        taken(&mut stream).await;
        let served = match node.older.load(Ordering::SeqCst) {
            true => abi::encode(&Vec::<String>::new()),
            false => abi::encode(&capabilities::served()),
        };
        return answered(stream, &served).await;
    }
    if line.starts_with("GET /v1/status ") {
        node.statuses.fetch_add(1, Ordering::SeqCst);
        if node.says_after_the_socket.load(Ordering::SeqCst) {
            node.socket_came.notified().await;
        }
        taken(&mut stream).await;
        return answered(stream, &status_of(NODE)).await;
    }
    if line.is_empty() {
        return;
    }
    if !line.starts_with("GET /v1/session ") {
        node.others.fetch_add(1, Ordering::SeqCst);
        return;
    }
    if node.older.load(Ordering::SeqCst) {
        node.futile.fetch_add(1, Ordering::SeqCst);
        taken(&mut stream).await;
        let refused = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        return stream.write_all(refused).await.unwrap();
    }
    node.held_by(&node.holds_sessions).await;
    node.socket_came.notify_one();
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    let (mut is_asked, mut late) = (false, None);
    loop {
        let message = tokio::select! {
            message = socket.next() => message,
            () = node.drops.notified() => return,
        };
        let Some(Ok(Message::Binary(ask))) = message else {
            node.left.notify_one();
            return;
        };
        if !std::mem::replace(&mut is_asked, true) {
            node.sessions.fetch_add(1, Ordering::SeqCst);
        }
        let SessionAsk { id, asked, pass } = abi::decode(&ask).unwrap();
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
                "aged" => {
                    let mut passes = node.passes.lock().unwrap();
                    passes.push(pass);
                    let refused = abi::Refusal::new(abi::reason::ANCHOR, "aged");
                    match passes.len() {
                        1 => vec![
                            (id, Told::Status(400)),
                            (id, body(&refused)),
                            (id, Told::Ended),
                        ],
                        _ => vec![(id, Told::Status(200))],
                    }
                }
                "taken once asked" => {
                    late = Some(id);
                    Vec::new()
                }
                _ => vec![(id, Told::Status(200))],
            },
            SessionAsked::Watch {
                follow,
                watch: Watch::Ask { id, frame },
            } => {
                let answer = Pushed::Answer {
                    id,
                    height: 7,
                    outcome: Outcome::Answered(frame),
                };
                let taken = late.take().map(|follow| (follow, Told::Status(200)));
                taken.into_iter().chain([(follow, body(&answer))]).collect()
            }
            SessionAsked::Lane(call) => {
                let ends = match call.lane.as_str() {
                    "program/whole" => vec![(id, Told::Ended)],
                    "program/cut" => vec![(id, Told::Cut("no longer read".to_owned()))],
                    _ => Vec::new(),
                };
                let opens = vec![(id, Told::Status(200)), (id, Told::Body(call.body))];
                [opens, ends].concat()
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

type Followed = Result<(crate::Watching, rt::BoxStream<'static, Result<Pushed>>)>;

/// A follow of `program` once the node took it, with what it is told from there on.
async fn followed(client: &Client, program: &str) -> Followed {
    let (watching, mut hears) = client.watch(program, Writes::Every).await?;
    match hears.next().await {
        Some(Ok(Heard::Stands)) => {}
        Some(Err(refused)) => return Err(refused),
        other => panic!("{other:?}"),
    }
    let pushed = hears.map(|heard| match heard {
        Ok(Heard::Pushed(pushed)) => Ok(pushed),
        Ok(Heard::Stands) => panic!("it was said to stand twice"),
        Err(lost) => Err(lost),
    });
    Ok((watching, Box::pin(pushed)))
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
        let follow = followed(&Client::new(&base), &program).await.unwrap();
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
    let refused = followed(&client, "unreadable").await.err();
    assert!(
        matches!(&refused, Some(Error::Failed { status: 404, sentence }) if sentence == "no such program"),
        "{refused:?}"
    );
    assert_eq!(heads.next().await.unwrap().unwrap(), head(7));
    assert!(followed(&client, "chat").await.is_ok());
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
async fn a_lane_says_how_its_far_end_ended_and_a_session_that_went_is_no_word_of_that() {
    let (base, node) = serving().await;
    let client = Client::new(&base);
    let call = |lane: &str| LaneCall {
        node: vec![7; 32],
        lane: lane.to_owned(),
        meta: Vec::new(),
        body: b"said".to_vec(),
    };
    let ends = [
        ("program/whole", Some(LaneSaid::Finished)),
        (
            "program/cut",
            Some(LaneSaid::Broken("no longer read".to_owned())),
        ),
        ("program/open", None),
    ];
    for (lane, last) in ends {
        let mut said = client.lane_said(&call(lane)).await.unwrap().unwrap();
        let first = said.next().await.unwrap().unwrap();
        assert_eq!(first, LaneSaid::Bytes(b"said".to_vec()), "{lane}");
        if last.is_none() {
            node.drops.notify_one();
        }
        assert_eq!(said.next().await.unwrap().ok(), last, "{lane}");
        assert!(said.next().await.is_none(), "{lane}");
    }
    let (base, node) = serving().await;
    node.older.store(true, Ordering::SeqCst);
    let (client, whole) = (Client::new(&base), call("program/whole"));
    assert!(client.lane_said(&whole).await.unwrap().is_none());
}

#[tokio::test]
async fn a_follow_whose_client_is_gone_keeps_the_session_the_next_client_joins_without_asking() {
    let (base, node) = serving().await;
    let (_, alone) = followed(&Client::new(&base), "chat").await.unwrap();
    let joining = Client::new(&base);
    let joined = followed(&joining, "forge").await.unwrap();
    let known = joining.known_capabilities().await.unwrap();
    assert!(known.serves(SESSION_FOLLOWS));
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(node.asked.load(Ordering::SeqCst), 1);
    drop((alone, joined));
}

async fn all_at_once(base: &str) -> Vec<Followed> {
    let asked = (0..FOLLOWED).map(|asked| async move {
        let program = format!("program{asked}");
        followed(&Client::new(base), &program).await
    });
    join_all(asked).await
}

#[tokio::test]
async fn follows_that_find_no_session_open_it_once_together_and_again_once_it_is_lost() {
    let (base, node) = serving().await;
    for opened in 1..=2 {
        let mut follows = all_at_once(&base).await;
        assert!(follows.iter().all(Result::is_ok));
        assert_eq!(node.asked.load(Ordering::SeqCst), opened);
        assert_eq!(node.sessions.load(Ordering::SeqCst), opened);
        node.drops.notify_one();
        for (_, pushed) in follows.iter_mut().flatten() {
            assert!(matches!(pushed.next().await, Some(Err(_))));
        }
    }
    assert_eq!(node.others.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_node_that_serves_no_follows_on_a_session_says_so_once_to_all_that_wait() {
    let (base, node) = serving().await;
    let _on_the_node = Client::new(&base);
    node.older.store(true, Ordering::SeqCst);
    let unopened = all_at_once(&base).await;
    assert!(unopened.iter().all(Result::is_err), "it takes no socket");
    assert_eq!(node.asked.load(Ordering::SeqCst), 1);
    assert_eq!(node.sessions.load(Ordering::SeqCst), 0);
    assert_eq!(node.others.load(Ordering::SeqCst), FOLLOWED);
    assert!(all_at_once(&base).await.iter().all(Result::is_err));
    let futile = node.futile.load(Ordering::SeqCst);
    assert!(futile <= 1, "it was asked for a session again: {futile}");
}

#[tokio::test]
async fn an_opening_that_fails_fails_for_all_that_wait_and_the_next_follow_opens_anew() {
    let (base, node) = serving().await;
    node.away.store(true, Ordering::SeqCst);
    assert!(all_at_once(&base).await.iter().all(Result::is_err));
    assert_eq!(node.asked.load(Ordering::SeqCst), 1);
    assert!(all_at_once(&base).await.iter().all(Result::is_ok));
    assert_eq!(node.asked.load(Ordering::SeqCst), 2);
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_follow_given_up_while_the_session_opens_leaves_it_to_the_others_and_the_last_ends_it() {
    let (base, node) = serving().await;
    let (first, second) = (Client::new(&base), Client::new(&base));
    node.holds.store(true, Ordering::SeqCst);
    let mut given_up = Box::pin(followed(&first, "chat"));
    let mut waits = Box::pin(followed(&second, "forge"));
    assert!(futures::poll!(&mut given_up).is_pending());
    assert!(futures::poll!(&mut waits).is_pending());
    node.held.notified().await;
    drop(given_up);
    node.lets_go.notify_one();
    let mut opened = waits.await.unwrap();
    assert_eq!(node.asked.load(Ordering::SeqCst), 1);
    node.drops.notify_one();
    assert!(matches!(opened.1.next().await, Some(Err(_))));

    node.holds.store(true, Ordering::SeqCst);
    let mut last = Box::pin(followed(&first, "chat"));
    assert!(futures::poll!(&mut last).is_pending());
    node.held.notified().await;
    drop(last);
    assert!(followed(&second, "forge").await.is_ok());
    assert_eq!(node.asked.load(Ordering::SeqCst), 3);
    assert_eq!(node.sessions.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn a_way_told_gone_ends_the_opening_over_it_and_the_next_follow_is_not_held_by_it() {
    let (base, node) = serving().await;
    let client = Client::new(&base);
    node.holds.store(true, Ordering::SeqCst);
    let mut opening = Box::pin(followed(&client, "chat"));
    assert!(futures::poll!(&mut opening).is_pending());
    node.held.notified().await;
    Client::new(&base).way_lost();
    let ended = opening.await.err();
    assert!(matches!(ended, Some(Error::Transport(_))), "{ended:?}");
    assert!(followed(&client, "chat").await.is_ok());
    assert_eq!(node.asked.load(Ordering::SeqCst), 2);
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn connections_let_go_leave_what_is_followed_as_it_stands() {
    let (base, node) = serving().await;
    let client = Client::new(&base);
    let (_watching, mut pushed) = followed(&client, "blobs").await.unwrap();
    client.connects_anew();
    assert!(matches!(pushed.next().await, Some(Ok(_))));
    assert!(followed(&client, "chat").await.is_ok());
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_node_that_does_not_say_what_it_serves_leaves_no_follow_on_a_socket_of_its_own() {
    let (base, node) = serving().await;
    let client = Client::new(&base);
    node.away.store(true, Ordering::SeqCst);
    let away = followed(&client, "chat").await.err().unwrap();
    assert!(!away.refused_by_the_node(), "{away}");
    assert!(followed(&client, "chat").await.is_ok());
    assert_eq!(node.sessions.load(Ordering::SeqCst), 1);
    assert_eq!(node.others.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn what_is_followed_goes_on_over_a_nodes_way_once_its_link_stands_and_back_once_it_falls() {
    let (base, address) = serving().await;
    let (over, way) = serving().await;
    let base = elsewhere(&base);
    let linking = Linking::to(&over);
    let opener: Arc<dyn Opener> = linking.clone();
    hold(&base, opener.clone(), At::Node(NODE));
    let client = Client::new(&base);
    let mut heads = client.heads_kept().await.unwrap();
    assert_eq!(heads.next().await.unwrap().unwrap(), head(7));
    let (_, mut pushed) = followed(&client, "chat").await.unwrap();
    let mut changes = client.changes("forge").await.unwrap();
    let of_one_process = client.heads_of_one_process().await.unwrap();
    let sessions = || [&address, &way].map(|node| node.sessions.load(Ordering::SeqCst));
    assert_eq!(sessions(), [1, 0]);

    linking.stands.send_replace(true);
    let ended = pushed.next().await;
    assert!(matches!(ended, Some(Err(Error::Transport(_)))), "{ended:?}");
    assert!(pushed.next().await.is_none());
    assert_eq!(heads.next().await.unwrap().unwrap(), head(7), "they go on");
    assert!(followed(&client, "chat").await.is_ok());
    let mut ends = of_one_process.skip_while(|head| std::future::ready(head.is_ok()));
    assert!(matches!(ends.next().await, Some(Err(_))));
    drop(ends);
    assert_eq!(sessions(), [1, 1]);

    let heard_out = futures::poll!(changes.next());
    assert!(heard_out.is_pending(), "{heard_out:?}");
    drop(changes);
    address.left.notified().await;

    linking.stands.send_replace(false);
    assert_eq!(
        heads.next().await.unwrap().unwrap(),
        head(7),
        "they go back"
    );
    assert_eq!(sessions(), [2, 1]);
    way.left.notified().await;
    release(&base, &opener);
}

#[tokio::test]
async fn a_session_held_as_it_opens_at_the_address_opens_over_the_way_once_its_link_stands() {
    let held_at: [fn(&Node) -> &AtomicBool; 2] = [|node| &node.holds, |node| &node.holds_sessions];
    for holds in held_at {
        let (base, address) = serving().await;
        let (over, way) = serving().await;
        let base = elsewhere(&base);
        let linking = Linking::to(&over);
        let opener: Arc<dyn Opener> = linking.clone();
        hold(&base, opener.clone(), At::Node(NODE));
        let client = Client::new(&base);
        holds(&address).store(true, Ordering::SeqCst);
        let mut waits = Box::pin(client.heads_kept());
        assert!(futures::poll!(&mut waits).is_pending());
        address.held.notified().await;
        linking.stands.send_replace(true);
        let mut heads = waits.await.unwrap();
        assert_eq!(heads.next().await.unwrap().unwrap(), head(7));
        let sessions = [&address, &way].map(|node| node.sessions.load(Ordering::SeqCst));
        assert_eq!(sessions, [0, 1]);
        release(&base, &opener);
    }
}

#[tokio::test]
async fn a_lost_session_says_why_in_both_languages_and_a_nodes_own_words_stay_as_they_came() {
    async fn read(ends: impl FnOnce(&Follows, &Loss)) -> Phrase {
        let (follows, loss) = (Follows::default(), Loss::default());
        let reading = follows.heads().unwrap();
        let mut reading = Box::pin(heads(Session::over(Net::new), reading, loss.clone()));
        ends(&follows, &loss);
        match reading.next().await {
            Some(Err(Error::Transport(why))) => why,
            other => panic!("{other:?}"),
        }
    }
    let closed = read(|follows, loss| loss.told(follows, CLOSED)).await;
    assert_eq!(closed, CLOSED);
    let stopped = |follows: &Follows, loss: &Loss| {
        follows.lost("the node stopped");
        loss.told(follows, CLOSED);
    };
    assert_eq!(read(stopped).await, own("the node stopped"));
}

#[tokio::test]
async fn a_question_goes_out_behind_its_follow_before_the_node_has_taken_that() {
    let (base, _node) = serving().await;
    let client = Client::new(&base);
    let follow = client.watch("taken once asked", Writes::Every);
    let (watching, mut hears) = follow.await.unwrap();
    assert!(watching.send(Watch::Ask {
        id: 1,
        frame: b"ask".to_vec(),
    }));
    assert_eq!(hears.next().await.unwrap().unwrap(), Heard::Stands);
    let answer = Pushed::Answer {
        id: 1,
        height: 7,
        outcome: Outcome::Answered(b"ask".to_vec()),
    };
    assert_eq!(hears.next().await.unwrap().unwrap(), Heard::Pushed(answer));
}

fn reading(base: &str) -> Client {
    let readers: Readers = Arc::new(|_: &str| {
        let signer: Arc<dyn Signer> = Arc::new(FixedSigner);
        signer
    });
    Client::new(base).reading_as(readers)
}

#[tokio::test]
async fn a_node_says_what_it_is_once_for_every_client_and_its_session_opens_meanwhile() {
    let (base, node) = serving().await;
    node.says_after_the_socket.store(true, Ordering::SeqCst);
    let statuses = || node.statuses.load(Ordering::SeqCst);
    let asked = (0..FOLLOWED).map(|_| async { followed(&reading(&base), "chat").await });
    let follows = join_all(asked).await;
    assert!(follows.iter().all(Result::is_ok));
    assert_eq!(statuses(), 1);
    let later = reading(&base);
    assert!(followed(&later, "forge").await.is_ok());
    assert_eq!(later.bound(abi::role::IDENTITY).await.unwrap(), "i");
    assert_eq!(statuses(), 1, "one asked what another had heard");
    drop(follows);
}

#[tokio::test]
async fn whoever_waits_for_what_another_asks_is_answered_also_where_that_one_gives_up() {
    let (base, node) = serving().await;
    let (gives_up, waits) = (Client::new(&base), Client::new(&base));
    let mut asks = Box::pin(gives_up.a_status());
    assert!(futures::poll!(&mut asks).is_pending());
    let mut waits = Box::pin(waits.a_status());
    assert!(futures::poll!(&mut waits).is_pending());
    drop(asks);
    waits.await.unwrap();
    assert_eq!(node.statuses.load(Ordering::SeqCst), 1);
}

/// A window asks before it has a node, and is answered on its own thread.
#[tokio::test]
async fn a_client_of_no_address_says_at_once_that_it_has_no_node() {
    let nowhere = Client::new("");
    let status = nowhere.a_status().now_or_never();
    assert!(matches!(status, Some(Err(_))), "{status:?}");
    let serves = nowhere.known_capabilities().now_or_never();
    assert!(matches!(serves, Some(Err(_))), "{serves:?}");
}

#[tokio::test]
async fn a_follow_turned_down_for_the_block_of_its_pass_has_the_next_go_out_under_another() {
    let (base, node) = serving().await;
    let client = reading(&base);
    client.session.known().network = Some("n".into());
    client.heard(Tip {
        height: 1,
        id: [1; 32],
    });
    let refused = followed(&client, "aged").await.err();
    assert!(
        matches!(&refused, Some(Error::Refused(refusal)) if refusal.reason == abi::reason::ANCHOR),
        "{refused:?}"
    );
    assert!(followed(&client, "aged").await.is_ok());
    let passes = node.passes.lock().unwrap();
    assert!(passes.iter().all(Option::is_some));
    assert_ne!(passes[0], passes[1]);
}
