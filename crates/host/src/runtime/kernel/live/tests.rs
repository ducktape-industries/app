use super::*;
use crate::backend::live::{Code, Ends, Out, Request};
use crate::runtime::kernel::tests::{NEVER, view, waited};
use futures::FutureExt as _;
use std::sync::mpsc as std_mpsc;
use wire::methods::{LiveItem, LiveSend, LiveSubscribe};

struct Fake {
    opened: Mutex<std_mpsc::Sender<(Ask, Ends)>>,
    refusing: watch::Sender<Vec<wire::Error>>,
    released: watch::Sender<()>,
}

impl Fake {
    fn new(opened: std_mpsc::Sender<(Ask, Ends)>, refusing: Vec<wire::Error>) -> Self {
        Self {
            opened: Mutex::new(opened),
            refusing: watch::Sender::new(refusing),
            released: Default::default(),
        }
    }
}

impl Session for Fake {
    fn open(&self, ask: Ask) -> futures::future::BoxFuture<'static, Result<Request, wire::Error>> {
        let mut refused = None;
        self.refusing.send_if_modified(|left| {
            refused = left.pop();
            refused.is_some()
        });
        if let Some(refused) = refused {
            return Box::pin(async move { Err(refused) });
        }
        let (request, ends) = crate::backend::live::request(|| {});
        self.opened.lock().unwrap().send((ask, ends)).unwrap();
        Box::pin(async move { Ok(request) })
    }

    fn released(&self) -> watch::Receiver<()> {
        self.released.subscribe()
    }
}

#[cfg(feature = "call")]
struct Silent;

#[cfg(feature = "call")]
impl Session for Silent {
    fn open(&self, _: Ask) -> futures::future::BoxFuture<'static, Result<Request, wire::Error>> {
        Box::pin(std::future::pending())
    }
}

#[cfg(feature = "call")]
impl HostLive {
    /// On a network whose node never answers.
    pub(crate) fn silent() -> Self {
        let (_, reached) = watch::channel(Reached::default());
        Self::on(Arc::new(Silent), "net#1", "huddle", reached)
    }

    pub(crate) fn answered() -> (Self, Node) {
        let (opened, opens) = mpsc::unbounded_channel();
        let (tell, reached) = watch::channel(Reached::default());
        let node = Node {
            opens,
            held: Vec::new(),
            _reached: tell,
        };
        let session = Arc::new(Answered(opened));
        (Self::on(session, "net#1", "huddle", reached), node)
    }
}

#[cfg(feature = "call")]
struct Answered(mpsc::UnboundedSender<(Ask, Ends)>);

#[cfg(feature = "call")]
impl Session for Answered {
    fn open(&self, ask: Ask) -> futures::future::BoxFuture<'static, Result<Request, wire::Error>> {
        let (request, ends) = crate::backend::live::request(|| {});
        let _ = self.0.send((ask, ends));
        Box::pin(async move { Ok(request) })
    }
}

/// The node's end of [`HostLive::answered`]: what is asked of it, and each request it holds.
#[cfg(feature = "call")]
pub(crate) struct Node {
    opens: mpsc::UnboundedReceiver<(Ask, Ends)>,
    held: Vec<(Ask, Ends)>,
    _reached: watch::Sender<Reached>,
}

#[cfg(feature = "call")]
impl Node {
    pub(crate) async fn asked(&mut self) -> Ask {
        let (ask, ends) = self.opens.recv().await.expect("the network is held");
        self.held.push((ask.clone(), ends));
        ask
    }

    pub(crate) fn announces(&self, track: Track, up: bool) {
        let watch = Ask::Watch {
            namespace: track.namespace.clone(),
        };
        let mut held = self.held.iter();
        let (_, ends) = held
            .find(|(asked, _)| *asked == watch)
            .expect("the room is followed");
        let announce = Heard::Announce {
            track,
            by: 7,
            mode: Mode::Datagram,
            up,
        };
        ends.heard.send(announce).expect("the room is followed");
    }

    pub(crate) async fn let_go(&self, of: &Ask) {
        let mut held = self.held.iter();
        let (_, ends) = held.find(|(asked, _)| asked == of).expect("it was asked");
        ends.heard.closed().await;
    }
}

fn live_guest() -> (View, std_mpsc::Receiver<(Ask, Ends)>) {
    live_guest_refusing(Vec::new())
}

fn live_guest_refusing(refusing: Vec<wire::Error>) -> (View, std_mpsc::Receiver<(Ask, Ends)>) {
    let mut view = view();
    let (opened, opens) = std_mpsc::channel();
    view.connection = fake_connection(&view.connection, view.connection.rev, opened, refusing);
    (view, opens)
}

fn fake_connection(
    current: &super::super::super::Connection,
    rev: u64,
    opened: std_mpsc::Sender<(Ask, Ends)>,
    refusing: Vec<wire::Error>,
) -> super::super::super::Connection {
    super::super::super::Connection {
        components: None,
        client: Some(RpcClient::new("http://127.0.0.1:1")),
        network: "net".into(),
        chain: "net#1".into(),
        seat: None,
        rev,
        live: Some(Arc::new(Fake::new(opened, refusing))),
        on: current.on.clone(),
    }
}

fn ask(view: &mut View, id: u64, kind: &str, payload: Vec<u8>) {
    view.answer(
        wire::Request {
            id,
            kind: kind.into(),
            payload,
        },
        &None,
    );
}

fn opened(opens: &std_mpsc::Receiver<(Ask, Ends)>) -> (Ask, Ends) {
    opens
        .recv_timeout(NEVER)
        .expect("the kernel opened a request")
}

fn next(view: &View, changes: &mut tokio::sync::watch::Receiver<()>) -> wire::Event {
    loop {
        let mut events = Vec::new();
        view.replies.drain_into(&mut events);
        if let Some(event) = events.into_iter().next() {
            return event;
        }
        waited(changes.changed()).expect("the replies are alive");
    }
}

fn item<T: serde::de::DeserializeOwned>(event: wire::Event) -> (u64, Result<T, String>, bool) {
    let wire::Event::Response { id, result, done } = event else {
        panic!("an answer")
    };
    let result = result
        .map(|bytes| wire::decode::<T>(&bytes).unwrap())
        .map_err(|refusal| refusal.code);
    (id, result, done)
}

fn track(name: &str) -> LiveTrack {
    LiveTrack {
        room: "lobby".into(),
        name: name.into(),
    }
}

fn send(view: &mut View, id: u64, object: u32) {
    let send = LiveSend {
        track: track("presence/7"),
        group: 1,
        object,
        body: vec![object as u8],
        end: false,
    };
    ask(view, id, "live.send", wire::encode(&send));
}

#[test]
fn a_publication_is_stamped_and_its_sends_wait_for_the_node() {
    let (mut view, opens) = live_guest();
    let mut changes = view.replies.changes();
    let publish = LivePublish {
        track: track("presence/7"),
        mode: LiveMode::Datagram,
        priority: 9,
    };
    ask(&mut view, 1, "live.publish", wire::encode(&publish));
    let (asked, ends) = opened(&opens);
    let Ask::Publish {
        track: stamped,
        mode,
        priority,
        objects,
    } = asked
    else {
        panic!("a publication")
    };
    assert_eq!(
        (stamped, mode, priority),
        (
            Track {
                namespace: "net#1/request-test/lobby".into(),
                name: "presence/7".into(),
            },
            Mode::Datagram,
            9
        )
    );
    send(&mut view, 2, 0);
    assert_eq!(view.pending, [], "a send is not answered");
    let Some(Out::Object(out)) = handle().block_on(objects.take()) else {
        panic!("the send is in the publication's queue")
    };
    assert_eq!((out.group, out.object, out.body), (1, 0, vec![0]));
    ends.heard.send(Heard::Published).unwrap();
    ends.heard.send(Heard::Subscribers(2)).unwrap();
    let (id, count, done) = item::<Publishing>(next(&view, &mut changes));
    assert_eq!(
        (id, count, done),
        (1, Ok(Publishing::Subscribers(2)), false)
    );
    ends.heard.send(Heard::Dropped(Code::TooLarge)).unwrap();
    let (_, dropped, done) = item::<Publishing>(next(&view, &mut changes));
    assert_eq!((dropped, done), (Err(refusal::TOO_LARGE.into()), false));
    ends.heard
        .send(Heard::Closed(wire::Error::new(
            Code::NotGranted.as_str(),
            "the node ended this track",
        )))
        .unwrap();
    let (_, ended, done) = item::<Publishing>(next(&view, &mut changes));
    assert_eq!((ended, done), (Err(refusal::NOT_GRANTED.into()), true));
    assert!(handle().block_on(objects.take()).is_none());
    send(&mut view, 3, 1);
    assert_eq!(
        refusal_of(&mut view, 3),
        Some(refusal::LIVE_NOT_PUBLISHED.into())
    );
}

#[test]
fn a_full_stream_queue_cuts_the_group_whole_and_a_newer_one_starts_clean() {
    let (mut view, opens) = live_guest();
    let mut changes = view.replies.changes();
    let publish = LivePublish {
        track: track("presence/7"),
        mode: LiveMode::Stream,
        priority: 128,
    };
    ask(&mut view, 1, "live.publish", wire::encode(&publish));
    let (asked, _ends) = opened(&opens);
    let Ask::Publish { objects, .. } = asked else {
        panic!("a publication")
    };
    ask(&mut view, 2, "live.publish", wire::encode(&publish));
    assert_eq!(
        refusal_of(&mut view, 2),
        Some(refusal::DUPLICATE_TRACK.into())
    );
    for object in 0..=crate::backend::live::OUTBOX as u32 + 1 {
        send(&mut view, 10 + u64::from(object), object);
    }
    assert_eq!(
        item(next(&view, &mut changes)),
        (1, Ok(Publishing::Cut { group: 1 }), false)
    );
    let mut rest = Vec::new();
    view.replies.drain_into(&mut rest);
    assert_eq!(rest, [], "the cut is told once");
    let next_send = LiveSend {
        track: track("presence/7"),
        group: 2,
        object: 0,
        body: vec![9],
        end: false,
    };
    ask(&mut view, 99, "live.send", wire::encode(&next_send));
    assert_eq!(
        handle().block_on(objects.take()),
        Some(Out::Cut(1)),
        "the queued rest of the cut group goes with it"
    );
    let Some(Out::Object(out)) = handle().block_on(objects.take()) else {
        panic!("the newer group goes out")
    };
    assert_eq!((out.group, out.body), (2, vec![9]));
    assert!(
        view.pending
            .iter()
            .all(|event| matches!(event, wire::Event::Response { id: 2, .. })),
        "a send was answered: {:?}",
        view.pending
    );
}

fn refusal_of(view: &mut View, wanted: u64) -> Option<String> {
    view.pending.iter().find_map(|event| match event {
        wire::Event::Response {
            id,
            result: Err(refusal),
            ..
        } if *id == wanted => Some(refusal.code.clone()),
        _ => None,
    })
}

#[test]
fn a_send_too_large_or_to_no_track_is_refused() {
    let (mut view, opens) = live_guest();
    let mut changes = view.replies.changes();
    let publish = LivePublish {
        track: track("presence/7"),
        mode: LiveMode::Datagram,
        priority: 128,
    };
    ask(&mut view, 1, "live.publish", wire::encode(&publish));
    let (_, _ends) = opened(&opens);
    let big = LiveSend {
        track: track("presence/7"),
        group: 0,
        object: 0,
        body: vec![0; live_wire::MAX_DATAGRAM_OBJECT + 1],
        end: false,
    };
    ask(&mut view, 2, "live.send", wire::encode(&big));
    let (id, refused, done) = item::<Publishing>(next(&view, &mut changes));
    assert_eq!(
        (id, refused, done),
        (1, Err(refusal::TOO_LARGE.into()), false)
    );
    let elsewhere = LiveSend {
        track: track("cursor/7"),
        ..big
    };
    ask(&mut view, 3, "live.send", wire::encode(&elsewhere));
    assert_eq!(
        refusal_of(&mut view, 3),
        Some(refusal::LIVE_NOT_PUBLISHED.into())
    );
}

#[test]
fn a_subscription_hears_the_track_and_its_end() {
    let (mut view, opens) = live_guest();
    let mut changes = view.replies.changes();
    let subscribe = LiveSubscribe {
        track: track("doc"),
        from: LiveStart::Latest,
    };
    ask(&mut view, 1, "live.subscribe", wire::encode(&subscribe));
    let (asked, ends) = opened(&opens);
    assert!(
        matches!(asked, Ask::Subscribe { from: Start::Latest, ref track } if track.namespace == "net#1/request-test/lobby" && track.name == "doc"),
        "{asked:?}"
    );
    ends.heard
        .send(Heard::Subscribed {
            by: 7,
            mode: Mode::Datagram,
            latest: Some(3),
        })
        .unwrap();
    let opened_item = LiveItem::Opened {
        by: 7,
        mode: LiveMode::Datagram,
        latest: Some(3),
    };
    assert_eq!(item(next(&view, &mut changes)), (1, Ok(opened_item), false));
    ends.latest.put(Data::Object {
        group: 3,
        object: 0,
        body: vec![5],
    });
    let object = LiveItem::Object {
        group: 3,
        object: 0,
        body: vec![5],
    };
    assert_eq!(item(next(&view, &mut changes)), (1, Ok(object), false));
    handle()
        .block_on(ends.data.send(Data::GroupEnd {
            group: 3,
            complete: false,
        }))
        .unwrap();
    let end = LiveItem::GroupEnd {
        group: 3,
        complete: false,
    };
    assert_eq!(item(next(&view, &mut changes)), (1, Ok(end), false));
    ends.heard
        .send(Heard::Closed(wire::Error::new(
            refusal::PUBLISHER_GONE,
            "the node ended this subscription",
        )))
        .unwrap();
    assert_eq!(
        item::<LiveItem>(next(&view, &mut changes)),
        (1, Err(refusal::PUBLISHER_GONE.into()), true)
    );
}

#[test]
fn a_request_the_node_holds_hears_it_waits_and_goes_on() {
    let (mut view, opens) = live_guest();
    let mut changes = view.replies.changes();
    let publish = LivePublish {
        track: track("presence/7"),
        mode: LiveMode::Stream,
        priority: 128,
    };
    ask(&mut view, 1, "live.publish", wire::encode(&publish));
    let (_, published) = opened(&opens);
    send(&mut view, 2, 0);
    published.heard.send(Heard::Waiting).unwrap();
    assert_eq!(
        item(next(&view, &mut changes)),
        (1, Ok(Publishing::Waiting), false)
    );
    published.heard.send(Heard::Published).unwrap();
    published.heard.send(Heard::Subscribers(1)).unwrap();
    assert_eq!(
        item(next(&view, &mut changes)),
        (1, Ok(Publishing::Subscribers(1)), false)
    );

    let subscribe = LiveSubscribe {
        track: track("doc"),
        from: LiveStart::Next,
    };
    ask(&mut view, 3, "live.subscribe", wire::encode(&subscribe));
    let (_, subscribed) = opened(&opens);
    subscribed.heard.send(Heard::Waiting).unwrap();
    assert_eq!(
        item(next(&view, &mut changes)),
        (3, Ok(LiveItem::Waiting), false)
    );
    subscribed
        .heard
        .send(Heard::Subscribed {
            by: 7,
            mode: Mode::Stream,
            latest: None,
        })
        .unwrap();
    let opened_item = LiveItem::Opened {
        by: 7,
        mode: LiveMode::Stream,
        latest: None,
    };
    assert_eq!(item(next(&view, &mut changes)), (3, Ok(opened_item), false));

    ask(
        &mut view,
        4,
        "live.tracks",
        wire::encode(&"lobby".to_owned()),
    );
    let (_, watched) = opened(&opens);
    watched.heard.send(Heard::Waiting).unwrap();
    assert_eq!(
        item(next(&view, &mut changes)),
        (4, Ok(Watching::Waiting), false)
    );
    watched
        .heard
        .send(Heard::Announce {
            track: Track {
                namespace: "net#1/request-test/lobby".into(),
                name: "doc".into(),
            },
            by: 7,
            mode: Mode::Stream,
            up: true,
        })
        .unwrap();
    let announce = LiveAnnounce {
        name: "doc".into(),
        by: 7,
        mode: LiveMode::Stream,
        up: true,
    };
    assert_eq!(
        item(next(&view, &mut changes)),
        (4, Ok(Watching::Announce(announce)), false)
    );
}

#[test]
fn every_code_the_node_says_is_a_word_a_view_knows() {
    let codes = [
        (Code::BadProof, refusal::BAD_PROOF),
        (Code::NotGranted, refusal::NOT_GRANTED),
        (Code::Unknown, refusal::UNKNOWN_TRACK),
        (Code::Duplicate, refusal::DUPLICATE_TRACK),
        (Code::TooLarge, refusal::TOO_LARGE),
        (Code::Malformed, refusal::MALFORMED_REQUEST),
    ];
    for (code, word) in codes {
        assert_eq!(code.as_str(), word);
    }
}

#[test]
fn a_lost_session_takes_a_rooms_tracks_down_and_opens_the_list_again() {
    let (mut view, opens) = live_guest();
    let mut changes = view.replies.changes();
    ask(
        &mut view,
        1,
        "live.tracks",
        wire::encode(&"lobby".to_owned()),
    );
    let (asked, ends) = opened(&opens);
    assert_eq!(
        asked,
        Ask::Watch {
            namespace: "net#1/request-test/lobby".into()
        }
    );
    let up = |name: &str, up| Heard::Announce {
        track: Track {
            namespace: "net#1/request-test/lobby".into(),
            name: name.into(),
        },
        by: 7,
        mode: Mode::Stream,
        up,
    };
    let announce = |name: &str, up| {
        Watching::Announce(LiveAnnounce {
            name: name.into(),
            by: 7,
            mode: LiveMode::Stream,
            up,
        })
    };
    ends.heard.send(up("echo/7", true)).unwrap();
    assert_eq!(
        item(next(&view, &mut changes)),
        (1, Ok(announce("echo/7", true)), false)
    );
    drop(ends);
    assert_eq!(
        item(next(&view, &mut changes)),
        (1, Ok(announce("echo/7", false)), false)
    );
    let (again, _ends) = opened(&opens);
    assert_eq!(again, asked);
}

fn every_live_request() -> [(&'static str, Vec<u8>); 3] {
    let publish = LivePublish {
        track: track("doc"),
        mode: LiveMode::Stream,
        priority: 128,
    };
    let subscribe = LiveSubscribe {
        track: track("doc"),
        from: LiveStart::Latest,
    };
    [
        ("live.publish", wire::encode(&publish)),
        ("live.subscribe", wire::encode(&subscribe)),
        ("live.tracks", wire::encode(&"lobby".to_owned())),
    ]
}

#[test]
fn a_path_that_reaches_no_node_ends_no_request_of_a_view() {
    let network = super::super::tests::own_network();
    let lost = || wire::Error::new(refusal::LIVE_UNAVAILABLE, "no path");
    for (kind, payload) in every_live_request() {
        let (mut view, _) = live_guest();
        let (tell, opens) = std_mpsc::channel();
        let session = Arc::new(Fake::new(tell, vec![lost(), lost()]));
        view.connection.live = Some(session.clone());
        ask(&mut view, 1, kind, payload);
        assert!(view.pending.is_empty(), "{kind}: {:?}", view.pending);
        let mut refusing = session.refusing.subscribe();
        for left in [1, 0] {
            waited(refusing.wait_for(|refusals| refusals.len() == left)).unwrap();
            network.reached.send_modify(a_block);
        }
        let _asked = opened(&opens);
        let mut told = Vec::new();
        view.replies.drain_into(&mut told);
        assert!(told.is_empty(), "{kind}: {told:?}");
    }
}

#[test]
fn a_word_of_the_node_ends_a_request_of_a_view() {
    for (kind, payload) in every_live_request() {
        for code in [refusal::NOT_GRANTED, refusal::NODE_FAILED] {
            let (mut view, _opens) = live_guest_refusing(vec![wire::Error::new(code, "no")]);
            let mut changes = view.replies.changes();
            ask(&mut view, 1, kind, payload.clone());
            assert!(view.pending.is_empty(), "{kind}: {:?}", view.pending);
            assert_eq!(
                item::<LiveItem>(next(&view, &mut changes)),
                (1, Err(code.into()), true),
                "{kind}"
            );
        }
    }
}

#[test]
fn a_reconnect_inside_the_network_takes_a_rooms_tracks_down_first() {
    let (mut view, opens) = live_guest();
    let mut changes = view.replies.changes();
    ask(
        &mut view,
        1,
        "live.tracks",
        wire::encode(&"lobby".to_owned()),
    );
    let (_asked, ends) = opened(&opens);
    ends.heard
        .send(Heard::Announce {
            track: Track {
                namespace: "net#1/request-test/lobby".into(),
                name: "echo/7".into(),
            },
            by: 7,
            mode: Mode::Stream,
            up: true,
        })
        .unwrap();
    let (_, got, _) = item::<Watching>(next(&view, &mut changes));
    assert!(matches!(
        got,
        Ok(Watching::Announce(LiveAnnounce { up: true, .. }))
    ));
    let (reopened, reopens) = std_mpsc::channel();
    let connection = fake_connection(
        &view.connection,
        view.connection.rev + 1,
        reopened,
        Vec::new(),
    );
    view.reconnect(&connection);
    let (again, _ends) = opened(&reopens);
    assert!(matches!(again, Ask::Watch { .. }));
    let mut events = Vec::new();
    view.replies.drain_into(&mut events);
    let downs: Vec<String> = events
        .into_iter()
        .filter_map(|event| match item::<Watching>(event) {
            (
                1,
                Ok(Watching::Announce(LiveAnnounce {
                    up: false, name, ..
                })),
                false,
            ) => Some(name),
            _ => None,
        })
        .collect();
    assert_eq!(downs, ["echo/7"], "echo/7 went down on the reconnect");
}

#[test]
fn a_reconnect_opens_a_live_subscription_again_on_the_new_session() {
    let (mut view, opens) = live_guest();
    let subscribe = LiveSubscribe {
        track: track("doc"),
        from: LiveStart::Next,
    };
    ask(&mut view, 1, "live.subscribe", wire::encode(&subscribe));
    let (first, _ends) = opened(&opens);
    assert!(matches!(
        first,
        Ask::Subscribe {
            from: Start::Next,
            ..
        }
    ));
    let (reopened, reopens) = std_mpsc::channel();
    let connection = fake_connection(
        &view.connection,
        view.connection.rev + 1,
        reopened,
        Vec::new(),
    );
    view.reconnect(&connection);
    assert_eq!(view.pending, [], "the subscription was not refused");
    let (again, _ends) = opened(&reopens);
    assert!(
        matches!(
            again,
            Ask::Subscribe {
                from: Start::Latest,
                ..
            }
        ),
        "{again:?}"
    );
}

#[test]
fn a_room_or_a_name_outside_the_rule_is_malformed() {
    let (mut view, _opens) = live_guest();
    for (id, room, name) in [(1, "", "doc"), (2, "lobby", "a//b"), (3, "lob\nby", "doc")] {
        let subscribe = LiveSubscribe {
            track: LiveTrack {
                room: room.into(),
                name: name.into(),
            },
            from: LiveStart::Latest,
        };
        ask(&mut view, id, "live.subscribe", wire::encode(&subscribe));
        assert_eq!(
            refusal_of(&mut view, id),
            Some(refusal::MALFORMED_REQUEST.into()),
            "{room:?} {name:?}"
        );
    }
}

struct Host {
    live: HostLive,
    opens: std_mpsc::Receiver<(Ask, Ends)>,
    session: Arc<Fake>,
    reached: watch::Sender<Reached>,
}

impl Host {
    fn refusing(refusing: Vec<wire::Error>) -> Self {
        let (opened, opens) = std_mpsc::channel();
        let session = Arc::new(Fake::new(opened, refusing));
        let (reached, watched) = watch::channel(Reached::default());
        Self {
            live: HostLive::on(session.clone(), "net#1", "huddle", watched),
            opens,
            session,
            reached,
        }
    }

    fn a_block(&self) {
        self.reached.send_modify(a_block);
    }

    fn another_connection(&self) {
        self.reached.send_modify(another_connection);
    }
}

fn host_live() -> Host {
    Host::refusing(Vec::new())
}

fn ended(code: &str) -> TrackHeard {
    TrackHeard::Ended { code: code.into() }
}

fn heard_next(publication: &mut HostPublication) -> TrackHeard {
    waited(publication.next_heard()).expect("the publication is held")
}

fn a_block(reached: &mut Reached) {
    reached.head += 1;
}

fn another_connection(reached: &mut Reached) {
    reached.rev += 1;
}

#[test]
fn a_refused_ask_goes_on_only_with_what_can_answer_it_otherwise() {
    let at = Reached::default();
    let goes_on = |code: &str, then: fn(&mut Reached)| {
        let (tell, mut reached) = watch::channel(at);
        let before = again(&mut reached, at, code).now_or_never();
        tell.send_modify(then);
        (before, again(&mut reached, at, code).now_or_never())
    };
    let at_once = (Some(true), Some(true));
    let never = (Some(false), Some(false));
    let then = (None, Some(true));
    let not_then = (None, None);
    assert_eq!(goes_on(refusal::NOT_CONNECTED, a_block), at_once);
    for code in [refusal::MALFORMED_REQUEST, refusal::TOO_LARGE] {
        assert_eq!(goes_on(code, another_connection), never, "{code}");
    }
    assert_eq!(goes_on(refusal::NODE_FAILED, a_block), not_then);
    assert_eq!(goes_on(refusal::NODE_FAILED, another_connection), then);
    assert_eq!(goes_on(refusal::LIVE_UNAVAILABLE, a_block), then);
    assert_eq!(goes_on(refusal::LIVE_UNAVAILABLE, another_connection), then);
}

#[test]
fn a_track_held_elsewhere_here_waits_for_that_one_or_another_connection_and_no_block() {
    let at = Reached::default();
    let (release, mut released) = watch::channel(());
    let (tell, mut reached) = watch::channel(at);
    let mut free = || freed(&mut released, &mut reached, at).now_or_never();
    assert_eq!(free(), None);
    tell.send_modify(a_block);
    assert_eq!(free(), None);
    release.send_replace(());
    assert_eq!(free(), Some(true));
    tell.send_modify(another_connection);
    assert_eq!(free(), Some(true));
    drop(tell);
    let gone = Reached { rev: 1, ..at };
    let freed = freed(&mut released, &mut reached, gone).now_or_never();
    assert_eq!(freed, Some(false), "the network is gone");
}

#[test]
fn a_track_another_window_publishes_is_asked_for_again_as_that_one_ends_and_not_told() {
    let host = Host::refusing(vec![wire::Error::new(
        refusal::DUPLICATE_TRACK,
        "still held",
    )]);
    let mut publication = host.live.publish(&track("mic/7"), Mode::Datagram, 64);
    waited(async {
        while host.session.released.receiver_count() == 0 {
            tokio::task::yield_now().await;
        }
    });
    host.session.released.send_replace(());
    let (asked, ends) = opened(&host.opens);
    assert!(matches!(asked, Ask::Publish { .. }));
    ends.heard.send(Heard::Published).unwrap();
    assert_eq!(
        heard_next(&mut publication),
        TrackHeard::Up { subscribers: 0 },
        "the refusal was not told as an ending"
    );
}

#[test]
fn a_node_that_did_not_answer_is_asked_again_once_a_block_says_it_does() {
    let host = Host::refusing(vec![wire::Error::new(refusal::LIVE_UNAVAILABLE, "no path")]);
    let mut publication = host.live.publish(&track("mic/7"), Mode::Datagram, 64);
    assert_eq!(
        heard_next(&mut publication),
        ended(refusal::LIVE_UNAVAILABLE)
    );
    host.a_block();
    let (asked, _ends) = opened(&host.opens);
    assert!(matches!(asked, Ask::Publish { .. }));
}

#[test]
fn a_node_of_another_wire_is_asked_again_on_another_connection() {
    let host = Host::refusing(vec![wire::Error::new(refusal::NODE_FAILED, "another wire")]);
    let mut publication = host.live.publish(&track("mic/7"), Mode::Datagram, 64);
    assert_eq!(heard_next(&mut publication), ended(refusal::NODE_FAILED));
    host.another_connection();
    let (asked, _ends) = opened(&host.opens);
    assert!(matches!(asked, Ask::Publish { .. }));
}

#[test]
fn a_malformed_track_ends_its_publication() {
    let host = Host::refusing(vec![wire::Error::new(refusal::MALFORMED_REQUEST, "bad")]);
    let mut publication = host.live.publish(&track("mic/7"), Mode::Datagram, 64);
    assert_eq!(
        heard_next(&mut publication),
        ended(refusal::MALFORMED_REQUEST)
    );
    assert_eq!(handle().block_on(publication.next_heard()), None);
}

#[test]
fn a_publication_losing_its_session_is_told_and_opened_again() {
    let Host { live, opens, .. } = &host_live();
    let mut publication = live.publish(&track("cam/7"), Mode::Stream, 128);
    let (_, ends) = opened(opens);
    ends.heard.send(Heard::Published).unwrap();
    assert_eq!(
        heard_next(&mut publication),
        TrackHeard::Up { subscribers: 0 }
    );
    drop(ends);
    assert_eq!(
        heard_next(&mut publication),
        TrackHeard::Ended {
            code: refusal::NOT_CONNECTED.into()
        }
    );
    let (again, _ends) = opened(opens);
    assert!(matches!(again, Ask::Publish { .. }));
}

#[test]
fn a_subscription_losing_its_session_is_told_and_opened_again() {
    let Host { live, opens, .. } = &host_live();
    let mut subscription = live.subscribe(&track("cam/7"), Start::Latest);
    let (_, ends) = opened(opens);
    drop(ends);
    assert_eq!(
        handle().block_on(subscription.recv()),
        Some(Subscribed::Heard(TrackHeard::Ended {
            code: refusal::NOT_CONNECTED.into()
        }))
    );
    let (again, _ends) = opened(opens);
    assert!(matches!(again, Ask::Subscribe { .. }));
}

#[test]
fn a_host_subscription_queues_a_datagram_burst() {
    let Host { live, opens, .. } = &host_live();
    let mut subscription = live.subscribe(&track("mic/7"), Start::Next);
    let (_, ends) = opened(opens);
    ends.heard
        .send(Heard::Subscribed {
            by: 9,
            mode: Mode::Datagram,
            latest: None,
        })
        .unwrap();
    assert_eq!(
        handle().block_on(subscription.recv()),
        Some(Subscribed::Heard(TrackHeard::Up { subscribers: 0 }))
    );
    let object = |object: u32| Data::Object {
        group: 0,
        object,
        body: vec![object as u8],
    };
    for n in 0..3 {
        ends.latest.put(object(n));
    }
    for n in 0..3 {
        assert_eq!(
            handle().block_on(subscription.recv()),
            Some(Subscribed::Data(object(n)))
        );
    }
}

#[test]
fn a_host_watch_tells_a_rooms_tracks_and_takes_them_down_when_the_session_goes() {
    let Host { live, opens, .. } = &host_live();
    let mut tracks = live.tracks("lobby");
    let (asked, ends) = opened(opens);
    assert_eq!(
        asked,
        Ask::Watch {
            namespace: "net#1/huddle/lobby".into()
        }
    );
    ends.heard
        .send(Heard::Announce {
            track: Track {
                namespace: "net#1/huddle/lobby".into(),
                name: "mic/7".into(),
            },
            by: 7,
            mode: Mode::Datagram,
            up: true,
        })
        .unwrap();
    let announce = |up| LiveAnnounce {
        name: "mic/7".into(),
        by: 7,
        mode: LiveMode::Datagram,
        up,
    };
    assert_eq!(handle().block_on(tracks.recv()), Some(announce(true)));
    drop(ends);
    assert_eq!(handle().block_on(tracks.recv()), Some(announce(false)));
    let (again, _ends) = opened(opens);
    assert_eq!(again, asked);
}

#[test]
fn a_host_publication_is_stamped_fed_and_published_again_after_a_refusal() {
    let host = host_live();
    let Host { live, opens, .. } = &host;
    let mut publication = live.publish(&track("cam/7"), Mode::Stream, 128);
    let (asked, ends) = opened(opens);
    let Ask::Publish {
        track: stamped,
        mode,
        priority,
        objects,
    } = asked
    else {
        panic!("a publication")
    };
    assert_eq!(stamped.namespace, "net#1/huddle/lobby");
    assert_eq!(stamped.name, "cam/7");
    assert_eq!((mode, priority), (Mode::Stream, 128));
    let pushed = publication.push(Object {
        group: 0,
        object: 0,
        body: vec![1, 2, 3],
        end: false,
    });
    assert_eq!(pushed, Pushed::Queued { ahead: 0 });
    let Some(Out::Object(out)) = handle().block_on(objects.take()) else {
        panic!("the object queued")
    };
    assert_eq!(out.body, vec![1, 2, 3]);
    ends.heard.send(Heard::Waiting).unwrap();
    assert_eq!(heard_next(&mut publication), TrackHeard::Waiting);
    ends.heard.send(Heard::Published).unwrap();
    assert_eq!(
        heard_next(&mut publication),
        TrackHeard::Up { subscribers: 0 }
    );
    ends.heard.send(Heard::Subscribers(3)).unwrap();
    assert_eq!(
        heard_next(&mut publication),
        TrackHeard::Up { subscribers: 3 }
    );
    ends.heard
        .send(Heard::Closed(wire::Error::new(
            refusal::NOT_GRANTED,
            "no row",
        )))
        .unwrap();
    assert_eq!(
        heard_next(&mut publication),
        TrackHeard::Ended {
            code: refusal::NOT_GRANTED.into()
        }
    );
    host.a_block();
    let (again, _ends) = opened(opens);
    assert!(matches!(again, Ask::Publish { objects: same, .. } if Arc::ptr_eq(&same, &objects)));
    drop(publication);
    assert!(
        handle().block_on(objects.take()).is_none(),
        "dropped: the queue closes"
    );
}

#[test]
fn a_host_subscription_streams_items_and_subscribes_again_on_the_announce() {
    let Host { live, opens, .. } = &host_live();
    let mut subscription = live.subscribe(&track("cam/7"), Start::Latest);
    let (asked, ends) = opened(opens);
    let Ask::Subscribe {
        track: stamped,
        from,
    } = asked
    else {
        panic!("a subscription")
    };
    assert_eq!(stamped.namespace, "net#1/huddle/lobby");
    assert_eq!(from, Start::Latest);
    ends.heard
        .send(Heard::Subscribed {
            by: 9,
            mode: Mode::Stream,
            latest: None,
        })
        .unwrap();
    assert_eq!(
        handle().block_on(subscription.recv()),
        Some(Subscribed::Heard(TrackHeard::Up { subscribers: 0 }))
    );
    let object = Data::Object {
        group: 0,
        object: 0,
        body: vec![7],
    };
    handle().block_on(ends.data.send(object.clone())).unwrap();
    assert_eq!(
        handle().block_on(subscription.recv()),
        Some(Subscribed::Data(object))
    );
    ends.heard
        .send(Heard::Closed(wire::Error::new(
            refusal::UNKNOWN_TRACK,
            "no such track",
        )))
        .unwrap();
    assert_eq!(
        handle().block_on(subscription.recv()),
        Some(Subscribed::Heard(TrackHeard::Ended {
            code: refusal::UNKNOWN_TRACK.into()
        }))
    );
    let (watch, watch_ends) = opened(opens);
    assert!(matches!(watch, Ask::Watch { namespace } if namespace == "net#1/huddle/lobby"));
    watch_ends
        .heard
        .send(Heard::Announce {
            track: stamped,
            by: 9,
            mode: Mode::Stream,
            up: true,
        })
        .unwrap();
    let (again, _ends) = opened(opens);
    assert!(matches!(again, Ask::Subscribe { .. }));
    drop(subscription);
}

#[tokio::test]
async fn a_pieces_tracks_go_on_its_seats_network() {
    let network = crate::runtime::Network::new();
    let client = crate::backend::rpc_client("http://127.0.0.1:9");
    network.take(
        &client,
        &crate::backend::KeySeats::default().of("other#1", "other"),
        false,
    );
    let live = HostLive::new("piece", &network);
    let (_, chain) = live.current().expect("its network's live session");
    assert_eq!(chain, "other#1", "on the network in hand");
}

#[test]
fn a_close_ends_every_networks_live_session() {
    let networks = [
        crate::runtime::Network::new(),
        crate::runtime::Network::new(),
    ];
    let client = crate::backend::rpc_client("http://127.0.0.1:9");
    for (nth, network) in networks.iter().enumerate() {
        network.take(
            &client,
            &crate::backend::KeySeats::default().of(&format!("other#{nth}"), "other"),
            false,
        );
    }
    drop(close(&networks));
    for network in &networks {
        let live = network.connection.lock().unwrap().live.is_some();
        assert!(!live, "a network's live session outlived the close");
    }
}
