//! A finger's pan, a trackpad gesture or a wheel over a block that scrolls
//! sideways, inside a list that scrolls down: each moves one box, one way.
use super::*;

const WIDE: u32 = 0x00ff00;

fn wide_block() -> wire::Node {
    let mut wide = div().w(px(600.)).h(px(40.)).flex_none();
    wide.style().background = Some(rgb(WIDE).into());
    let mut table = div().w_full().h(px(40.)).flex_none().flex();
    table.style().overflow.x = Some(gpui_kit::Overflow::Scroll);
    container_with_style(
        "table",
        table.style().clone(),
        [container_with_style("wide", wide.style().clone(), [])],
    )
}

fn wide_in_a_list() -> wire::Node {
    let mut list = div().w_full().h(px(100.)).flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let row = |at: usize| {
        let style = div().w_full().h(px(40.)).flex_none().style().clone();
        container_with_style(&format!("row-{at}"), style, [])
    };
    container_with_style(
        "list",
        list.style().clone(),
        std::iter::once(row(0))
            .chain([wide_block()])
            .chain((1..6).map(row)),
    )
}

fn wide_at(native: &mut gpui_kit::VisualTestContext) -> (f32, f32) {
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let quad = window
            .painted_quads()
            .into_iter()
            .find(|quad| quad.background.as_solid() == Some(rgb(WIDE).into()))
            .expect("the wide block paints");
        (quad.bounds.origin.x.0, quad.bounds.origin.y.0)
    })
}

pub(super) fn finger(
    native: &mut gpui_kit::VisualTestContext,
    phase: gpui_kit::TouchPhase,
    at: gpui_kit::Point<gpui_kit::Pixels>,
) {
    let touch = gpui_kit::TouchEvent {
        id: gpui_kit::TouchId(1),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    };
    native.update(|window, cx| {
        let _ = window.dispatch_event(touch.to_platform_input(), cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
}

fn panned(path: &[(f32, f32)], cx: &mut gpui_kit::TestAppContext) -> ((f32, f32), (f32, f32)) {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let root = wide_in_a_list();
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let before = wide_at(&mut native);
    let at = |(x, y): (f32, f32)| point(px(x), px(y));
    let (first, rest) = path.split_first().expect("a path");
    finger(&mut native, gpui_kit::TouchPhase::Started, at(*first));
    for step in rest {
        finger(&mut native, gpui_kit::TouchPhase::Moved, at(*step));
    }
    let last = *path.last().expect("a path");
    finger(&mut native, gpui_kit::TouchPhase::Ended, at(last));
    let after = wide_at(&mut native);
    crate::contract::testing::touch_first_for_test(false);
    (before, after)
}

#[derive(Clone, Copy)]
enum Step {
    Notch(f32, f32),
    Swipe(gpui_kit::TouchPhase, f32, f32),
}

fn scrolled(
    root: wire::Node,
    at: (f32, f32),
    steps: &[Step],
    cx: &mut gpui_kit::TestAppContext,
) -> ((f32, f32), (f32, f32)) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let before = wide_at(&mut native);
    for step in steps {
        let (delta, touch_phase) = match *step {
            Step::Notch(x, y) => (
                gpui_kit::ScrollDelta::Lines(point(x, y)),
                gpui_kit::TouchPhase::Moved,
            ),
            Step::Swipe(phase, x, y) => (gpui_kit::ScrollDelta::Pixels(point(px(x), px(y))), phase),
        };
        let event = gpui_kit::ScrollEvent {
            position: point(px(at.0), px(at.1)),
            delta,
            touch_phase,
            ..Default::default()
        };
        native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
            crate::render::draw_frame(window, cx);
        });
        native.run_until_parked();
    }
    let after = wide_at(&mut native);
    (before, after)
}

#[gpui_kit::test]
fn a_mostly_upright_pan_over_a_wide_block_moves_the_list_and_not_the_block(
    cx: &mut gpui_kit::TestAppContext,
) {
    let path = [(60., 78.), (63., 63.), (66., 48.), (69., 33.)];
    let (before, after) = panned(&path, cx);
    assert!(
        after.1 < before.1,
        "the list moved up: {before:?} -> {after:?}"
    );
    assert_eq!(after.0, before.0, "the block kept its place sideways");
}

#[gpui_kit::test]
fn a_mostly_sideways_pan_over_a_wide_block_moves_the_block_and_not_the_list(
    cx: &mut gpui_kit::TestAppContext,
) {
    let path = [(150., 60.), (130., 63.), (110., 66.), (90., 69.)];
    let (before, after) = panned(&path, cx);
    assert!(
        after.0 < before.0,
        "the block moved sideways: {before:?} -> {after:?}"
    );
    assert_eq!(after.1, before.1, "the list kept its place");
}

#[gpui_kit::test]
fn a_wheel_notch_over_a_wide_block_moves_the_list_and_not_the_block(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (before, after) = scrolled(wide_in_a_list(), (60., 60.), &[Step::Notch(0., -1.)], cx);
    assert!(
        after.1 < before.1,
        "the list moved up: {before:?} -> {after:?}"
    );
    assert_eq!(after.0, before.0, "the block kept its place sideways");
}

#[gpui_kit::test]
fn a_sideways_trackpad_gesture_moves_the_block_and_not_the_list(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::TouchPhase::{Ended, Moved, Started};
    let steps = [
        Step::Swipe(Started, 0., 0.),
        Step::Swipe(Moved, -20., -3.),
        Step::Swipe(Moved, -20., -4.),
        Step::Swipe(Ended, 0., 0.),
    ];
    let (before, after) = scrolled(wide_in_a_list(), (60., 60.), &steps, cx);
    assert!(
        after.0 < before.0,
        "the block moved sideways: {before:?} -> {after:?}"
    );
    assert_eq!(after.1, before.1, "the list kept its place");
}

#[gpui_kit::test]
fn an_upright_trackpad_gesture_keeps_the_list_when_it_drifts_sideways(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::TouchPhase::{Ended, Moved, Started};
    let steps = [
        Step::Swipe(Started, 0., 0.),
        Step::Swipe(Moved, 0., -10.),
        Step::Swipe(Moved, -15., -3.),
        Step::Swipe(Ended, 0., 0.),
    ];
    let (before, after) = scrolled(wide_in_a_list(), (60., 60.), &steps, cx);
    assert!(
        after.1 < before.1,
        "the list moved up: {before:?} -> {after:?}"
    );
    assert_eq!(after.0, before.0, "the block kept its place sideways");
}

#[gpui_kit::test]
fn a_wheel_notch_over_a_lone_wide_block_moves_it_sideways(cx: &mut gpui_kit::TestAppContext) {
    let (before, after) = scrolled(wide_block(), (60., 20.), &[Step::Notch(0., -1.)], cx);
    assert!(
        after.0 < before.0,
        "the block moved sideways: {before:?} -> {after:?}"
    );
}

#[gpui_kit::test]
fn opening_a_dialog_keeps_an_already_latched_list_still(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::TouchPhase::{Ended, Moved, Started};
    cx.update(gpui_kit::init);
    let screen = |open| {
        let mut children = vec![wide_in_a_list()];
        if open {
            children.push(container_with_style(
                "picture",
                div().size(px(40.)).style().clone(),
                [],
            ));
        }
        wire::Node::Overlay {
            id: named_id("preview"),
            label: Some("Picture".into()),
            on_dismiss: None,
            children,
            style: crate::render::test_style(div().size_full().style().clone()),
        }
    };
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| {
        ViewTree::new(screen(false))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let send = |native: &mut gpui_kit::VisualTestContext, touch_phase, x| {
        native.update(|window, cx| {
            let event = gpui_kit::ScrollEvent {
                position: point(px(x), px(20.)),
                delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-5.))),
                touch_phase,
                ..Default::default()
            };
            let _ = window.dispatch_event(event.to_platform_input(), cx);
        });
        native.run_until_parked();
        wide_at(native).1
    };
    let before = wide_at(&mut native).1;
    let moving = send(&mut native, Started, 20.);
    assert!(moving < before);
    tree.update(&mut native, |tree, cx| tree.replace(screen(true), &[], cx));
    let behind = wide_at(&mut native).1;
    assert_eq!(moving, behind);
    assert_eq!(send(&mut native, Moved, 20.), behind);
    assert_eq!(send(&mut native, Ended, 100.), behind);
    assert_eq!(send(&mut native, Moved, 100.), behind);
    tree.update(&mut native, |tree, cx| tree.replace(screen(false), &[], cx));
    assert_eq!(wide_at(&mut native).1, behind);
    assert!(send(&mut native, Started, 20.) < behind);
}

#[gpui_kit::test]
fn a_wheel_over_a_full_field_leaves_the_list_around_it_still(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let lines = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight";
    let field = area(
        "draft",
        None,
        lines,
        div().w_full().max_h(px(60.)).flex_none().style().clone(),
    );
    let mut list = div().w_full().h(px(100.)).flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let row = |at: usize| {
        let style = div().w_full().h(px(40.)).flex_none().style().clone();
        container_with_style(&format!("row-{at}"), style, [])
    };
    let rows = [field].into_iter().chain((0..6).map(row));
    let root = container_with_style("list", list.style().clone(), rows);
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.update(|window, cx| {
        let front = wire::WidgetCommand::CursorFront {
            target: vec![named_id("list"), named_id("draft")],
        };
        tree.update(cx, |tree, cx| {
            tree.execute_widget_command(front, window, cx)
        })
        .unwrap();
    });
    native.update(crate::render::draw_frame);
    let mut notch = |at: f32, by: f32| {
        native.update(|window, cx| {
            let event = gpui_kit::ScrollEvent {
                position: point(px(20.), px(at)),
                delta: gpui_kit::ScrollDelta::Lines(point(0., by)),
                ..Default::default()
            };
            let _ = window.dispatch_event(event.to_platform_input(), cx);
            crate::render::draw_frame(window, cx);
        });
        native.run_until_parked();
        native.update(|window, cx| {
            let fields = &tree.read(cx).fields;
            let crate::render::inputs::Engine::Area(state) =
                &fields.values().next().expect("the field").engine
            else {
                unreachable!("a growing field is an area")
            };
            let list = window
                .find(crate::render::view_id("row-0"))
                .bounds()
                .origin
                .y;
            (state.read(cx).scroll_offset().y, list)
        })
    };
    let (_, still) = notch(20., 0.);
    let (field, list) = notch(20., -1.);
    assert!(field < px(0.), "the field under the wheel moves");
    assert_eq!(list, still, "and the list around it does not");
    let (after, list) = notch(80., -1.);
    assert_eq!(after, field);
    assert!(list < still, "beside the field the list moves");
}
