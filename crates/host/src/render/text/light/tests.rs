//! The light over words, read off gpui's scene as its clock steps: how often anything moves, and
//! that the pane it stands in is never woken for it.
#![cfg(target_os = "linux")]

use super::*;
use gpui_kit::HeadlessAppContext;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

fn light() -> wire::Repeat {
    wire::Repeat {
        timing: wire::Timing {
            duration_ms: 1900,
            delay_ms: 0,
            curve: wire::Curve {
                steps: Some(57),
                ..Default::default()
            },
        },
        light: Some(wire::Light {
            rest: 0.5,
            reach: 54.,
        }),
        ..Default::default()
    }
}

fn boxed(key: &str, style: Div, motion: Option<wire::Motion>, child: wire::Node) -> wire::Node {
    let mut style = style;
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(key.into())),
        style: crate::render::test_style(style.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: motion.map(Box::new),
            ..Default::default()
        })),
        children: vec![child],
    })
}

fn words() -> wire::Node {
    text("Writing an answer")
}

fn text(content: &str) -> wire::Node {
    wire::Node::Text(view_wire::TextNode {
        id: None,
        style: crate::render::test_style(div().style().clone()),
        content: content.into(),
        transform: None,
    })
}

fn lit_and_breathing() -> wire::Motion {
    let mut faint = div().text_color(rgb(0x808080));
    wire::Motion {
        repeat: Some(wire::Repeat {
            pose: wire::Pose {
                style: Some(crate::render::test_style(faint.style().clone())),
                ..Default::default()
            },
            alternate: true,
            ..light()
        }),
        ..Default::default()
    }
}

fn said(motion: wire::Motion, child: wire::Node) -> wire::Node {
    boxed("said", div().text_color(rgb(0x202020)), Some(motion), child)
}

fn wakes_and_moves_in_a_second(root: wire::Node, still: bool) -> (usize, usize) {
    let mut cx = HeadlessAppContext::new(Arc::new(crate::fonts::font_fallback::text_system()));
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_reduce_motion(still));
    let tree = cx.update(|cx| cx.new(|_| ViewTree::new(root)));
    let shown = tree.clone();
    let window = cx
        .open_window(size(px(300.), px(200.)), move |_, _| shown)
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        crate::render::draw_frame(window, cx);
    })
    .unwrap();
    let woken = Rc::new(Cell::new(0));
    let counted = woken.clone();
    cx.update(|cx| cx.observe(&tree, move |_, _| counted.set(counted.get() + 1)))
        .detach();
    let mut moved = 0;
    for _ in 0..120 {
        cx.advance_clock(Duration::from_micros(8334));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            moved += usize::from(window.simulate_motion(cx));
        })
        .unwrap();
    }
    (woken.get(), moved)
}

#[test]
fn a_light_moves_thirty_times_a_second_in_place_of_the_repeat_and_wakes_nothing() {
    let (woken, moved) = wakes_and_moves_in_a_second(said(lit_and_breathing(), words()), false);
    assert_eq!(woken, 0, "the pane woke");
    assert!((24..=31).contains(&moved), "{moved} moves in a second");
}

fn thread(answer: &str) -> wire::Node {
    let writing = said(lit_and_breathing(), text("writing"));
    let clip = boxed("line", div().flex().overflow_hidden(), None, writing);
    let mut column = div().size_full().flex().flex_col();
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("thread".into())),
        style: crate::render::test_style(column.style().clone()),
        interactivity: None,
        children: vec![text(answer), clip],
    })
}

#[test]
fn a_light_keeps_its_words_when_the_answer_above_grows_a_line() {
    let mut cx = HeadlessAppContext::new(Arc::new(crate::fonts::font_fallback::text_system()));
    cx.update(gpui_kit::init);
    let first = thread("The harbor opens at six.");
    let tree = cx.update(|cx| cx.new(|_| ViewTree::new(first)));
    let shown = tree.clone();
    let window = cx
        .open_window(size(px(390.), px(844.)), move |_, _| shown)
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        crate::render::draw_frame(window, cx);
    })
    .unwrap();
    let next = thread("The harbor opens at six.\nBefore that, walk the quay.");
    cx.update(|cx| tree.update(cx, |tree, cx| tree.replace(next, &[], cx)));
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        crate::render::draw_frame(window, cx);
    })
    .unwrap();
    cx.advance_clock(Duration::from_millis(40));
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.simulate_motion(cx));
        let unlike = window.unlike_drawn_whole(cx);
        assert!(unlike.is_empty(), "{unlike:?}");
    })
    .unwrap();
}

#[test]
fn a_light_goes_over_the_words_a_node_holds_itself_and_no_deeper() {
    let deeper = boxed("deeper", div(), None, words());
    let only_light = wire::Motion {
        repeat: Some(light()),
        ..Default::default()
    };
    assert_eq!(
        wakes_and_moves_in_a_second(said(only_light, deeper), false),
        (0, 0)
    );
}

#[test]
fn a_light_out_of_sight_rests() {
    let below = div().absolute().top(px(400.)).w(px(200.));
    let root = boxed("below", below, None, said(lit_and_breathing(), words()));
    let root = boxed("root", div().relative().size_full(), None, root);
    assert_eq!(wakes_and_moves_in_a_second(root, false), (0, 0));
}

#[test]
fn a_light_rests_under_reduce_motion() {
    assert_eq!(
        wakes_and_moves_in_a_second(said(lit_and_breathing(), words()), true),
        (0, 0)
    );
}

#[test]
fn words_are_whole_in_the_middle_of_the_light_and_at_rest_where_it_has_not_come() {
    let light = light().light.unwrap();
    assert_eq!(brightness(&light, 0.), 1.);
    assert_eq!(brightness(&light, 54.), 0.5);
    assert_eq!(brightness(&light, -300.), 0.5);
    let falls = [0., 10., 20., 30., 40.].map(|away| brightness(&light, away));
    assert!(falls.is_sorted_by(|nearer, further| nearer > further));
    let jump = brightness(&light, 53.9) - brightness(&light, 54.1);
    assert!(jump < 1. / 255., "it goes out without an edge: {jump}");
}

#[test]
fn the_slices_meet_at_whole_pixels_of_every_display() {
    let over = Bounds::from_corners(point(px(10.3), px(4.)), point(px(121.7), px(20.)));
    for scale in [1., 1.25, 1.5, 2., 2.625, 3.] {
        let slices = slices(over, over, 16., scale);
        let edges = slices.iter().map(|(slice, _)| {
            let left = (f32::from(slice.left()) * scale).floor();
            let right = (f32::from(slice.right()) * scale).ceil();
            (left, right)
        });
        let edges: Vec<_> = edges.collect();
        assert!(
            edges.windows(2).all(|pair| pair[0].1 == pair[1].0),
            "{scale}: {edges:?}"
        );
        assert!(edges[0].0 < 10. * scale);
        assert!(edges[edges.len() - 1].1 > 122. * scale);
    }
}

#[test]
fn only_what_a_pane_shows_of_long_words_is_sliced() {
    let over = Bounds::from_corners(point(px(0.), px(0.)), point(px(3_000_000.), px(20.)));
    let shown = Bounds::from_corners(point(px(900.), px(0.)), point(px(1200.), px(800.)));
    let sliced = slices(over, shown, 16., 2.);
    assert_eq!(sliced.len(), 100);
    assert!(sliced[0].0.left() < px(901.) && sliced[99].0.right() > px(1199.));
    let below = Bounds::from_corners(point(px(0.), px(400.)), point(px(300.), px(800.)));
    assert!(slices(over, below, 16., 2.).is_empty());
}
