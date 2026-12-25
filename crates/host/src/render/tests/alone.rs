//! What is drawn and shown of a window in which one thing moves or changes.

use super::moves::{following, moving, talk_of};
use super::*;
use crate::perf::draws::told::{drawn_for, listen};
use crate::runtime::Touched;
use gpui_kit::{Bounds, ScaledPixels, VisualTestContext};
use std::time::Duration;

fn within(shown: Vec<Bounds<ScaledPixels>>, place: Bounds<gpui_kit::Pixels>, said: &str) {
    assert!(!shown.is_empty(), "{said}: nothing was shown");
    let place = place.dilate(px(2.)).scale(2.);
    for region in shown {
        let union = region.union(&place);
        assert_eq!(union, place, "{said}: {region:?} was shown");
    }
}

fn stands_as_drawn_whole(native: &mut VisualTestContext, said: &str) {
    let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
    assert!(unlike.is_empty(), "{said}: {unlike:#?}");
}

fn renders(tree: &Entity<ViewTree>, native: &VisualTestContext) -> u64 {
    tree.read_with(native, |tree, _| tree.renders)
}

pub(super) fn display_frames(count: usize, native: &VisualTestContext) {
    for _ in 0..count {
        native.executor().advance_clock(Duration::from_micros(8334));
        native.run_until_parked();
        native.simulate_scheduled_frame();
    }
}

pub(super) fn seated(
    root: wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(root)))
    });
    let seat = window.root(cx).unwrap();
    let tree = seat.read_with(cx, |seat, _| seat.0.clone());
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    native.update(|window, _| window.activate_window());
    display_frames(4, &native);
    native.take_shown();
    (tree, native)
}

pub(super) fn painted(native: &mut VisualTestContext, colour: u32) -> Bounds<gpui_kit::Pixels> {
    let quads = native.update(|window, _| window.painted_quads());
    let quad = (quads.iter())
        .find(|quad| quad.background.as_solid() == Some(gpui_kit::rgb(colour).into()))
        .expect("the box is painted");
    quad.bounds.map(|side| px(side.0 / 2.))
}

pub(super) fn page(answer: &str) -> wire::Node {
    let row = |key: &str, colour: u32, said: &str| {
        let look = div().w_full().bg(gpui_kit::rgb(colour)).style().clone();
        container_with_style(key, look, [text(&format!("{key}-text"), said)])
    };
    let rows = vec![
        row("asked", 0x112233, "why"),
        row("answer", 0x445566, answer),
    ];
    let list = wire::Node::List {
        id: named_id("messages"),
        path: vec![named_id("page"), named_id("messages")],
        item_count: rows.len(),
        alignment: wire::ListAlignment::Top,
        overdraw: 0.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: false,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().w_full().h(px(120.)).style().clone()),
        interactivity: Default::default(),
        children: rows,
    };
    container_with_style(
        "page",
        div().size_full().flex().flex_col().style().clone(),
        [text("title", "room"), list, input("composer", false, false)],
    )
}

#[gpui_kit::test]
fn an_answer_that_grows_is_drawn_alone_and_its_list_only_as_it_takes_another_line(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = seated(page("one"), cx);
    let before = renders(&tree, &native);
    let one_line = painted(&mut native, 0x445566);
    let mut answered = |answer: &str| {
        let touched = Touched::At(vec![vec![1, 1]]);
        native.update(|_, cx| {
            tree.update(cx, |tree, cx| {
                tree.replace_touched(page(answer), &[], touched, cx)
            })
        });
        native.run_until_parked();
        display_frames(1, &native);
        let shown = native.take_shown();
        stands_as_drawn_whole(&mut native, answer);
        let drawn = renders(&tree, &native);
        display_frames(1, &native);
        native.take_shown();
        (shown, painted(&mut native, 0x445566), drawn)
    };

    let (shown, stands, drawn) = answered("one two");
    assert_eq!(stands, one_line);
    within(shown, one_line, "a word on the same line");
    assert_eq!(
        drawn,
        before + 1,
        "the pane rendered other than to be compared"
    );

    let (shown, stands, drawn) = answered(&"one two ".repeat(9));
    assert!(stands.size.height > one_line.size.height);
    let list = Bounds::new(
        point(px(0.), one_line.top() - one_line.size.height),
        size(px(300.), px(120.)),
    );
    within(shown, list, "another line");
    assert_eq!(
        drawn,
        before + 2,
        "the pane rendered other than to be compared"
    );
}

#[gpui_kit::test]
fn a_letter_typed_shows_its_field_and_no_more(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| {
        super::floating::Pane(cx.new(|_| ViewTree::new(page("one"))))
    });
    let pane = window.root(cx).unwrap();
    let tree = pane.read_with(cx, |pane, _| pane.0.clone());
    let mut native = VisualTestContext::from_window(window.into(), cx);
    let field = native.update(|window, cx| {
        window.activate_window();
        crate::render::refresh_and_draw(window, cx);
        let field = tree.read(cx).first_input_for_test().expect("a field");
        field.update(cx, |field, cx| field.focus(window, cx));
        field
    });
    native.update(|_, cx| listen(cx));
    display_frames(4, &native);
    native.simulate_input("a");
    display_frames(4, &native);
    native.take_shown();
    drawn_for("text");
    let before = renders(&tree, &native);
    let list_ends = painted(&mut native, 0x112233).top() + px(120.);
    native.simulate_input("b");
    display_frames(1, &native);
    let place = Bounds::from_corners(point(px(0.), list_ends), point(px(300.), px(200.)));
    within(native.take_shown(), place, "a letter");
    let typed = drawn_for("text");
    assert!(!typed.is_empty(), "the letter is said to be typed");
    assert!(typed.iter().all(Option::is_none), "{typed:?}");
    assert_eq!(renders(&tree, &native), before);
    let holds = field.read_with(&native, |field, _| field.value().to_string());
    assert!(holds.ends_with("ab"), "{holds}");
    stands_as_drawn_whole(&mut native, "a letter");
}

#[gpui_kit::test]
fn a_mark_that_moves_shows_its_own_place_and_no_more(cx: &mut gpui_kit::TestAppContext) {
    let styled = |style: gpui_kit::StyleRefinement| wire::Pose {
        style: Some(crate::render::test_style(style)),
        ..Default::default()
    };
    let poses = [
        (
            "turns",
            wire::Pose {
                rotate_turns: Some(1.),
                ..Default::default()
            },
        ),
        (
            "grows",
            wire::Pose {
                scale: Some(1.4),
                ..Default::default()
            },
        ),
        (
            "slides",
            wire::Pose {
                translate: Some([8., 8.]),
                ..Default::default()
            },
        ),
        ("fades", styled(div().opacity(0.2).style().clone())),
        (
            "dims",
            styled(div().bg(gpui_kit::rgb(0x000000)).style().clone()),
        ),
    ];
    for (said, pose) in poses {
        let look = div()
            .absolute()
            .left(px(100.))
            .top(px(80.))
            .size(px(40.))
            .bg(gpui_kit::rgb(0x112233));
        let mut mark = container_with_style("mark", { look }.style().clone(), []);
        let wire::Node::Container(own) = &mut mark else {
            unreachable!("a mark is a container");
        };
        own.interactivity = Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                repeat: Some(wire::Repeat {
                    pose,
                    timing: wire::Timing {
                        duration_ms: 300,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            })),
            ..Default::default()
        }));
        let root = container_with_style(
            "root",
            div().size_full().style().clone(),
            [text("said", "at work"), mark],
        );
        let (tree, mut native) = seated(root, cx);
        let before = renders(&tree, &native);
        display_frames(40, &native);
        let place = Bounds::new(point(px(91.), px(71.)), size(px(58.), px(58.)));
        within(native.take_shown(), place, said);
        assert_eq!(renders(&tree, &native), before, "{said}: the pane rendered");
        stands_as_drawn_whole(&mut native, said);
    }
}

fn comes_and_changes(key: &str, colour: u32) -> wire::Node {
    let timing = wire::Timing {
        duration_ms: 300,
        ..Default::default()
    };
    let unseen = wire::Pose {
        style: Some(crate::render::test_style(div().opacity(0.).style().clone())),
        ..Default::default()
    };
    let look = div().w_full().h(px(20.)).bg(gpui_kit::rgb(colour));
    let mut row = container_with_style(key, { look }.style().clone(), []);
    let wire::Node::Container(own) = &mut row else {
        unreachable!("a row is a container");
    };
    own.interactivity = Some(Box::new(wire::Interactivity {
        motion: Some(Box::new(wire::Motion {
            enter: Some(wire::Enter {
                pose: unseen,
                timing: timing.clone(),
                joining: false,
            }),
            change: Some(timing),
            ..Default::default()
        })),
        ..Default::default()
    }));
    row
}

#[gpui_kit::test]
fn a_row_that_comes_or_changes_shows_its_own_place_on_its_way(cx: &mut gpui_kit::TestAppContext) {
    let page = |rows: &[(&str, u32)]| {
        let rows = rows
            .iter()
            .map(|(key, colour)| comes_and_changes(key, *colour));
        let look = div().w_full().h(px(120.)).flex().flex_col();
        let rows = container_with_style("rows", { look }.style().clone(), rows);
        let look = div().size_full().flex().flex_col();
        container_with_style(
            "page",
            { look }.style().clone(),
            [text("title", "now"), rows],
        )
    };
    let (first, second, third) = (
        ("first", 0x112233),
        ("second", 0x334455),
        ("third", 0x556677),
    );
    let (tree, mut native) = seated(page(&[first, second]), cx);
    display_frames(60, &native);
    native.take_shown();
    let top = painted(&mut native, 0x112233);
    let steps = [
        (
            "another look",
            page(&[first, ("second", 0x99aabb)]),
            vec![1, 1],
            1.,
        ),
        (
            "another row",
            page(&[first, ("second", 0x99aabb), third]),
            vec![1],
            2.,
        ),
    ];
    for (said, root, touched, nth) in steps {
        let before = renders(&tree, &native);
        native.update(|_, cx| {
            tree.update(cx, |tree, cx| {
                tree.replace_touched(root, &[], Touched::At(vec![touched]), cx)
            })
        });
        native.run_until_parked();
        display_frames(2, &native);
        native.take_shown();
        display_frames(20, &native);
        let place = top + point(px(0.), px(20. * nth));
        within(native.take_shown(), place, said);
        display_frames(30, &native);
        native.take_shown();
        display_frames(10, &native);
        assert_eq!(native.take_shown(), [], "{said}: shown once it is there");
        assert_eq!(renders(&tree, &native), before, "{said}: the pane rendered");
        stands_as_drawn_whole(&mut native, said);
        native.take_shown();
    }
}

#[gpui_kit::test]
fn a_look_follows_a_list_that_opens_at_its_end_with_nothing_else_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    let look = div().w(px(80.)).h(px(60.)).bg(gpui_kit::rgb(0x112233));
    let follows = following("talk", Some(50.), false);
    let head = moving("head", look, follows, Vec::new());
    let row = |at: usize| {
        let look = div().h(px(60.));
        moving(&format!("row-{at}"), look, Default::default(), Vec::new())
    };
    let look = div().w_full().h(px(200.));
    let mut talk = talk_of(
        (0..30).map(row).collect(),
        wire::ListSizingBehavior::Auto,
        look,
    );
    if let wire::Node::List { alignment, .. } = &mut talk {
        *alignment = wire::ListAlignment::Bottom;
    }
    cx.update(gpui_kit::init);
    let root = container("root", [head, talk]);
    let window = cx.open_window(size(px(300.), px(400.)), |_, _| ViewTree::new(root));
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.run_until_parked();
    assert_eq!(painted(&mut native, 0x112233).size.height, px(20.));
}

#[gpui_kit::test]
fn a_row_drawn_alone_follows_its_list_to_where_the_layout_left_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let page = |said: &str, below: f32| {
        let look = div().w(px(80.)).h(px(60.)).bg(gpui_kit::rgb(0x112233));
        let follows = following("talk", Some(50.), false);
        let picture = moving("picture", look, follows, Vec::new());
        let held = vec![picture, text("words", said)];
        let first = moving("first", div().h(px(100.)), Default::default(), held);
        let last = moving("last", div().h(px(below)), Default::default(), Vec::new());
        let look = div().w_full().h(px(200.));
        let talk = talk_of(vec![first, last], wire::ListSizingBehavior::Auto, look);
        container("root", [talk])
    };
    let (tree, mut native) = seated(page("one", 300.), cx);
    let over_the_list = point(px(20.), px(150.));
    native.simulate_mouse_move(over_the_list, None, Default::default());
    native.simulate_event(gpui_kit::ScrollEvent {
        position: over_the_list,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-25.))),
        ..Default::default()
    });
    display_frames(2, &native);
    let tall = painted(&mut native, 0x112233).size.height;
    assert_eq!(tall, px(40.), "25 of the way of 50 gone");

    for (words, touched) in [("one", vec![0, 1]), ("two", vec![0, 0])] {
        let root = page(words, 110.);
        native.update(|_, cx| {
            tree.update(cx, |tree, cx| {
                tree.replace_touched(root, &[], Touched::At(vec![touched]), cx)
            })
        });
        native.run_until_parked();
        display_frames(1, &native);
    }
    let tall = painted(&mut native, 0x112233).size.height;
    assert_eq!(tall, px(52.), "10 gone, all that the shorter rows leave");
}
