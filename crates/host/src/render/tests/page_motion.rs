//! A view's page change, and the swipe back that drags the page on top off the one Back shows.
use super::*;
use crate::perf::draws::told::{drawn_for, listen};
use std::time::Duration;

mod framed;

const WIDTH: f32 = 390.;
const FLIES: Duration = Duration::from_millis(400);

fn page(key: &str, depth: u32) -> wire::Node {
    page_of(key, depth, vec![text(&format!("{key}-words"), key)])
}

fn page_of(key: &str, depth: u32, children: Vec<wire::Node>) -> wire::Node {
    let page = page_alone(key, depth, children);
    sized("view", page, Some(fill()), Some(fill()))
}

fn page_alone(key: &str, depth: u32, children: Vec<wire::Node>) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(sized_style(Some(fill()), Some(fill()))),
        interactivity: Some(Box::new(wire::Interactivity {
            page: Some(depth),
            ..Default::default()
        })),
        children,
    })
}

fn rows(key: &str) -> wire::Node {
    let row = |id: u64| {
        container_with_style(
            &format!("row-{id}"),
            div().h(px(600.)).w_full().style().clone(),
            [],
        )
    };
    wire::Node::List {
        id: named_id("rows"),
        path: vec![named_id("view"), named_id(key), named_id("rows")],
        item_count: 3,
        alignment: wire::ListAlignment::Top,
        overdraw: 32.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: false,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(sized_style(Some(fill()), Some(fill()))),
        interactivity: Default::default(),
        children: (0..3).map(row).collect(),
    }
}

fn open(
    cx: &mut gpui_kit::TestAppContext,
    first: wire::Node,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(WIDTH), px(844.)), |_, _| ViewTree::new(first));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    (tree, native)
}

fn show(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, root: wire::Node) {
    tree.update(native, |tree, cx| tree.replace(root, &[], cx));
    native.update(crate::render::draw_frame);
}

fn later(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, by: Duration) {
    native.executor().advance_clock(by);
    native.update(|window, cx| {
        window.simulate_next_frame(cx);
    });
    native.run_until_parked();
    let _ = tree;
}

fn plays(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, frames: u32) {
    for _ in 0..frames {
        later(tree, native, Duration::from_millis(10));
    }
}

fn bounds(
    native: &mut gpui_kit::VisualTestContext,
    key: &str,
) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    native.update(|window, _| {
        window
            .find(crate::render::gpui_of::element_id(
                &named_id(key).to_gpui().unwrap(),
            ))
            .bounds()
    })
}

fn left(native: &mut gpui_kit::VisualTestContext, key: &str) -> f32 {
    f32::from(bounds(native, key).left())
}

fn drawn(native: &mut gpui_kit::VisualTestContext, key: &str) -> bool {
    native.update(|window, _| {
        window
            .try_find(crate::render::gpui_of::element_id(
                &named_id(key).to_gpui().unwrap(),
            ))
            .is_some()
    })
}

fn moving(tree: &Entity<ViewTree>, native: &gpui_kit::VisualTestContext) -> bool {
    tree.read_with(native, |tree, _| tree.page_moving())
}

#[gpui_kit::test]
fn a_page_a_press_opens_is_timed_until_it_moves(cx: &mut gpui_kit::TestAppContext) {
    let _on = crate::perf::on_for_test();
    cx.update(listen);
    let waits = || {
        let shell = crate::perf::snapshot(false)["shell"].take();
        ["page.came", "page.moves"].map(|stage| shell[stage]["n"].as_u64())
    };
    let press = |tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext| {
        let now = rt::time::Instant::now();
        tree.update(native, |tree, _| tree.set_answers_press(Some(now)))
    };
    let (tree, mut native) = open(cx, page("rooms", 0));
    drawn_for("open");
    press(&tree, &mut native);
    show(&tree, &mut native, page("room", 1));
    assert_eq!(waits(), [Some(1), None], "it stands off the edge");
    assert!(!drawn_for("open").is_empty(), "its first drawing");
    plays(&tree, &mut native, 3);
    assert_eq!(waits(), [Some(1), Some(1)], "from the press, once");
    later(&tree, &mut native, Duration::from_secs(1));
    press(&tree, &mut native);
    show(&tree, &mut native, page("rooms", 0));
    plays(&tree, &mut native, 3);
    assert_eq!(
        waits(),
        [Some(1), Some(1)],
        "a page gone back to is not one"
    );
}

#[gpui_kit::test]
fn a_push_and_a_pop_slide_and_land_still(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = open(cx, page("rooms", 0));
    show(&tree, &mut native, page("room", 1));
    assert!(moving(&tree, &native));
    assert_eq!(
        left(&mut native, "room"),
        WIDTH,
        "the new page starts off the right edge"
    );
    assert_eq!(left(&mut native, "rooms"), 0.);
    later(&tree, &mut native, Duration::from_millis(100));
    let (over, under) = (left(&mut native, "room"), left(&mut native, "rooms"));
    assert!(0. < over && over < WIDTH, "{over}");
    assert!((-WIDTH * 0.3..0.).contains(&under), "{under}");
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(!moving(&tree, &native));
    assert_eq!(left(&mut native, "room"), 0.);
    assert!(!drawn(&mut native, "rooms"), "the old page is gone");

    show(&tree, &mut native, page("rooms", 0));
    assert!(moving(&tree, &native));
    assert_eq!(
        left(&mut native, "room"),
        0.,
        "the popped page starts in place"
    );
    later(&tree, &mut native, Duration::from_millis(100));
    let (over, under) = (left(&mut native, "room"), left(&mut native, "rooms"));
    assert!(0. < over && over < WIDTH, "{over}");
    assert!(-WIDTH * 0.3 < under && under < 0., "{under}");
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(!moving(&tree, &native));
    assert_eq!(left(&mut native, "rooms"), 0.);
    assert!(!drawn(&mut native, "room"));
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn the_page_going_is_as_large_as_it_stood_and_follows_its_views_text_size(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let points = |points: u8| crate::session::TextSize::of_points(Some(points.into()));
    let wide = |native: &mut gpui_kit::VisualTestContext| {
        native.update(crate::render::draw_frame);
        f32::from(bounds(native, "card").size.width)
    };
    let card = container_with_style("card", div().size(px(85.)).style().clone(), []);
    let (tree, mut native) = open(cx, page_of("rooms", 0, vec![card]));
    tree.update(&mut native, |tree, cx| {
        tree.set_text_size(Some(points(21)), cx)
    });
    assert_eq!(wide(&mut native), 105.);
    show(&tree, &mut native, page("room", 1));
    assert!(moving(&tree, &native));
    assert_eq!(wide(&mut native), 105., "the page going shrank");
    tree.update(&mut native, |tree, cx| {
        tree.set_text_size(Some(points(17)), cx)
    });
    assert_eq!(wide(&mut native), 85., "the page going kept the old size");
    crate::contract::testing::touch_first_for_test(false);
}

fn held_at(page: &str, depth: u32, id: &str, top: f32, side: f32) -> wire::Node {
    let face = named_at("face", FLIES, id, top, side);
    page_of(page, depth, vec![face])
}

fn named_at(name: &str, flies: Duration, id: &str, top: f32, side: f32) -> wire::Node {
    let motion = wire::Motion {
        moves: Some(wire::Moves {
            timing: wire::Timing {
                duration_ms: flies.as_millis() as u32,
                ..Default::default()
            },
            name: Some(name.into()),
            slides: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let look = div()
        .absolute()
        .top(px(top))
        .left(px(0.))
        .w(px(side))
        .h(px(side));
    let mut look = look;
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(id)),
        style: crate::render::test_style(look.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

#[gpui_kit::test]
fn what_two_pages_hold_by_one_name_goes_from_the_one_to_the_other_and_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let middle = |native: &mut gpui_kit::VisualTestContext, key: &str| {
        f32::from(bounds(native, key).center().y)
    };
    let people = || held_at("people", 0, "row", 300., 40.);
    let person = || held_at("person", 1, "head", 60., 80.);
    let (tree, mut native) = open(cx, people());
    show(&tree, &mut native, person());
    assert_eq!(left(&mut native, "person"), 0., "the page does not slide");
    near(
        middle(&mut native, "head"),
        320.,
        "it starts where the row had it",
    );
    plays(&tree, &mut native, 12);
    let on_its_way = middle(&mut native, "head");
    assert!((101. ..319.).contains(&on_its_way), "{on_its_way}");
    plays(&tree, &mut native, 40);
    assert!(!moving(&tree, &native));
    near(middle(&mut native, "head"), 100., "and ends at the head");

    show(&tree, &mut native, people());
    assert_eq!(left(&mut native, "person"), 0.);
    near(middle(&mut native, "row"), 100., "and goes back from there");
    plays(&tree, &mut native, 50);
    near(middle(&mut native, "row"), 320., "to its row");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_name_goes_from_row_to_row_of_a_page_that_no_row_was_drawn_on_since_it_came_to_rest(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let room = |held: usize| {
        let row = |at: usize| {
            let motion = wire::Motion {
                moves: Some(super::motion::goes(Some("face"))),
                ..Default::default()
            };
            let look = div().w(px(40.)).h(px(40.));
            let face = super::moves::moving("face", look, motion, Vec::new());
            let look = div().w_full().h(px(60.)).flex_none().style().clone();
            container_with_style(&format!("row-{at}"), look, (at == held).then_some(face))
        };
        page_of("room", 1, (0..2).map(row).collect())
    };
    let top = |native: &mut gpui_kit::VisualTestContext| f32::from(bounds(native, "face").top());
    let (tree, mut native) = open(cx, page("rooms", 0));
    show(&tree, &mut native, room(0));
    assert!(left(&mut native, "room") > 0., "the page does not slide");
    later(&tree, &mut native, Duration::from_secs(1));
    plays(&tree, &mut native, 5);
    assert!(!moving(&tree, &native));
    let began = top(&mut native);
    show(&tree, &mut native, room(1));
    near(top(&mut native), began, "it starts from the row it was in");
    plays(&tree, &mut native, 100);
    near(top(&mut native), began + 60., "and ends in the other");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_and_the_name_it_takes_along_are_on_their_way_in_its_first_drawing(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let mut drawn_after_a_wait = |was: wire::Node, now: wire::Node, key: &str| {
        let (tree, mut native) = open(cx, was);
        native.run_until_parked();
        native.update(|window, cx| {
            tree.update(cx, |tree, cx| tree.replace(now, &[], cx));
            (cx.background_executor()).advance_clock(Duration::from_millis(40));
            crate::render::draw_frame(window, cx);
        });
        bounds(&mut native, key)
    };
    let slid = drawn_after_a_wait(page("rooms", 0), page("room", 1), "room");
    let left = f32::from(slid.left());
    assert!(0. < left && left < WIDTH, "a page off the edge: {left}");
    let people = held_at("people", 0, "row", 300., 40.);
    let person = held_at("person", 1, "head", 60., 80.);
    let flown = drawn_after_a_wait(people, person, "head");
    let middle = f32::from(flown.center().y);
    assert!(100. < middle && middle < 320., "a name: {middle}");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_line_of_words_starts_where_its_box_starts_and_is_as_tall(cx: &mut gpui_kit::TestAppContext) {
    let named = |page: &str, depth: u32, id: &str, [left, top, wide, tall]: [f32; 4]| {
        let motion = wire::Motion {
            moves: Some(wire::Moves {
                timing: wire::Timing {
                    duration_ms: 400,
                    ..Default::default()
                },
                name: Some("name".into()),
                line: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let mut look = div().absolute().left(px(left)).top(px(top));
        look = look.w(px(wide)).h(px(tall));
        let name = wire::Node::Container(view_wire::ContainerNode {
            id: Some(named_id(id)),
            style: crate::render::test_style(look.style().clone()),
            interactivity: Some(Box::new(wire::Interactivity {
                motion: Some(Box::new(motion)),
                ..Default::default()
            })),
            children: Vec::new(),
        });
        page_of(page, depth, vec![name])
    };
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = open(cx, named("rooms", 0, "row", [60., 300., 280., 20.]));
    show(
        &tree,
        &mut native,
        named("room", 1, "head", [50., 10., 100., 40.]),
    );
    let middle = bounds(&mut native, "head").center();
    near(
        f32::from(middle.x),
        60. + 100. * 0.5 * 0.5,
        "half as big, from the row's start",
    );
    near(f32::from(middle.y), 310., "on the row's line");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn the_pages_fade_for_as_long_as_the_slowest_name_between_them_flies(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let step = Duration::from_millis(50);
    let holding = |page: &str, depth: u32, top: f32, slowest: Duration| {
        let named = |name: &str, flies: Duration| {
            named_at(name, flies, &format!("{page}-{name}"), top, 40.)
        };
        let held = vec![named("face", step), named("name", slowest)];
        page_of(page, depth, held)
    };
    let (tree, mut native) = open(cx, holding("people", 0, 300., step));
    for slowest in [Duration::from_millis(200), Duration::from_millis(600)] {
        for (page, depth, top) in [("person", 1, 60.), ("people", 0, 300.)] {
            show(&tree, &mut native, holding(page, depth, top, slowest));
            later(&tree, &mut native, slowest - step);
            assert!(moving(&tree, &native), "{page} came before its name");
            later(&tree, &mut native, step);
            assert!(!moving(&tree, &native), "{page} is still coming");
        }
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_slides_over_one_its_view_keeps_out_of_sight_and_no_name_goes_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let room = || page_alone("room", 0, vec![named_at("face", FLIES, "face", 60., 40.)]);
    let view = |children| container_with_style("view", div().size_full().style().clone(), children);
    let shown = || view(vec![room()]);
    let covered = || {
        let kept = wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(div().hidden().style().clone()),
            interactivity: None,
            children: vec![room()],
        });
        view(vec![page_alone("details", 1, Vec::new()), kept])
    };
    let slides = |tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext| {
        plays(tree, native, 3);
        let details = left(native, "details");
        assert!(
            0. < details && details < WIDTH,
            "it does not slide: {details}"
        );
        assert_eq!(left(native, "face"), left(native, "room"));
        let top = f32::from(bounds(native, "face").top());
        near(top, 60., "the name stands where it stood");
    };
    let (tree, mut native) = open(cx, shown());
    show(&tree, &mut native, covered());
    slides(&tree, &mut native);
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(!moving(&tree, &native));

    show(&tree, &mut native, shown());
    slides(&tree, &mut native);
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_that_comes_while_the_one_before_it_is_out_of_sight_is_put_in_place(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let people = || held_at("people", 0, "row", 300., 40.);
    let (tree, mut native) = open(cx, people());
    tree.update(&mut native, |tree, _| tree.goes_elsewhere());
    show(&tree, &mut native, held_at("person", 1, "head", 60., 80.));
    assert!(!moving(&tree, &native), "it moves once more by itself");
    assert_eq!(left(&mut native, "person"), 0.);
    let head = f32::from(bounds(&mut native, "head").center().y);
    near(head, 100., "what it shares with the last page stands still");
    assert!(!drawn(&mut native, "people"));

    show(&tree, &mut native, people());
    assert!(moving(&tree, &native), "a page seen since moves again");
    crate::contract::testing::touch_first_for_test(false);
}

/// A tree in its pane, which is not drawn while it is behind another tab.
struct Tab {
    tree: Entity<ViewTree>,
    is_behind: bool,
}

impl gpui_kit::Render for Tab {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        let tree = gpui_kit::AnyView::from(self.tree.clone())
            .cached(gpui_kit::StyleRefinement::default().size_full());
        div()
            .size_full()
            .children((!self.is_behind).then_some(tree))
    }
}

#[gpui_kit::test]
fn a_page_that_comes_to_a_pane_behind_another_tab_is_put_in_place(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(WIDTH), px(844.)), |_, cx| Tab {
        tree: cx.new(|_| ViewTree::new(held_at("people", 0, "row", 300., 40.))),
        is_behind: false,
    });
    let tab = window.root(cx).unwrap();
    let tree = tab.read_with(cx, |tab, _| tab.tree.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let goes_behind = |is_behind, native: &mut gpui_kit::VisualTestContext| {
        tab.update(native, |tab, cx| {
            tab.is_behind = is_behind;
            cx.notify();
        });
        native.update(crate::render::draw_frame);
    };
    goes_behind(true, &mut native);
    show(&tree, &mut native, held_at("person", 1, "head", 60., 80.));
    goes_behind(false, &mut native);
    assert!(!moving(&tree, &native), "it slides in late");
    assert_eq!(left(&mut native, "person"), 0.);
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_that_comes_as_its_sheet_goes_down_is_put_in_place(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let whole = div().size_full().style().clone();
    let menu = wire::Node::Sheet {
        id: named_id("menu"),
        label: Some("Menu".into()),
        style: crate::render::plain_style(),
        detents: vec![0.5],
        on_dismiss: None,
        docks_below: None,
        child: Box::new(container_with_style("menu-rows", whole, [])),
    };
    let (tree, mut native) = open(cx, page_of("rooms", 0, vec![menu]));
    let sheet = crate::motion::idiom().sheet.duration;
    later(&tree, &mut native, sheet);
    show(&tree, &mut native, page("room", 1));
    assert!(!moving(&tree, &native), "the page moves as the sheet does");
    assert_eq!(left(&mut native, "room"), 0.);
    assert!(!drawn(&mut native, "rooms"));
    assert!(drawn(&mut native, "menu-rows"), "the sheet goes down");
    later(&tree, &mut native, sheet);
    assert!(!drawn(&mut native, "menu-rows"));

    assert!(drag(&tree, &mut native, 0.5));
    assert!(drawn(&mut native, "rooms"), "a swipe back uncovers it");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn under_a_finger_the_page_slides_with_what_it_holds(cx: &mut gpui_kit::TestAppContext) {
    let people = || held_at("people", 0, "row", 300., 40.);
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = open(cx, people());
    show(&tree, &mut native, held_at("person", 1, "head", 60., 80.));
    later(&tree, &mut native, FLIES);
    assert!(drag(&tree, &mut native, 0.5));
    tree.update(&mut native, |tree, _| tree.back_heard());
    show(&tree, &mut native, people());
    assert!(
        left(&mut native, "person") > 0.,
        "it goes on from the finger"
    );
    let row = f32::from(bounds(&mut native, "row").center().y);
    near(row, 320., "and the row is where it stands");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn reduce_motion_slides_nothing(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(|cx| cx.set_reduce_motion(true));
    let (tree, mut native) = open(cx, page("rooms", 0));
    show(&tree, &mut native, page("room", 1));
    later(&tree, &mut native, Duration::from_millis(50));
    assert!(moving(&tree, &native));
    assert_eq!(left(&mut native, "room"), 0.);
    assert_eq!(left(&mut native, "rooms"), 0.);
    later(&tree, &mut native, crate::motion::FADE.duration);
    assert!(!moving(&tree, &native));
    assert!(!drawn(&mut native, "rooms"));
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_at_the_same_depth_does_not_slide(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = open(cx, page("overview", 0));
    show(&tree, &mut native, page("blocks", 0));
    assert!(!moving(&tree, &native));
    assert_eq!(left(&mut native, "blocks"), 0.);
    assert!(!drawn(&mut native, "overview"));
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_pointer_window_slides_the_pages_its_view_marks_by_the_pointers_motion(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::motion_for_test(crate::motion::POINTER);
    let (tree, mut native) = open(cx, page("rooms", 0));
    show(&tree, &mut native, page("room", 1));
    assert!(moving(&tree, &native));
    assert_eq!(
        left(&mut native, "room"),
        WIDTH,
        "the new level starts off the end edge"
    );
    later(&tree, &mut native, Duration::from_millis(100));
    let over = left(&mut native, "room");
    assert!(0. < over && over < WIDTH, "{over}");
    assert_eq!(
        left(&mut native, "rooms"),
        0.,
        "the level under holds still"
    );
    later(&tree, &mut native, crate::motion::POINTER.push.duration);
    assert!(!moving(&tree, &native));
    assert_eq!(left(&mut native, "room"), 0.);
    assert!(!drawn(&mut native, "rooms"));

    show(&tree, &mut native, page("rooms", 0));
    assert!(moving(&tree, &native));
    assert_eq!(
        left(&mut native, "room"),
        0.,
        "the level going starts in place"
    );
    later(&tree, &mut native, crate::motion::POINTER.pop.duration);
    assert!(!moving(&tree, &native));
    assert_eq!(left(&mut native, "rooms"), 0.);
    assert!(!drawn(&mut native, "room"));
    crate::contract::testing::motion_for_test(crate::motion::IOS);
}

#[gpui_kit::test]
fn the_page_going_keeps_its_list_where_it_was_left(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = open(cx, page_of("rooms", 0, vec![rows("rooms")]));
    let scrolled = gpui_kit::ListOffset {
        item_ix: 1,
        offset_in_item: px(30.),
    };
    tree.update(&mut native, |tree, _| {
        let list = tree
            .variable_lists
            .values()
            .next()
            .expect("the list is drawn");
        list.state.scroll_to(scrolled);
    });
    show(&tree, &mut native, page("room", 1));
    let leaving = tree
        .read_with(&native, |tree, _| tree.leaving_page())
        .expect("the push moves");
    let top = leaving.read_with(&native, |tree, _| {
        let list = tree
            .variable_lists
            .values()
            .next()
            .expect("the list went with it");
        list.state.logical_scroll_top()
    });
    assert_eq!((top.item_ix, top.offset_in_item), (1, px(30.)));
    assert!(
        tree.read_with(&native, |tree, _| tree.variable_lists.is_empty()),
        "the page coming has no list of its own"
    );
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_pop_gives_the_page_it_uncovers_its_list_where_it_was_left(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = open(cx, page("rooms", 0));
    show(&tree, &mut native, page_of("room", 1, vec![rows("room")]));
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    let scrolled = gpui_kit::ListOffset {
        item_ix: 1,
        offset_in_item: px(30.),
    };
    tree.update(&mut native, |tree, _| {
        let list = tree
            .variable_lists
            .values()
            .next()
            .expect("the list is drawn");
        list.state.scroll_to(scrolled);
    });
    show(&tree, &mut native, page("thread", 2));
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(tree.read_with(&native, |tree, _| tree.variable_lists.is_empty()));

    show(&tree, &mut native, page_of("room", 1, vec![rows("room")]));
    let top = tree.read_with(&native, |tree, _| {
        let list = tree
            .variable_lists
            .values()
            .next()
            .expect("the room's list is drawn");
        list.state.logical_scroll_top()
    });
    assert_eq!(
        (top.item_ix, top.offset_in_item),
        (1, px(30.)),
        "the room's list started over"
    );
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(drag(&tree, &mut native, 0.3));
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_press_on_the_page_going_reaches_nothing(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let mut control = container_with_style("open", div().w_full().h(px(24.)).style().clone(), []);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut control {
        interactivity.get_or_insert_default().on_click = Some(9);
    }
    let (tree, mut native) = open(cx, page("room", 1));
    let (events, _subscription) = emitted(&tree, &mut native);
    let press = |native: &mut gpui_kit::VisualTestContext| {
        let at = point(px(WIDTH / 2.), px(10.));
        native.simulate_mouse_move(at, None, Default::default());
        native.simulate_mouse_down(at, MouseButton::Left, Default::default());
        native.simulate_mouse_up(at, MouseButton::Left, Default::default());
        native.update(crate::render::draw_frame);
    };
    let clicks = |events: &RefCell<Vec<wire::Event>>| {
        events
            .borrow()
            .iter()
            .filter(|event| matches!(event, wire::Event::Click { handler: 9, .. }))
            .count()
    };
    show(&tree, &mut native, page_of("rooms", 0, vec![control]));
    assert!(moving(&tree, &native));
    press(&mut native);
    assert_eq!(clicks(&events), 0, "the press went through the page going");
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(!moving(&tree, &native));
    press(&mut native);
    assert_eq!(
        clicks(&events),
        1,
        "the control under it is where the press was"
    );
    crate::contract::testing::touch_first_for_test(false);
}

fn pushed(cx: &mut gpui_kit::TestAppContext) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    let (tree, mut native) = open(cx, page("rooms", 0));
    show(&tree, &mut native, page("room", 1));
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(!moving(&tree, &native));
    (tree, native)
}

fn drag(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, progress: f32) -> bool {
    drag_at(tree, native, progress, 0.)
}

fn drag_at(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    progress: f32,
    speed: f32,
) -> bool {
    drag_off(tree, native, Uncovers::Parent, (progress, speed))
}

fn drag_off(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    uncovers: Uncovers,
    (progress, speed): (f32, f32),
) -> bool {
    let followed = tree.update(native, |tree, cx| {
        let held = tree.page_finger().is_some() || tree.hold_page(uncovers, cx);
        held && tree.drag_page(progress, speed, cx)
    });
    native.update(crate::render::draw_frame);
    followed
}

fn rolling(words: &str) -> wire::Node {
    let mut below = gpui_kit::StyleRefinement::default();
    below.inset.top = Some(gpui_kit::relative(1.).into());
    let enter = wire::Enter {
        pose: wire::Pose {
            style: Some(crate::render::test_style(below)),
            ..Default::default()
        },
        timing: wire::Timing {
            duration_ms: 200,
            ..Default::default()
        },
        joining: false,
    };
    let mut line = div().relative().top(gpui_kit::relative(0.));
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(words)),
        style: crate::render::test_style(line.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                enter: Some(enter),
                ..Default::default()
            })),
            ..Default::default()
        })),
        children: vec![text(&format!("{words}-words"), words)],
    })
}

#[gpui_kit::test]
fn a_line_rolling_in_on_a_page_goes_with_the_finger_between_the_frames_it_asked_for(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = open(cx, page("room", 0));
    let thread = |line: &str| page_of("thread", 1, vec![rolling(line)]);
    show(&tree, &mut native, thread("thinking"));
    later(&tree, &mut native, crate::motion::idiom().push.duration * 2);
    assert_eq!(left(&mut native, "thinking"), 0.);
    show(&tree, &mut native, thread("answering"));
    for progress in [0.25, 0.5] {
        native.executor().advance_clock(Duration::from_millis(50));
        assert!(drag(&tree, &mut native, progress));
        assert_eq!(left(&mut native, "answering"), WIDTH * progress);
    }
    crate::contract::testing::touch_first_for_test(false);
}

fn let_go_short(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) {
    tree.update(native, |tree, cx| tree.drag_page_cancelled(cx));
    native.update(crate::render::draw_frame);
}

fn finger(tree: &Entity<ViewTree>, native: &gpui_kit::VisualTestContext) -> Option<(f32, bool)> {
    tree.read_with(native, |tree, _| tree.page_finger())
}

fn frames(native: &mut gpui_kit::VisualTestContext) -> usize {
    native.update(|window, cx| {
        window.simulate_next_frame(cx);
        crate::render::draw_frame(window, cx);
        window.simulate_next_frame(cx)
    })
}

fn near(drawn: f32, expected: f32, what: &str) {
    assert!(
        (drawn - expected).abs() < 1.,
        "{what}: {drawn}, not {expected}"
    );
}

#[gpui_kit::test]
fn the_edge_swipe_drags_a_page_off_the_one_under_it_and_back(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = pushed(cx);
    assert!(!drawn(&mut native, "rooms"));
    assert!(drag(&tree, &mut native, 0.25), "the page did not follow");
    near(left(&mut native, "room"), WIDTH * 0.25, "the page on top");
    near(
        left(&mut native, "rooms"),
        -WIDTH * 0.3 * 0.75,
        "the page under it",
    );
    assert_eq!(
        frames(&mut native),
        0,
        "the finger moves it: no frame asked for"
    );
    assert!(drag(&tree, &mut native, 0.5));
    near(left(&mut native, "room"), WIDTH * 0.5, "the page on top");

    let_go_short(&tree, &mut native);
    assert_eq!(finger(&tree, &native), None);
    assert!(
        moving(&tree, &native),
        "let go short, it did not slide back"
    );
    near(
        left(&mut native, "room"),
        WIDTH * 0.5,
        "it slides back from the finger",
    );
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(!moving(&tree, &native));
    assert_eq!(left(&mut native, "room"), 0.);
    assert!(!drawn(&mut native, "rooms"));
    assert_eq!(frames(&mut native), 0, "a frame asked for once still");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_swipe_let_go_as_back_pops_from_where_the_finger_left(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = pushed(cx);
    assert!(drag(&tree, &mut native, 0.4));
    tree.update(&mut native, |tree, _| tree.back_heard());
    assert!(
        !drag(&tree, &mut native, 0.6),
        "a page let go followed again"
    );
    assert_eq!(finger(&tree, &native), Some((0.4, true)));
    near(
        left(&mut native, "room"),
        WIDTH * 0.4,
        "held where the finger left it",
    );
    assert_eq!(frames(&mut native), 0, "a held page asked for a frame");

    show(&tree, &mut native, page("rooms", 0));
    assert!(moving(&tree, &native));
    assert_eq!(finger(&tree, &native), None);
    near(
        left(&mut native, "room"),
        WIDTH * 0.4,
        "the pop starts at the finger",
    );
    near(
        left(&mut native, "rooms"),
        -WIDTH * 0.3 * 0.6,
        "the page coming back",
    );
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(!moving(&tree, &native));
    assert_eq!(left(&mut native, "rooms"), 0.);
    assert!(!drawn(&mut native, "room"));
    assert_eq!(frames(&mut native), 0, "a frame asked for once still");
    assert!(!drag(&tree, &mut native, 0.3), "a root page followed");
    crate::contract::testing::touch_first_for_test(false);
}

fn page_with_a_row(key: &str, depth: u32) -> wire::Node {
    let row = moves_by_itself(&format!("{key}-row"));
    page_of(key, depth, vec![row])
}

fn rows_move_with_their_pages(native: &mut gpui_kit::VisualTestContext, moved: &str) {
    for key in ["rooms", "room"] {
        let (page, row) = (left(native, key), left(native, &format!("{key}-row")));
        near(row, page, &format!("the row of {key}, {moved}"));
    }
}

#[gpui_kit::test]
fn a_row_that_moves_by_itself_goes_where_its_page_goes(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let step = Duration::from_millis(50);
    let lands = crate::motion::idiom().push.duration;
    let (tree, mut native) = open(cx, page_with_a_row("rooms", 0));
    show(&tree, &mut native, page_with_a_row("room", 1));
    for _ in 0..3 {
        later(&tree, &mut native, step);
        rows_move_with_their_pages(&mut native, "pushed");
    }
    assert!(left(&mut native, "rooms") < 0., "nothing was pushed");
    later(&tree, &mut native, lands);
    assert_eq!(left(&mut native, "room-row"), 0.);

    for progress in [0.25, 0.5] {
        assert!(drag(&tree, &mut native, progress));
        rows_move_with_their_pages(&mut native, "under the finger");
    }
    let_go_short(&tree, &mut native);
    later(&tree, &mut native, step);
    rows_move_with_their_pages(&mut native, "let go");
    later(&tree, &mut native, lands);
    assert_eq!(left(&mut native, "room-row"), 0.);

    show(&tree, &mut native, page_with_a_row("rooms", 0));
    for _ in 0..3 {
        later(&tree, &mut native, step);
        rows_move_with_their_pages(&mut native, "popped");
    }
    later(&tree, &mut native, lands);
    assert_eq!(left(&mut native, "rooms-row"), 0.);
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_row_in_what_unfolds_stands_still_on_the_page_going_as_the_keys_leave_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    use super::moves::{moving as declared, timing};
    crate::contract::testing::touch_first_for_test(true);
    let slides = wire::Motion {
        moves: Some(wire::Moves {
            timing: timing(),
            slides: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    let unfolds = wire::Motion {
        height: Some(timing()),
        ..Default::default()
    };
    let mut look = div().w_full().h(px(300.)).flex_none();
    let above = container_with_style("above", look.style().clone(), []);
    let row = declared("row", div().w_full().h(px(40.)), slides, Vec::new());
    let fold = declared("fold", div().w_full().flex_none(), unfolds, vec![row]);
    let stands = |native: &mut gpui_kit::VisualTestContext| f32::from(bounds(native, "row").top());
    let (tree, mut native) = open(cx, page_of("rooms", 0, vec![above, fold]));
    assert_eq!(stands(&mut native), 300.);
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| tree.replace(page("room", 1), &[], cx));
        (cx.background_executor()).advance_clock(Duration::from_millis(40));
        crate::render::draw_frame(window, cx);
    });
    assert!(left(&mut native, "rooms") < 0., "it is not on its way yet");
    let frame = Duration::from_millis(16);
    native.update(|window, cx| {
        (cx.background_executor()).advance_clock(frame);
        let of_the_new_page = cx.focus_handle();
        window.focus(&of_the_new_page, cx);
        window.simulate_next_frame(cx);
    });
    let mut stood = vec![stands(&mut native)];
    while moving(&tree, &native) && stood.len() < 100 {
        later(&tree, &mut native, frame);
        if drawn(&mut native, "row") {
            stood.push(stands(&mut native));
        }
    }
    assert!(stood.len() > 5, "{stood:?}");
    assert!(stood.iter().all(|top| *top == 300.), "{stood:?}");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_row_under_one_name_in_both_pages_goes_where_a_finger_takes_its_page(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let named = |key: &str, depth: u32| {
        let mut row = moves_by_itself(&format!("{key}-row"));
        let motion = row.interactivity_mut().and_then(|has| has.motion.as_mut());
        let moves = motion.and_then(|motion| motion.moves.as_mut());
        moves.unwrap().name = Some("row".into());
        page_of(key, depth, vec![row])
    };
    let (tree, mut native) = open(cx, named("rooms", 0));
    show(&tree, &mut native, named("room", 1));
    later(&tree, &mut native, Duration::from_millis(200));
    for progress in [0.25, 0.5] {
        assert!(drag(&tree, &mut native, progress));
        rows_move_with_their_pages(&mut native, "under the finger, under one name");
    }
    tree.update(&mut native, |tree, _| tree.back_heard());
    show(&tree, &mut native, named("rooms", 0));
    for _ in 0..3 {
        later(&tree, &mut native, Duration::from_millis(50));
        rows_move_with_their_pages(&mut native, "popped under one name");
    }
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert_eq!(left(&mut native, "rooms-row"), 0.);
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_let_go_starts_at_the_fingers_speed(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = pushed(cx);
    let velocity = |native: &gpui_kit::VisualTestContext| {
        tree.read_with(native, |tree, _| tree.page_velocity())
    };
    assert!(drag_at(&tree, &mut native, 0.2, 0.5));
    let_go_short(&tree, &mut native);
    assert_eq!(velocity(&native), Some(-0.5), "slid back from still");
    later(&tree, &mut native, crate::motion::idiom().push.duration);

    assert!(drag_at(&tree, &mut native, 0.2, 3.));
    tree.update(&mut native, |tree, _| tree.back_heard());
    show(&tree, &mut native, page("rooms", 0));
    assert_eq!(velocity(&native), Some(3.), "popped from still");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_back_answered_without_a_pop_slides_the_page_back(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = pushed(cx);
    assert!(drag(&tree, &mut native, 0.4));
    tree.update(&mut native, |tree, _| tree.back_heard());
    show(&tree, &mut native, page("room", 1));
    assert_eq!(
        finger(&tree, &native),
        Some((0.4, true)),
        "a frame at the same depth let the page go"
    );
    assert!(!moving(&tree, &native));
    tree.update(&mut native, |tree, cx| tree.back_answered(cx));
    native.update(crate::render::draw_frame);
    assert_eq!(finger(&tree, &native), None);
    assert!(moving(&tree, &native), "the page held did not slide back");
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert_eq!(left(&mut native, "room"), 0.);
    assert!(!drawn(&mut native, "rooms"));
    assert_eq!(frames(&mut native), 0, "a frame asked for once still");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_with_none_kept_under_it_follows_over_a_blank(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = open(cx, page("room", 1));
    assert!(drag(&tree, &mut native, 0.3), "opened straight, it stayed");
    near(left(&mut native, "room"), WIDTH * 0.3, "opened straight");
    tree.update(&mut native, |tree, _| tree.back_heard());
    show(&tree, &mut native, page("rooms", 0));
    near(left(&mut native, "room"), WIDTH * 0.3, "the pop's start");
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    show(&tree, &mut native, page("member", 2));
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(drag(&tree, &mut native, 0.3), "two over the one kept");
    assert!(
        !drawn(&mut native, "rooms"),
        "a page that Back does not show is under the finger"
    );
    let_go_short(&tree, &mut native);
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert_eq!(left(&mut native, "member"), 0.);
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_swipe_uncovers_the_page_back_shows_and_no_other(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = pushed(cx);
    show(&tree, &mut native, page("thread", 2));
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    let under = [
        (Uncovers::Parent, [true, false]),
        (Uncovers::Root, [false, true]),
        (Uncovers::Unseen, [false, false]),
    ];
    for (uncovers, shown) in under {
        assert!(drag_off(&tree, &mut native, uncovers, (0.4, 0.)));
        near(left(&mut native, "thread"), WIDTH * 0.4, "the page on top");
        assert_eq!(
            ["room", "rooms"].map(|page| drawn(&mut native, page)),
            shown,
            "{uncovers:?}"
        );
        let_go_short(&tree, &mut native);
        later(&tree, &mut native, crate::motion::idiom().push.duration);
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_let_go_as_a_return_pops_to_the_place_shown_at_any_depth(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    for (place, depth) in [("other", 1), ("thread", 2), ("rooms", 0)] {
        let (tree, mut native) = pushed(cx);
        assert!(drag_off(&tree, &mut native, Uncovers::Unseen, (0.4, 0.)));
        tree.update(&mut native, |tree, _| {
            tree.back_returned();
            tree.set_back_queued(true);
        });
        show(&tree, &mut native, page("room", 1));
        assert_eq!(
            finger(&tree, &native),
            Some((0.4, true)),
            "{place}: a frame before the return's let the page go"
        );
        tree.update(&mut native, |tree, _| tree.set_back_queued(false));
        show(&tree, &mut native, page(place, depth));
        assert_eq!(finger(&tree, &native), None);
        near(left(&mut native, "room"), WIDTH * 0.4, place);
        later(&tree, &mut native, crate::motion::idiom().push.duration);
        assert_eq!(left(&mut native, place), 0.);
        assert!(!drawn(&mut native, "room"), "{place}: the page left stayed");
        assert_eq!(frames(&mut native), 0, "{place}: a frame once still");
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_returned_to_stands_where_it_was_left_and_the_one_a_finger_takes_off_it_stays_put(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let room = || {
        let tall = div().h(px(3000.)).w_full().flex_none().style().clone();
        let mut talk = div().size_full().flex().flex_col();
        talk.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
        let rows = container_with_style("rows", tall, []);
        page_of(
            "room",
            1,
            vec![container_with_style("talk", talk.style().clone(), [rows])],
        )
    };
    let talk = ["view", "room", "talk"].map(named_id);
    let reader_scrolls_to = |tree: &Entity<ViewTree>, native: &mut _, y: f32| {
        tree.update(native, |tree, cx| {
            let scroller = tree.scrolls.get(&talk[..]).expect("the talk scrolls");
            scroller.handle.set_offset(point(px(0.), px(y)));
            cx.notify();
        })
    };
    let (tree, mut native) = open(cx, room());
    reader_scrolls_to(&tree, &mut native, -900.);
    let stood = tree.read_with(&native, |tree, _| tree.stood());
    show(&tree, &mut native, room());
    reader_scrolls_to(&tree, &mut native, -300.);
    native.update(crate::render::draw_frame);
    assert!(drag_off(&tree, &mut native, Uncovers::Unseen, (0.4, 0.)));
    tree.update(&mut native, |tree, cx| {
        tree.back_returned();
        tree.stands_again(stood, cx);
        tree.replace(room(), &[], cx);
    });
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, cx| {
        assert_eq!(tree.scrolled_for_test(&talk), Some(-900.));
        let leaving = tree.leaving_page().expect("the page slides off");
        assert_eq!(leaving.read(cx).scrolled_for_test(&talk[1..]), Some(-300.));
    });
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn each_depth_keeps_the_page_under_it(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = pushed(cx);
    show(&tree, &mut native, page("member", 2));
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(drag(&tree, &mut native, 0.5));
    assert!(drawn(&mut native, "room") && !drawn(&mut native, "rooms"));
    let_go_short(&tree, &mut native);
    later(&tree, &mut native, crate::motion::idiom().push.duration);

    show(&tree, &mut native, page("room", 1));
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(drag(&tree, &mut native, 0.5));
    assert!(drawn(&mut native, "rooms") && !drawn(&mut native, "member"));
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_sheet_over_the_page_or_reduce_motion_holds_it_still(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = pushed(cx);
    native.update(|_, cx| cx.set_reduce_motion(true));
    assert!(
        !drag(&tree, &mut native, 0.3),
        "it followed under Reduce Motion"
    );
    native.update(|_, cx| cx.set_reduce_motion(false));

    let sheet = wire::Node::Sheet {
        id: named_id("actions"),
        label: Some("Message actions".into()),
        style: crate::render::plain_style(),
        detents: vec![0.5, 1.],
        on_dismiss: Some(7),
        child: Box::new(text("copy", "Copy text")),
        docks_below: None,
    };
    show(
        &tree,
        &mut native,
        page_of("room", 1, vec![text("room-words", "room"), sheet]),
    );
    assert!(!drag(&tree, &mut native, 0.3), "it followed under a sheet");
    assert_eq!(finger(&tree, &native), None);
    crate::contract::testing::touch_first_for_test(false);
}

fn rests(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext) -> bool {
    native.update(|_, cx| tree.read(cx).page_rests(cx))
}

#[gpui_kit::test]
fn a_box_going_out_with_a_menu_open_in_it_holds_the_page_no_longer(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let (tree, mut native) = pushed(cx);
    assert!(rests(&tree, &mut native));
    let menu = wire::Node::Overlay {
        id: named_id("menu"),
        label: Some("Actions".into()),
        on_dismiss: None,
        children: vec![container("under", []), container("items", [])],
        style: crate::render::plain_style(),
    };
    let mut card = super::motion::card(rgb(0xff0000).into());
    if let wire::Node::Container(card) = &mut card {
        card.children.push(menu);
    }
    show(&tree, &mut native, page_of("room", 1, vec![card]));
    assert!(!rests(&tree, &mut native), "a menu is over the page");
    show(&tree, &mut native, page("room", 1));
    for _ in 0..3 {
        later(&tree, &mut native, Duration::from_secs(1));
    }
    assert!(rests(&tree, &mut native), "a menu long gone holds the page");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_left_on_top_as_it_already_stood_comes_to_rest(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let stands = |key: &str, depth: u32| {
        let mut place = div().absolute().inset_0();
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(named_id(key)),
            style: crate::render::test_style(place.style().clone()),
            interactivity: Some(Box::new(wire::Interactivity {
                page: Some(depth),
                ..Default::default()
            })),
            children: vec![text(&format!("{key}-words"), key)],
        })
    };
    let both = container_with_style(
        "view",
        sized_style(Some(fill()), Some(fill())),
        [stands("over", 2), stands("room", 1)],
    );
    let one = container_with_style(
        "view",
        sized_style(Some(fill()), Some(fill())),
        [stands("room", 1)],
    );
    let (tree, mut native) = open(cx, both);
    show(&tree, &mut native, one);
    for _ in 0..3 {
        later(&tree, &mut native, Duration::from_secs(1));
    }
    assert!(rests(&tree, &mut native), "the page never comes to rest");
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn the_page_kept_under_opens_no_device(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let style = crate::render::test_style(div().w(px(40.)).h(px(40.)).style().clone());
    let camera = wire::Node::Camera {
        id: named_id("camera"),
        style,
        device: Some("no-such".into()),
        mirror: true,
        object_fit: wire::ImageObjectFit::Cover,
        on_state: None,
        publish: None,
    };
    let microphone = wire::Node::Microphone {
        id: named_id("mic"),
        style,
        device: Some("no-such".into()),
        output: None,
        monitor: false,
        revision: 0,
        commands: Vec::new(),
        on_state: None,
        publish: None,
        muted: false,
        on_level: None,
    };
    let voice = wire::Node::Remote {
        id: named_id("voice"),
        style,
        track: view_wire::methods::LiveTrack {
            room: "lobby".into(),
            name: "voice/7".into(),
        },
        media: wire::RemoteMedia::Audio { output: None },
        on_state: None,
    };
    let box_below = div().w(px(40.)).h(px(40.)).style().clone();
    let below = container_with_style("below", box_below, []);
    let pieces = vec![camera, microphone, voice, below];
    let (tree, mut native) = open(cx, page_of("call", 0, pieces));
    let above_below = |native: &mut gpui_kit::VisualTestContext| {
        bounds(native, "below").top() - bounds(native, "call").top()
    };
    let above = above_below(&mut native);
    assert_eq!(above, px(120.), "each piece takes its place");
    show(&tree, &mut native, page("room", 1));
    let kept = tree
        .read_with(&native, |tree, _| tree.leaving_page())
        .expect("the push moves");
    later(&tree, &mut native, crate::motion::idiom().push.duration);
    assert!(drag(&tree, &mut native, 0.5), "the page did not follow");
    assert_eq!(
        above_below(&mut native),
        above,
        "the copy lost the pieces' places"
    );
    let opened = kept.read_with(&native, |kept, _| {
        kept.calls.opened() + kept.videos.opened() + kept.sounds.opened()
    });
    assert_eq!(opened, 0, "the copy opened a track");
    #[cfg(feature = "av")]
    {
        let (cameras, meters) = kept.read_with(&native, |kept, _| kept.media_for_test());
        assert!(
            cameras.is_empty() && meters.is_empty(),
            "the copy opened a device"
        );
    }
    crate::contract::testing::touch_first_for_test(false);
}

#[gpui_kit::test]
fn a_page_that_slides_off_shows_the_words_last_typed_in_it(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = open(cx, page("rooms", 0));
    let form = page_of("room", 1, vec![input("Name", false, false)]);
    show(&tree, &mut native, form);
    later(&tree, &mut native, Duration::from_secs(1));
    let state = super::typed::focused(&tree, &mut native);
    native.simulate_keystrokes("right");
    native.simulate_input(" typed");
    let words = super::typed::value(&state, &mut native);
    assert_eq!(words, "hunter2 typed");
    show(&tree, &mut native, page("rooms", 0));
    let leaving = tree.read_with(&native, |tree, _| tree.leaving_page());
    let leaving = leaving.expect("the page slides off");
    native.update(crate::render::draw_frame);
    let leaves = leaving.read_with(&native, |tree, _| tree.first_input_for_test());
    let leaves = leaves.expect("its field is drawn");
    assert_eq!(super::typed::value(&leaves, &mut native), words);
}
