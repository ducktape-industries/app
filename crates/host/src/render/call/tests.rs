//! A call's pieces at their own edge: what a tree opens for each one, what each one says, and what
//! is drawn by how loud a voice is.
use ducktape_av::choice::Pick;
use gpui_kit::px;

use super::*;
use crate::backend::live::{Ask, Track};
use crate::runtime::devices::{self, Device};

const SPEAKER: &str = "no-such-speaker";
const HEADSET: &str = "no-such-headset";

fn voice(id: String, output: Option<&str>) -> wire::Node {
    wire::Node::Remote {
        id: wire::ElementIdWire::Name(id.clone().into()),
        style: crate::render::plain_style(),
        track: LiveTrack {
            room: "lobby".into(),
            name: id,
        },
        media: wire::RemoteMedia::Audio {
            output: output.map(Into::into),
        },
        on_state: Some(1),
    }
}

fn holder(children: Vec<wire::Node>) -> wire::Node {
    within("call", children)
}

fn within(name: &str, children: Vec<wire::Node>) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(name.into())),
        style: crate::render::plain_style(),
        interactivity: Default::default(),
        children,
    })
}

fn drawn(
    children: Vec<wire::Node>,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
        ViewTree::new(holder(children)).with_live(HostLive::silent())
    });
    let tree = window.root(cx).unwrap();
    cx.update(|cx| tree.update(cx, |tree, cx| tree.run_undrawn(cx)));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| window.draw(cx).clear(cx));
    native.run_until_parked();
    (tree, native)
}

fn seen_by_no_window(cx: &mut gpui_kit::TestAppContext) -> Entity<ViewTree> {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let asker = devices::Asker::new("net#1", "covered-call", 1);
    devices::grants().allow(asker.view(), &[Device::Microphone].into());
    cx.new(|_| {
        let tree = ViewTree::new(holder(Vec::new())).with_live(HostLive::silent());
        tree.with_devices(asker, false)
    })
}

fn arrives(tree: &Entity<ViewTree>, children: Vec<wire::Node>, cx: &mut gpui_kit::TestAppContext) {
    tree.update(cx, |tree, cx| tree.replace(holder(children), &[], cx));
}

fn open(tree: &Entity<ViewTree>, cx: &gpui_kit::TestAppContext) -> (u64, u64, gpui_kit::EntityId) {
    tree.read_with(cx, |tree, _| {
        let heard = tree.calls.remotes.values().next().expect("a voice");
        let sent = tree.calls.publishers.values().next().expect("a publisher");
        let microphone = tree.media_for_test().1.pop().expect("a microphone");
        (heard.piece, sent.piece, microphone.entity_id())
    })
}

fn speaking_as(name: &str, muted: bool) -> wire::Node {
    wire::Node::Microphone {
        id: wire::ElementIdWire::Name("mic".into()),
        style: crate::render::plain_style(),
        device: Some("no-such-microphone".into()),
        output: None,
        monitor: false,
        revision: 0,
        commands: Vec::new(),
        on_state: Some(1),
        publish: Some(LiveTrack {
            room: "lobby".into(),
            name: name.into(),
        }),
        muted,
        on_level: None,
    }
}

fn picks(another: &str, microphone: &mut wire::Node) {
    if let wire::Node::Microphone { device, .. } = microphone {
        *device = Some(another.into());
    }
}

#[gpui_kit::test]
fn whoever_joins_a_call_nobody_is_looking_at_is_heard(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    let heard = |cx: &gpui_kit::TestAppContext| {
        tree.read_with(cx, |tree, _| {
            let plays = |held: &&Remote| matches!(held.plays, Plays::Audio(..));
            let playing = tree.calls.remotes.values().filter(plays);
            let mut names: Vec<_> = playing.map(|held| held.track.name.to_string()).collect();
            names.sort();
            names
        })
    };
    arrives(&tree, vec![voice("voice/1".into(), None)], cx);
    let both = vec![voice("voice/1".into(), None), voice("voice/2".into(), None)];
    arrives(&tree, both, cx);
    assert_eq!(heard(cx), ["voice/1", "voice/2"]);
    arrives(&tree, vec![voice("voice/2".into(), None)], cx);
    assert_eq!(heard(cx), ["voice/2"]);
}

fn everyone(but: &str) -> wire::Node {
    wire::Node::Voices {
        id: wire::ElementIdWire::Name("everyone".into()),
        room: "lobby".into(),
        hears: vec!["mic/".into(), "voice/".into()],
        except: vec![but.into()],
    }
}

fn playing(tree: &Entity<ViewTree>, cx: &gpui_kit::TestAppContext) -> Vec<(String, u64)> {
    tree.read_with(cx, |tree, _| {
        let voices = tree.calls.remotes.values().chain(&tree.calls.unplaced);
        let mut playing: Vec<_> = voices
            .filter(|held| matches!(held.plays, Plays::Audio(..)))
            .map(|held| (held.track.name.clone(), held.piece))
            .collect();
        playing.sort();
        playing
    })
}

fn names(tree: &Entity<ViewTree>, cx: &gpui_kit::TestAppContext) -> Vec<String> {
    let playing = playing(tree, cx).into_iter();
    playing.map(|(name, _)| name).collect()
}

fn announced(name: &str, up: bool, tree: &Entity<ViewTree>, cx: &mut gpui_kit::TestAppContext) {
    let announce = view_wire::methods::LiveAnnounce {
        name: name.into(),
        by: 7,
        mode: view_wire::methods::LiveMode::Datagram,
        up,
    };
    tree.update(cx, |tree, cx| {
        let room = tree.calls.rooms.values().next().expect("a room");
        tree.room_told(room.piece, announce, cx)
    });
}

#[gpui_kit::test]
fn whoever_comes_in_is_heard_with_no_turn_of_the_view(cx: &mut gpui_kit::TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let (live, mut node) = HostLive::answered();
    let tree = cx.new(|_| ViewTree::new(holder(Vec::new())).with_live(live));
    let track = |name: &str| Track {
        namespace: "net#1/huddle/lobby".into(),
        name: name.into(),
    };
    let voice = |name: &str| Ask::Subscribe {
        track: track(name),
        from: Start::Next,
    };
    arrives(&tree, vec![everyone("mic/1")], cx);
    let namespace = "net#1/huddle/lobby".into();
    let asked = cx.foreground_executor().block_test(node.asked());
    assert_eq!(asked, Ask::Watch { namespace });
    assert!(names(&tree, cx).is_empty(), "alone in the room");
    for name in ["mic/2", "voice/3"] {
        node.announces(track(name), true);
        let asked = cx.foreground_executor().block_test(node.asked());
        assert_eq!(asked, voice(name));
    }
    assert_eq!(names(&tree, cx), ["mic/2", "voice/3"]);
    node.announces(track("mic/2"), false);
    let gone = voice("mic/2");
    cx.foreground_executor().block_test(node.let_go(&gone));
    assert_eq!(names(&tree, cx), ["voice/3"]);
}

#[gpui_kit::test]
fn a_room_plays_its_voices_alone_and_none_that_is_left_out(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    arrives(&tree, vec![everyone("mic/1")], cx);
    for name in ["mic/1", "cam/2", "words/2", "mic/2"] {
        announced(name, true, &tree, cx);
    }
    assert_eq!(names(&tree, cx), ["mic/2"]);
    arrives(&tree, vec![everyone("mic/2")], cx);
    assert_eq!(names(&tree, cx), ["mic/1"], "left out from now on");
    arrives(&tree, Vec::new(), cx);
    let open = tree.read_with(cx, |tree, _| tree.calls.opened());
    assert_eq!(open, 0, "nothing goes on once the room is gone");
}

#[gpui_kit::test]
fn a_voice_placed_by_the_view_is_the_one_already_heard(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let kept = told.clone();
    cx.update(|cx| {
        cx.subscribe(&tree, move |_, event: &wire::Event, _| {
            if let wire::Event::Media { handler, state } = event {
                kept.borrow_mut().push((*handler, state.track.clone()));
            }
        })
        .detach()
    });
    arrives(&tree, vec![everyone("mic/1")], cx);
    announced("mic/2", true, &tree, cx);
    let heard = playing(&tree, cx);
    let up = TrackHeard::Up { subscribers: 0 };
    tree.update(cx, |tree, cx| {
        tree.call_told(heard[0].1, News::Track(up.clone()), cx)
    });
    assert!(told.borrow().is_empty(), "the view has no piece of theirs");

    let both = || vec![everyone("mic/1"), voice("mic/2".into(), None)];
    arrives(&tree, both(), cx);
    assert_eq!(playing(&tree, cx), heard, "one voice, never cut");
    assert_eq!(told.borrow().last(), Some(&(1, up)), "told how it plays");
    announced("mic/2", true, &tree, cx);
    assert_eq!(playing(&tree, cx), heard, "and never twice");

    announced("mic/2", false, &tree, cx);
    arrives(&tree, vec![everyone("mic/1")], cx);
    assert!(names(&tree, cx).is_empty(), "gone from the room");
}

#[gpui_kit::test]
fn a_room_put_elsewhere_in_the_view_goes_on_being_heard(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    arrives(&tree, vec![within("strip", vec![everyone("mic/1")])], cx);
    announced("mic/2", true, &tree, cx);
    let heard = playing(&tree, cx);
    arrives(&tree, vec![within("stage", vec![everyone("mic/1")])], cx);
    assert_eq!(playing(&tree, cx), heard);
}

#[gpui_kit::test]
fn a_microphone_is_let_in_and_muted_with_nobody_looking(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    let sends = |cx: &gpui_kit::TestAppContext| {
        tree.read_with(cx, |tree, _| {
            let publishers = tree.calls.publishers.values();
            let voices = publishers.filter_map(|held| held.voice.as_ref());
            voices.map(|voice| voice.muted).collect::<Vec<_>>()
        })
    };
    arrives(&tree, vec![speaking_as("voice/3", false)], cx);
    assert_eq!(sends(cx), [false], "let in, it speaks");
    arrives(&tree, vec![speaking_as("voice/3", true)], cx);
    assert_eq!(sends(cx), [true], "muted, it is muted at once");
}

#[test]
fn what_a_piece_sends_ends_as_the_piece_goes() {
    let mut publication =
        HostLive::silent().publish(&track("voice/3"), Mode::Datagram, VOICE_PRIORITY);
    let (_tell, mut asked) = mpsc::unbounded::<()>();
    let (piece, mut ended) = running();
    {
        let mut waits = std::pin::pin!(woke(&mut ended, &mut publication, &mut asked));
        assert!(waits.as_mut().now_or_never().is_none());
        drop(piece);
        assert!(matches!(waits.now_or_never(), Some(Woke::Ended)));
    }
    let next = woke(&mut ended, &mut publication, &mut asked).now_or_never();
    assert!(
        matches!(next, Some(Woke::Ended)),
        "gone before it was waited for"
    );
}

#[gpui_kit::test]
fn whoever_leaves_a_call_gives_the_track_of_their_voice_back(cx: &mut gpui_kit::TestAppContext) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let asker = devices::Asker::new("net#1", "left-call", 1);
    devices::grants().allow(asker.view(), &[Device::Microphone].into());
    let (live, mut node) = HostLive::answered();
    let tree = cx.new(|_| {
        let tree = ViewTree::new(holder(Vec::new())).with_live(live);
        tree.with_devices(asker, false)
    });
    arrives(&tree, vec![speaking_as("mic/3", false)], cx);
    let sent = cx.foreground_executor().block_test(node.asked());
    assert!(matches!(&sent, Ask::Publish { track, .. } if track.name == "mic/3"));
    arrives(&tree, Vec::new(), cx);
    cx.foreground_executor().block_test(node.let_go(&sent));
}

#[gpui_kit::test]
fn whoever_picks_another_microphone_goes_on_in_the_same_track(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let kept = told.clone();
    cx.update(|cx| {
        cx.subscribe(&tree, move |_, event: &wire::Event, _| {
            if let wire::Event::Media { handler, .. } = event {
                kept.borrow_mut().push(*handler);
            }
        })
        .detach()
    });
    let in_a_call = |microphone| vec![voice("voice/1".into(), None), microphone];
    arrives(&tree, in_a_call(speaking_as("mic/3", false)), cx);
    let before = open(&tree, cx);

    let mut another = speaking_as("mic/3", false);
    picks(HEADSET, &mut another);
    if let wire::Node::Microphone { on_state, .. } = &mut another {
        *on_state = Some(2);
    }
    arrives(&tree, in_a_call(another), cx);
    assert_eq!(open(&tree, cx), before);
    assert_eq!(
        told.borrow().last(),
        Some(&2),
        "the view hears how it stands"
    );
    let headset = Some(HEADSET.into());
    let left_to_pick = tree.update(cx, |tree, _| tree.calls.named.moved(&headset, &None));
    assert_eq!(left_to_pick, Pick::default());
}

#[gpui_kit::test]
fn a_muted_microphone_no_longer_says_its_device_is_open(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    let feed = Arc::<MicFeed>::default();
    let (tell, asked) = mpsc::unbounded();
    let nowhere = Some("no-such-microphone".into());
    let microphone = Microphone {
        io: voice::hold(Named::default().opened(&nowhere, &None)),
        feed: feed.clone(),
        publication: HostLive::silent().publish(&track("voice/3"), Mode::Datagram, VOICE_PRIORITY),
        teller: tree.update(cx, |tree, cx| tree.calls.teller(cx)),
        muted: false,
        tell: tell.clone(),
    };
    let its_name = Phrase::as_is("desk microphone");
    for asks in [Mic::Status(Status::Live, its_name), Mic::Muted(true)] {
        tell.unbounded_send(asks).unwrap();
    }
    let (_running, ended) = running();
    let ran_out = microphone.sent(asked, ended).now_or_never();
    assert!(ran_out.is_none());
    assert_eq!(feed.status(), (Status::Starting, Phrase::default()));
}

#[gpui_kit::test]
fn whoever_is_put_elsewhere_in_the_view_goes_on_being_heard(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    let everyone = |place| {
        let pieces = vec![voice("voice/1".into(), None), speaking_as("voice/3", false)];
        vec![within(place, pieces)]
    };
    arrives(&tree, everyone("grid"), cx);
    let before = open(&tree, cx);
    arrives(&tree, everyone("stage"), cx);
    assert_eq!(open(&tree, cx), before);
}

#[gpui_kit::test]
fn a_voice_and_a_microphone_of_one_id_change_places_and_both_stay_open(
    cx: &mut gpui_kit::TestAppContext,
) {
    let tree = seen_by_no_window(cx);
    let both = |speaks, hears| {
        let microphone = within(speaks, vec![speaking_as("voice/3", false)]);
        vec![microphone, within(hears, vec![voice("mic".into(), None)])]
    };
    arrives(&tree, both("small", "big"), cx);
    let before = open(&tree, cx);
    arrives(&tree, both("big", "small"), cx);
    assert_eq!(open(&tree, cx), before);
}

/// A window on a call's view the person was not asked for yet, with what its microphone says.
struct Unasked {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
    asker: devices::Asker,
    says: std::rc::Rc<std::cell::RefCell<wire::MediaState>>,
}

impl Unasked {
    fn opened(program: &'static str, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.executor().allow_parking();
        cx.update(gpui_kit::init);
        let asker = devices::Asker::new("net#1", program, 1);
        let asks = asker.clone();
        let window = cx.open_window(gpui_kit::size(px(400.), px(300.)), |_, _| {
            let tree = ViewTree::new(holder(Vec::new())).with_live(HostLive::silent());
            tree.with_devices(asks, false)
        });
        let tree = window.root(cx).unwrap();
        let says = std::rc::Rc::new(std::cell::RefCell::new(wire::MediaState::default()));
        let into = says.clone();
        cx.update(|cx| {
            cx.subscribe(&tree, move |_, event: &wire::Event, _| {
                if let wire::Event::Media { state, .. } = event {
                    *into.borrow_mut() = state.clone();
                }
            })
            .detach()
        });
        let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        Self {
            tree,
            native,
            asker,
            says,
        }
    }

    fn drawn(&mut self) {
        self.native.run_until_parked();
        self.native.update(|window, cx| window.draw(cx).clear(cx));
        self.native.run_until_parked();
    }

    fn places(&mut self, muted: bool) {
        self.shows(speaking_as("voice/3", muted));
    }

    fn shows(&mut self, microphone: wire::Node) {
        arrives(&self.tree, vec![microphone], &mut self.native.cx);
        self.drawn();
    }

    fn is_asked(&self) -> bool {
        crate::runtime::consent::front().is_some()
    }

    fn answers(&mut self, yes: bool) {
        let (id, _) = crate::runtime::consent::front().expect("the person is asked");
        crate::runtime::consent::answer(id, yes);
        self.drawn();
    }

    /// The microphone's track, by the number of the piece that sends it, and whether it is muted.
    fn sends(&self) -> Option<(u64, bool)> {
        self.tree.read_with(&self.native, |tree, _| {
            let mut publishers = tree.calls.publishers.values();
            publishers.find_map(|held| Some((held.piece, held.voice.as_ref()?.muted)))
        })
    }

    fn failed(&self) -> Option<String> {
        let says = self.says.borrow();
        (says.status == wire::MediaStatus::Failed).then(|| says.detail.clone())
    }
}

#[gpui_kit::test]
fn whoever_joins_muted_is_there_and_is_asked_only_as_they_unmute(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut call = Unasked::opened("joins-muted", cx);
    call.places(true);
    let (track, muted) = call.sends().expect("a track");
    assert!(muted);
    assert!(!call.is_asked(), "a muted microphone opens no device");
    call.places(false);
    assert!(call.is_asked());
    assert_eq!(call.sends(), Some((track, true)), "muted until the answer");
    call.answers(true);
    assert_eq!(call.sends(), Some((track, false)), "the same track, let in");
}

#[gpui_kit::test]
fn a_microphone_refused_in_a_call_leaves_its_person_there_muted(cx: &mut gpui_kit::TestAppContext) {
    let mut call = Unasked::opened("refused-in-a-call", cx);
    let device = Device::Microphone;
    call.places(false);
    let (track, muted) = call.sends().expect("a track");
    assert!(muted, "muted until the answer");
    call.answers(false);
    assert_eq!(call.sends(), Some((track, true)));
    let refused = devices::not_allowed(device).english().to_string();
    assert_eq!(call.failed(), Some(refused));
    call.places(false);
    assert!(!call.is_asked(), "asked again by itself");
    call.places(true);
    assert_eq!(call.failed(), None, "muted, it is in no trouble");
    call.places(false);
    assert!(call.is_asked(), "unmuted, it is needed again");
    call.answers(true);
    assert_eq!(call.sends(), Some((track, false)));

    devices::grants().remove(call.asker.view());
    call.drawn();
    assert_eq!(call.sends(), Some((track, true)));
    let taken_back = devices::taken_back(device).english().to_string();
    assert_eq!(call.failed(), Some(taken_back));
    assert!(!call.is_asked());
}

#[gpui_kit::test]
fn whoever_refused_a_microphone_is_asked_again_as_they_pick_another(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut call = Unasked::opened("picks-after-refusing", cx);
    call.places(false);
    let (track, _) = call.sends().expect("a track");
    call.answers(false);
    let mut another = speaking_as("voice/3", false);
    picks(HEADSET, &mut another);
    call.shows(another);
    assert!(call.is_asked());
    assert_eq!(call.failed(), None);
    assert_eq!(call.sends(), Some((track, true)), "muted until the answer");
    call.answers(true);
    assert_eq!(call.sends(), Some((track, false)), "the same track, let in");
}

#[gpui_kit::test]
fn the_seventeenth_voice_of_a_call_plays_as_the_first_does(cx: &mut gpui_kit::TestAppContext) {
    let everyone = (0..17).map(|nth| voice(format!("voice/{nth}"), None));
    let (tree, native) = drawn(everyone.collect(), cx);
    let playing = tree.read_with(&native, |tree, _| {
        let remotes = tree.calls.remotes.values();
        remotes
            .filter(|held| matches!(held.plays, Plays::Audio(..)) && held.stopper.is_some())
            .filter(|held| held.standing.unsupported.is_none())
            .count()
    });
    assert_eq!(playing, 17);
}

#[gpui_kit::test]
fn the_speaker_a_call_picked_ends_with_it(cx: &mut gpui_kit::TestAppContext) {
    let speaks = vec![voice("voice/1".into(), Some(SPEAKER))];
    let (tree, native) = drawn(speaks, cx);
    native.cx.update(|cx| {
        tree.update(cx, |tree, cx| {
            tree.replace(holder(Vec::new()), &[], cx);
            assert!(tree.calls.remotes.is_empty());
            assert_eq!(
                tree.calls.named.moved_output(&None),
                Pick::default(),
                "the next call opens on the last one's"
            );
        })
    });
}

/// A number no piece is given, so that nothing but the test tells of the one that takes it.
const ALONE: u64 = u64::MAX;

const RED: u32 = 0xff0000;
const BLUE: u32 = 0x0000ff;

fn track(name: &str) -> LiveTrack {
    LiveTrack {
        room: "lobby".into(),
        name: name.into(),
    }
}

fn ring(name: &str) -> wire::Node {
    let filled = |colour| div().bg(gpui_kit::rgb(colour)).style().clone();
    let mut look = div().w(px(40.)).h(px(40.)).bg(gpui_kit::rgb(RED));
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("ring".into())),
        style: crate::render::test_style(look.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                follows: Some(wire::Follows {
                    pose: wire::Pose {
                        style: Some(crate::render::test_style(filled(BLUE))),
                        ..Default::default()
                    },
                    scroll: None,
                    voice: Some(track(name)),
                    plays: None,
                }),
                ..Default::default()
            })),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

fn drawn_again(native: &mut gpui_kit::VisualTestContext) {
    native.run_until_parked();
    native.update(crate::render::refresh_and_draw);
}

/// A display frame with nothing to draw: whether the ring moved on it.
fn moved(native: &mut gpui_kit::VisualTestContext) -> bool {
    native.update(|window, cx| window.simulate_motion(cx))
}

fn ring_is(colour: u32, native: &mut gpui_kit::VisualTestContext) -> bool {
    let grounds: Vec<gpui_kit::Rgba> = native.update(|window, _| {
        let quads = window.painted_quads().into_iter();
        let solid = quads.filter_map(|quad| quad.background.as_solid());
        solid.map(gpui_kit::Rgba::from).collect()
    });
    let wanted = gpui_kit::rgb(colour);
    grounds.iter().any(|ground| {
        (ground.r - wanted.r).abs() < 0.01 && (ground.b - wanted.b).abs() < 0.01 && ground.a > 0.99
    })
}

fn ring_beside_a_voice(
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext, Arc<Loudness>) {
    let pieces = vec![ring("voice/1"), voice("voice/1".into(), None)];
    let (tree, mut native) = drawn(pieces, cx);
    let loudness = Arc::new(Loudness::default());
    tree.update(&mut native, |tree, _| {
        let remote = tree.calls.remotes.values_mut().next().unwrap();
        remote.piece = ALONE;
        remote.standing = heard_live();
        if let Plays::Audio(_, heard) = &mut remote.plays {
            *heard = loudness.clone();
        }
    });
    (tree, native, loudness)
}

/// How often the ring was drawn, which is a view of its own beside its pane.
fn ring_draws(tree: &Entity<ViewTree>, native: &gpui_kit::VisualTestContext) -> u64 {
    tree.read_with(native, |tree, cx| {
        let ring = wire::ElementIdWire::Name("ring".into());
        let mut owners = tree.boundary_renders(cx).into_iter();
        let own = owners.find(|(path, _)| path.last() == Some(&ring));
        own.expect("the ring keeps its own drawing").1
    })
}

fn says(speaking: bool, tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) {
    let before = ring_draws(tree, native);
    tree.update(native, |tree, cx| {
        tree.call_told(ALONE, News::Speaking(speaking), cx)
    });
    native.run_until_parked();
    assert_eq!(ring_draws(tree, native), before + 1, "drawn again, once");
}

#[gpui_kit::test]
fn a_ring_follows_a_voice_while_it_speaks_and_no_level_draws_its_pane_again(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native, loudness) = ring_beside_a_voice(cx);
    loudness.hear(1.);
    drawn_again(&mut native);
    assert!(ring_is(RED, &mut native) && !moved(&mut native), "unspoken");

    says(true, &tree, &mut native);
    assert!(ring_is(BLUE, &mut native), "as loud as can be");
    let before = tree.read_with(&native, |tree, _| tree.renders);
    for _ in 0..7 {
        loudness.hear(0.);
    }
    let mut heard = |colour: u32| {
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(34));
        moved(&mut native) && ring_is(colour, &mut native)
    };
    assert!(heard(RED), "the voice falls silent between two words");
    loudness.hear(1.);
    assert!(heard(BLUE), "and is loud again");
    native.run_until_parked();
    let after = tree.read_with(&native, |tree, _| tree.renders);
    assert_eq!(after, before, "a level drew the pane");

    says(false, &tree, &mut native);
    assert!(ring_is(RED, &mut native) && !moved(&mut native), "silent");

    native.update(|_, cx| cx.set_reduce_motion(true));
    let still = ring_draws(&tree, &native);
    tree.update(&mut native, |tree, cx| {
        tree.call_told(ALONE, News::Speaking(true), cx)
    });
    native.run_until_parked();
    assert!(
        ring_is(RED, &mut native) && !moved(&mut native),
        "held still"
    );
    assert_eq!(ring_draws(&tree, &native), still, "drawn to stand still");
}

#[gpui_kit::test]
fn a_ring_rests_once_the_voice_it_follows_is_gone(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, loudness) = ring_beside_a_voice(cx);
    loudness.hear(1.);
    says(true, &tree, &mut native);
    assert!(ring_is(BLUE, &mut native));
    arrives(&tree, vec![ring("voice/1")], cx);
    native.run_until_parked();
    assert!(ring_is(RED, &mut native) && !moved(&mut native));
}

#[gpui_kit::test]
fn a_ring_rests_in_the_tree_a_stopped_view_leaves_standing(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, loudness) = ring_beside_a_voice(cx);
    loudness.hear(1.);
    says(true, &tree, &mut native);
    assert!(ring_is(BLUE, &mut native));
    tree.update(&mut native, |tree, cx| tree.release_media(cx));
    native.run_until_parked();
    assert!(ring_is(RED, &mut native) && !moved(&mut native));
}

#[gpui_kit::test]
fn a_ring_follows_the_microphone_that_publishes_its_track_while_it_speaks(
    cx: &mut gpui_kit::TestAppContext,
) {
    let tree = seen_by_no_window(cx);
    arrives(&tree, vec![speaking_as("voice/1", false)], cx);
    let meter = tree.read_with(cx, |tree, _| tree.media_for_test().1.remove(0));
    let says = |speaking, cx: &mut gpui_kit::TestAppContext| {
        meter.update(cx, |meter, cx| {
            let state = ducktape_av::State {
                speaking,
                ..Default::default()
            };
            meter.tell(state, cx)
        });
    };
    let followed = |name: &str, cx: &gpui_kit::TestAppContext| {
        tree.read_with(cx, |tree, cx| tree.loudness(&track(name), cx))
    };
    assert!(followed("voice/1", cx).is_none(), "nothing said yet");
    says(true, cx);
    let heard = followed("voice/1", cx).expect("the microphone speaks");
    let own = meter.read_with(cx, |meter, _| meter.loudness().clone());
    assert!(Arc::ptr_eq(&heard, &own));
    assert!(followed("voice/2", cx).is_none(), "not its track");
    says(false, cx);
    assert!(followed("voice/1", cx).is_none(), "silent");
}

#[gpui_kit::test]
fn a_view_is_told_how_wide_and_tall_the_picture_it_plays_is(cx: &mut gpui_kit::TestAppContext) {
    let mut screen = voice("screen/1".into(), None);
    if let wire::Node::Remote { media, .. } = &mut screen {
        *media = wire::RemoteMedia::Video {
            object_fit: wire::ImageObjectFit::Contain,
        };
    }
    let (tree, mut native) = drawn(vec![screen], cx);
    let told = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let kept = told.clone();
    native
        .update(|_, cx| {
            cx.subscribe(&tree, move |_, event: &wire::Event, _| {
                if let wire::Event::Media { state, .. } = event {
                    kept.borrow_mut().push(state.picture);
                }
            })
        })
        .detach();
    let camera = tree.read_with(&native, |tree, _| {
        match &tree.calls.remotes.values().next().unwrap().plays {
            Plays::Video(camera) => camera.clone(),
            _ => unreachable!("a picture is played"),
        }
    });
    for size in [[1920, 1080], [1280, 800]] {
        camera.update(&mut native, |_, cx| {
            cx.emit(ducktape_av::State {
                picture: Some(size),
                ..Default::default()
            })
        });
        native.run_until_parked();
        assert!(told.borrow().contains(&Some(size)), "{size:?}");
    }
}

fn heard_live() -> Standing {
    let mut standing = Standing::default();
    standing.heard(News::Track(TrackHeard::Up { subscribers: 0 }));
    standing.heard(News::Status(Status::Live));
    standing.heard(News::Speaker(voice::Speaker {
        status: Status::Live,
        instead: false,
    }));
    standing
}

#[test]
fn what_is_wrong_with_the_speaker_is_said_while_it_holds_and_never_as_the_voices_own() {
    let mut standing = heard_live();
    standing.heard(News::Speaking(true));
    assert!(standing.played(Tongue::ENGLISH).speaking);
    let speaker = |status, instead| News::Speaker(voice::Speaker { status, instead });
    standing.heard(speaker(Status::Starting, true));
    let told = standing.played(Tongue::ENGLISH);
    assert!(!told.speaker_problem.is_empty(), "from the first moment");
    assert!(!told.speaking, "nothing sounds yet");
    standing.heard(speaker(Status::Live, true));
    let elsewhere = standing.played(Tongue::ENGLISH);
    assert_eq!(elsewhere.speaker_problem, told.speaker_problem);
    assert!(elsewhere.speaking);
    standing.heard(speaker(Status::NoDevice, true));
    let told = standing.played(Tongue::ENGLISH);
    assert_eq!(told.speaker_problem, "No speaker found.");
    assert_eq!(told.status, wire::MediaStatus::Live, "the voice arrives");
    assert_eq!(told.detail, "");
    standing.heard(speaker(Status::Live, false));
    assert_eq!(standing.played(Tongue::ENGLISH).speaker_problem, "");
}

#[test]
fn what_a_call_says_is_said_in_the_readers_language() {
    let mut standing = heard_live();
    standing.heard(News::Detail(LESS_PICTURE));
    assert_eq!(
        standing.played(Tongue::brought("ko")).detail,
        "화질을 낮춰 보내는 중"
    );
    standing.heard(News::Unsupported(unsent(&VOICE, "no encoder")));
    assert_eq!(
        standing.played(Tongue::brought("ko")).detail,
        "음성을 보내지 못했습니다: no encoder"
    );
    assert_eq!(
        standing.played(Tongue::ENGLISH).detail,
        "no voice sent: no encoder"
    );
}

#[test]
fn a_voice_whose_track_came_back_is_no_longer_gone_before_it_is_heard() {
    let mut standing = heard_live();
    let code = "publisher_gone".into();
    standing.heard(News::Track(TrackHeard::Ended { code }));
    assert_eq!(
        standing.played(Tongue::ENGLISH).status,
        wire::MediaStatus::Gone
    );
    standing.heard(News::Track(TrackHeard::Up { subscribers: 0 }));
    let told = standing.played(Tongue::ENGLISH);
    assert_eq!(told.status, wire::MediaStatus::Starting);
    assert_eq!(told.detail, "");
}
