//! A dial's click as rows pass under a finger: one for each row that comes to stand across the top
//! edge of its list, either way, and none for what a finger did not move.
use super::axis_lock::finger;
use super::*;
use crate::contract::testing::{haptics_played_for_test, touch_first_for_test};
use gpui_kit::TouchPhase::{Ended, Moved, Started};
use view_wire::methods::Haptic;

const ROW: f32 = 40.;

fn marked(is_marked: bool) -> wire::Interactivity {
    wire::Interactivity {
        detent: is_marked,
        ..Default::default()
    }
}

fn dial(row: &wire::Interactivity) -> wire::Node {
    let mut list = div().w_full().h(px(100.)).flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let rows = (0..12).map(|at| {
        let style = div().w_full().h(px(ROW)).flex_none().style().clone();
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(named_id(&format!("row-{at}"))),
            style: crate::render::test_style(style),
            interactivity: Some(Box::new(row.clone())),
            children: Vec::new(),
        })
    });
    container_with_style("list", list.style().clone(), rows)
}

fn dialled(
    row: wire::Interactivity,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(dial(&row)));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    (tree, native)
}

fn dragged(from: f32, to: f32, native: &mut gpui_kit::VisualTestContext) -> usize {
    let at = |y: f32| point(px(20.), px(y));
    let steps = 24;
    finger(native, Started, at(from));
    for step in 1..=steps {
        let way = step as f32 / steps as f32;
        finger(native, Moved, at(from + (to - from) * way));
    }
    let played = haptics_played_for_test();
    assert!(played.iter().all(|haptic| *haptic == Haptic::Tick));
    finger(native, gpui_kit::TouchPhase::Cancelled, at(to));
    haptics_played_for_test();
    played.len()
}

fn list_of(tree: &ViewTree) -> gpui_kit::ScrollHandle {
    let list = [named_id("list")];
    tree.scrolls[&list[..]].handle.clone()
}

fn the_program_scrolls(tree: &Entity<ViewTree>, to: f32, native: &mut gpui_kit::VisualTestContext) {
    native.update(|window, cx| {
        list_of(tree.read(cx)).set_offset(point(px(0.), px(-to)));
        window.refresh();
        crate::render::draw_frame(window, cx);
    });
}

#[gpui_kit::test]
fn each_row_that_passes_the_top_edge_under_a_finger_clicks_once_either_way(
    cx: &mut gpui_kit::TestAppContext,
) {
    touch_first_for_test(true);
    let (tree, mut native) = dialled(marked(true), cx);
    haptics_played_for_test();
    let up = dragged(95., 5., &mut native);
    let scrolled = native.update(|_, cx| -f32::from(list_of(tree.read(cx)).offset().y));
    assert!(scrolled > ROW, "the drag scrolled past a row: {scrolled}");
    let stands_across = (scrolled / ROW).ceil() as usize;
    assert_eq!(up, stands_across, "at {scrolled}");
    let back = dragged(5., 95., &mut native);
    assert_eq!(
        back,
        stands_across - 1,
        "the row across the edge clicked already"
    );
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_list_the_program_scrolls_clicks_nothing(cx: &mut gpui_kit::TestAppContext) {
    touch_first_for_test(true);
    let (tree, mut native) = dialled(marked(true), cx);
    the_program_scrolls(&tree, 3. * ROW + 1., &mut native);
    assert!(haptics_played_for_test().is_empty());
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_list_the_program_scrolls_under_a_finger_that_pulls_a_row_aside_clicks_nothing(
    cx: &mut gpui_kit::TestAppContext,
) {
    touch_first_for_test(true);
    let row = wire::Interactivity {
        on_scroll_wheel: Some(7),
        pans: Some(wire::Pans::Left),
        ..marked(true)
    };
    let (tree, mut native) = dialled(row, cx);
    haptics_played_for_test();
    for (phase, x) in [(Started, 180.), (Moved, 150.), (Moved, 120.)] {
        finger(&mut native, phase, point(px(x), px(20.)));
    }
    the_program_scrolls(&tree, 3. * ROW + 1., &mut native);
    assert!(haptics_played_for_test().is_empty());
    finger(&mut native, Ended, point(px(120.), px(20.)));
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_list_at_its_end_clicks_nothing_for_the_finger_that_moves_it_no_further(
    cx: &mut gpui_kit::TestAppContext,
) {
    touch_first_for_test(true);
    let (tree, mut native) = dialled(marked(true), cx);
    for (phase, y) in [(Started, 95.), (Moved, -500.), (Moved, -520.)] {
        finger(&mut native, phase, point(px(20.), px(y)));
    }
    assert!(!haptics_played_for_test().is_empty(), "it went to its end");
    the_program_scrolls(&tree, 3. * ROW + 1., &mut native);
    assert!(haptics_played_for_test().is_empty());
    finger(&mut native, Ended, point(px(20.), px(-520.)));
    touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_row_no_view_marked_and_a_pointers_scroll_click_nothing(cx: &mut gpui_kit::TestAppContext) {
    touch_first_for_test(true);
    let (_tree, mut native) = dialled(marked(false), cx);
    assert_eq!(dragged(95., 5., &mut native), 0);
    touch_first_for_test(false);
    let (_tree, mut native) = dialled(marked(true), cx);
    for (phase, by) in [(Started, 0.), (Moved, -90.), (Ended, 0.)] {
        let event = gpui_kit::ScrollEvent {
            position: point(px(20.), px(50.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by))),
            touch_phase: phase,
            ..Default::default()
        };
        native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
            crate::render::draw_frame(window, cx);
        });
    }
    assert!(haptics_played_for_test().is_empty());
}

struct Shelf;

impl gpui_kit::Render for Shelf {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{
            InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _,
        };
        let rows =
            (0..12_usize).map(|at| crate::render::detent(div().id(at).h(px(ROW)).flex_none()));
        div()
            .id("shelf")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .children(rows)
    }
}

#[gpui_kit::test]
fn a_row_of_the_apps_own_screens_clicks_as_a_views_does(cx: &mut gpui_kit::TestAppContext) {
    touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| Shelf);
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    haptics_played_for_test();
    assert!(dragged(95., 5., &mut native) > 1);
    touch_first_for_test(false);
}
