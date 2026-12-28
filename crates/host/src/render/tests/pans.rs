//! A row a finger pulls aside, around a block that scrolls sideways and inside a list that scrolls
//! down, and a page it pulls down around such a list: each gesture is one node's, and the view hears
//! of the row's or the page's own alone.
use super::axis_lock::finger;
use super::*;
use gpui_kit::TouchPhase::{Ended, Moved, Started};

const PULLED: u32 = 7;
const PRESSED: u32 = 8;
const WIDE: u32 = 0x00ff00;

fn pulled_row(pans: Option<wire::Pans>) -> wire::Node {
    let mut wide = div().w(px(300.)).h(px(40.)).flex_none();
    wide.style().background = Some(rgb(WIDE).into());
    let mut code = div().w(px(100.)).h(px(40.)).flex_none().flex();
    code.style().overflow.x = Some(gpui_kit::Overflow::Scroll);
    let code = container_with_style(
        "code",
        code.style().clone(),
        [container_with_style("wide", wide.style().clone(), [])],
    );
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("row")),
        style: crate::render::test_style(
            div().w_full().h(px(40.)).flex_none().flex().style().clone(),
        ),
        interactivity: Some(Box::new(wire::Interactivity {
            on_click: Some(PRESSED),
            on_scroll_wheel: Some(PULLED),
            pans,
            ..Default::default()
        })),
        children: vec![code],
    })
}

fn listed(row: wire::Node) -> wire::Node {
    let mut list = div().w_full().h(px(100.)).flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let below = div().w_full().h(px(400.)).flex_none().style().clone();
    container_with_style(
        "list",
        list.style().clone(),
        [row, container_with_style("below", below, [])],
    )
}

type Heard = Rc<RefCell<Vec<(wire::interactivity::TouchPhase, f32, f32)>>>;

struct Seated {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
    heard: Heard,
    presses: Rc<std::cell::Cell<usize>>,
    _hears: gpui_kit::Subscription,
}

fn seated(pans: Option<wire::Pans>, cx: &mut gpui_kit::TestAppContext) -> Seated {
    drawn(listed(pulled_row(pans)), cx)
}

fn drawn(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Seated {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let heard = Heard::default();
    let presses = Rc::new(std::cell::Cell::new(0));
    let hears = native.update(|_, cx| {
        let (heard, presses) = (heard.clone(), presses.clone());
        cx.subscribe(&tree, move |_, event: &wire::Event, _| match event {
            wire::Event::Click {
                handler: PRESSED, ..
            } => presses.set(presses.get() + 1),
            wire::Event::ScrollWheel { event, .. } => {
                let wire::mouse::ScrollDelta::Pixels { x, y } = event.delta else {
                    panic!("a finger's scroll is in pixels");
                };
                heard.borrow_mut().push((event.touch_phase, x, y));
            }
            _ => {}
        })
    });
    native.update(crate::render::draw_frame);
    Seated {
        tree,
        native,
        heard,
        presses,
        _hears: hears,
    }
}

struct Pulled {
    heard: Vec<(wire::interactivity::TouchPhase, f32, f32)>,
    wide_moved: (f32, f32),
}

fn pulled(
    pans: Option<wire::Pans>,
    path: &[(f32, f32)],
    cx: &mut gpui_kit::TestAppContext,
) -> Pulled {
    crate::contract::testing::touch_first_for_test(true);
    let Seated {
        mut native,
        heard,
        _hears,
        ..
    } = seated(pans, cx);
    let wide = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            let quads = window.painted_quads();
            let wide = (quads.iter())
                .find(|quad| quad.background.as_solid() == Some(rgb(WIDE).into()))
                .expect("the wide block paints");
            (wide.bounds.origin.x.0, wide.bounds.origin.y.0)
        })
    };
    let before = wide(&mut native);
    let at = |(x, y): (f32, f32)| point(px(x), px(y));
    let (first, rest) = path.split_first().expect("a path");
    finger(&mut native, Started, at(*first));
    for step in rest {
        finger(&mut native, Moved, at(*step));
    }
    finger(&mut native, Ended, at(*path.last().expect("a path")));
    let after = wide(&mut native);
    crate::contract::testing::touch_first_for_test(false);
    Pulled {
        heard: heard.take(),
        wide_moved: (after.0 - before.0, after.1 - before.1),
    }
}

const LEFT_OVER_THE_ROW: [(f32, f32); 4] = [(180., 20.), (160., 21.), (130., 22.), (100., 23.)];
const LEFT_OVER_THE_CODE: [(f32, f32); 4] = [(90., 20.), (70., 21.), (50., 22.), (30., 23.)];
const UP_OVER_THE_ROW: [(f32, f32); 4] = [(180., 38.), (179., 26.), (178., 14.), (177., 2.)];

#[gpui_kit::test]
fn a_pull_its_way_is_the_rows_and_comes_with_no_part_up_or_down(cx: &mut gpui_kit::TestAppContext) {
    let pull = pulled(Some(wire::Pans::Left), &LEFT_OVER_THE_ROW, cx);
    let by: f32 = pull.heard.iter().map(|(_, x, _)| x).sum();
    assert!(by < -50., "the row heard its pull: {:?}", pull.heard);
    assert!(pull.heard.iter().all(|(_, _, y)| *y == 0.));
    let first = pull.heard.first().map(|(phase, ..)| *phase);
    assert_eq!(first, Some(wire::interactivity::TouchPhase::Started));
    assert_eq!(pull.wide_moved, (0., 0.), "nothing else moved");
}

#[gpui_kit::test]
fn a_scroll_down_the_list_over_the_row_never_reaches_the_view(cx: &mut gpui_kit::TestAppContext) {
    let pull = pulled(Some(wire::Pans::Left), &UP_OVER_THE_ROW, cx);
    assert!(pull.heard.is_empty(), "{:?}", pull.heard);
    assert!(pull.wide_moved.1 < 0., "the list scrolled");
}

#[gpui_kit::test]
fn a_drag_the_block_inside_scrolls_by_moves_the_block_and_not_the_row(
    cx: &mut gpui_kit::TestAppContext,
) {
    let pull = pulled(Some(wire::Pans::Left), &LEFT_OVER_THE_CODE, cx);
    assert!(pull.heard.is_empty(), "{:?}", pull.heard);
    assert!(pull.wide_moved.0 < 0., "the block scrolled");
}

#[gpui_kit::test]
fn a_swipe_past_the_end_of_the_block_inside_pulls_no_row(cx: &mut gpui_kit::TestAppContext) {
    let mut row = seated(Some(wire::Pans::Left), cx);
    for (phase, by) in [(Started, 0.), (Moved, -300.), (Moved, -30.), (Ended, 0.)] {
        let event = gpui_kit::ScrollEvent {
            position: point(px(50.), px(20.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(by), px(0.))),
            touch_phase: phase,
            ..Default::default()
        };
        row.native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
            crate::render::draw_frame(window, cx);
        });
    }
    assert!(row.heard.take().is_empty());
}

#[gpui_kit::test]
fn a_pull_by_the_finger_that_caught_a_glide_starts_as_any_other(cx: &mut gpui_kit::TestAppContext) {
    use wire::interactivity::TouchPhase;
    let mut row = seated(Some(wire::Pans::Left), cx);
    let caught = [(Started, 0.), (Moved, -30.), (Moved, -30.), (Ended, 0.)];
    for (phase, by) in caught {
        let event = gpui_kit::ScrollEvent {
            position: point(px(180.), px(20.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(by), px(0.))),
            touch_phase: phase,
            source: gpui_kit::ScrollSource::Touch,
            ..Default::default()
        };
        row.native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
        });
    }
    let phases: Vec<_> = row.heard.take().iter().map(|(phase, ..)| *phase).collect();
    assert_eq!(
        phases,
        [TouchPhase::Started, TouchPhase::Moved, TouchPhase::Ended]
    );
}

/// A finger flicks through `flick` and is gone; another taps at `tap` some frames later.
fn flicked_then_tapped(row: &mut Seated, flick: [(f32, f32); 4], tap: (f32, f32)) {
    let [down, way @ .., up] = flick;
    let flicks = (way.map(|at| (1, Moved, at)).into_iter()).chain([
        (1, Moved, up),
        (1, Ended, up),
        (2, Started, tap),
        (2, Ended, tap),
    ]);
    for (finger, phase, (x, y)) in std::iter::once((1, Started, down)).chain(flicks) {
        let a_frame = std::time::Duration::from_millis(8);
        row.native.executor().advance_clock(a_frame);
        let touch = gpui_kit::TouchEvent {
            id: gpui_kit::TouchId(finger),
            phase,
            position: point(px(x), px(y)),
            predicted_position: None,
            force: None,
            ..Default::default()
        };
        row.native.update(|window, cx| {
            window.simulate_next_frame(cx);
            let _ = window.dispatch_event(touch.to_platform_input(), cx);
        });
    }
    row.native.run_until_parked();
}

#[gpui_kit::test]
fn a_finger_that_lands_while_a_pulls_glide_goes_on_can_tap(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let mut row = seated(Some(wire::Pans::Left), cx);
    let flick = [180., 160., 140., 120.].map(|x| (x, 20.));
    flicked_then_tapped(&mut row, flick, (150., 20.));
    let by: f32 = row.heard.take().iter().map(|(_, x, _)| x).sum();
    assert!(by < -50., "the row heard its pull: {by}");
    assert_eq!(row.presses.get(), 1);
    crate::contract::testing::touch_first_for_test(false);
}

/// The list stands at its start, so a finger that swipes down moves nothing: the next one's press
/// was taken for the catch of a glide nobody saw.
#[gpui_kit::test]
fn a_finger_that_lands_after_a_swipe_a_list_had_no_room_for_can_tap(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let mut row = seated(None, cx);
    let down = [10., 30., 50., 70.].map(|y| (180., y));
    flicked_then_tapped(&mut row, down, (150., 20.));
    assert_eq!(row.presses.get(), 1, "the press after the swipe was eaten");

    let up = [60., 55., 50., 45.].map(|y| (180., y));
    flicked_then_tapped(&mut row, up, (150., 4.));
    assert_eq!(row.presses.get(), 1, "a list on its way took a press");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_node_that_names_no_way_hears_every_scroll_over_it(cx: &mut gpui_kit::TestAppContext) {
    let pull = pulled(None, &UP_OVER_THE_ROW, cx);
    assert!(pull.heard.iter().any(|(_, _, y)| *y < 0.));
}

fn page_pulled_down(cx: &mut gpui_kit::TestAppContext) -> Seated {
    let row = div().w_full().h(px(40.)).flex_none().style().clone();
    let page = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("page")),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_scroll_wheel: Some(PULLED),
            pans: Some(wire::Pans::Down),
            ..Default::default()
        })),
        children: vec![listed(container_with_style("row", row, []))],
    });
    drawn(page, cx)
}

fn drags(page: &mut Seated, ys: &[f32]) {
    let at = |y: f32| point(px(100.), px(y));
    let (first, rest) = ys.split_first().expect("a way");
    finger(&mut page.native, Started, at(*first));
    for y in rest {
        finger(&mut page.native, Moved, at(*y));
    }
    let up = gpui_kit::TouchPhase::Cancelled;
    finger(&mut page.native, up, at(*ys.last().expect("a way")));
}

#[gpui_kit::test]
fn a_finger_pulls_a_page_down_from_the_start_of_its_list_and_back_up(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let mut page = page_pulled_down(cx);
    drags(&mut page, &[10., 30., 60., 90., 70.]);
    let heard = page.heard.take();
    let first = heard.first().map(|(phase, ..)| *phase);
    assert_eq!(first, Some(wire::interactivity::TouchPhase::Started));
    assert!(heard.iter().all(|(_, x, _)| *x == 0.), "{heard:?}");
    assert!(heard.iter().any(|(_, _, y)| *y >= 30.), "{heard:?}");
    assert!(heard.iter().any(|(_, _, y)| *y <= -20.), "{heard:?}");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_scroll_that_comes_to_the_start_of_the_list_pulls_no_page(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let mut page = page_pulled_down(cx);
    drags(&mut page, &[90., 60., 30.]);
    drags(&mut page, &[10., 40., 70., 99.]);
    let heard = page.heard.take();
    assert!(heard.is_empty(), "{heard:?}");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_wheel_pulls_no_page_down(cx: &mut gpui_kit::TestAppContext) {
    let mut page = page_pulled_down(cx);
    for (phase, by) in [(Started, 0.), (Moved, 60.), (Ended, 0.)] {
        let event = gpui_kit::ScrollEvent {
            position: point(px(100.), px(20.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by))),
            touch_phase: phase,
            ..Default::default()
        };
        page.native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
        });
    }
    assert!(page.heard.take().is_empty());
}

#[gpui_kit::test]
fn a_page_that_is_pulled_down_leaves_a_sideways_swipe_to_the_host(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let Seated {
        tree, mut native, ..
    } = page_pulled_down(cx);
    let taken = native.update(|window, cx| tree.read(cx).sideways(window, cx).len());
    assert_eq!(taken, 0);
    crate::contract::testing::touch_first_for_test(false);
}
