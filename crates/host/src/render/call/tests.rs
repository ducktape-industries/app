//! A call's pieces at their own edge: what a tree opens for each one, and what each one says.
use ducktape_av::choice::Pick;
use gpui_kit::px;

use super::*;
use crate::runtime::devices::{self, Device};

const SPEAKER: &str = "no-such-speaker";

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
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("call".into())),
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

fn speaking_as(name: &str, muted: bool) -> wire::Node {
    wire::Node::Microphone {
        id: wire::ElementIdWire::Name("mic".into()),
        style: crate::render::plain_style(),
        device: Some("no-such-microphone".into()),
        output: None,
        monitor: false,
        revision: 0,
        commands: Vec::new(),
        on_state: None,
        publish: Some(LiveTrack {
            room: "lobby".into(),
            name: name.into(),
        }),
        muted,
        on_level: None,
    }
}

#[gpui_kit::test]
fn whoever_joins_a_call_nobody_is_looking_at_is_heard(cx: &mut gpui_kit::TestAppContext) {
    let tree = seen_by_no_window(cx);
    let heard = |cx: &gpui_kit::TestAppContext| {
        tree.read_with(cx, |tree, _| {
            let plays = |held: &&Remote| matches!(held.plays, Plays::Audio(_));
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

#[gpui_kit::test]
fn the_seventeenth_voice_of_a_call_plays_as_the_first_does(cx: &mut gpui_kit::TestAppContext) {
    let everyone = (0..17).map(|nth| voice(format!("voice/{nth}"), None));
    let (tree, native) = drawn(everyone.collect(), cx);
    let playing = tree.read_with(&native, |tree, _| {
        let remotes = tree.calls.remotes.values();
        remotes
            .filter(|held| matches!(held.plays, Plays::Audio(_)) && held.stopper.is_some())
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
    assert!(standing.played(Tongue::English).speaking);
    let speaker = |status, instead| News::Speaker(voice::Speaker { status, instead });
    standing.heard(speaker(Status::Starting, true));
    let told = standing.played(Tongue::English);
    assert!(!told.speaker_problem.is_empty(), "from the first moment");
    assert!(!told.speaking, "nothing sounds yet");
    standing.heard(speaker(Status::Live, true));
    let elsewhere = standing.played(Tongue::English);
    assert_eq!(elsewhere.speaker_problem, told.speaker_problem);
    assert!(elsewhere.speaking);
    standing.heard(speaker(Status::NoDevice, true));
    let told = standing.played(Tongue::English);
    assert_eq!(told.speaker_problem, "No speaker found.");
    assert_eq!(told.status, wire::MediaStatus::Live, "the voice arrives");
    assert_eq!(told.detail, "");
    standing.heard(speaker(Status::Live, false));
    assert_eq!(standing.played(Tongue::English).speaker_problem, "");
}

#[test]
fn what_a_call_says_is_said_in_the_readers_language() {
    let mut standing = heard_live();
    standing.heard(News::Detail(LESS_PICTURE.into()));
    assert_eq!(
        standing.played(Tongue::Korean).detail,
        "화질을 낮춰 보내는 중"
    );
    standing.heard(News::Unsupported(unsent(VOICE, "no encoder")));
    assert_eq!(
        standing.played(Tongue::Korean).detail,
        "음성을 보내지 못했습니다: no encoder"
    );
    assert_eq!(
        standing.played(Tongue::English).detail,
        "no voice sent: no encoder"
    );
}

#[test]
fn a_voice_whose_track_came_back_is_no_longer_gone_before_it_is_heard() {
    let mut standing = heard_live();
    let code = "publisher_gone".into();
    standing.heard(News::Track(TrackHeard::Ended { code }));
    assert_eq!(
        standing.played(Tongue::English).status,
        wire::MediaStatus::Gone
    );
    standing.heard(News::Track(TrackHeard::Up { subscribers: 0 }));
    let told = standing.played(Tongue::English);
    assert_eq!(told.status, wire::MediaStatus::Starting);
    assert_eq!(told.detail, "");
}
