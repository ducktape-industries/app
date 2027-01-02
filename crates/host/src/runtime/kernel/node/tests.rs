use super::*;
use crate::runtime::kernel::tests::{Mode, fake_node, read_request, respond, view};

/// The one refusal `id` got, as (code, message).
fn refused(view: &mut View, id: u64) -> (String, String) {
    match view.pending.pop() {
        Some(wire::Event::Response {
            id: answered,
            result: Err(refusal),
            done: true,
        }) if answered == id => (refusal.code, refusal.message),
        other => panic!("{other:?}"),
    }
}

/// A `program.changes` that names no program is malformed.
#[test]
fn a_nameless_changes_subscription_is_malformed() {
    let mut view = view();
    changes(&mut view, 1, &wire::encode(&String::new()));
    assert_eq!(
        refused(&mut view, 1),
        (
            refusal::MALFORMED_REQUEST.to_owned(),
            "`program.changes` names no program".to_owned()
        )
    );
}

/// A host that runs no node (`OsServices::mint_invite` answers `None`)
/// refuses `invite.create` with the account gate's sentence, before any
/// request reaches the node.
#[tokio::test]
async fn a_host_that_runs_no_node_mints_no_invite() {
    let node = Node {
        client: RpcClient::new("http://127.0.0.1:1"),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    let ask = wire::encode(&methods::CreateInvite { ttl_days: 7 });
    let refusal = invite(node, ask, Asker::of(&view())).await.unwrap_err();
    assert_eq!(refusal.code, refusal::INVITE_UNSUPPORTED);
    assert_eq!(
        refusal.message,
        "Only the computer running this copy can make its invites."
    );
}

#[tokio::test]
async fn invite_refuses_a_ttl_it_cannot_mint_before_asking_the_node() {
    let held = fake_node(Vec::new());
    let mint = |ttl_days| wire::encode(&methods::CreateInvite { ttl_days });
    for ask in [Vec::new(), mint(0), b"7".to_vec()] {
        assert_eq!(
            invite(held.node.clone(), ask, Asker::of(&view()))
                .await
                .unwrap_err()
                .code,
            refusal::MALFORMED_REQUEST
        );
    }
    assert_eq!(held.accepted.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn a_validator_invite_needs_its_own_yes_for_the_actual_signer() {
    use crate::runtime::consent;
    use futures::FutureExt as _;
    let mut view = view();
    view.instance = 1;
    view.program = "an-office";
    let ask = |days| {
        let node = Node {
            client: RpcClient::new("http://127.0.0.1:1"),
            network: "test-network".into(),
            seat: None,
            on: crate::runtime::roster::On::none(),
            unsealing: Default::default(),
        };
        let payload = wire::encode(&methods::CreateInvite { ttl_days: days });
        invitation(node, &payload, Asker::of(&view))
    };
    for yes in [false, true, false] {
        let mut permission = (ask(7).unwrap().confirm)([0xab; 32]);
        assert!(permission.as_mut().now_or_never().is_none());
        let (id, words) = consent::front().unwrap();
        let korean = words.said(crate::locale::Tongue::brought("ko"));
        assert!(korean.head.contains("전체 사본"));
        let card = words.said(crate::locale::Tongue::ENGLISH);
        let facts = card
            .facts
            .iter()
            .map(|fact| fact.value.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            facts,
            [
                "an-office",
                "test-network",
                "ab".repeat(32).as_str(),
                "7 days"
            ]
        );
        assert!(!consent::answer(id, yes));
        let result = permission.now_or_never().unwrap();
        if yes {
            assert_eq!(result.unwrap(), 7);
        } else {
            assert_eq!(result.unwrap_err().code, refusal::CONSENT_REFUSED);
        }
    }
    let mut left = (ask(1).unwrap().confirm)([0; 32]);
    assert!(left.as_mut().now_or_never().is_none());
    drop(left);
    assert!(consent::front().is_none());
}

#[test]
fn a_browser_is_told_where_an_invite_is_made() {
    let browser = makes_no_invite(false);
    assert!(browser.contains("Ducktape app"), "{browser}");
    assert!(browser.contains("Add a device"), "{browser}");
    assert!(!makes_no_invite(true).contains("browser"));
}

pub(super) fn status_at(anchor: noded::Tip) -> noded::Status {
    noded::Status {
        network: "test-network".into(),
        time: 1,
        block_time_ms: 1_000,
        epoch_length: 100,
        height: anchor.height,
        tip: anchor.id,
        root: abi::Root([0; 32]),
        epoch: 0,
        identity: Vec::new(),
        contract: noded::NODE_CONTRACT,
        genesis: [0; 32],
        roles: crate::backend::test_roles(),
    }
}

pub(super) const TIP: noded::Tip = noded::Tip {
    height: 7,
    id: [3; 32],
};

fn call_registry() -> Vec<u8> {
    wire::encode(&methods::Call {
        target: "programs".into(),
        body: vec![1, 2, 3],
    })
}

/// A view's `program.query` to a node that takes the request and never
/// answers holds its in-flight slot until the view cancels it, and the
/// cancel gives the slot back.
#[test]
fn a_query_to_a_stalled_node_holds_its_slot_until_the_view_cancels_it() {
    let fake = fake_node(vec![(noded::route::QUERY, Mode::Stall)]);
    fake.node.client.heard(TIP);
    let mut view = view();
    let replies = view.replies.clone();
    let mut changed = view.replies.changes();
    start(&mut view, 1, None, Claim::default(), async move {
        let answer = query(fake.node.clone(), call_registry()).await;
        replies.item(1, answer, true);
    });
    assert!(view.replies.answer_owed());
    changed.borrow_and_update();
    view.tasks.clear();
    futures::executor::block_on(async {
        while view.replies.answer_owed() {
            changed.changed().await.unwrap();
        }
    });
    let mut answered = Vec::new();
    assert_eq!(view.replies.drain_into(&mut answered), 0, "no answer came");
}

/// A recovering node holds a request and answers once it is back: the
/// answer is waited for, however long the hold.
#[tokio::test]
async fn a_held_answer_lands() {
    let fake = fake_node(vec![(
        noded::route::QUERY,
        Mode::After(
            std::time::Duration::from_millis(1500),
            abi::encode(&vec![7u8]),
        ),
    )]);
    fake.node.client.heard(TIP);
    let answer = query(fake.node.clone(), call_registry()).await;
    assert_eq!(answer, Ok(vec![7]), "the held answer is the answer");
}

/// A node that hangs up on a read is asked once: the transport failure is
/// the view's answer.
#[tokio::test]
async fn a_node_that_hangs_up_is_asked_once() {
    let fake = fake_node(vec![(noded::route::QUERY, Mode::Close)]);
    fake.node.client.heard(TIP);
    let answer = query(fake.node.clone(), call_registry()).await;
    assert!(transport_failed(&answer.unwrap_err()));
    assert_eq!(fake.accepted.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// `blob.get` of a blob bigger than any one answer the app once read is
/// answered whole.
#[tokio::test]
async fn a_large_blob_is_read_whole() {
    let body = vec![7u8; 17 << 20];
    let framed = [format!("blob {}\0", body.len()).as_bytes(), &body].concat();
    let id = blob::id_of(abi::HashKind::Sha256, &framed).unwrap();
    let fake = fake_node(vec![(
        noded::route::BLOB_GET,
        Mode::Answer(abi::encode(&Some(framed))),
    )]);
    let ask = wire::encode(&format!("sha256:{}", abi::hex(id.digest())));
    let answer = blob_get(fake.node.clone(), ask).await.unwrap();
    assert_eq!(
        wire::decode::<Option<Vec<u8>>>(&answer).unwrap(),
        Some(body)
    );
}

/// `file.save` over a file already there: a blob the node does not hold
/// leaves the file as it was and nothing beside it; a save of every blob
/// puts them in its place, in order.
#[cfg(feature = "ui")]
#[tokio::test]
async fn a_failed_save_leaves_the_file_it_would_replace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.txt");
    std::fs::write(&path, b"kept").unwrap();
    let save = |blobs| methods::SaveFile {
        name: "notes.txt".into(),
        blobs,
    };
    let none = abi::encode(&None::<Vec<u8>>);
    let missing = fake_node(vec![(noded::route::BLOB_GET, Mode::Answer(none))]);
    let chosen = std::future::ready(Ok(Some(path.clone())));
    let refused = saved(missing.node.clone(), save(vec![[1; 32]]), chosen)
        .await
        .unwrap_err();
    assert_eq!(refused.code, refusal::NODE_FAILED);
    assert_eq!(std::fs::read(&path).unwrap(), b"kept");
    let beside = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(beside, 1, "nothing is left beside it");

    let new = b"blob 3\0new";
    let abi::BlobId::Sha256(digest) = blob::id_of(abi::HashKind::Sha256, new).unwrap() else {
        panic!("a sha256 id");
    };
    let framed = abi::encode(&Some(new.to_vec()));
    let holding = fake_node(vec![(noded::route::BLOB_GET, Mode::Answer(framed))]);
    let chosen = std::future::ready(Ok(Some(path.clone())));
    let answer = saved(holding.node.clone(), save(vec![digest, digest]), chosen).await;
    assert_eq!(answer, Ok(wire::encode(&true)));
    assert_eq!(std::fs::read(&path).unwrap(), b"newnew");
    let beside = std::fs::read_dir(dir.path()).unwrap().count();
    assert_eq!(beside, 1, "the new file took the old one's place");
}

fn changes_node(heights: &'static [u64]) -> Node {
    counted_changes_node(heights, None).node
}

/// A changes node that also counts its sockets: those it took, and those
/// the client closed since.
struct Watched {
    node: Node,
    opened: std::sync::Arc<tokio::sync::watch::Sender<usize>>,
    closed: std::sync::Arc<tokio::sync::watch::Sender<usize>>,
}

/// [`changes_node`], each change sent once `paced` (if any) gives a permit,
/// counted when it opens and when the client closes it.
fn counted_changes_node(
    heights: &'static [u64],
    paced: Option<std::sync::Arc<tokio::sync::Semaphore>>,
) -> Watched {
    let opened = std::sync::Arc::new(tokio::sync::watch::channel(0usize).0);
    let closed = std::sync::Arc::new(tokio::sync::watch::channel(0usize).0);
    let (taken, gone) = (opened.clone(), closed.clone());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let node = Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    handle().spawn(async move {
        use futures::{SinkExt as _, StreamExt as _};
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        while let Ok((mut stream, _)) = listener.accept().await {
            let (taken, gone, paced) = (taken.clone(), gone.clone(), paced.clone());
            tokio::spawn(async move {
                let line = request_line(&stream).await;
                if looks_for_a_session(&line) {
                    return answer(&mut stream, "404 Not Found", b"").await;
                }
                let heads = line.contains(noded::route::HEADS);
                // anything but the socket (a `chain.heads` status read) is dropped
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                taken.send_modify(|count| *count += 1);
                for &height in heights {
                    // each block once the test lets it go
                    if let Some(paced) = &paced {
                        paced.acquire().await.unwrap().forget();
                    }
                    // each block wrote one row, as a program's block does
                    let change = noded::Pushed::Block {
                        height,
                        root: abi::Root([0; 32]),
                        writes: vec![(format!("row/{height}").into_bytes(), None)],
                        answers: Vec::new(),
                    };
                    let news = match heads {
                        true => abi::encode(&head_at(height)),
                        false => abi::encode(&change),
                    };
                    let sent = tokio_tungstenite::tungstenite::Message::Binary(news);
                    socket.send(sent).await.unwrap();
                }
                while let Some(Ok(_)) = socket.next().await {}
                gone.send_modify(|count| *count += 1);
            });
        }
    });
    Watched {
        node,
        opened,
        closed,
    }
}

/// Two subscriptions to one program's changes on one node, as a program's
/// pane and its notifier: ONE socket to the node, and each hears every
/// block it publishes. The node sends each block once both took the one
/// before, as a block's time apart lets a view that keeps up.
#[test]
fn followers_of_one_programs_changes_share_one_socket() {
    let paced = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    let Watched {
        node,
        opened: sockets,
        ..
    } = counted_changes_node(&[5, 6], Some(paced.clone()));
    let mut first = view();
    let mut second = view();
    follow_changes(&mut first, 1, node.clone(), "chat".into());
    follow_changes(&mut second, 1, node, "chat".into());
    let block = |height: u64| wire::Event::Response {
        id: 1,
        result: Ok(wire::encode(&Some(methods::Change {
            height,
            keys: vec![format!("row/{height}").into_bytes()],
        }))),
        done: false,
    };
    for height in [5, 6] {
        // both joined, or both took the block before: the next one goes
        paced.add_permits(1);
        for follower in [&first, &second] {
            assert_eq!(drained(follower, 1), [block(height)]);
        }
    }
    assert_eq!(*sockets.borrow(), 1);
}

/// A changes node the test takes away and brings back, as a node restart
/// behind Cloudflare looks from outside: while up it answers its status
/// (a 20 ms block time, so a feed reads it again every 10 ms) and takes
/// the socket, which sends each height the test gives it until the test
/// cuts it; while down, both get a proxy's 502.
type Page = (&'static str, Vec<u8>);

struct Flaky {
    node: Node,
    up: std::sync::Arc<std::sync::atomic::AtomicBool>,
    instead: std::sync::Arc<std::sync::Mutex<Option<Page>>>,
    answered_instead: tokio::sync::mpsc::UnboundedReceiver<()>,
    blocks: tokio::sync::mpsc::UnboundedSender<u64>,
    cut: std::sync::Arc<tokio::sync::Notify>,
    /// One item per status read it answered 502.
    away_reads: tokio::sync::mpsc::UnboundedReceiver<()>,
    opened: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}

fn flaky_changes_node() -> Flaky {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let node = Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    let up = Arc::new(AtomicBool::new(true));
    let instead = Arc::new(std::sync::Mutex::new(None::<Page>));
    let (say_instead, answered_instead) = tokio::sync::mpsc::unbounded_channel();
    let (blocks, heights) = tokio::sync::mpsc::unbounded_channel::<u64>();
    let heights = Arc::new(tokio::sync::Mutex::new(heights));
    let cut = Arc::new(tokio::sync::Notify::new());
    let (read_away, away_reads) = tokio::sync::mpsc::unbounded_channel();
    let opened = Arc::new(AtomicUsize::new(0));
    let (is_up, page, cutting, taken) = (up.clone(), instead.clone(), cut.clone(), opened.clone());
    handle().spawn(async move {
        use futures::SinkExt as _;
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        while let Ok((mut stream, _)) = listener.accept().await {
            let (is_up, page, say_instead, cutting, taken, heights, read_away) = (
                is_up.clone(),
                page.clone(),
                say_instead.clone(),
                cutting.clone(),
                taken.clone(),
                heights.clone(),
                read_away.clone(),
            );
            tokio::spawn(async move {
                let line = request_line(&stream).await;
                let status = line.contains(noded::route::STATUS);
                let heads = line.contains(noded::route::HEADS);
                if !is_up.load(SeqCst) {
                    if status {
                        let _ = read_away.send(());
                    }
                    return answer(&mut stream, "502 Bad Gateway", b"").await;
                }
                if status {
                    let status = noded::Status {
                        block_time_ms: 20,
                        ..status_at(TIP)
                    };
                    return answer(&mut stream, "200 OK", &abi::encode(&status)).await;
                }
                let unserved = line.contains(noded::route::WATCH) || looks_for_a_session(&line);
                if unserved {
                    return answer(&mut stream, "404 Not Found", b"").await;
                }
                let page = page.lock().unwrap().clone();
                if let Some((status, body)) = page {
                    answer(&mut stream, status, &body).await;
                    let _ = say_instead.send(());
                    return;
                }
                let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                taken.fetch_add(1, SeqCst);
                let mut heights = heights.lock().await;
                loop {
                    tokio::select! {
                        Some(height) = heights.recv() => {
                            let change = noded::Change {
                                height,
                                root: abi::Root([0; 32]),
                                writes: vec![(format!("row/{height}").into_bytes(), None)],
                            };
                            let news = match heads {
                                true => abi::encode(&head_at(height)),
                                false => abi::encode(&change),
                            };
                            let sent = tokio_tungstenite::tungstenite::Message::Binary(news);
                            socket.send(sent).await.unwrap();
                        }
                        // the node goes away: its socket drops, unclosed
                        () = cutting.notified() => return,
                    }
                }
            });
        }
    });
    Flaky {
        node,
        up,
        instead,
        answered_instead,
        blocks,
        cut,
        away_reads,
        opened,
    }
}

/// The request line `stream` starts with, peeked: a socket's handshake
/// still reads it whole.
pub(super) async fn request_line(stream: &tokio::net::TcpStream) -> String {
    let mut head = [0; 256];
    loop {
        let read = stream.peek(&mut head).await.unwrap_or(0);
        if let Some(end) = head[..read].windows(2).position(|pair| pair == b"\r\n") {
            return String::from_utf8_lossy(&head[..end]).into_owned();
        }
        if read == 0 {
            return String::new();
        }
        tokio::task::yield_now().await;
    }
}

/// `status` and `body` for the request `stream` holds, read first so that
/// the close does not reset it.
pub(super) async fn answer(stream: &mut tokio::net::TcpStream, status: &str, body: &[u8]) {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let mut head = Vec::new();
    let mut byte = [0; 1];
    while !head.ends_with(b"\r\n\r\n") && matches!(stream.read(&mut byte).await, Ok(1)) {
        head.push(byte[0]);
    }
    let answer = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let whole = [answer.as_bytes(), body].concat();
    let _ = stream.write_all(&whole).await;
}

/// The node goes away mid-feed, as duckpond's did for a few seconds at a
/// restart behind Cloudflare: its socket drops, and while it is away the
/// socket and the status both answer 502. The feed reads the status
/// again at half the block time rather than ending, its follower hears
/// nothing meanwhile (no refusal, no re-read), and once the node is back
/// the socket opens again: the follower re-reads once, then hears its
/// blocks. Before, the one reopen at the drop met the 502 and ended the
/// feed for good, and a host that reconnects nothing went deaf.
#[test]
fn a_feed_whose_node_goes_away_opens_again_once_it_answers() {
    use std::sync::atomic::Ordering::SeqCst;
    let mut flaky = flaky_changes_node();
    let mut view = view();
    follow_changes(&mut view, 1, flaky.node.clone(), "chat".into());
    flaky.blocks.send(5).unwrap();
    assert_eq!(drained(&view, 1), [change_item(Some(5))]);
    handle().block_on(flaky.node.client.learn_block_time());
    let mut changes = view.replies.changes();
    flaky.up.store(false, SeqCst);
    flaky.cut.notify_one();
    handle().block_on(async {
        for _ in 0..2 {
            loop {
                let mut events = Vec::new();
                view.replies.drain_into(&mut events);
                assert_eq!(
                    events,
                    [],
                    "the feed must stay alive while the node is away"
                );
                tokio::select! {
                    biased;
                    changed = changes.changed() => changed.expect("the replies are alive"),
                    read = flaky.away_reads.recv() => {
                        read.expect("the fake node is alive");
                        break;
                    }
                }
            }
        }
    });
    let mut meanwhile = Vec::new();
    view.replies.drain_into(&mut meanwhile);
    assert_eq!(meanwhile, [], "nothing while the node is away");
    flaky.up.store(true, SeqCst);
    assert_eq!(
        drained(&view, 1),
        [change_item(None)],
        "re-read once it is back"
    );
    flaky.blocks.send(7).unwrap();
    assert_eq!(drained(&view, 1), [change_item(Some(7))]);
    assert_eq!(flaky.opened.load(SeqCst), 2);
}

#[test]
fn a_feed_first_asked_for_while_its_node_is_away_opens_once_any_client_is_answered_there() {
    use std::sync::atomic::Ordering::SeqCst;
    type Follows = fn(&mut View, Node);
    let changes: Follows = |view, node| follow_changes(view, 1, node, "chat".into());
    let heads: Follows = |view, node| follow_heads(view, 1, node);
    let feeds = [
        (changes, 1, None, change_item(None)),
        (heads, 2, Some(7), head_item(7)),
    ];
    for (follows, asks_before_it_waits, block, told) in feeds {
        let mut flaky = flaky_changes_node();
        flaky.up.store(false, SeqCst);
        let mut view = view();
        follows(&mut view, flaky.node.clone());
        let session = RpcClient::new(flaky.node.client.endpoint());
        handle().block_on(async {
            for _ in 0..asks_before_it_waits {
                let asked = flaky.away_reads.recv().await;
                asked.expect("the fake node is alive");
            }
            flaky.up.store(true, SeqCst);
            session.status().await.expect("the node is up");
        });
        if let Some(height) = block {
            flaky.blocks.send(height).unwrap();
        }
        assert_eq!(drained(&view, 1), [told]);
    }
}

#[test]
fn a_feed_whose_networks_block_time_was_kept_opens_by_itself_once_its_node_is_up() {
    use std::sync::atomic::Ordering::SeqCst;
    let mut flaky = flaky_changes_node();
    flaky.up.store(false, SeqCst);
    flaky.node.client.presume_block_time(20);
    let mut view = view();
    follow_changes(&mut view, 1, flaky.node.clone(), "chat".into());
    handle().block_on(async {
        for _ in 0..2 {
            let asked = flaky.away_reads.recv().await;
            asked.expect("the fake node is alive");
        }
    });
    let mut meanwhile = Vec::new();
    view.replies.drain_into(&mut meanwhile);
    assert_eq!(meanwhile, [], "nothing while the node is away");
    flaky.up.store(true, SeqCst);
    assert_eq!(drained(&view, 1), [change_item(None)]);
}

fn refused_as_a_node_does() -> Page {
    let refusal = abi::Refusal::new(abi::reason::UNAUTHORIZED, "this key reads nothing here");
    ("400 Bad Request", abi::encode(&refusal))
}

#[test]
fn a_page_in_the_nodes_place_ends_no_feed_and_it_opens_again_on_the_node() {
    let mut flaky = flaky_changes_node();
    let sign_in = b"<html>Sign in to the hotel's network</html>".to_vec();
    *flaky.instead.lock().unwrap() = Some(("403 Forbidden", sign_in));
    let mut view = view();
    follow_changes(&mut view, 1, flaky.node.clone(), "chat".into());
    handle().block_on(async {
        for _ in 0..4 {
            let answered = flaky.answered_instead.recv().await;
            answered.expect("the fake node is alive");
        }
    });
    let mut meanwhile = Vec::new();
    view.replies.drain_into(&mut meanwhile);
    assert_eq!(meanwhile, [], "nothing while another page answers");
    *flaky.instead.lock().unwrap() = None;
    assert_eq!(
        drained(&view, 1),
        [change_item(None)],
        "re-read once the node answers"
    );
    flaky.blocks.send(7).unwrap();
    assert_eq!(drained(&view, 1), [change_item(Some(7))]);
}

#[test]
fn a_node_that_refuses_the_socket_ends_the_feed_with_why() {
    use std::sync::atomic::Ordering::SeqCst;
    let flaky = flaky_changes_node();
    *flaky.instead.lock().unwrap() = Some(refused_as_a_node_does());
    let mut view = view();
    follow_changes(&mut view, 1, flaky.node.clone(), "chat".into());
    let ended = drained(&view, 1);
    assert!(
        matches!(
            &ended[..],
            [wire::Event::Response {
                id: 1,
                result: Err(_),
                done: true
            }]
        ),
        "{ended:?}"
    );
    assert_eq!(flaky.opened.load(SeqCst), 0);
}

#[test]
fn a_reconnect_opens_a_views_subscriptions_again_on_the_new_node() {
    let mut view = view();
    follow_changes(&mut view, 1, changes_node(&[]), "chat".into());
    spawn_reply(&mut view, 2, std::future::pending::<Answer>());
    let stalled = fake_node(vec![(noded::route::HEADS, Mode::Stall)]);
    follow_heads(&mut view, 3, stalled.node.clone());
    let new = changes_node(&[7]);
    let rev = view.connection.rev + 1;
    view.reconnect(&crate::runtime::Connection {
        components: None,
        client: Some(new.client),
        network: new.network,
        seat: new.seat,
        chain: String::new(),
        rev,
        live: None,
        on: crate::runtime::roster::On::none(),
    });
    assert_eq!(refused(&mut view, 2).0, refusal::STALE_CONNECTION);
    assert_eq!(view.pending, [], "a subscription was refused");
    let following: Vec<u64> = view
        .tasks
        .iter()
        .filter_map(|(id, task)| task.follows.as_ref().map(|_| *id))
        .collect();
    assert_eq!(following, [1, 3], "both subscriptions run again");
    let items = drained(&view, 3);
    let item = |change: Option<methods::Change>| wire::Event::Response {
        id: 1,
        result: Ok(wire::encode(&change)),
        done: false,
    };
    let block = methods::Change {
        height: 7,
        keys: vec![b"row/7".to_vec()],
    };
    let (changes, heads): (Vec<_>, Vec<_>) = items
        .into_iter()
        .partition(|event| matches!(event, wire::Event::Response { id: 1, .. }));
    assert_eq!(
        changes,
        [item(None), item(Some(block))],
        "the follower is told to re-read, then hears the new node's block with the keys it wrote"
    );
    assert_eq!(heads, [head_item_of(3, 7)], "heard from the new node");
    assert!(
        view.tasks.iter().any(|(id, _)| *id == 1),
        "the follower goes on under the new node"
    );
}

/// What `view`'s replies hold once `count` have come, woken by each reply.
pub(super) fn drained(view: &View, count: usize) -> Vec<wire::Event> {
    let mut changes = view.replies.changes();
    let mut items = Vec::new();
    handle().block_on(async {
        view.replies.drain_into(&mut items);
        while items.len() < count {
            changes.changed().await.expect("the replies are alive");
            view.replies.drain_into(&mut items);
        }
    });
    items
}

/// The connection to `node`, one rev on from the view's.
pub(super) fn connection_to(view: &View, node: Node) -> crate::runtime::Connection {
    crate::runtime::Connection {
        components: None,
        client: Some(node.client),
        network: node.network,
        seat: node.seat,
        chain: String::new(),
        rev: view.connection.rev + 1,
        live: None,
        on: crate::runtime::roster::On::none(),
    }
}

/// A request is ended once. A `chain.heads` the old node ended (it refuses
/// its reader) and a reply already given, each still listed when the
/// connect comes, stay ended: the heads is not opened again on the new
/// node and the reply is not refused
/// `stale_connection` after its answer. Before, a reconnect under load
/// reopened a heads the old node had just ended, and the view heard two
/// ends for one id. One request per view: a later spawn prunes a finished
/// task from the list.
#[test]
fn a_reconnect_leaves_an_ended_request_ended() {
    let ended_then_reconnected = |begin: &dyn Fn(&mut View)| {
        let mut view = view();
        begin(&mut view);
        let ended = drained(&view, 1);
        assert!(
            matches!(&ended[..], [wire::Event::Response { done: true, .. }]),
            "{ended:?}"
        );
        assert_eq!(view.tasks.len(), 1, "still listed");
        let new = connection_to(&view, changes_node(&[]));
        view.reconnect(&new);
        assert_eq!(view.pending, [], "nothing answered for an ended request");
        assert!(view.tasks.is_empty(), "nothing opened again");
        let mut after = Vec::new();
        view.replies.drain_into(&mut after);
        assert_eq!(after, [], "and nothing came after");
    };
    ended_then_reconnected(&|view| {
        let refusing = flaky_changes_node();
        *refusing.instead.lock().unwrap() = Some(refused_as_a_node_does());
        follow_heads(view, 3, refusing.node)
    });
    ended_then_reconnected(&|view| spawn_reply(view, 2, std::future::ready(Ok(vec![1]))));
}

/// One request off an upload's socket: its request line, and its body
/// whether sent by length or chunked (an upload streams, so it is chunked).
async fn read_http(stream: &mut tokio::io::BufReader<tokio::net::TcpStream>) -> (String, Vec<u8>) {
    use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _};
    let mut request = String::new();
    stream.read_line(&mut request).await.unwrap();
    let (mut length, mut chunked) = (0, false);
    loop {
        let mut line = String::new();
        stream.read_line(&mut line).await.unwrap();
        if line == "\r\n" {
            break;
        }
        let line = line.to_ascii_lowercase();
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
        chunked |= line.starts_with("transfer-encoding:") && line.contains("chunked");
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    while chunked {
        let mut size = String::new();
        stream.read_line(&mut size).await.unwrap();
        let size = usize::from_str_radix(size.trim(), 16).unwrap();
        let mut chunk = vec![0; size + 2];
        stream.read_exact(&mut chunk).await.unwrap();
        body.extend_from_slice(&chunk[..size]);
        chunked = size > 0;
    }
    (request, body)
}

/// The program [`put_node`] binds to the blobs role: not the role's name,
/// so a put that names the role instead of its program goes nowhere.
const KEEPER: &str = "keeper";

/// A node an `op.put` meets: one blob upload taken (its body kept). With
/// `carried`, block 8 carries the upload's frame with that outcome (bundle
/// 5, receipted there) and the bundle is held at 9 once `hold` lets it;
/// without, block 8 + the anchor window (the frame's `until`) comes and no
/// block carries it.
struct PutNode {
    node: Node,
    upload: Upload,
    core: AskedCore,
    hold: std::sync::Arc<tokio::sync::Notify>,
    receipted: std::sync::Arc<tokio::sync::Notify>,
}

type Upload = std::sync::Arc<std::sync::Mutex<Option<Vec<u8>>>>;

/// The core a [`put_node`]'s release channel has: whether the network holds
/// its halo already, and each take the node was asked for.
#[derive(Default)]
struct Core {
    held: bool,
    takes: Vec<Vec<abi::BlobId>>,
}

type AskedCore = std::sync::Arc<std::sync::Mutex<Core>>;

const NODE_BINARY: noded::CoreBinary = noded::CoreBinary {
    blob: abi::BlobId::Sha256([1; 32]),
    len: 5,
};
const HALO_BINARY: noded::CoreBinary = noded::CoreBinary {
    blob: abi::BlobId::Sha256([2; 32]),
    len: 6,
};

/// What every connection to a [`put_node`] shares.
#[derive(Clone)]
struct Put {
    upload: Upload,
    core: AskedCore,
    hold: std::sync::Arc<tokio::sync::Notify>,
    receipted: std::sync::Arc<tokio::sync::Notify>,
    landed: std::sync::Arc<tokio::sync::watch::Sender<bool>>,
    landing: tokio::sync::watch::Receiver<bool>,
    carried: Option<abi::Outcome>,
}

/// [`put_node`]'s block 8 carrying the frame as applied, putting bundle 5.
fn bundle_five() -> Option<abi::Outcome> {
    Some(abi::Outcome::Applied {
        output: abi::encode(&5u64),
    })
}

fn put_node(carried: Option<abi::Outcome>) -> PutNode {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let node = Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    let fake = PutNode {
        node,
        upload: Default::default(),
        core: Default::default(),
        hold: Default::default(),
        receipted: Default::default(),
    };
    let (landed, landing) = tokio::sync::watch::channel(false);
    let put = Put {
        upload: fake.upload.clone(),
        core: fake.core.clone(),
        hold: fake.hold.clone(),
        receipted: fake.receipted.clone(),
        landed: std::sync::Arc::new(landed),
        landing,
        carried,
    };
    handle().spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(serve_put(stream, put.clone()));
        }
    });
    fake
}

/// The frame an upload carried: its length, then the frame.
fn uploaded_frame(upload: &[u8]) -> noded::Frame {
    let len = u32::from_le_bytes(upload[..4].try_into().unwrap()) as usize;
    abi::decode(&upload[4..4 + len]).unwrap()
}

/// What a socket tells an upload.
enum Told {
    Heads,
    Changes,
}

/// Whether `line` asks for what a node that serves no session answers 404.
fn looks_for_a_session(line: &str) -> bool {
    [noded::route::CAPABILITIES, noded::route::SESSION]
        .iter()
        .any(|route| line.contains(route))
}

fn told_on(line: &str) -> Option<Told> {
    let heads = format!("GET {} ", noded::route::HEADS);
    let changes = format!("GET {}/", noded::route::CHANGES);
    match line {
        line if line.starts_with(&heads) => Some(Told::Heads),
        line if line.starts_with(&changes) => Some(Told::Changes),
        _ => None,
    }
}

/// One connection to a [`put_node`]: its heads, its program's changes, or one request.
async fn serve_put(mut stream: tokio::net::TcpStream, mut put: Put) {
    use futures::{SinkExt as _, StreamExt as _};
    use tokio::io::AsyncWriteExt as _;
    let mut head = [0; 64];
    let read = stream.peek(&mut head).await.unwrap();
    let line = String::from_utf8_lossy(&head[..read]).into_owned();
    if looks_for_a_session(&line) {
        return answer(&mut stream, "404 Not Found", b"").await;
    }
    if let Some(told) = told_on(&line) {
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        put.landing.wait_for(|landed| *landed).await.unwrap();
        let change = |height, key: Vec<u8>, value| {
            let writes = vec![(key, Some(value))];
            let change = noded::Change {
                height,
                root: abi::Root([0; 32]),
                writes,
            };
            tokio_tungstenite::tungstenite::Message::Binary(abi::encode(&change))
        };
        let bundle = |custody| {
            abi::encode(&blob::contract::Bundle {
                putter: 1,
                height: 8,
                blobs: Vec::new(),
                custody,
            })
        };
        let key = blob::contract::bundle_key(5);
        let height = match put.carried {
            Some(_) => 8,
            None => TIP.height + noded::ANCHOR_WINDOW,
        };
        if matches!(told, Told::Heads) {
            let head = abi::encode(&head_at(height));
            let head = tokio_tungstenite::tungstenite::Message::Binary(head);
            socket.send(head).await.unwrap();
        } else if put.carried.is_some() {
            use tokio_tungstenite::tungstenite::Message;
            let receipted = blob::contract::Custody::Receipted(Vec::new());
            socket
                .send(change(8, key.clone(), bundle(receipted)))
                .await
                .unwrap();
            if socket.send(Message::Ping(Vec::new())).await.is_err() {
                return;
            }
            loop {
                match socket.next().await {
                    Some(Ok(Message::Pong(_))) => break,
                    Some(Ok(_)) => {}
                    _ => return,
                }
            }
            put.receipted.notify_one();
            put.hold.notified().await;
            let held = blob::contract::Custody::Held { since: 9 };
            socket.send(change(9, key, bundle(held))).await.unwrap();
            let _ = socket.close(None).await;
        }
        while socket.next().await.is_some() {}
        return;
    }
    let mut stream = tokio::io::BufReader::new(stream);
    let (line, body) = read_http(&mut stream).await;
    let answer = match line.split(' ').nth(1).unwrap() {
        noded::route::STATUS => {
            let mut status = status_at(TIP);
            status.roles = status
                .roles
                .iter()
                .map(|(role, program)| (role.to_owned(), program.clone()))
                .chain([(abi::role::BLOBS.to_owned(), KEEPER.into())])
                .collect();
            abi::encode(&status)
        }
        noded::route::BLOB_PUT_PART => {
            *put.upload.lock().unwrap() = Some(body);
            put.landed.send_replace(true);
            abi::encode(&noded::PartPut::Submitted(noded::Submitted::Pooled))
        }
        noded::route::CATALOG_PUT => {
            *put.upload.lock().unwrap() = Some(body);
            put.landed.send_replace(true);
            abi::encode(&noded::Submitted::Pooled)
        }
        noded::route::QUERY => {
            let holding = blob::contract::Holding {
                bundle: 5,
                len: 13,
                kind: noded::CORE_KIND.into(),
                since: 9,
            };
            let is_held = put.core.lock().unwrap().held;
            let reply = blob::contract::Reply::Held(is_held.then_some(holding));
            abi::encode(&abi::encode(&reply))
        }
        noded::route::CORE => {
            let ask: noded::CoreAsk = abi::decode(&body).unwrap();
            assert!(put.upload.lock().unwrap().is_none(), "taken before its put");
            put.core.lock().unwrap().takes.push(ask.take);
            abi::encode(&noded::CoreOffer {
                node: vec![4; 32],
                executes: 7,
                commit: None,
                platforms: vec![noded::CorePlatform {
                    name: "linux-x86_64".into(),
                    node: NODE_BINARY,
                    halo: HALO_BINARY,
                }],
            })
        }
        // block 8 carried the uploaded frame, and only that one
        noded::route::TX => {
            let ask: noded::TxAsk = abi::decode(&body).unwrap();
            let upload = put.upload.lock().unwrap().clone().unwrap();
            let id = uploaded_frame(&upload).body.id();
            let carried = put.carried.filter(|_| ask.tx == noded::TxRef::Hash(id));
            let located = carried.map(|outcome| noded::Located {
                height: 8,
                position: 0,
                time: 0,
                tx: noded::Tx {
                    hash: id,
                    signer: Vec::new(),
                    anchor: TIP,
                    target: KEEPER.into(),
                    size: 0,
                    payload: None,
                    receipt: Some(noded::Receipt {
                        program: KEEPER.into(),
                        outcome,
                        events: Vec::new(),
                        nested: Vec::new(),
                    }),
                },
            });
            abi::encode(&located)
        }
        other => panic!("{other}"),
    };
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    stream.write_all(reply.as_bytes()).await.unwrap();
    stream.write_all(&answer).await.unwrap();
}

fn bytes(kind: &str, bytes: &[u8]) -> methods::NewBlob {
    methods::NewBlob {
        kind: kind.into(),
        body: methods::BlobBody::Bytes(bytes.to_vec()),
    }
}

fn picked(file: u64, offset: u64, len: u64) -> methods::NewBlob {
    methods::NewBlob {
        kind: "chunk".into(),
        body: methods::BlobBody::Picked { file, offset, len },
    }
}

/// `op.put` of `blobs` as its ask checks it.
fn asked(view: &View, blobs: Vec<methods::NewBlob>) -> Result<Vec<Blob>, wire::Error> {
    blobs_of(view, methods::PutBlobs { blobs })
}

/// The blobs of a put the ask takes.
fn put_of(view: &View, blobs: Vec<methods::NewBlob>) -> Vec<Blob> {
    match asked(view, blobs) {
        Ok(blobs) => blobs,
        Err(refusal) => panic!("{refusal:?}"),
    }
}

/// `op.put` puts two slices of a picked file and bytes of the view's own
/// as one bundle: a `Put` to the program bound to the blobs role naming
/// each framed blob's id, length and kind, and the framed blobs after it
/// on the upload, in order. It answers each one's sha256 only once the
/// network holds the bundle: a receipted bundle is not yet held.
#[tokio::test]
async fn a_put_answers_each_framed_blobs_sha256_once_the_bundle_is_held() {
    use commonware_cryptography::Signer as _;
    const MOST: u64 = 3 << 20;
    crate::backend::test_seat("test-network")
        .seat_key(std::sync::Arc::new(
            commonware_cryptography::ed25519::PrivateKey::from_seed(43),
        ))
        .await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tape.bin");
    let file: Vec<u8> = (0..MOST + 5).map(|at| at as u8).collect();
    std::fs::write(&path, &file).unwrap();
    let view = view();
    let handle = view.picker.pick(vec![path])[0].file;
    let blobs = vec![
        picked(handle, 0, MOST),
        picked(handle, MOST, 5),
        bytes("note", b"hi"),
    ];
    let blobs = put_of(&view, blobs);
    let fake = put_node(bundle_five());
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let (said, mut heard) = tokio::sync::watch::channel(0u64);
    let sent = {
        let told = told.clone();
        move |bytes| {
            told.lock().unwrap().push(bytes);
            said.send_replace(bytes);
        }
    };
    let mut answer = std::pin::pin!(put(fake.node.clone(), blobs, sent));
    tokio::select! {
        biased;
        answered = &mut answer => panic!("answered before the upload was done: {answered:?}"),
        _ = heard.wait_for(|bytes| *bytes == MOST + 7) => {}
    }
    assert!(fake.upload.lock().unwrap().is_some(), "the upload went in");
    tokio::select! {
        biased;
        answered = &mut answer => panic!("answered before the bundle was held: {answered:?}"),
        () = fake.receipted.notified() => {}
    }
    fake.hold.notify_one();
    let answer = answer.await;
    let framed = [
        blob::frame("chunk", &file[..MOST as usize]).unwrap(),
        blob::frame("chunk", &file[MOST as usize..]).unwrap(),
        blob::frame("note", b"hi").unwrap(),
    ];
    let entries: Vec<_> = framed
        .iter()
        .map(|framed| blob::contract::Entry::of(framed).unwrap())
        .collect();
    let ids: Vec<[u8; 32]> = entries
        .iter()
        .map(|entry| match entry.id {
            abi::BlobId::Sha256(digest) => digest,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        wire::decode::<methods::Putting>(&answer.unwrap()).unwrap(),
        methods::Putting::Held(ids)
    );
    assert_eq!(
        *told.lock().unwrap(),
        [MOST, MOST + 5, MOST + 7],
        "the bodies' bytes the upload took, as it took each"
    );
    let upload = fake.upload.lock().unwrap().take().unwrap();
    let len = u32::from_le_bytes(upload[..4].try_into().unwrap()) as usize;
    let frame = uploaded_frame(&upload);
    assert_eq!(frame.body.target, KEEPER, "to the program the role binds");
    assert_eq!(frame.body.anchor, TIP);
    assert_eq!(
        abi::decode::<blob::contract::Op>(&frame.body.payload).unwrap(),
        blob::contract::Op::Put { blobs: entries },
        "the op names ids, lengths and kinds, never bytes"
    );
    assert_eq!(
        upload[4 + len..4 + len + 8],
        0u64.to_le_bytes(),
        "one part, from the start"
    );
    assert_eq!(
        upload[4 + len + 8..],
        framed.concat(),
        "each blob framed, in order"
    );
}

/// A segment of a picked file goes up sealed, the same bytes at each read of it, from wherever an upload goes on.
#[tokio::test]
async fn a_put_seals_the_segments_of_a_picked_file() {
    use futures::TryStreamExt as _;
    use seal::segments;
    const KEY: [u8; 32] = [7; 32];
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("film.mov");
    let file: Vec<u8> = (0..segments::SEGMENT + 5).map(|at| at as u8).collect();
    std::fs::write(&path, &file).unwrap();
    let view = view();
    let handle = view.picker.pick(vec![path])[0].file;
    let segment = |file, index| methods::NewBlob {
        kind: "chunk".into(),
        body: methods::BlobBody::Sealed {
            file,
            index,
            key: KEY,
        },
    };
    for (file, index) in [(handle, 2), (handle, u64::MAX), (handle + 1, 0)] {
        let refused = asked(&view, vec![segment(file, index)]).err().unwrap();
        assert_eq!(refused.code, refusal::MALFORMED_REQUEST);
    }
    let blobs = put_of(&view, vec![segment(handle, 0), segment(handle, 1)]);
    let mut opened = Vec::new();
    for (index, put) in (0..).zip(&blobs) {
        let framed: Vec<u8> = put.framed_from(0).try_concat().await.unwrap();
        let (header, body) = blob::parse(&framed).unwrap();
        assert_eq!((&*header.kind, header.len), ("chunk", put.len()));
        opened.extend(segments::open(&KEY, index, index == 1, body).unwrap());
        for skipped in [1, framed.len() - 3, framed.len()] {
            let left: Vec<u8> = put.framed_from(skipped as u64).try_concat().await.unwrap();
            assert!(left == framed[skipped..]);
        }
    }
    assert!(opened == file);
}

fn offered(kind: &str, blob: &str, len: u64) -> methods::NewBlob {
    methods::NewBlob {
        kind: kind.to_owned(),
        body: methods::BlobBody::Offered {
            blob: blob.to_owned(),
            len,
        },
    }
}

async fn put_offered_to(fake: &PutNode, blobs: Vec<methods::NewBlob>, seed: u64) -> Answer {
    use commonware_cryptography::Signer as _;
    crate::backend::test_seat("test-network")
        .seat_key(std::sync::Arc::new(
            commonware_cryptography::ed25519::PrivateKey::from_seed(seed),
        ))
        .await;
    let put = methods::PutBlobs { blobs };
    let offered = catalog::offered_in(&put)?.expect("the node offers each");
    fake.hold.notify_one();
    catalog::put_offered(fake.node.clone(), offered).await
}

async fn core_put_to(fake: &PutNode, blob: &str, seed: u64) -> Answer {
    put_offered_to(fake, vec![offered("core", blob, 0)], seed).await
}

#[tokio::test]
async fn what_the_node_offers_is_put_by_its_names_and_answered_with_its_digests() {
    let fake = put_node(bundle_five());
    let code = format!("sha256:{}", "05".repeat(32));
    let answer = put_offered_to(&fake, vec![offered("program", &code, 70)], 50).await;
    let answer = wire::decode::<methods::Putting>(&answer.unwrap()).unwrap();
    assert_eq!(answer, methods::Putting::Held(vec![[5; 32]]));
    let upload = fake.upload.lock().unwrap().take().unwrap();
    assert_eq!(
        abi::decode::<blob::contract::Op>(&uploaded_frame(&upload).body.payload).unwrap(),
        blob::contract::Op::Put {
            blobs: vec![blob::contract::Entry {
                id: abi::BlobId::Sha256([5; 32]),
                kind: "program".into(),
                len: 70,
            }],
        }
    );
}

#[test]
fn a_put_of_what_the_view_holds_and_what_the_node_offers_together_is_refused() {
    let code = format!("sha256:{}", "05".repeat(32));
    let mixed = methods::PutBlobs {
        blobs: vec![offered("program", &code, 70), bytes("note", b"hi")],
    };
    let refusal = catalog::offered_in(&mixed).unwrap_err();
    assert_eq!(refusal.code, refusal::MALFORMED_REQUEST);
    let own = methods::PutBlobs {
        blobs: vec![bytes("note", b"hi")],
    };
    assert_eq!(catalog::offered_in(&own).unwrap(), None);
}

/// The node takes the named binary to its disk first, and the put after it
/// names the binary as the blob of kind `core` the network keeps it as.
#[tokio::test]
async fn a_core_binary_is_taken_by_the_node_before_it_is_put() {
    let fake = put_node(bundle_five());
    let halo = format!("sha256:{}", "02".repeat(32));
    core_put_to(&fake, &halo, 47).await.unwrap();
    assert_eq!(fake.core.lock().unwrap().takes, [vec![HALO_BINARY.blob]]);
    let upload = fake.upload.lock().unwrap().take().unwrap();
    let frame = uploaded_frame(&upload);
    assert_eq!(frame.body.target, KEEPER, "to the program the role binds");
    assert_eq!(
        abi::decode::<blob::contract::Op>(&frame.body.payload).unwrap(),
        blob::contract::Op::Put {
            blobs: vec![blob::contract::Entry {
                id: HALO_BINARY.blob,
                kind: "core".into(),
                len: "core 6\0".len() as u64 + HALO_BINARY.len,
            }],
        }
    );
}

/// A press that goes on after one that stopped, or after another
/// validator's, fetches nothing the network holds.
#[tokio::test]
async fn a_core_binary_the_network_holds_is_neither_taken_nor_put() {
    let fake = put_node(bundle_five());
    fake.core.lock().unwrap().held = true;
    let halo = format!("sha256:{}", "02".repeat(32));
    core_put_to(&fake, &halo, 48).await.unwrap();
    assert!(fake.core.lock().unwrap().takes.is_empty());
    assert!(fake.upload.lock().unwrap().is_none());
}

/// The channel moved between the check and the press: what it no longer
/// has is refused, and nothing is put.
#[tokio::test]
async fn a_core_binary_the_channel_no_longer_has_is_refused() {
    let fake = put_node(bundle_five());
    let gone = format!("sha256:{}", "03".repeat(32));
    let refusal = core_put_to(&fake, &gone, 49).await.unwrap_err();
    assert_eq!(refusal.code, abi::reason::NOT_FOUND);
    assert!(fake.upload.lock().unwrap().is_none());
}

struct Parted {
    kept: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
    starts: std::sync::Arc<std::sync::Mutex<Vec<u64>>>,
}

fn parted_node(total: u64, first_part_keeps: usize) -> (Node, Parted) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let node = Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    let parted = Parted {
        kept: Default::default(),
        starts: Default::default(),
    };
    let (kept, starts) = (parted.kept.clone(), parted.starts.clone());
    handle().spawn(async move {
        use tokio::io::AsyncWriteExt as _;
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let mut first_part_cut = false;
        while let Ok((stream, _)) = listener.accept().await {
            let mut stream = tokio::io::BufReader::new(stream);
            let (line, body) = read_http(&mut stream).await;
            let route = format!("POST {} ", noded::route::BLOB_PUT_PART);
            assert!(line.starts_with(&route), "{line}");
            let frame_len = u32::from_le_bytes(body[..4].try_into().unwrap()) as usize;
            let at = 4 + frame_len;
            let from = u64::from_le_bytes(body[at..at + 8].try_into().unwrap());
            let carried = &body[at + 8..];
            starts.lock().unwrap().push(from);
            if !first_part_cut {
                first_part_cut = true;
                kept.lock()
                    .unwrap()
                    .extend_from_slice(&carried[..first_part_keeps]);
                continue;
            }
            let held = kept.lock().unwrap().len() as u64;
            let carried_by_a_block = held == total;
            let starts_where_held = from == held;
            if starts_where_held {
                kept.lock().unwrap().extend_from_slice(carried);
            }
            let now = kept.lock().unwrap().len() as u64;
            let (status, answer) = match (carried_by_a_block, now == total) {
                (true, _) => (
                    "400 Bad Request",
                    abi::encode(&abi::Refusal::new(
                        abi::reason::DUPLICATE,
                        "a block already carried this frame",
                    )),
                ),
                (false, true) => (
                    "200 OK",
                    abi::encode(&noded::PartPut::Submitted(noded::Submitted::Pooled)),
                ),
                (false, false) => ("200 OK", abi::encode(&noded::PartPut::Held(now))),
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                answer.len()
            );
            stream.write_all(reply.as_bytes()).await.unwrap();
            stream.write_all(&answer).await.unwrap();
        }
    });
    (node, parted)
}

#[tokio::test]
async fn an_upload_cut_short_goes_on_from_what_the_node_holds() {
    let body = b"tape and more tape".to_vec();
    let blobs = put_of(&view(), vec![bytes("chunk", &body)]);
    let framed = blob::frame("chunk", &body).unwrap();
    let header = framed.len() - body.len();
    let (node, parted) = parted_node(framed.len() as u64, header + 3);
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sent: SentBytes = {
        let told = told.clone();
        std::sync::Arc::new(move |bytes| told.lock().unwrap().push(bytes))
    };
    let framed_lens = [framed.len() as u64];
    upload(&node, &[7; 30], &blobs, &framed_lens, &sent)
        .await
        .unwrap();
    assert_eq!(
        *parted.kept.lock().unwrap(),
        framed,
        "every framed byte, once, in order"
    );
    let after_the_cut = (header + 3) as u64;
    assert_eq!(
        *parted.starts.lock().unwrap(),
        [0, 0, after_the_cut],
        "the put, the ask where the node stands, then the rest from there"
    );
    assert_eq!(
        *told.lock().unwrap(),
        [3],
        "the body bytes the node held after the cut"
    );
}

#[tokio::test]
async fn an_upload_cut_with_nothing_held_answers_the_cut() {
    let body = b"tape".to_vec();
    let blobs = put_of(&view(), vec![bytes("chunk", &body)]);
    let framed = blob::frame("chunk", &body).unwrap();
    let (node, parted) = parted_node(framed.len() as u64, 0);
    let sent: SentBytes = std::sync::Arc::new(|_| {});
    let framed_lens = [framed.len() as u64];
    let refusal = upload(&node, &[7; 30], &blobs, &framed_lens, &sent)
        .await
        .unwrap_err();
    assert!(
        refusal
            .message
            .starts_with("This workspace's answer did not come back"),
        "{}",
        refusal.message
    );
    assert_eq!(*parted.starts.lock().unwrap(), [0, 0]);
}

#[tokio::test]
async fn an_upload_a_block_carried_before_its_answer_came_back_is_done() {
    let body = b"tape".to_vec();
    let blobs = put_of(&view(), vec![bytes("chunk", &body)]);
    let framed = blob::frame("chunk", &body).unwrap();
    let (node, parted) = parted_node(framed.len() as u64, framed.len());
    let sent: SentBytes = std::sync::Arc::new(|_| {});
    let framed_lens = [framed.len() as u64];
    upload(&node, &[7; 30], &blobs, &framed_lens, &sent)
        .await
        .unwrap();
    assert_eq!(
        *parted.starts.lock().unwrap(),
        [0, 0],
        "the whole put, then the ask the node refuses as carried"
    );
}

async fn put_meeting(carried: Option<abi::Outcome>, seed: u64) -> Answer {
    use commonware_cryptography::Signer as _;
    crate::backend::test_seat("test-network")
        .seat_key(std::sync::Arc::new(
            commonware_cryptography::ed25519::PrivateKey::from_seed(seed),
        ))
        .await;
    let blobs = put_of(&view(), vec![bytes("chunk", b"tape")]);
    let fake = put_node(carried);
    put(fake.node.clone(), blobs, |_| {}).await
}

/// The block that carries the put rejects it: the program's refusal is
/// the answer, as it said it.
#[tokio::test]
async fn a_put_the_program_rejects_answers_its_refusal() {
    let rejected = abi::Refusal::new(abi::reason::UNAUTHORIZED, "no account puts here");
    let refusal = put_meeting(Some(abi::Outcome::Rejected(rejected)), 45)
        .await
        .unwrap_err();
    assert_eq!(
        (refusal.code.as_str(), refusal.message.as_str()),
        (abi::reason::UNAUTHORIZED, "no account puts here")
    );
}

#[tokio::test]
async fn a_blob_put_from_here_is_read_with_no_node_once_the_network_holds_it() {
    use crate::backend::blobs::already_kept;
    use commonware_cryptography::Signer as _;
    let body = b"a photograph taken here";
    let framed = blob::frame("chunk", body).unwrap();
    let id = blob::contract::Entry::of(&framed).unwrap().id;
    let unkept = async || matches!(already_kept(&id).await, Err(Fetch::NotHeld));
    crate::backend::test_seat("test-network")
        .seat_key(std::sync::Arc::new(
            commonware_cryptography::ed25519::PrivateKey::from_seed(49),
        ))
        .await;

    let rejected = abi::Refusal::new(abi::reason::UNAUTHORIZED, "no account puts here");
    let refusing = put_node(Some(abi::Outcome::Rejected(rejected)));
    let blobs = put_of(&view(), vec![bytes("chunk", body)]);
    put(refusing.node.clone(), blobs, |_| {}).await.unwrap_err();
    assert!(unkept().await, "a put the network refused leaves nothing");

    let fake = put_node(bundle_five());
    let blobs = put_of(&view(), vec![bytes("chunk", body)]);
    let mut answer = std::pin::pin!(put(fake.node.clone(), blobs, |_| {}));
    tokio::select! {
        biased;
        answered = &mut answer => panic!("answered before the bundle was held: {answered:?}"),
        () = fake.receipted.notified() => {}
    }
    assert!(unkept().await, "the network does not hold it yet");
    fake.hold.notify_one();
    answer.await.unwrap();
    assert_eq!(&already_kept(&id).await.unwrap()[..], body);
}

/// No block carries the put by its frame's `until`: refused `anchor`,
/// saying so, not waited on forever.
#[tokio::test]
async fn a_put_no_block_carries_by_its_until_is_refused_anchor() {
    let refusal = put_meeting(None, 46).await.unwrap_err();
    assert_eq!(refusal.code, abi::reason::ANCHOR);
    let until = TIP.height + noded::ANCHOR_WINDOW;
    assert_eq!(
        refusal.message,
        format!("no block carried the put by block {until}, the last its frame may land at")
    );
}

#[tokio::test]
async fn a_block_heard_while_the_upload_went_is_read_by_the_wait_for_its_landing() {
    use commonware_cryptography::Signer as _;
    crate::backend::test_seat("test-network")
        .seat_key(std::sync::Arc::new(
            commonware_cryptography::ed25519::PrivateKey::from_seed(48),
        ))
        .await;
    let fake = put_node(bundle_five());
    let frame = (fake.node.seat().unwrap())
        .seated_frame(&fake.node.client, KEEPER, Vec::new())
        .await
        .unwrap();
    let encoded = abi::encode(&frame);
    let mut upload = (encoded.len() as u32).to_le_bytes().to_vec();
    upload.extend(encoded);
    *fake.upload.lock().unwrap() = Some(upload);
    let (id, until) = (frame.body.id(), frame.body.until());
    let (tell, mut blocks) = futures::channel::mpsc::unbounded();
    tell.unbounded_send(Ok(head_at(8))).unwrap();
    let mut heard = None;
    {
        let mut lapse = std::pin::pin!(lapsed(&fake.node, &mut blocks, id, until, &mut heard));
        assert!(futures::poll!(&mut lapse).is_pending());
    }
    assert_eq!(heard, Some(8), "the block went by while the upload went");
    drop(tell);
    match landed(&fake.node, &mut blocks, id, until, heard).await {
        Ok(bundle) => assert_eq!(bundle, 5),
        Err(refusal) => panic!("the block that carried the put was lost: {refusal:?}"),
    }
}

#[tokio::test]
async fn a_put_whose_upload_is_unanswered_past_its_frames_until_is_refused_and_cut() {
    use commonware_cryptography::Signer as _;
    crate::backend::test_seat("test-network")
        .seat_key(std::sync::Arc::new(
            commonware_cryptography::ed25519::PrivateKey::from_seed(47),
        ))
        .await;
    let blobs = put_of(&view(), vec![bytes("chunk", b"tape")]);
    let (node, mut cut) = unanswered_put_node();
    let refusal = put(node, blobs, |_| {}).await.unwrap_err();
    let until = TIP.height + noded::ANCHOR_WINDOW;
    assert_eq!(refusal.code, abi::reason::ANCHOR);
    assert_eq!(
        refusal.message,
        format!(
            "the upload was still going past block {until}, the last its frame may land at: attach it again"
        )
    );
    cut.wait_for(|cut| *cut).await.unwrap();
}

fn unanswered_put_node() -> (Node, tokio::sync::watch::Receiver<bool>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let node = Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    let (began, beginning) = tokio::sync::watch::channel(false);
    let (cut, cutting) = tokio::sync::watch::channel(false);
    let (began, cut) = (std::sync::Arc::new(began), std::sync::Arc::new(cut));
    handle().spawn(async move {
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        while let Ok((stream, _)) = listener.accept().await {
            let (began, beginning, cut) = (began.clone(), beginning.clone(), cut.clone());
            tokio::spawn(serve_unanswered_put(stream, began, beginning, cut));
        }
    });
    (node, cutting)
}

async fn serve_unanswered_put(
    mut stream: tokio::net::TcpStream,
    began: std::sync::Arc<tokio::sync::watch::Sender<bool>>,
    mut beginning: tokio::sync::watch::Receiver<bool>,
    cut: std::sync::Arc<tokio::sync::watch::Sender<bool>>,
) {
    use futures::{SinkExt as _, StreamExt as _};
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let mut head = [0; 64];
    let read = stream.peek(&mut head).await.unwrap();
    let line = String::from_utf8_lossy(&head[..read]).into_owned();
    if looks_for_a_session(&line) {
        return answer(&mut stream, "404 Not Found", b"").await;
    }
    if let Some(told) = told_on(&line) {
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        if matches!(told, Told::Heads) {
            beginning.wait_for(|began| *began).await.unwrap();
            let until = TIP.height + noded::ANCHOR_WINDOW;
            for height in [until, until + 1] {
                let head = abi::encode(&head_at(height));
                let head = tokio_tungstenite::tungstenite::Message::Binary(head);
                socket.send(head).await.unwrap();
            }
        }
        while socket.next().await.is_some() {}
        return;
    }
    let mut stream = tokio::io::BufReader::new(stream);
    let (request, _) = read_http(&mut stream).await;
    let answer = match request.split(' ').nth(1).unwrap() {
        noded::route::STATUS => {
            let mut status = status_at(TIP);
            status.roles = status
                .roles
                .iter()
                .map(|(role, program)| (role.to_owned(), program.clone()))
                .chain([(abi::role::BLOBS.to_owned(), KEEPER.into())])
                .collect();
            abi::encode(&status)
        }
        noded::route::TX => abi::encode(&None::<noded::Located>),
        noded::route::BLOB_PUT_PART => {
            began.send_replace(true);
            let mut rest = [0; 4096];
            while matches!(stream.read(&mut rest).await, Ok(read) if read > 0) {}
            cut.send_replace(true);
            return;
        }
        other => panic!("{other}"),
    };
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    stream.write_all(reply.as_bytes()).await.unwrap();
    stream.write_all(&answer).await.unwrap();
}

/// What `op.put` refuses at the ask, before anything is read or signed;
/// a blob of any size is taken.
#[test]
fn a_put_of_no_blob_or_a_slice_of_no_pick_is_malformed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    std::fs::write(&path, b"abc").unwrap();
    let view = view();
    assert_eq!(view.picker.pick(vec![path])[0].file, 1);
    let cases = [
        (Vec::new(), "names no blob"),
        (vec![picked(1, 0, 4)], "past"),
        (vec![picked(1, 2, 2)], "past"),
        (vec![picked(1, u64::MAX, 2)], "past"),
        (vec![picked(2, 0, 1)], "not one the view holds"),
        (vec![bytes("two words", b"x")], "one word"),
        (vec![bytes("", b"x")], "one word"),
    ];
    for (blobs, why) in cases {
        let Err(refusal) = asked(&view, blobs) else {
            panic!("taken: {why}")
        };
        assert_eq!(refusal.code, refusal::MALFORMED_REQUEST);
        assert!(refusal.message.contains(why), "{}", refusal.message);
    }
    put_of(
        &view,
        vec![bytes("chunk", &vec![0; 3 << 20]), picked(1, 0, 3)],
    );
}

/// A picked file whose size changed since the pick is refused
/// `host_fault` by the hash pass, before the node is asked anything.
#[tokio::test]
async fn a_put_of_a_file_whose_size_changed_since_the_pick_is_a_host_fault() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("log.txt");
    std::fs::write(&path, b"one").unwrap();
    let view = view();
    view.picker.pick(vec![path.clone()]);
    let blobs = put_of(&view, vec![picked(1, 0, 3)]);
    std::fs::write(&path, b"one two").unwrap();
    let nowhere = Node {
        client: RpcClient::new("http://127.0.0.1:1"),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    let refusal = put(nowhere, blobs, |_| {}).await.unwrap_err();
    assert_eq!(refusal.code, refusal::HOST_FAULT);
    assert_eq!(refusal.message, "log.txt changed since it was picked");
}

/// A put waiting for its bundle to be held is a node task: cancelled
/// (as a view going away cancels its tasks), it gives its slot back and
/// answers nothing.
#[test]
fn a_put_waiting_for_its_bundle_goes_with_the_view() {
    use commonware_cryptography::Signer as _;
    futures::executor::block_on(crate::backend::test_seat("test-network").seat_key(
        std::sync::Arc::new(commonware_cryptography::ed25519::PrivateKey::from_seed(44)),
    ));
    let fake = put_node(bundle_five());
    let mut view = view();
    let blobs = put_of(&view, vec![bytes("chunk", b"tape")]);
    let replies = view.replies.clone();
    let mut changed = view.replies.changes();
    let node = fake.node.clone();
    start(&mut view, 1, None, Claim::default(), async move {
        let answer = put(node, blobs, |_| {}).await;
        replies.item(1, answer, true);
    });
    for _ in 0..200 {
        if fake.upload.lock().unwrap().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(fake.upload.lock().unwrap().is_some(), "the upload went in");
    assert!(view.replies.answer_owed());
    changed.borrow_and_update();
    view.tasks.clear();
    futures::executor::block_on(async {
        while view.replies.answer_owed() {
            changed.changed().await.unwrap();
        }
    });
    let mut answered = Vec::new();
    assert_eq!(view.replies.drain_into(&mut answered), 0, "no answer came");
}

/// `count`'s value once it reached `want`, woken by each change of it.
fn counted(count: &tokio::sync::watch::Sender<usize>, want: usize) -> usize {
    let mut seen = count.subscribe();
    handle().block_on(async move {
        let reached = seen
            .wait_for(|count| *count >= want)
            .await
            .map(|count| *count);
        reached.expect("the fake node keeps the count")
    })
}

/// One `program.changes` item: the block at `height`, as the watched node
/// writes it, or `None`.
fn change_item(height: Option<u64>) -> wire::Event {
    let change = height.map(|height| methods::Change {
        height,
        keys: vec![format!("row/{height}").into_bytes()],
    });
    wire::Event::Response {
        id: 1,
        result: Ok(wire::encode(&change)),
        done: false,
    }
}

/// A view whose pane was never shown.
fn unseen() -> View {
    let view = view();
    view.was_shown.send_replace(false);
    view
}

#[test]
fn a_phones_view_opens_its_feed_once_it_shows_and_keeps_it_until_its_app_is_behind_another() {
    let watched = counted_changes_node(&[5], None);
    let (front, in_front) = tokio::sync::watch::channel(true);
    let mut view = unseen();
    view.in_front = in_front;
    follow_changes(&mut view, 1, watched.node.clone(), "chat".into());
    assert_eq!(drained(&view, 0), []);
    view.begins_to_follow();
    let from_the_start = [change_item(None), change_item(Some(5))];
    assert_eq!(drained(&view, 2), from_the_start, "shown first");
    assert_eq!(counted(&watched.opened, 1), 1);
    view.set_visible(true);
    view.set_visible(false);
    front.send_replace(false);
    assert_eq!(counted(&watched.closed, 1), 1, "behind another app");
    front.send_replace(true);
    assert_eq!(drained(&view, 2), from_the_start, "in front, covered");
    assert_eq!(counted(&watched.opened, 2), 2);
}

/// Behind another app (a phone's lifecycle, `set_in_front`) no view holds
/// a socket, its notifier neither, though a notifier follows with no
/// screen: the socket closes, and in front again it opens and the follower
/// re-reads first. Before, a phone in the background kept every socket,
/// and the node queued each block's writes for it until it woke.
#[test]
fn an_app_behind_another_holds_no_socket() {
    let watched = counted_changes_node(&[5], None);
    let (front, in_front) = tokio::sync::watch::channel(true);
    let mut notifier = unseen();
    notifier.entries = crate::contract::Entries::Notifier;
    notifier.in_front = in_front;
    follow_changes(&mut notifier, 1, watched.node.clone(), "chat".into());
    assert_eq!(
        drained(&notifier, 1),
        [change_item(Some(5))],
        "a notifier follows with no screen"
    );
    front.send_replace(false);
    assert_eq!(counted(&watched.closed, 1), 1, "behind, the socket closes");
    front.send_replace(true);
    assert_eq!(
        drained(&notifier, 2),
        [change_item(None), change_item(Some(5))],
        "in front again: re-read, then the blocks"
    );
    assert_eq!(counted(&watched.opened, 2), 2);
}

#[test]
fn heads_begin_once_a_view_shows_and_go_on_while_it_is_covered() {
    let fake = heads_node(5);
    let mut view = unseen();
    follow_heads(&mut view, 1, fake.node.clone());
    assert_eq!(fake.sockets.try_recv().ok(), None, "a socket for no one");
    view.begins_to_follow();
    assert_eq!(fake.sockets.recv().unwrap(), Socket::Opened);
    assert_eq!(heard(&view, 1), [head_item(5)]);
    view.set_visible(true);
    view.set_visible(false);
    fake.tip.send_replace(8);
    assert_eq!(heard(&view, 1), [head_item(8)], "covered");
    assert_eq!(fake.sockets.try_recv().ok(), None, "the same socket");
}

#[derive(Debug, PartialEq)]
enum Socket {
    Opened,
    Closed,
}

struct HeadsNode {
    node: Node,
    sockets: std::sync::mpsc::Receiver<Socket>,
    tip: tokio::sync::watch::Sender<u64>,
}

fn head_at(height: u64) -> noded::Head {
    noded::Head {
        height,
        id: [height as u8; 32],
        time: height * 1_000,
    }
}

fn head_item(height: u64) -> wire::Event {
    head_item_of(1, height)
}

fn head_item_of(id: u64, height: u64) -> wire::Event {
    let head = head_at(height);
    let head = methods::Head {
        height: head.height,
        time: head.time,
        id: head.id,
    };
    wire::Event::Response {
        id,
        result: Ok(wire::encode(&head)),
        done: false,
    }
}

fn heads_node(tip: u64) -> HeadsNode {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let node = Node {
        client: RpcClient::new(format!("http://{}", listener.local_addr().unwrap())),
        network: "test-network".into(),
        seat: Some(crate::backend::test_seat("test-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    let (told, sockets) = std::sync::mpsc::channel();
    let (tip, heads) = tokio::sync::watch::channel(tip);
    handle().spawn(async move {
        use futures::{SinkExt as _, StreamExt as _};
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        while let Ok((mut stream, _)) = listener.accept().await {
            let (told, mut heads) = (told.clone(), heads.clone());
            tokio::spawn(async move {
                let line = request_line(&stream).await;
                if looks_for_a_session(&line) {
                    return answer(&mut stream, "404 Not Found", b"").await;
                }
                let Ok(socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let _ = told.send(Socket::Opened);
                let (mut sink, mut heard) = socket.split();
                loop {
                    let head = abi::encode(&head_at(*heads.borrow_and_update()));
                    let sent = tokio_tungstenite::tungstenite::Message::Binary(head);
                    if sink.send(sent).await.is_err() {
                        break;
                    }
                    let closed = tokio::select! {
                        moved = heads.changed() => moved.is_err(),
                        () = async { while let Some(Ok(_)) = heard.next().await {} } => true,
                    };
                    if closed {
                        break;
                    }
                }
                let _ = told.send(Socket::Closed);
            });
        }
    });
    HeadsNode { node, sockets, tip }
}

fn heard(view: &View, count: usize) -> Vec<wire::Event> {
    let mut changed = view.replies.changes();
    let mut items = Vec::new();
    futures::executor::block_on(async {
        loop {
            view.replies.drain_into(&mut items);
            if items.len() >= count {
                break;
            }
            changed.changed().await.unwrap();
        }
    });
    items
}

#[test]
fn followers_of_the_heads_share_one_socket_and_a_late_one_starts_at_the_newest() {
    let fake = heads_node(5);
    let mut first = view();
    follow_heads(&mut first, 1, fake.node.clone());
    assert_eq!(heard(&first, 1), [head_item(5)]);
    let mut second = view();
    follow_heads(&mut second, 1, fake.node.clone());
    assert_eq!(heard(&second, 1), [head_item(5)]);
    fake.tip.send_replace(6);
    assert_eq!(heard(&first, 1), [head_item(6)]);
    assert_eq!(heard(&second, 1), [head_item(6)]);
    assert_eq!(
        fake.sockets.try_iter().collect::<Vec<_>>(),
        [Socket::Opened]
    );
}

#[test]
fn a_heads_slot_holds_the_newest_head() {
    let head = |height| -> Answer {
        Ok(wire::encode(&methods::Head {
            height,
            time: 0,
            id: [0; 32],
        }))
    };
    let slot = Slot::merging(newest);
    slot.offer(head(5));
    slot.offer(head(6));
    assert_eq!(handle().block_on(slot.take()), head(6));
    let refused = || Err(wire::Error::new(refusal::NODE_FAILED, "refused"));
    assert_eq!(newest(Some(refused()), head(7)), refused());
    assert_eq!(newest(Some(head(7)), refused()), refused());
}

/// A follower's slot holds one item: two blocks that come before its view
/// takes either leave exactly one re-read (`None`) and nothing else; a view
/// that keeps up takes each block; a refusal stands whatever else came.
#[test]
fn two_blocks_before_a_take_are_one_reread() {
    let block = |height| -> Answer {
        let change = methods::Change {
            height,
            keys: Vec::new(),
        };
        Ok(wire::encode(&Some(change)))
    };
    let slot = Slot::merging(coalesced);
    slot.offer(block(5));
    slot.offer(block(6));
    assert_eq!(handle().block_on(slot.take()), Ok(reread()));
    let left = slot.pending.lock().unwrap().take();
    assert_eq!(left, None, "nothing else queued");
    slot.offer(block(7));
    assert_eq!(
        handle().block_on(slot.take()),
        block(7),
        "a view that keeps up"
    );
    let refused = || Err(wire::Error::new(refusal::NODE_FAILED, "refused"));
    assert_eq!(coalesced(Some(block(8)), refused()), refused());
    assert_eq!(coalesced(Some(refused()), block(9)), refused());
}

/// A request (`Connection::on`) is asked of its own network's node while
/// that network holds the connection it was made on, and refused
/// `stale_connection` once the network moved on (a reconnect or a let go
/// moves `rev`) or is gone.
#[test]
fn a_request_is_stale_once_its_network_moved_on() {
    let mut view = view();
    let network = super::super::super::roster::Network::new();
    let mut connection = network.connection.lock().unwrap().clone();
    connection.client = Some(RpcClient::new("http://127.0.0.1:1"));
    connection.network = "net".into();
    view.connection = connection;
    assert!(
        connected(&mut view, 1).is_some(),
        "asked of its network's node"
    );
    network.connection.lock().unwrap().rev += 1;
    assert!(connected(&mut view, 2).is_none());
    assert_eq!(refused(&mut view, 2).0, refusal::STALE_CONNECTION);

    view.connection.rev = network.connection.lock().unwrap().rev;
    view.connection.on = crate::runtime::roster::On::none();
    assert!(connected(&mut view, 3).is_none());
    assert_eq!(refused(&mut view, 3).0, refusal::STALE_CONNECTION);
}

/// A `program.query` goes out signed by the key seated for its network, else by the device's
/// reader.
#[test]
fn a_query_is_signed_by_its_networks_seated_key_else_the_devices_reader() {
    use commonware_cryptography::Signer as _;
    let seated = commonware_cryptography::ed25519::PrivateKey::from_seed(61);
    let seated_key = noded_client::Signer::public_key(&seated).to_vec();
    handle()
        .block_on(crate::backend::test_seat("other-network").seat_key(std::sync::Arc::new(seated)));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let (heard, signed) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let (_, body) = read_request(&mut stream);
            let query: noded::Query = abi::decode(&body).unwrap();
            let noded::Ask::Signed(frame) = query.ask else {
                panic!("an unsigned query");
            };
            let frame: noded::Frame = abi::decode(&frame).unwrap();
            assert_eq!(frame.body.anchor, TIP);
            let _ = heard.send(frame.body.signer);
            respond(&mut stream, "200 OK", &abi::encode(&Vec::<u8>::new()));
        }
    });
    let ask = wire::encode(&methods::Call {
        target: "chat".into(),
        body: Vec::new(),
    });
    let node = Node {
        client: RpcClient::new(format!("http://{address}")),
        network: "other-network".into(),
        seat: Some(crate::backend::test_seat("other-network")),
        on: crate::runtime::roster::On::none(),
        unsealing: Default::default(),
    };
    node.client.heard(TIP);
    node.client.heard_capabilities(Default::default());
    handle().block_on(query(node.clone(), ask.clone())).unwrap();
    assert_eq!(signed.recv().unwrap(), seated_key, "its network's own");
    let unseated = Node { seat: None, ..node };
    handle().block_on(query(unseated, ask)).unwrap();
    let reader = crate::contract::os().reader();
    let reader = noded_client::Signer::public_key(&*reader).to_vec();
    assert_eq!(signed.recv().unwrap(), reader);
    assert_ne!(reader, seated_key);
    crate::backend::test_seats().lock_signer();
}

/// A changes socket whose task dies (here a panic: no services for its reader) ends its
/// followers with why on its way out, so none of them waits on a feed nothing feeds.
#[test]
fn a_changes_socket_whose_task_dies_ends_its_followers_with_why() {
    let flaky = flaky_changes_node();
    let readers: noded_client::Readers =
        std::sync::Arc::new(|_: &str| -> std::sync::Arc<dyn noded_client::Signer> {
            panic!("the shell installed no services")
        });
    let client = flaky.node.client.clone().reading_as(readers);
    let slot = std::sync::Arc::new(Slot::merging(standing::delivered));
    let fanout = Fanout::to(vec![std::sync::Arc::downgrade(&slot)]);
    let followers = std::sync::Arc::new(std::sync::Mutex::new(fanout));
    let socket = standing::socket(
        client,
        "programs".into(),
        Hears::Every,
        followers,
        Default::default(),
    );
    let died = handle().block_on(handle().spawn(socket));
    assert!(
        died.is_err_and(|died| died.is_panic()),
        "the socket's task died"
    );
    let told = slot.pending.lock().unwrap().take();
    assert!(
        matches!(told.and_then(|delivery| delivery.change), Some(Err(_))),
        "its followers heard no end"
    );
}

/// A feed its last holder dropped (a view gone away) stops its socket without ending its
/// followers: that is no failure, and a watch's standings outlive it for the view's return.
#[test]
fn a_feed_its_holders_dropped_stops_its_socket_without_ending_it() {
    let slot = std::sync::Arc::new(Slot::merging(newest));
    let fanout = Fanout::to(vec![std::sync::Arc::downgrade(&slot)]);
    let is_lost = fanout.is_lost.subscribe();
    let followers: Followers<Answer> = std::sync::Arc::new(std::sync::Mutex::new(fanout));
    let (gone, stopped) = tokio::sync::oneshot::channel::<()>();
    let (began, begun) = tokio::sync::oneshot::channel::<()>();
    let fed = followers.clone();
    let socket = rt::task::spawn(async move {
        let _gone = gone;
        let _dying = Dying::new(&fed, |refusal: wire::Error| end(&fed, Err(refusal)));
        let _ = began.send(());
        std::future::pending::<()>().await
    });
    handle().block_on(begun).expect("the socket's task ran");
    drop(Feed {
        followers,
        socket,
        is_lost,
    });
    let _ = handle().block_on(stopped);
    assert!(
        slot.pending.lock().unwrap().is_none(),
        "a dropped feed ended its followers"
    );
}

#[test]
fn a_programs_writes_are_heard_and_end_when_the_node_refuses() {
    let paced = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    let watched = counted_changes_node(&[5, 6], Some(paced.clone()));
    let mut heard = writes(&watched.node.client, "programs");
    for _ in [5, 6] {
        paced.add_permits(1);
        assert_eq!(handle().block_on(heard.next()), Some(()));
    }
    let flaky = flaky_changes_node();
    *flaky.instead.lock().unwrap() = Some(refused_as_a_node_does());
    let mut refused = writes(&flaky.node.client, "programs");
    assert_eq!(handle().block_on(refused.next()), None);
}

/// A node that holds the first follow it is asked until it hears a word, then refuses it, and tells every later one of a
/// block at once: its client, that the first came in, and the word.
fn node_that_refuses_the_first_follow_on_a_word() -> (
    RpcClient,
    tokio::sync::oneshot::Receiver<()>,
    tokio::sync::oneshot::Sender<()>,
) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let client = RpcClient::new(format!("http://{}", listener.local_addr().unwrap()));
    let (came, first_came) = tokio::sync::oneshot::channel();
    let (refuse, word) = tokio::sync::oneshot::channel();
    handle().spawn(async move {
        use futures::{SinkExt as _, StreamExt as _};
        let listener = tokio::net::TcpListener::from_std(listener).unwrap();
        let first = std::sync::Arc::new(Mutex::new(Some((came, word))));
        while let Ok((mut stream, _)) = listener.accept().await {
            let first = first.clone();
            tokio::spawn(async move {
                let line = request_line(&stream).await;
                if line.contains(noded::route::STATUS) {
                    return answer(&mut stream, "200 OK", &abi::encode(&status_at(TIP))).await;
                }
                if !line.contains(noded::route::WATCH) {
                    return answer(&mut stream, "404 Not Found", b"").await;
                }
                let is_first = lock(&first).take();
                if let Some((came, word)) = is_first {
                    came.send(()).unwrap();
                    word.await.unwrap();
                    let (status, why) = refused_as_a_node_does();
                    return answer(&mut stream, status, &why).await;
                }
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                let block = abi::encode(&pushed_block(7, &[b"row"], Vec::new()));
                let told = tokio_tungstenite::tungstenite::Message::Binary(block);
                socket.send(told).await.unwrap();
                while let Some(Ok(_)) = socket.next().await {}
            });
        }
    });
    (client, first_came, refuse)
}

#[test]
fn what_is_followed_once_another_reads_outlives_the_refusal_of_who_read_before() {
    let (client, first_came, refuse) = node_that_refuses_the_first_follow_on_a_word();
    let network = super::super::super::roster::Network::new();
    {
        let mut connection = lock(&network.connection);
        connection.client = Some(client.clone());
        connection.seat = Some(crate::backend::test_seat("test-network"));
    }
    let mut before = writes(&client, "programs");
    handle().block_on(first_came).unwrap();
    network.another_reads();
    let mut now = writes(&client, "programs");
    refuse.send(()).unwrap();
    assert_eq!(handle().block_on(before.next()), None);
    assert_eq!(handle().block_on(now.next()), Some(()));
}

#[derive(Debug, PartialEq)]
enum Seen {
    Opened,
    Ask(u32, Box<noded::Frame>),
    Drop(u32),
    Closed,
}

struct WatchNode {
    node: Node,
    seen: std::sync::mpsc::Receiver<Seen>,
    push: tokio::sync::mpsc::UnboundedSender<noded::Pushed>,
    head: tokio::sync::watch::Sender<Option<noded::Head>>,
    cut: std::sync::Arc<tokio::sync::Notify>,
    answers: tokio::sync::watch::Sender<bool>,
    asked: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    _network: std::sync::Arc<super::super::super::roster::Network>,
}

fn seen(fake: &WatchNode) -> Seen {
    fake.seen.recv().expect("the fake node is gone")
}

fn first(body: &[u8], id: u32) -> Vec<u8> {
    [body, &id.to_le_bytes()].concat()
}

fn at_ask(body: &[u8], id: u32) -> noded::Outcome {
    match body {
        b"refused" => noded::Outcome::Refused(abi::Refusal::new(
            abi::reason::UNSUPPORTED,
            "this node caps no query's fuel",
        )),
        b"denied" => noded::Outcome::Refused(abi::Refusal::new("not_member", "not in this room")),
        b"moved" => noded::Outcome::Moved,
        b"stale" => noded::Outcome::Refused(abi::Refusal::new(
            abi::reason::ANCHOR,
            "the anchor is behind",
        )),
        body => noded::Outcome::Answered(first(body, id)),
    }
}

fn watch_node(routed: bool) -> WatchNode {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let listens = async move { tokio::net::TcpListener::from_std(listener).unwrap() };
    watch_node_at(address, routed, listens)
}

fn watch_node_not_up_yet() -> (WatchNode, tokio::sync::oneshot::Sender<()>) {
    let refuses_until_it_listens = tokio::net::TcpSocket::new_v4().unwrap();
    let any_port = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    refuses_until_it_listens.bind(any_port).unwrap();
    let address = refuses_until_it_listens.local_addr().unwrap();
    let (comes_up, up) = tokio::sync::oneshot::channel();
    let listens = async move {
        up.await.unwrap();
        refuses_until_it_listens.listen(64).unwrap()
    };
    (watch_node_at(address, true, listens), comes_up)
}

fn watch_node_at(
    address: std::net::SocketAddr,
    routed: bool,
    listens: impl Future<Output = tokio::net::TcpListener> + Send + 'static,
) -> WatchNode {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    let network = super::super::super::roster::Network::new();
    let node = Node {
        client: RpcClient::new(format!("http://{address}")),
        network: "watch-network".into(),
        seat: Some(crate::backend::test_seat("watch-network")),
        on: super::super::super::roster::On::of(&network),
        unsealing: Default::default(),
    };
    let (saw, seen) = std::sync::mpsc::channel();
    let (push, pushes) = tokio::sync::mpsc::unbounded_channel::<noded::Pushed>();
    let pushes = Arc::new(tokio::sync::Mutex::new(pushes));
    let (head, heads) = tokio::sync::watch::channel(None);
    let cut = Arc::new(tokio::sync::Notify::new());
    let (answers, mut answering) = tokio::sync::watch::channel(true);
    let asked = Arc::new(AtomicUsize::new(0));
    let (cutting, counted) = (cut.clone(), asked.clone());
    handle().spawn(async move {
        let listener = listens.await;
        while let Ok((mut stream, _)) = listener.accept().await {
            if answering.wait_for(|answers| *answers).await.is_err() {
                return;
            }
            let (saw, pushes, cutting, counted) = (
                saw.clone(),
                pushes.clone(),
                cutting.clone(),
                counted.clone(),
            );
            let heads = heads.clone();
            tokio::spawn(async move {
                let line = request_line(&stream).await;
                if line.contains(noded::route::STATUS) {
                    return answer(&mut stream, "200 OK", &abi::encode(&status_at(TIP))).await;
                }
                if line.contains(noded::route::CAPABILITIES) {
                    let named = vec![noded_client::capabilities::FLUSHED.to_owned()];
                    return answer(&mut stream, "200 OK", &abi::encode(&named)).await;
                }
                if line.contains(noded::route::HEADS) {
                    return serve_heads(stream, heads).await;
                }
                if looks_for_a_session(&line) {
                    return answer(&mut stream, "404 Not Found", b"").await;
                }
                let watching = line.contains(noded::route::WATCH);
                let served = line.contains(noded::route::CHANGES) || (watching && routed);
                if !served {
                    if !watching {
                        counted.fetch_add(1, SeqCst);
                    }
                    return answer(&mut stream, "404 Not Found", b"").await;
                }
                let Ok(socket) = tokio_tungstenite::accept_async(stream).await else {
                    return;
                };
                let _ = saw.send(Seen::Opened);
                serve_watch(socket, watching, &saw, &pushes, &cutting).await;
            });
        }
    });
    WatchNode {
        node,
        seen,
        push,
        head,
        cut,
        answers,
        asked,
        _network: network,
    }
}

async fn serve_heads(
    stream: tokio::net::TcpStream,
    mut heads: tokio::sync::watch::Receiver<Option<noded::Head>>,
) {
    use futures::SinkExt as _;
    let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
    while heads.changed().await.is_ok() {
        let head = heads.borrow_and_update().unwrap();
        let told = tokio_tungstenite::tungstenite::Message::Binary(abi::encode(&head));
        if socket.send(told).await.is_err() {
            return;
        }
    }
}

async fn serve_watch(
    socket: tokio_tungstenite::WebSocketStream<tokio::net::TcpStream>,
    watching: bool,
    saw: &std::sync::mpsc::Sender<Seen>,
    pushes: &tokio::sync::Mutex<tokio::sync::mpsc::UnboundedReceiver<noded::Pushed>>,
    cut: &tokio::sync::Notify,
) {
    use futures::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::tungstenite::Message;
    let (mut sink, mut heard) = socket.split();
    let mut stands = std::collections::BTreeSet::new();
    loop {
        let sent = tokio::select! {
            message = heard.next() => {
                let Some(Ok(message)) = message else {
                    let _ = saw.send(Seen::Closed);
                    return;
                };
                let Message::Binary(bytes) = message else {
                    continue;
                };
                match abi::decode::<noded::Watch>(&bytes).unwrap() {
                    noded::Watch::Ask { id, frame } => {
                        let frame: noded::Frame = abi::decode(&frame).unwrap();
                        let has_room = stands.len() < noded::MOST_LISTED as usize;
                        let outcome = match has_room {
                            true => at_ask(&frame.body.payload, id),
                            false => noded::Outcome::Refused(abi::Refusal::new(
                                abi::reason::CAPACITY,
                                "no room on this follow",
                            )),
                        };
                        if !matches!(outcome, noded::Outcome::Refused(_)) {
                            stands.insert(id);
                        }
                        let _ = saw.send(Seen::Ask(id, Box::new(frame)));
                        let height = TIP.height;
                        abi::encode(&noded::Pushed::Answer { id, height, outcome })
                    }
                    noded::Watch::Drop { id } => {
                        stands.remove(&id);
                        let _ = saw.send(Seen::Drop(id));
                        continue;
                    }
                }
            }
            Some(pushed) = async { pushes.lock().await.recv().await } => match (watching, pushed) {
                (true, pushed) => abi::encode(&pushed),
                (false, noded::Pushed::Block { height, root, writes, .. }) => {
                    abi::encode(&noded::Change { height, root, writes })
                }
                (false, _) => continue,
            },
            () = cut.notified() => return,
        };
        if sink.send(Message::Binary(sent)).await.is_err() {
            return;
        }
    }
}

fn on(view: &mut View, fake: &WatchNode) {
    view.connection = crate::runtime::Connection {
        components: None,
        client: Some(fake.node.client.clone()),
        network: fake.node.network.clone(),
        seat: fake.node.seat.clone(),
        chain: String::new(),
        rev: 0,
        live: None,
        on: fake.node.on.clone(),
    };
}

fn requested(view: &mut View, id: u64, kind: &str, payload: Vec<u8>) {
    let request = wire::Request {
        id,
        kind: kind.into(),
        payload,
    };
    view.answer(request, &None);
    assert_eq!(view.pending, [], "{kind} is a subscription the node feeds");
}

fn watched(view: &mut View, id: u64, body: &[u8]) {
    let call = methods::Call {
        target: "probe".into(),
        body: body.to_vec(),
    };
    requested(view, id, "program.watch", wire::encode(&call));
}

fn changes_of_probe(view: &mut View, id: u64) {
    requested(
        view,
        id,
        "program.changes",
        wire::encode(&"probe".to_owned()),
    );
}

fn asked_of(fake: &WatchNode) -> (u32, noded::Frame) {
    match seen(fake) {
        Seen::Ask(id, frame) => (id, *frame),
        other => panic!("{other:?}"),
    }
}

fn one_drain(view: &View) -> Vec<wire::Event> {
    let mut changed = view.replies.changes();
    futures::executor::block_on(async {
        loop {
            let mut items = Vec::new();
            view.replies.drain_into(&mut items);
            if !items.is_empty() {
                return items;
            }
            changed.changed().await.unwrap();
        }
    })
}

/// What a view that nobody sees takes: the answers, its news left where it is.
fn one_drain_unseen(view: &View) -> Vec<wire::Event> {
    let mut changed = view.replies.changes();
    let mut items = Vec::new();
    futures::executor::block_on(async {
        while view.replies.drain_answers_into(&mut items) == 0 {
            changed.changed().await.unwrap();
        }
    });
    items
}

fn watch_item<A: AsRef<[u8]>>(id: u64, answer: Option<A>) -> wire::Event {
    let pushed = methods::Pushed(answer.map(|bytes| bytes.as_ref().to_vec()));
    wire::Event::Response {
        id,
        result: Ok(wire::encode(&pushed)),
        done: false,
    }
}

fn refusal_item(id: u64, code: &str, message: &str, done: bool) -> wire::Event {
    wire::Event::Response {
        id,
        result: Err(wire::Error::new(code, message)),
        done,
    }
}

fn change_at(id: u64, height: u64, key: &[u8]) -> wire::Event {
    let change = methods::Change {
        height,
        keys: vec![key.to_vec()],
    };
    wire::Event::Response {
        id,
        result: Ok(wire::encode(&Some(change))),
        done: false,
    }
}

fn pushed_block(
    height: u64,
    writes: &[&[u8]],
    answers: Vec<(u32, noded::Outcome)>,
) -> noded::Pushed {
    noded::Pushed::Block {
        height,
        root: abi::Root([0; 32]),
        writes: writes.iter().map(|key| (key.to_vec(), None)).collect(),
        answers,
    }
}

#[test]
fn the_app_hears_an_answer_as_it_stands_and_each_time_it_moves() {
    let fake = watch_node(true);
    let mut heard = StandingAnswer::of(&fake.node, "probe", b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, frame) = asked_of(&fake);
    assert_eq!(frame.body.payload, b"x");
    let mut next = || handle().block_on(heard.next());
    assert_eq!(next(), Some(Some(first(b"x", id))));
    let block = |height, answers| {
        let pushed = pushed_block(height, &[b"k"], answers);
        fake.push.send(pushed).unwrap();
    };
    block(8, Vec::new());
    block(9, vec![(id, noded::Outcome::Answered(b"y".to_vec()))]);
    let told = next();
    assert_eq!(told, Some(Some(b"y".to_vec())), "another write told it");
    block(10, vec![(id, noded::Outcome::Moved)]);
    assert_eq!(next(), Some(None));
    drop(heard);
    while seen(&fake) != Seen::Closed {}

    for (body, routed) in [(&b"denied"[..], true), (&b"x"[..], false)] {
        let fake = watch_node(routed);
        let mut ended = StandingAnswer::of(&fake.node, "probe", body);
        assert_eq!(handle().block_on(ended.next()), None);
    }
}

#[test]
fn a_standing_query_is_answered_at_once_then_only_with_a_block_that_names_it() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    changes_of_probe(&mut view, 1);
    watched(&mut view, 2, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, frame) = asked_of(&fake);
    assert_eq!(frame.body.target, "probe");
    assert_eq!(frame.body.payload, b"x");
    assert_eq!(frame.body.network, b"watch-network");
    assert_eq!(frame.body.anchor, TIP);
    let reader = crate::contract::os().reader();
    let key = noded_client::Signer::public_key(&*reader);
    assert_eq!(frame.body.signer, key);
    let preimage = frame.body.preimage();
    let signed = futures::executor::block_on(noded_client::Signer::sign(
        &*reader,
        noded::QUERY_NAMESPACE,
        &preimage,
    ))
    .unwrap();
    assert_eq!(frame.proof, signed, "a query frame its reader signed");
    assert_eq!(one_drain(&view), [watch_item(2, Some(&first(b"x", id)))]);
    fake.push
        .send(pushed_block(8, &[b"b"], Vec::new()))
        .unwrap();
    assert_eq!(one_drain(&view), [change_at(1, 8, b"b")], "no answer moved");
    let moved = noded::Outcome::Answered(b"a1".to_vec());
    fake.push
        .send(pushed_block(9, &[b"a"], vec![(id, moved)]))
        .unwrap();
    assert_eq!(
        one_drain(&view),
        [change_at(1, 9, b"a"), watch_item(2, Some(b"a1"))],
        "one block, one drain"
    );
    assert_eq!(
        fake.asked.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "nothing but the socket asked the node"
    );
    assert!(fake.seen.try_recv().is_err(), "one ask");
}

#[test]
fn views_watching_one_query_cost_one_ask_and_the_last_gone_drops_it() {
    let fake = watch_node(true);
    let mut keeper = view();
    on(&mut keeper, &fake);
    watched(&mut keeper, 1, b"kept");
    assert_eq!(seen(&fake), Seen::Opened);
    asked_of(&fake);
    let mut views: Vec<View> = (0..3)
        .map(|_| {
            let mut view = view();
            on(&mut view, &fake);
            view
        })
        .collect();
    watched(&mut views[0], 1, b"x");
    let (id, _) = asked_of(&fake);
    let held = first(b"x", id);
    assert_eq!(one_drain(&views[0]), [watch_item(1, Some(&held))]);
    watched(&mut views[1], 1, b"x");
    assert_eq!(
        one_drain(&views[1]),
        [watch_item(1, Some(&held))],
        "the answer held, at once"
    );
    views[0].tasks.clear();
    watched(&mut views[2], 1, b"x");
    assert_eq!(
        one_drain(&views[2]),
        [watch_item(1, Some(&held))],
        "the first view gone, the query still stands"
    );
    views[1].tasks.clear();
    views[2].tasks.clear();
    assert_eq!(seen(&fake), Seen::Drop(id));
    watched(&mut views[0], 2, b"y");
    let (other, frame) = asked_of(&fake);
    assert_ne!(other, id);
    assert_eq!(frame.body.payload, b"y", "nothing was asked between");
}

#[test]
fn a_refused_ask_ends_its_watch_and_the_socket_goes_on() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    changes_of_probe(&mut view, 1);
    watched(&mut view, 2, b"refused");
    assert_eq!(seen(&fake), Seen::Opened);
    asked_of(&fake);
    let unsupported = "this node caps no query's fuel";
    assert_eq!(
        one_drain(&view),
        [refusal_item(2, abi::reason::UNSUPPORTED, unsupported, true)]
    );
    fake.push
        .send(pushed_block(8, &[b"b"], Vec::new()))
        .unwrap();
    assert_eq!(one_drain(&view), [change_at(1, 8, b"b")]);
    watched(&mut view, 3, b"denied");
    asked_of(&fake);
    assert_eq!(
        one_drain(&view),
        [refusal_item(3, "not_member", "not in this room", true)]
    );
}

#[test]
fn a_passing_refusal_at_ask_keeps_the_question_held_and_the_next_head_asks_it_again() {
    for hears_keys in [true, false] {
        let fake = watch_node(true);
        let mut view = view();
        on(&mut view, &fake);
        if hears_keys {
            changes_of_probe(&mut view, 1);
        }
        watched(&mut view, 2, b"stale");
        assert_eq!(seen(&fake), Seen::Opened);
        let (id, _) = asked_of(&fake);
        let (again, _) = asked_of(&fake);
        assert_eq!(again, id, "a stale anchor is asked again at once");
        if hears_keys {
            fake.push
                .send(pushed_block(8, &[b"b"], Vec::new()))
                .unwrap();
            let told = one_drain(&view);
            assert_eq!(told, [change_at(1, 8, b"b")], "neither ended nor told");
        }
        for height in [8, 9] {
            fake.head.send_replace(Some(head_at(height)));
            let (once_more, _) = asked_of(&fake);
            assert_eq!(once_more, id, "still held: block {height} asks it again");
        }
    }
}

#[test]
fn a_node_without_the_watch_route_feeds_changes_and_ends_each_watch_unsupported() {
    let fake = watch_node(false);
    let mut view = view();
    on(&mut view, &fake);
    changes_of_probe(&mut view, 1);
    watched(&mut view, 2, b"x");
    assert_eq!(seen(&fake), Seen::Opened, "the changes socket");
    let ended = one_drain(&view);
    assert!(
        matches!(&ended[..], [wire::Event::Response { id: 2, result: Err(refusal), done: true }] if refusal.code == abi::reason::UNSUPPORTED),
        "{ended:?}"
    );
    fake.push
        .send(pushed_block(5, &[b"a"], Vec::new()))
        .unwrap();
    assert_eq!(one_drain(&view), [change_at(1, 5, b"a")]);
    assert_eq!(fake.asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn a_moved_answer_is_none_and_a_refused_rerun_leaves_the_watch_standing() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    watched(&mut view, 1, b"moved");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, _) = asked_of(&fake);
    assert_eq!(
        one_drain(&view),
        [watch_item(1, None::<&[u8]>)],
        "ask it yourself"
    );
    let gone = noded::Outcome::Refused(abi::Refusal::new("not_member", "left the room"));
    fake.push
        .send(pushed_block(8, &[], vec![(id, gone)]))
        .unwrap();
    assert_eq!(
        one_drain(&view),
        [refusal_item(1, "not_member", "left the room", false)]
    );
    let back = noded::Outcome::Answered(b"back".to_vec());
    fake.push
        .send(pushed_block(9, &[], vec![(id, back)]))
        .unwrap();
    assert_eq!(one_drain(&view), [watch_item(1, Some(b"back"))]);
}

#[test]
fn a_question_asked_while_no_node_is_reached_hears_so_and_its_answer_once_one_is() {
    let (fake, comes_up) = watch_node_not_up_yet();
    fake.node.client.presume_block_time(20);
    let mut view = view();
    on(&mut view, &fake);
    let unreached = |id| {
        let code = methods::refusal::RPC_CLIENT;
        refusal_item(
            id,
            code,
            "This workspace can't be reached right now.",
            false,
        )
    };
    watched(&mut view, 1, b"x");
    assert_eq!(one_drain(&view), [unreached(1)]);
    watched(&mut view, 2, b"y");
    assert_eq!(
        one_drain(&view),
        [unreached(2)],
        "asked while the feed waits already"
    );
    comes_up.send(()).unwrap();
    assert_eq!(seen(&fake), Seen::Opened);
    let answers = [1, 2].map(|id| {
        let (standing, frame) = asked_of(&fake);
        watch_item(id, Some(first(&frame.body.payload, standing)))
    });
    assert_eq!(drained(&view, 2), answers);
}

#[test]
fn a_reopened_socket_asks_again_and_an_unchanged_answer_tells_the_view_nothing() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    watched(&mut view, 1, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, _) = asked_of(&fake);
    assert_eq!(one_drain(&view), [watch_item(1, Some(&first(b"x", id)))]);
    fake.cut.notify_one();
    assert_eq!(seen(&fake), Seen::Opened, "opened again");
    let (again, frame) = asked_of(&fake);
    assert_eq!((again, &frame.body.payload[..]), (id, &b"x"[..]));
    let moved = noded::Outcome::Answered(b"x1".to_vec());
    fake.push
        .send(pushed_block(9, &[], vec![(id, moved)]))
        .unwrap();
    assert_eq!(
        one_drain(&view),
        [watch_item(1, Some(b"x1"))],
        "the same answer again told nothing; the next one is the item"
    );
}

#[test]
fn a_replacement_carries_its_predecessors_questions_and_the_node_is_asked_nothing_again() {
    let fake = watch_node(true);
    let mut old = view();
    on(&mut old, &fake);
    watched(&mut old, 1, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, _) = asked_of(&fake);
    let held = first(b"x", id);
    assert_eq!(one_drain(&old), [watch_item(1, Some(&held))]);
    let carried = super::carried(&old);
    old.tasks.clear();
    let mut fresh = view();
    on(&mut fresh, &fake);
    watched(&mut fresh, 1, b"x");
    assert_eq!(
        one_drain(&fresh),
        [watch_item(1, Some(&held))],
        "the held answer"
    );
    drop(carried);
    watched(&mut fresh, 2, b"y");
    let (other, frame) = asked_of(&fake);
    assert_ne!(other, id);
    assert_eq!(
        frame.body.payload, b"y",
        "the socket stayed open and x was neither dropped nor asked again"
    );
}

#[test]
fn a_view_that_goes_on_once_another_reads_is_answered_on_the_follow_its_reconnect_opens() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    watched(&mut view, 1, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, _) = asked_of(&fake);
    assert_eq!(one_drain(&view), [watch_item(1, Some(&first(b"x", id)))]);
    joins_no_follow_from_before(fake.node.client.endpoint());
    let before = view.connection.clone();
    view.reconnect(&crate::runtime::Connection {
        rev: before.rev + 1,
        ..before
    });
    let again = loop {
        if let Seen::Ask(again, _) = seen(&fake) {
            break again;
        }
    };
    assert_eq!(one_drain(&view), [watch_item(1, Some(&first(b"x", again)))]);
    let moved = noded::Outcome::Answered(b"x1".to_vec());
    fake.push
        .send(pushed_block(9, &[], vec![(again, moved)]))
        .unwrap();
    assert_eq!(one_drain(&view), [watch_item(1, Some(b"x1"))]);
}

#[test]
fn a_view_whose_app_was_behind_keeps_its_answers_and_hears_only_what_moved() {
    let fake = watch_node(true);
    let (front, in_front) = tokio::sync::watch::channel(true);
    let mut view = view();
    view.in_front = in_front;
    on(&mut view, &fake);
    watched(&mut view, 1, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, _) = asked_of(&fake);
    assert_eq!(one_drain(&view), [watch_item(1, Some(&first(b"x", id)))]);
    front.send_replace(false);
    assert_eq!(seen(&fake), Seen::Closed, "away, the socket closes");
    front.send_replace(true);
    assert_eq!(seen(&fake), Seen::Opened, "back");
    let (again, _) = asked_of(&fake);
    assert_eq!(again, id, "the question was held while away");
    let moved = noded::Outcome::Answered(b"x1".to_vec());
    fake.push
        .send(pushed_block(9, &[], vec![(id, moved)]))
        .unwrap();
    assert_eq!(
        one_drain(&view),
        [watch_item(1, Some(b"x1"))],
        "the unchanged answer on coming back told nothing"
    );
}

#[test]
fn a_covered_view_hears_each_block_and_nothing_is_read_again_when_it_shows() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    changes_of_probe(&mut view, 1);
    watched(&mut view, 2, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, _) = asked_of(&fake);
    let first_answer = watch_item(2, Some(&first(b"x", id)));
    assert_eq!(one_drain(&view), [first_answer]);
    let block = |height, key: &[u8], answer: &[u8]| {
        let moved = noded::Outcome::Answered(answer.to_vec());
        let pushed = pushed_block(height, &[key], vec![(id, moved)]);
        fake.push.send(pushed).unwrap();
    };
    for (shows, height, key, answer) in [(false, 9, b"row/1", b"x1"), (true, 10, b"row/2", b"x2")] {
        view.set_visible(shows);
        block(height, key, answer);
        assert_eq!(
            one_drain(&view),
            [change_at(1, height, key), watch_item(2, Some(answer))],
            "shown: {shows}"
        );
    }
    assert_eq!(fake.seen.try_recv().ok(), None, "the node is asked nothing");
}

#[test]
fn each_question_is_answered_however_many_stand_of_one_program() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    let questions = u64::from(noded::MOST_LISTED) + 3;
    for id in 1..=questions {
        watched(&mut view, id, &id.to_le_bytes());
    }
    let is_answered = |event: &wire::Event| matches!(event, wire::Event::Response { result, .. } if result.is_ok());
    assert!(drained(&view, questions as usize).iter().all(is_answered));
    let follows = fake.seen.try_iter().filter(|seen| *seen == Seen::Opened);
    assert_eq!(follows.count(), 2);
}

fn until_only_these_are_held(fake: &WatchNode, count: usize) {
    let standings = standings_of(&fake.node.client, "probe", Hears::Every);
    handle().block_on(async {
        while standings.held() != count {
            tokio::task::yield_now().await;
        }
    });
}

fn is_told_nothing(view: &View) -> bool {
    view.replies.drain_into(&mut Vec::new()) == 0
}

#[test]
fn a_node_that_comes_back_is_asked_for_the_view_seen_and_for_one_at_rest_as_that_is_seen_next() {
    let fake = watch_node(true);
    let [mut seen_now, mut at_rest] = [view(), view()];
    let asks = |view: &mut View, body: &[u8]| {
        on(view, &fake);
        changes_of_probe(view, 1);
        watched(view, 2, body);
    };
    asks(&mut seen_now, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (x, _) = asked_of(&fake);
    assert_eq!(one_drain(&seen_now), [watch_item(2, Some(first(b"x", x)))]);
    asks(&mut at_rest, b"y");
    let (y, _) = asked_of(&fake);
    assert_eq!(one_drain(&at_rest), [watch_item(2, Some(first(b"y", y)))]);

    at_rest.set_stays_current(false);
    let block = |height| fake.push.send(pushed_block(height, &[b"k"], Vec::new()));
    block(8).unwrap();
    for view in [&seen_now, &at_rest] {
        assert_eq!(one_drain(view), [change_at(1, 8, b"k")], "it stands");
    }

    fake.answers.send_replace(false);
    fake.cut.notify_one();
    until_only_these_are_held(&fake, 1);
    fake.answers.send_replace(true);
    assert_eq!(seen(&fake), Seen::Opened);
    assert_eq!(asked_of(&fake).0, x);
    let reread = change_item(None);
    assert_eq!(one_drain(&seen_now), std::slice::from_ref(&reread));
    block(9).unwrap();
    assert_eq!(one_drain(&seen_now), [change_at(1, 9, b"k")]);
    assert_eq!(
        fake.seen.try_recv().ok(),
        None,
        "asked for what nobody sees"
    );
    assert!(is_told_nothing(&at_rest));

    at_rest.set_stays_current(true);
    let (again, frame) = asked_of(&fake);
    assert_eq!(frame.body.payload, b"y");
    let told = [reread, watch_item(2, Some(first(b"y", again)))];
    assert_eq!(drained(&at_rest, 2), told);
    block(10).unwrap();
    assert_eq!(one_drain(&at_rest), [change_at(1, 10, b"k")]);
}

#[test]
fn a_view_at_rest_still_hears_the_first_word_of_what_it_asks() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    changes_of_probe(&mut view, 1);
    assert_eq!(seen(&fake), Seen::Opened);
    view.set_stays_current(false);
    let again = connection_to(&view, fake.node.clone());
    view.reconnect(&again);
    assert_eq!(seen(&fake), Seen::Closed);
    assert!(is_told_nothing(&view));
    on(&mut view, &fake);
    watched(&mut view, 2, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, _) = asked_of(&fake);
    let told = [change_item(None), watch_item(2, Some(first(b"x", id)))];
    assert_eq!(drained(&view, 2), told);
}

#[test]
fn a_view_at_rest_follows_no_head_of_a_node_that_comes_back_until_it_is_seen() {
    let fake = heads_node(5);
    let mut view = view();
    follow_heads(&mut view, 1, fake.node.clone());
    assert_eq!(fake.sockets.recv().unwrap(), Socket::Opened);
    assert_eq!(heard(&view, 1), [head_item(5)]);
    view.set_stays_current(false);
    fake.tip.send_replace(6);
    assert_eq!(heard(&view, 1), [head_item(6)], "it stands");
    let again = connection_to(&view, fake.node.clone());
    view.reconnect(&again);
    assert_eq!(fake.sockets.recv().unwrap(), Socket::Closed);
    fake.tip.send_replace(7);
    assert!(is_told_nothing(&view));
    view.set_stays_current(true);
    assert_eq!(fake.sockets.recv().unwrap(), Socket::Opened);
    assert_eq!(heard(&view, 1), [head_item(7)]);
}

/// It has a post on its way, whose next step waits for what it asks here.
#[test]
fn a_view_nobody_sees_hears_what_it_asks_of_a_program_whose_news_it_left() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    changes_of_probe(&mut view, 1);
    assert_eq!(seen(&fake), Seen::Opened);
    let block = |height, answers| {
        let pushed = pushed_block(height, &[b"k"], answers);
        fake.push.send(pushed).unwrap();
    };
    block(8, Vec::new());
    assert_eq!(one_drain_unseen(&view), [change_at(1, 8, b"k")]);
    watched(&mut view, 2, b"x");
    let (id, _) = asked_of(&fake);
    let answer = first(b"x", id);
    let is_told = |id| [watch_item(id, Some(&answer))];
    assert_eq!(one_drain_unseen(&view), is_told(2), "asked of the node");
    watched(&mut view, 3, b"x");
    assert_eq!(one_drain_unseen(&view), is_told(3), "held already");
    block(9, vec![(id, noded::Outcome::Answered(b"x1".to_vec()))]);
    let news = [
        change_at(1, 9, b"k"),
        watch_item(2, Some(b"x1")),
        watch_item(3, Some(b"x1")),
    ];
    assert_eq!(one_drain(&view), news, "seen again");
}

#[test]
fn a_standing_query_rides_a_feed_its_view_already_has_else_one_that_hears_no_key() {
    let fake = watch_node(true);
    let mut view = view();
    on(&mut view, &fake);
    changes_of_probe(&mut view, 1);
    assert_eq!(seen(&fake), Seen::Opened);
    let endpoint = fake.node.client.endpoint();
    assert_eq!(standing::ridden(&view, endpoint, "probe"), Hears::Every);
    assert_eq!(standing::ridden(&view, endpoint, "other"), Hears::NoKey);
}

#[test]
fn a_view_that_takes_nothing_while_two_blocks_come_gets_one_reread_and_the_newest_answer() {
    let fake = watch_node(true);
    let (mut slow, mut quick) = (view(), view());
    on(&mut slow, &fake);
    on(&mut quick, &fake);
    changes_of_probe(&mut slow, 1);
    watched(&mut slow, 2, b"x");
    assert_eq!(seen(&fake), Seen::Opened);
    let (id, _) = asked_of(&fake);
    changes_of_probe(&mut quick, 2);
    watched(&mut quick, 1, b"x");
    let held = first(b"x", id);
    assert_eq!(one_drain(&quick), [watch_item(1, Some(&held))]);
    let answered = |bytes: &[u8]| vec![(id, noded::Outcome::Answered(bytes.to_vec()))];
    fake.push
        .send(pushed_block(8, &[b"a"], answered(b"a1")))
        .unwrap();
    fake.push
        .send(pushed_block(9, &[b"b"], answered(b"a2")))
        .unwrap();
    let newest = watch_item(1, Some(b"a2"));
    while !one_drain(&quick).contains(&newest) {}
    assert_eq!(one_drain(&slow), [watch_item(2, Some(&held))]);
    let reread = wire::Event::Response {
        id: 1,
        result: Ok(wire::encode(&None::<methods::Change>)),
        done: false,
    };
    assert_eq!(
        one_drain(&slow),
        [reread, watch_item(2, Some(b"a2"))],
        "one re-read and the newest answer"
    );
}

#[derive(borsh::BorshSerialize, borsh::BorshSchema)]
#[allow(dead_code)]
enum Asks {
    Kept(u64),
    LinkPreviews(store::labels::LinkPreviews),
}

#[derive(borsh::BorshSerialize, borsh::BorshSchema)]
#[allow(dead_code)]
enum Tells {
    LinkPreviews(store::labels::Labels),
    Kept(u64),
}

/// The app holds none of that program's shapes: its own code says how it is asked and how it answers. An item names it
/// by the id its code was written as, whatever this network runs it under. An account is asked of whatever program is in
/// the role `identity` the same way.
#[tokio::test]
async fn a_card_asks_the_program_that_keeps_an_item_what_it_calls_it() {
    use super::super::super::consent;
    use crate::runtime::kernel::describe::tests::{asking as asking_of, serving_sections};
    use ::describe::{Description, Value, field};
    use std::collections::BTreeMap;
    const KEEPER: &str = "keeps-policies";
    const WRITTEN_AS: &str = "acme/policies";
    let path = |id: &str| vec!["policy".to_owned(), id.to_owned()];
    let interface = abi::section::schema::interface::<u8, Asks, Tells>(KEEPER, &[], &[]);
    let labels = Tells::LinkPreviews(store::PageResponse {
        height: 1,
        items: vec![
            (path("1"), Some("anyone may write".to_owned())),
            (path("2"), None),
            (vec!["15".to_owned()], Some("orthory".to_owned())),
        ],
        next: None,
    });
    let answers = Mode::Answer(abi::encode(&abi::encode(&labels)));
    let (served, code, cached) = serving_sections(
        &[(abi::section::schema::SECTION, &abi::encode(&interface)[..])],
        vec![(noded::route::QUERY, answers)],
    );
    let network = crate::runtime::Network::new();
    network
        .roster
        .list_for_test(crate::backend::views::Program {
            name: KEEPER.into(),
            code,
            bare: false,
        });
    network.roster.written_for_test(KEEPER, WRITTEN_AS);
    let policy = |program: &str, id: &str| Value::Item {
        program: program.to_owned(),
        path: path(id),
        said: format!("#{id}"),
    };
    let policies = [
        policy(KEEPER, "1"),
        policy(KEEPER, "2"),
        policy(WRITTEN_AS, "1"),
        policy("gone", "1"),
    ];
    let read = consent::Read {
        words: Vec::new(),
        description: Some(Description {
            title: "Change who may write".into(),
            fields: vec![field("policy", Value::List(policies.into()))],
        }),
        filled: Vec::new(),
        takes: consent::Takes::Nothing,
        by: crate::backend::guard::By::TheSeat,
        account: Default::default(),
    };
    let node = asking_of(&served, &network);
    node.client.heard(TIP);
    let office = consent::Signing {
        program: "chat".into(),
        formerly: Vec::new(),
        offices: Some(abi::Roles::from_iter([(abi::role::IDENTITY, KEEPER)])),
        target: KEEPER.into(),
        body: Vec::new(),
        own: Some(15),
    };
    let names = asking::names(&node, Some(15), [&office], [&read]).await;
    let _ = std::fs::remove_file(&cached);
    let called = BTreeMap::from([
        (path("1"), "anyone may write".to_owned()),
        (vec!["15".to_owned()], "orthory".to_owned()),
    ]);
    let people = BTreeMap::from([(15, "orthory".to_owned())]);
    assert_eq!(names.accounts, people);
    assert_eq!(names.items[KEEPER], called);
    assert_eq!(names.items[WRITTEN_AS], called);
    assert!(
        names.items["gone"].is_empty(),
        "no program of that name runs"
    );
}

/// Which keys an account holds is asked of the role, how many of them agree to a removal of today's identity alone.
#[test]
fn an_accounts_keys_are_read_also_where_identity_knows_no_agreements() {
    let key = identity::Key {
        scheme: abi::Scheme::Ed25519,
        key: vec![1],
        label: None,
        added_at: 1,
    };
    let held = || {
        let account = identity::Account {
            number: 7,
            card: identity::Card {
                name: "ada".into(),
                avatar: None,
                bio: None,
                updated_at: 1,
            },
            control: identity::Control::User {
                keys: vec![key.clone()],
            },
        };
        Ok(Some(identity::Reply::Account(Some(account))))
    };
    let agreed = identity_contract::Reply::RemovalAgreements(Vec::new());
    let read = asking::told(held(), Ok(Some(agreed)));
    assert_eq!(read, Some((vec![key.clone()], Some(Vec::new()))));
    for unknown in [abi::reason::INVALID_INPUT, abi::reason::UNSUPPORTED] {
        let read = asking::told(held(), Err(wire::Error::new(unknown, "no such query")));
        assert_eq!(read, Some((vec![key.clone()], None)), "{unknown}");
    }
    let unreached = wire::Error::new(refusal::NODE_FAILED, "the node went away");
    let read = asking::told(held(), Err(unreached));
    assert_eq!(read, None, "whether others have to agree isn't known");
}

#[test]
fn signing_names_only_keys_the_identity_role_matches_to_computers() {
    use identity::{Category, Kind, Known, Profile, Reply, Standing};
    let keys = std::collections::BTreeSet::from([vec![1], vec![2], vec![3]]);
    let account = |number, name: &str, kind| {
        let known = Known::from(Profile {
            number,
            name: name.into(),
            kind,
        });
        Some(abi::open::Open::of(&known))
    };
    let computer = Kind::Program {
        script: None,
        manager: 4,
        category: Category::Computer,
        standing: Standing::Active,
    };
    let studio = account(6, "studio", computer);
    let names = |held| asking::computer_names(keys.clone(), Ok(Some(Reply::Known(held))));
    assert!(names(vec![studio.clone()]).is_empty());
    assert!(asking::computer_names(keys.clone(), Ok(None)).is_empty());
    let shown = names(vec![None, account(5, "mina", Kind::User), studio]);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[&vec![3]], "studio");
}
