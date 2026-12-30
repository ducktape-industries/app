//! A picture that its view steers (`wire::Plays`): what the view hears of it, that the last word on it
//! counts wherever it is drawn, where it goes, and what goes along with it.
use super::moves::moving;
use super::*;
use std::time::Duration;
use wire::PlayCommand::{GoOn, GoTo, Hold};

const CARD: u32 = 5;
const LARGE: u32 = 6;
const TENTH: Duration = Duration::from_millis(100);

/// A picture of 64 by 64 with so many frames, each half a second long.
fn gif(frames: u8) -> Vec<u8> {
    let palette = [0, 0, 0, 255, 0, 0, 0, 255, 0, 0, 0, 255];
    let mut encoder = gif::Encoder::new(Vec::new(), 64, 64, &palette).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for shade in 0..frames {
        let frame = gif::Frame {
            width: 64,
            height: 64,
            buffer: vec![shade; 64 * 64].into(),
            delay: 50,
            ..gif::Frame::default()
        };
        encoder.write_frame(&frame).unwrap();
    }
    encoder.into_inner().unwrap()
}

fn picture(id: &str, side: f32, frames: u8, plays: wire::Plays) -> wire::Node {
    wire::Node::Image {
        id: Some(named_id(id)),
        hash: 3079 + u64::from(frames),
        data: Some(wire::ImageData::Encoded(gif(frames))),
        label: None,
        image_style: wire::ImageStyle {
            grayscale: false,
            object_fit: wire::ImageObjectFit::Fill,
        },
        loading: false,
        fallback: false,
        state_children: Vec::new(),
        style: crate::render::test_style(div().w(px(side)).h(px(side)).flex_none().style().clone()),
        interactivity: Default::default(),
        plays: Some(Box::new(plays)),
    }
}

fn told(on_state: u32) -> wire::Plays {
    wire::Plays {
        on_state: Some(on_state),
        ..Default::default()
    }
}

fn asked(on_state: u32, revision: u64, command: wire::PlayCommand) -> wire::Plays {
    wire::Plays {
        revision,
        commands: vec![command],
        ..told(on_state)
    }
}

struct Desk {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
    events: Rc<RefCell<Vec<wire::Event>>>,
    _heard: Subscription,
}

impl Desk {
    fn of(
        children: Vec<wire::Node>,
        reduce_motion: bool,
        cx: &mut gpui_kit::TestAppContext,
    ) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
            ViewTree::new(container("root", children))
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let (events, _heard) = emitted(&tree, &mut native);
        native.update(|window, cx| {
            cx.set_reduce_motion(reduce_motion);
            window.activate_window();
            crate::render::refresh_and_draw(window, cx);
        });
        let mut desk = Self {
            tree,
            native,
            events,
            _heard,
        };
        desk.frames();
        desk
    }

    /// Draws what asks to be drawn, and answers how many frames that took.
    fn frames(&mut self) -> usize {
        let mut taken = 0;
        while taken < 20 {
            self.native.run_until_parked();
            if !self.native.simulate_scheduled_frame() {
                break;
            }
            taken += 1;
        }
        taken
    }

    fn passes(&mut self, tenths: u32) {
        for _ in 0..tenths {
            self.native.executor().advance_clock(TENTH);
            self.frames();
        }
    }

    fn takes(&mut self, children: Vec<wire::Node>) {
        self.tree.update(&mut self.native, |tree, cx| {
            tree.replace(container("root", children), &[], cx)
        });
    }

    fn shows(&mut self, children: Vec<wire::Node>) {
        self.takes(children);
        self.frames();
    }

    /// What the view heard under `handler`: how it plays, the second it is at, and how long it is.
    fn heard(&self, handler: u32) -> Vec<(wire::Playback, u64, u64)> {
        let of_it = |event: &wire::Event| match event {
            wire::Event::Media { handler: to, state } if *to == handler => {
                Some((state.playback.clone(), state.at_ms / 1_000, state.length_ms))
            }
            _ => None,
        };
        self.events.borrow().iter().filter_map(of_it).collect()
    }

    fn playback(&self, handler: u32) -> wire::Playback {
        self.heard(handler).pop().expect("it was told").0
    }

    fn at_ms(&mut self, id: &str) -> u128 {
        let tree = self.tree.clone();
        let reached = self.native.update(|window, cx| {
            let tree = tree.read(cx);
            tree.reached(&named_id(id), window, cx)
        });
        reached.expect("it plays").at.as_millis()
    }
}

#[gpui_kit::test]
fn a_view_hears_each_second_of_a_picture_that_moves_and_nothing_of_one_that_stands_still(
    cx: &mut gpui_kit::TestAppContext,
) {
    use wire::Playback::Playing;
    let children = vec![
        picture("card", 30., 4, told(CARD)),
        picture("still", 30., 1, told(LARGE)),
    ];
    let mut desk = Desk::of(children, false, cx);
    assert_eq!(desk.heard(CARD), [(Playing, 0, 2_000)]);
    desk.passes(15);
    assert_eq!(desk.heard(CARD), [(Playing, 0, 2_000), (Playing, 1, 2_000)]);
    desk.passes(10);
    assert_eq!(desk.heard(CARD).last(), Some(&(Playing, 0, 2_000)));
    assert!(desk.heard(LARGE).is_empty());
}

#[gpui_kit::test]
fn a_picture_moves_under_reduce_motion_where_the_person_asked_for_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    use wire::Playback::{Idle, Playing};
    let card = |plays| vec![picture("card", 30., 4, plays)];
    let mut desk = Desk::of(card(told(CARD)), true, cx);
    desk.passes(12);
    assert_eq!(desk.heard(CARD), [(Idle, 0, 2_000)]);
    desk.shows(card(asked(CARD, 1, GoOn)));
    desk.passes(12);
    let heard = [(Idle, 0, 2_000), (Playing, 0, 2_000), (Playing, 1, 2_000)];
    assert_eq!(desk.heard(CARD), heard);
}

#[gpui_kit::test]
fn the_last_word_on_a_picture_counts_wherever_it_is_drawn(cx: &mut gpui_kit::TestAppContext) {
    use wire::Playback::{Idle, Playing};
    let card = |plays| picture("card", 10., 4, plays);
    let large = |plays| picture("large", 60., 4, plays);
    let heard = |desk: &Desk| [desk.playback(CARD), desk.playback(LARGE)];
    let mut desk = Desk::of(vec![card(told(CARD))], false, cx);
    desk.shows(vec![card(asked(CARD, 1, Hold))]);
    desk.shows(vec![large(told(LARGE))]);
    assert_eq!(heard(&desk), [Idle, Idle], "held in its card, it opens so");
    let stood = desk.at_ms("large");
    desk.passes(3);
    assert_eq!(desk.at_ms("large"), stood);

    desk.shows(vec![card(told(CARD)), large(asked(LARGE, 1, GoOn))]);
    assert_eq!(heard(&desk), [Playing, Playing], "the last word counts");
    desk.shows(vec![card(told(CARD)), large(asked(LARGE, 2, Hold))]);
    assert_eq!(heard(&desk), [Idle, Idle]);
    desk.shows(vec![card(told(CARD))]);
    desk.passes(3);
    assert_eq!(desk.playback(CARD), Idle, "and when that place is gone");
}

#[gpui_kit::test]
fn a_picture_goes_once_to_where_it_is_sent_and_is_there_at_every_size(
    cx: &mut gpui_kit::TestAppContext,
) {
    let shown = |side, plays| vec![picture("card", side, 4, plays)];
    let mut desk = Desk::of(shown(10., told(CARD)), false, cx);
    desk.shows(shown(10., asked(CARD, 1, Hold)));
    desk.takes(shown(10., asked(CARD, 2, GoTo { at_ms: 1_200 })));
    let said = wire::Plays {
        revision: 2,
        ..told(CARD)
    };
    desk.shows(shown(10., said.clone()));
    assert_eq!(
        desk.at_ms("card"),
        1_200,
        "nobody drew the frame that said so"
    );
    desk.shows(shown(60., said));
    assert_eq!(desk.at_ms("card"), 1_200, "decoded anew for a larger box");
    desk.shows(shown(60., asked(CARD, 3, GoTo { at_ms: 9_000 })));
    assert_eq!(desk.at_ms("card"), 2_000, "no further than its end");
}

#[gpui_kit::test]
fn a_picture_that_stands_goes_elsewhere_in_another_window_too_and_the_view_there_hears_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let card = |plays| vec![picture("card", 10., 4, plays)];
    let large = vec![picture("large", 60., 4, told(LARGE))];
    let mut here = Desk::of(card(told(CARD)), true, cx);
    let mut there = Desk::of(large, true, cx);
    here.shows(card(asked(CARD, 1, GoTo { at_ms: 1_200 })));
    there.frames();
    let now = (wire::Playback::Idle, 1, 2_000);
    assert_eq!(there.heard(LARGE).last(), Some(&now));
}

#[gpui_kit::test]
fn a_picture_opened_large_goes_on_from_where_it_is(cx: &mut gpui_kit::TestAppContext) {
    let card = || picture("card", 10., 4, told(CARD));
    let large = || picture("large", 60., 4, told(LARGE));
    let mut desk = Desk::of(vec![card()], false, cx);
    for _ in 0..2 {
        desk.passes(7);
        desk.shows(vec![card(), large()]);
        let (small, whole) = (desk.at_ms("card"), desk.at_ms("large"));
        assert!(small > 0 && small.abs_diff(whole) <= 1, "{small} {whole}");
        desk.shows(vec![card()]);
    }
}

fn left_along_the_way(desk: &mut Desk) -> f32 {
    let bar: gpui_kit::Hsla = gpui_kit::rgb(0xff0000).into();
    desk.native.update(|window, _| {
        let quads = window.painted_quads();
        let bar = quads.iter().find(|quad| quad.background == bar.into());
        bar.expect("the bar").bounds.origin.x.0 / window.scale_factor()
    })
}

#[gpui_kit::test]
fn what_goes_along_with_a_picture_is_as_far_as_that_and_rests_with_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let shown = |plays| {
        let at_its_end = div().left(gpui_kit::relative(1.)).style().clone();
        let along = wire::Motion {
            follows: Some(wire::Follows {
                pose: wire::Pose {
                    style: Some(crate::render::test_style(at_its_end)),
                    ..Default::default()
                },
                plays: Some(named_id("card")),
                ..Default::default()
            }),
            ..Default::default()
        };
        let bar = div()
            .absolute()
            .top_0()
            .left(gpui_kit::relative(0.))
            .size_full()
            .bg(rgb(0xff0000));
        let way = div().relative().w(px(100.)).h(px(4.)).style().clone();
        let bar = moving("bar", bar, along, Vec::new());
        let way = container_with_style("way", way, [bar]);
        vec![picture("card", 30., 4, plays), way]
    };
    let mut desk = Desk::of(shown(asked(CARD, 1, Hold)), false, cx);
    desk.shows(shown(asked(CARD, 2, GoTo { at_ms: 500 })));
    assert_eq!(left_along_the_way(&mut desk), 25.);
    desk.shows(shown(asked(CARD, 3, GoTo { at_ms: 1_000 })));
    assert_eq!(left_along_the_way(&mut desk), 50.);
    desk.native.executor().advance_clock(TENTH);
    assert_eq!(desk.frames(), 0, "it goes nowhere while the picture stands");
    desk.shows(shown(asked(CARD, 4, GoOn)));
    desk.passes(5);
    let left = left_along_the_way(&mut desk);
    assert!((74. ..=76.).contains(&left), "{left}");
}
