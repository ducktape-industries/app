use super::redraw::{painted, seated};
use super::*;
use crate::contract::testing::touch_first_for_test;
use crate::perf::draws::told::{drawn, listen};
use gpui_kit::TouchPhase::{Cancelled, Ended, Moved, Started};

const RELEASED: u32 = 7;

fn split() -> wire::Node {
    split_by(1., None, None)
}

fn split_by(line: f32, on_release: Option<u32>, hold: Option<wire::ResizeHold>) -> wire::Node {
    let mut row = div().flex().flex_row().size_full();
    let row = row.style().clone();
    let mut right = container_with_style("right", div().flex_1().h_full().style().clone(), []);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut right {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_click = Some(9);
    }
    container_with_style(
        "split",
        row,
        [
            container_with_style("left", div().w(px(100.)).h_full().style().clone(), []),
            wire::Node::ResizeHandle {
                id: named_id("divider"),
                style: crate::render::plain_style(),
                interactivity: Default::default(),
                on_press: None,
                on_release,
                on_drag: Some(5),
                cursor: Some(wire::mouse::Cursor::ResizingHorizontally),
                content: Box::new(container_with_style(
                    "line",
                    div().w(px(line)).flex_none().h_full().style().clone(),
                    [],
                )),
                hold,
            },
            right,
        ],
    )
}

fn drag_from(x: f32, cx: &mut gpui_kit::TestAppContext) -> (f64, bool) {
    let window = cx.open_window(size(px(300.), px(80.)), |_, _| ViewTree::new(split()));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.update(|window, cx| _ = window.simulate_next_frame(cx));
    events.borrow_mut().clear();
    let at = point(px(x), px(40.));
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    native.simulate_mouse_up(at, MouseButton::Left, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    let to = point(px(x + 30.), px(40.));
    native.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    native.simulate_mouse_up(to, MouseButton::Left, Default::default());
    let events = events.borrow();
    let moved = events
        .iter()
        .filter_map(|event| match event {
            wire::Event::Drag { handler: 5, dx, .. } => Some(*dx),
            _ => None,
        })
        .sum();
    let clicked = events
        .iter()
        .any(|event| matches!(event, wire::Event::Click { handler: 9, .. }));
    (moved, clicked)
}

#[gpui_kit::test]
fn a_divider_wears_its_group_hover(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let lit: gpui_kit::Hsla = gpui_kit::rgb(0x4073bf).into();
    let mut root = split();
    let wire::Node::Container(view_wire::ContainerNode {
        interactivity,
        children,
        ..
    }) = &mut root
    else {
        unreachable!()
    };
    let interactivity = interactivity.get_or_insert_default();
    interactivity.group = Some("split".into());
    let wire::Node::ResizeHandle { interactivity, .. } = &mut children[1] else {
        unreachable!()
    };
    let mut style = div().bg(lit);
    let interactivity = interactivity.get_or_insert_default();
    interactivity.group_hover = Some(wire::GroupRefinement {
        group: "split".into(),
        style: crate::render::test_style(style.style().clone()),
    });
    let window = cx.open_window(size(px(300.), px(80.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let lit_quads = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            window
                .painted_quads()
                .iter()
                .filter(|quad| quad.background == lit.into())
                .count()
        })
    };
    native.simulate_mouse_move(point(px(400.), px(200.)), None, Default::default());
    assert_eq!(
        lit_quads(&mut native),
        0,
        "the pointer is out of the window"
    );
    native.simulate_mouse_move(point(px(50.), px(40.)), None, Default::default());
    assert_eq!(lit_quads(&mut native), 1, "the pointer is in the split");
}

#[gpui_kit::test]
fn a_focus_on_a_divider_is_refused(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut root = split();
    if let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut root
        && let wire::Node::ResizeHandle { content, .. } = &mut children[1]
        && let wire::Node::Container(view_wire::ContainerNode { id, .. }) = &mut **content
    {
        *id = None;
    }
    let window = cx.open_window(size(px(300.), px(80.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let answer = native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(
                wire::WidgetCommand::Focus {
                    target: vec![named_id("split"), named_id("divider")],
                },
                window,
                cx,
            )
        })
    });
    assert!(answer.is_err(), "{answer:?}");
}

#[gpui_kit::test]
fn a_divider_grips_a_near_miss_on_either_side(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    assert_eq!(drag_from(100.5, cx), (30., false), "on the line");
    assert_eq!(drag_from(96., cx), (30., false), "just left of it");
    assert_eq!(
        drag_from(105., cx),
        (30., false),
        "just right, over the pane: the press is the divider's"
    );
    assert_eq!(drag_from(108., cx), (0., true), "past the grip: the pane's");
}

#[test]
fn a_grip_reaches_along_the_axis_it_sizes() {
    let grab = crate::render::GRAB;
    assert_eq!(
        super::sensors::grip_reach(CursorStyle::ResizeLeftRight),
        (grab, 0.)
    );
    assert_eq!(
        super::sensors::grip_reach(CursorStyle::ResizeUpDown),
        (0., grab)
    );
    assert_eq!(super::sensors::grip_reach(CursorStyle::Arrow), (grab, grab));
}

fn scrolled_beside_the_divider(x: f32, cx: &mut gpui_kit::TestAppContext) -> usize {
    let mut root = split();
    let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut root else {
        unreachable!()
    };
    let rows = (0..40)
        .map(|key| {
            container_with_style(
                &format!("row-{key}"),
                div().h(px(20.)).w_full().style().clone(),
                [],
            )
        })
        .collect();
    children[0] = wire::Node::List {
        id: named_id("rows"),
        path: vec![named_id("split"), named_id("rows")],
        item_count: 40,
        alignment: wire::ListAlignment::Bottom,
        overdraw: 40.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: true,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: Some(42),
        range_start: 0,
        style: crate::render::test_style(div().w(px(100.)).h_full().style().clone()),
        interactivity: Default::default(),
        children: rows,
    };
    let window = cx.open_window(size(px(300.), px(80.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.update(|window, cx| _ = window.simulate_next_frame(cx));
    events.borrow_mut().clear();
    let at = point(px(x), px(40.));
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_event(gpui_kit::ScrollEvent {
        position: at,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(60.))),
        ..Default::default()
    });
    native.update(crate::render::draw_frame);
    native.update(|window, cx| _ = window.simulate_next_frame(cx));
    native.run_until_parked();
    events
        .borrow()
        .iter()
        .filter(|event| matches!(event, wire::Event::ListScroll { handler: 42, .. }))
        .count()
}

#[gpui_kit::test]
fn the_wheel_under_a_grip_scrolls_the_pane_beneath(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    assert_eq!(scrolled_beside_the_divider(50., cx), 1, "over the pane");
    assert_eq!(
        scrolled_beside_the_divider(97., cx),
        1,
        "over the pane, under the grip"
    );
    assert_eq!(
        drag_from(97., cx),
        (30., false),
        "the press is still the divider's"
    );
}

fn width_held() -> wire::ResizeHold {
    wire::ResizeHold {
        side: wire::HoldSide::Before,
        axis: wire::HoldAxis::Width,
        size: 100.,
        min: 50.,
        max: 200.,
    }
}

fn held_split() -> wire::Node {
    split_by(1., Some(RELEASED), Some(width_held()))
}

/// What a view heard of its divider: how far it was dragged, or that it was let go of.
#[derive(Debug, PartialEq)]
enum Told {
    Dragged(f64, f64),
    Released,
}

fn told(events: &RefCell<Vec<wire::Event>>) -> Vec<Told> {
    let of_the_divider = |event: &wire::Event| match event {
        wire::Event::Drag {
            handler: 5, dx, dy, ..
        } => Some(Told::Dragged(*dx, *dy)),
        wire::Event::Message(RELEASED) => Some(Told::Released),
        _ => None,
    };
    events.borrow().iter().filter_map(of_the_divider).collect()
}

fn click_at(x: f32, native: &mut gpui_kit::VisualTestContext) {
    native.update(crate::render::draw_frame);
    native.update(|window, cx| _ = window.simulate_next_frame(cx));
    let at = point(px(x), px(40.));
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    native.simulate_mouse_up(at, MouseButton::Left, Default::default());
}

#[gpui_kit::test]
fn a_held_divider_draws_its_pane_and_tells_the_view_once(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(80.)), |_, _| ViewTree::new(held_split()));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    let right_clicked = |events: &[wire::Event]| {
        events
            .iter()
            .any(|event| matches!(event, wire::Event::Click { handler: 9, .. }))
    };
    click_at(130., &mut native);
    assert!(
        right_clicked(&events.borrow()),
        "before: 130 is the right pane"
    );
    events.borrow_mut().clear();
    let at = point(px(100.5), px(40.));
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    for x in [120., 140., 150.5] {
        let to = point(px(x), px(40.));
        native.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    }
    native.run_until_parked();
    assert_eq!(told(&events), [], "a held drag ticks no view");
    native.simulate_mouse_up(
        point(px(150.5), px(40.)),
        MouseButton::Left,
        Default::default(),
    );
    assert_eq!(
        told(&events),
        [Told::Dragged(50., 0.), Told::Released],
        "one drag of the whole move, then the release"
    );
    events.borrow_mut().clear();
    click_at(130., &mut native);
    assert!(
        !right_clicked(&events.borrow()),
        "held: the left pane is drawn 150 wide until the view's next frame"
    );
    tree.update(&mut native, |tree, cx| tree.replace(held_split(), &[], cx));
    events.borrow_mut().clear();
    click_at(130., &mut native);
    assert!(
        right_clicked(&events.borrow()),
        "the view's next frame draws its own width again"
    );
}

const LIT: u32 = 0x4073bf;

/// `split` with rows in both panes that light up under the pointer and tell their view of it.
fn with_rows(mut split: wire::Node) -> wire::Node {
    let row = |pane: usize, at: usize| {
        let look = div().w_full().h(px(20.)).style().clone();
        let mut row = container_with_style(&format!("row-{pane}-{at}"), look, []);
        if let wire::Node::Container(row) = &mut row {
            row.interactivity = Some(Box::new(wire::Interactivity {
                hover: Some(crate::render::test_style(
                    div().bg(rgb(LIT)).style().clone(),
                )),
                on_hover: Some(11),
                on_mouse_move: Some(12),
                ..Default::default()
            }));
        }
        row
    };
    if let wire::Node::Container(split) = &mut split {
        for (pane, node) in split.children.iter_mut().enumerate() {
            if let wire::Node::Container(node) = node {
                node.children = (0..4).map(|at| row(pane, at)).collect();
            }
        }
    }
    split
}

#[gpui_kit::test]
fn what_a_divider_is_dragged_over_neither_lights_up_nor_hears_of_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    for split in [held_split(), split()] {
        let (tree, mut native) = seated(with_rows(split), cx);
        let (events, _subscription) = emitted(&tree, &mut native);
        native.update(|_, cx| listen(cx));
        let at = |x: f32| point(px(x), px(30.));
        native.simulate_mouse_move(at(100.5), None, Default::default());
        native.simulate_mouse_down(at(100.5), MouseButton::Left, Default::default());
        native.run_until_parked();
        events.borrow_mut().clear();
        drawn();
        let past_its_most = 260.;
        for x in [140., 180., past_its_most, 60.] {
            native.simulate_mouse_move(at(x), Some(MouseButton::Left), Default::default());
            native.run_until_parked();
            let drawn = drawn();
            let is_drawn_once = |told: &crate::perf::draws::told::Told| {
                told.whole.is_none() && told.given_up.is_empty()
            };
            assert!(drawn.iter().all(is_drawn_once), "at {x}: {drawn:?}");
            assert_eq!(painted(LIT, &mut native), 0, "at {x}");
        }
        let is_of_the_drag = |event: &wire::Event| matches!(event, wire::Event::Drag { .. });
        let heard = events.borrow();
        assert!(heard.iter().all(is_of_the_drag), "{heard:?}");
        drop(heard);
        native.simulate_mouse_up(at(60.), MouseButton::Left, Default::default());
        native.simulate_mouse_move(at(20.), None, Default::default());
        native.run_until_parked();
        assert_eq!(painted(LIT, &mut native), 1, "let go of, the row lights up");
    }
}

struct Phone {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
    events: Rc<RefCell<Vec<wire::Event>>>,
    _hears: Subscription,
}

impl Phone {
    fn draws(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        touch_first_for_test(true);
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(80.)), |_, _| ViewTree::new(root));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let (events, _hears) = emitted(&tree, &mut native);
        native.update(crate::render::draw_frame);
        Self {
            tree,
            native,
            events,
            _hears,
        }
    }

    fn touches(&mut self, finger: u64, path: &[(gpui_kit::TouchPhase, f32)]) {
        for (phase, x) in path {
            self.native.simulate_event(gpui_kit::TouchEvent {
                id: gpui_kit::TouchId(finger),
                phase: *phase,
                position: point(px(*x), px(40.)),
                predicted_position: None,
                force: None,
                ..Default::default()
            });
            self.native.update(crate::render::draw_frame);
        }
    }

    fn told(&self) -> Vec<Told> {
        told(&self.events)
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        touch_first_for_test(false);
    }
}

const A_FINGER_WIDE: f32 = 44.;

#[gpui_kit::test]
fn a_finger_drags_a_handle_from_its_first_move(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::draws(split_by(A_FINGER_WIDE, Some(RELEASED), None), cx);
    phone.touches(1, &[(Started, 110.), (Moved, 113.), (Moved, 150.)]);
    assert_eq!(
        phone.told(),
        [Told::Dragged(3., 0.), Told::Dragged(37., 0.)]
    );
    phone.touches(1, &[(Ended, 160.)]);
    assert_eq!(phone.told()[2..], [Told::Dragged(10., 0.), Told::Released]);
}

#[gpui_kit::test]
fn a_finger_drags_a_held_handle_and_its_view_hears_it_once(cx: &mut gpui_kit::TestAppContext) {
    let held = split_by(A_FINGER_WIDE, Some(RELEASED), Some(width_held()));
    let mut phone = Phone::draws(held, cx);
    phone.touches(1, &[(Started, 110.), (Moved, 130.), (Moved, 160.)]);
    assert_eq!(phone.told(), []);
    phone.touches(1, &[(Ended, 160.)]);
    assert_eq!(phone.told(), [Told::Dragged(50., 0.), Told::Released]);
}

#[gpui_kit::test]
fn a_finger_beside_a_line_takes_no_hold_of_it(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::draws(split_by(1., Some(RELEASED), None), cx);
    phone.touches(1, &[(Started, 97.), (Moved, 137.), (Ended, 137.)]);
    assert_eq!(
        phone.told(),
        [],
        "the grip's reach past the line is a pointer's"
    );
}

#[gpui_kit::test]
fn a_cancelled_drag_lets_go_and_a_second_finger_holds_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::draws(split_by(A_FINGER_WIDE, Some(RELEASED), None), cx);
    phone.touches(1, &[(Started, 110.), (Moved, 130.)]);
    phone.touches(2, &[(Started, 112.), (Moved, 190.), (Ended, 190.)]);
    assert_eq!(phone.told(), [Told::Dragged(20., 0.)]);
    phone.touches(1, &[(Cancelled, 130.)]);
    assert_eq!(phone.told(), [Told::Dragged(20., 0.), Told::Released]);
}

const TAKEN: u32 = 8;

/// A handle a finger wide that tells its view where it is taken hold of.
fn taken_split() -> wire::Node {
    let mut split = split_by(A_FINGER_WIDE, Some(RELEASED), None);
    if let wire::Node::Container(row) = &mut split
        && let wire::Node::ResizeHandle { interactivity, .. } = &mut row.children[1]
    {
        interactivity.get_or_insert_default().on_mouse_down = Some(TAKEN);
    }
    split
}

fn taken_at(events: &RefCell<Vec<wire::Event>>) -> Vec<(f32, f32)> {
    let taken = |event: &wire::Event| match event {
        wire::Event::MouseDown {
            handler: TAKEN,
            event,
            ..
        } => Some((event.position.x.into(), event.position.y.into())),
        _ => None,
    };
    events.borrow().iter().filter_map(taken).collect()
}

#[gpui_kit::test]
fn a_view_hears_once_where_its_handle_is_taken_hold_of(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::draws(taken_split(), cx);
    phone.touches(1, &[(Started, 110.), (Moved, 130.), (Ended, 130.)]);
    assert_eq!(taken_at(&phone.events), [(110., 40.)], "by a finger");
    phone.events.borrow_mut().clear();
    let at = |x: f32| point(px(x), px(40.));
    let (held, native) = (Some(MouseButton::Left), &mut phone.native);
    native.simulate_mouse_move(at(120.), None, Default::default());
    native.simulate_mouse_down(at(120.), MouseButton::Left, Default::default());
    native.simulate_mouse_move(at(140.), held, Default::default());
    native.simulate_mouse_up(at(140.), MouseButton::Left, Default::default());
    assert_eq!(taken_at(&phone.events), [(120., 40.)], "by a pointer");
    assert_eq!(phone.told(), [Told::Dragged(20., 0.), Told::Released]);
}

#[gpui_kit::test]
fn a_pointer_that_lost_its_release_lets_go(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::draws(split_by(A_FINGER_WIDE, Some(RELEASED), None), cx);
    let at = |x: f32| point(px(x), px(40.));
    let (held, native) = (Some(MouseButton::Left), &mut phone.native);
    native.simulate_mouse_move(at(110.), None, Default::default());
    native.simulate_mouse_down(at(110.), MouseButton::Left, Default::default());
    native.simulate_mouse_move(at(130.), held, Default::default());
    native.simulate_mouse_move(at(140.), None, Default::default());
    native.simulate_mouse_move(at(150.), None, Default::default());
    assert_eq!(phone.told(), [Told::Dragged(20., 0.), Told::Released]);
}

#[gpui_kit::test]
fn a_handle_dragged_sideways_keeps_the_swipe_back_off_it(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::draws(split_by(A_FINGER_WIDE, None, None), cx);
    let tree = phone.tree.clone();
    let taken = (phone.native).update(|window, cx| tree.read(cx).sideways(window, cx));
    let [handle] = taken[..] else {
        panic!("not one box takes a sideways drag: {taken:?}");
    };
    for way in [px(-30.), px(30.)] {
        assert!(handle.takes(point(px(110.), px(40.)), way));
        assert!(!handle.takes(point(px(97.), px(40.)), way));
    }
}
