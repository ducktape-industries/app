//! What is drawn and shown of a window in which one thing moves or changes.

use super::moves::{following, moving, talk_of};
use super::*;
use crate::perf::draws::told::{drawn, drawn_for, listen};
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
        native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(page(answer), &[], cx)));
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
        super::typed::Pane(cx.new(|_| ViewTree::new(page("one"))))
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
fn a_field_that_has_the_keys_grows_and_is_moved_with_no_drawing_of_the_window(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::EntityInputHandler as _;

    let room = |title: &str| {
        let mut room = page("one");
        let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut room else {
            unreachable!("a page is a container")
        };
        let look = div().w_full().flex_none().style().clone();
        children[0] = text("title", title);
        children[2] = area("composer", None, "", look);
        room
    };
    let (tree, mut native) = seated(room("room"), cx);
    let composer = native.update(|_, cx| super::field_height::areas(&tree, cx).swap_remove(0));
    native.update(|window, cx| composer.update(cx, |composer, cx| composer.focus(window, cx)));
    display_frames(4, &native);
    let stands = |native: &VisualTestContext| {
        composer.read_with(native, |composer, _| composer.input_bounds())
    };
    let before = (renders(&tree, &native), stands(&native));
    let wholes = || {
        let told = drawn();
        assert!(!told.is_empty(), "nothing was drawn");
        told.iter()
            .filter_map(|told| told.whole)
            .collect::<Vec<_>>()
    };
    native.update(|_, cx| listen(cx));
    drawn();

    native.update(|window, cx| {
        composer.update(cx, |composer, cx| {
            composer.replace_text_in_range(None, "one\ntwo", window, cx);
        })
    });
    native.run_until_parked();
    display_frames(4, &native);
    let grown = stands(&native);
    assert_eq!(grown.top(), before.1.top());
    assert!(grown.size.height > before.1.size.height, "{grown:?}");
    assert_eq!(
        renders(&tree, &native),
        before.0 + 1,
        "a line more is laid out by the nearest around that keeps its size, once"
    );
    assert_eq!(wholes(), [], "a line more drew the window");
    stands_as_drawn_whole(&mut native, "a line more");

    drawn();
    let taller = room("room\nof two lines");
    native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(taller, &[], cx)));
    native.run_until_parked();
    display_frames(4, &native);
    assert!(stands(&native).top() > grown.top(), "what is over it grew");
    assert_eq!(wholes(), [], "what is over it grew and drew the window");
    stands_as_drawn_whole(&mut native, "what is over it grew");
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
        ("another look", page(&[first, ("second", 0x99aabb)]), 1.),
        (
            "another row",
            page(&[first, ("second", 0x99aabb), third]),
            2.,
        ),
    ];
    for (said, root, nth) in steps {
        let before = renders(&tree, &native);
        native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(root, &[], cx)));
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

/// A page with a row that holds a square, in `boxes` more boxes that look as the row does, and a
/// square under it.
fn in_boxes_like_the_row(boxes: usize) -> wire::Node {
    let look = || div().pt(px(5.)).style().clone();
    let square = |key: &str, colour: u32| {
        let look = div().size(px(20.)).bg(gpui_kit::rgb(colour));
        container_with_style(key, { look }.style().clone(), [])
    };
    let held = (0..boxes).fold(square("held", 0x112233), |held, _| {
        wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(look()),
            interactivity: Default::default(),
            children: vec![held],
        })
    });
    let row = container_with_style("row", look(), [held]);
    let look = div().size_full().flex().flex_col();
    container_with_style(
        "page",
        { look }.style().clone(),
        [row, square("under", 0x445566)],
    )
}

#[gpui_kit::test]
fn a_box_that_comes_to_hold_others_like_it_or_lets_them_go_stands_where_it_stood(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = seated(in_boxes_like_the_row(0), cx);
    for boxes in [1, 0, 2, 1, 0] {
        let root = in_boxes_like_the_row(boxes);
        native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(root, &[], cx)));
        native.run_until_parked();
        display_frames(1, &native);
        let room = px(5. * (boxes + 1) as f32);
        let tops = [0x112233, 0x445566].map(|colour| painted(&mut native, colour).top());
        assert_eq!(tops, [room, room + px(20.)], "in {boxes} more");
        stands_as_drawn_whole(&mut native, &format!("in {boxes} more"));
    }
}

fn rolls(key: &str, colour: u32, holds: Vec<wire::Node>) -> wire::Node {
    let timing = wire::Timing {
        duration_ms: 300,
        ..Default::default()
    };
    let unseen = |below: f32| wire::Pose {
        style: Some(crate::render::test_style(div().opacity(0.).style().clone())),
        translate: Some([0., below]),
        ..Default::default()
    };
    let motion = wire::Motion {
        enter: Some(wire::Enter {
            pose: unseen(20.),
            timing: timing.clone(),
            joining: false,
        }),
        exit: Some(wire::Exit {
            pose: unseen(-20.),
            timing: timing.clone(),
            dust: false,
        }),
        moves: Some(wire::Moves {
            timing,
            ..Default::default()
        }),
        ..Default::default()
    };
    let look = div().w_full().h(px(20.)).bg(gpui_kit::rgb(colour));
    moving(key, look, motion, holds)
}

fn rolled(rows: [wire::Node; 3]) -> wire::Node {
    let look = div().w_full().h(px(60.)).flex().flex_col();
    let rows = container_with_style("rows", { look }.style().clone(), rows);
    let look = div().size_full().flex().flex_col();
    let look = { look }.style().clone();
    container_with_style("page", look, [rows, text("under", "workspace")])
}

#[gpui_kit::test]
fn a_line_that_rolls_in_beside_the_panes_draws_nothing_but_the_lines(
    cx: &mut gpui_kit::TestAppContext,
) {
    let lines = [
        ("first", 0x112233),
        ("second", 0x334455),
        ("third", 0x556677),
        ("fourth", 0x778899),
        ("fifth", 0x99aabb),
        ("sixth", 0xbbccdd),
    ];
    let page = |from: usize| {
        rolled([0, 1, 2].map(|line| {
            let (key, colour) = lines[from + line];
            rolls(key, colour, Vec::new())
        }))
    };
    let (tree, mut native) = seated(page(0), cx);
    tree.update(&mut native, |tree, cx| tree.set_over_window(true, cx));
    display_frames(60, &native);
    native.update(|_, cx| listen(cx));

    let roll = |to: usize, native: &mut VisualTestContext| {
        let before = renders(&tree, native);
        drawn();
        native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(page(to), &[], cx)));
        native.run_until_parked();
        display_frames(60, native);
        let on_its_way = drawn();
        assert!(on_its_way.len() > 10, "it comes at once: {on_its_way:?}");
        let whole: Vec<_> = on_its_way.iter().filter_map(|told| told.whole).collect();
        assert_eq!(whole, [], "the window was drawn");
        assert_eq!(
            renders(&tree, native),
            before + 1,
            "the tree is drawn for the line that leaves, and not again on its way"
        );
    };
    let unlike =
        |native: &mut VisualTestContext| native.update(|window, cx| window.unlike_drawn_whole(cx));

    roll(1, &mut native);
    let left = unlike(&mut native);
    assert!(
        left.iter().all(|unlike| unlike.starts_with("holds")),
        "the line that left leaves its empty place and nothing else: {left:#?}"
    );
    roll(2, &mut native);
    roll(3, &mut native);
    assert_eq!(
        unlike(&mut native),
        left,
        "each line that leaves takes the empty place of the one before it"
    );
}

#[gpui_kit::test]
fn a_line_that_left_takes_no_drag_and_no_drawing_of_the_tree_to_let_go(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let page = |rows: [&str; 3]| {
        rolled(rows.map(|key| {
            let mut look = div().size_full().flex();
            look.style().overflow.x = Some(gpui_kit::Overflow::Scroll);
            let long = div().flex_none().w(px(1000.)).h_full();
            let long = container_with_style("long", { long }.style().clone(), []);
            let wide = container_with_style("wide", look.style().clone(), [long]);
            rolls(key, 0x112233, vec![wide])
        }))
    };
    let (tree, mut native) = seated(page(["first", "second", "third"]), cx);
    display_frames(60, &native);
    let drags = |native: &mut VisualTestContext| {
        native.update(|window, cx| tree.read(cx).sideways(window, cx).len())
    };
    assert_eq!(drags(&mut native), 3);
    let before = renders(&tree, &native);

    let next = page(["second", "third", "fourth"]);
    native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(next, &[], cx)));
    native.run_until_parked();
    display_frames(4, &native);
    assert_eq!(drags(&mut native), 4, "it is drawn on its way");
    display_frames(60, &native);
    assert_eq!(
        drags(&mut native),
        3,
        "a drag over what nobody sees is a swipe"
    );
    assert_eq!(renders(&tree, &native), before + 1);
    crate::contract::testing::touch_first_for_test(false);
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

    for words in ["one", "two"] {
        let root = page(words, 110.);
        native.update(|_, cx| tree.update(cx, |tree, cx| tree.replace(root, &[], cx)));
        native.run_until_parked();
        display_frames(1, &native);
    }
    let tall = painted(&mut native, 0x112233).size.height;
    assert_eq!(tall, px(52.), "10 gone, all that the shorter rows leave");
}
