//! Where a page's scrollers stand as the reader leaves it, and as Back returns to it.
use super::follow::{self, opened, posted, reader_scrolls_to, scrolled, shown};
use super::uniform_list::uniform_node;
use super::*;
use crate::history::{At, Stood};
use crate::render::commands::ScrollRequest;

fn page(rows: u32) -> wire::Node {
    let row = |at: u32| {
        let style = div().w_full().flex_none().h(px(40.)).style().clone();
        container_with_style(&format!("row-{at}"), style, [])
    };
    let mut scroller = div().size_full().flex().flex_col();
    scroller.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    container_with_style("page", scroller.style().clone(), (0..rows).map(row))
}

fn left_at(
    cx: &mut gpui_kit::TestAppContext,
    y: f32,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext, Stood) {
    let (tree, mut native) = opened(cx, false);
    shown(&tree, &mut native, page(40));
    reader_scrolls_to(&tree, &mut native, y);
    let left = stood(&tree, &native);
    shown(&tree, &mut native, page(2));
    assert_eq!(scrolled(&tree, &mut native), Some(0.), "a shorter page");
    (tree, native, left)
}

fn stood(tree: &Entity<ViewTree>, native: &gpui_kit::VisualTestContext) -> Stood {
    tree.read_with(native, |tree, _| tree.stood())
}

fn returned(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, stood: &Stood) {
    tree.update(native, |tree, cx| tree.stands_again(stood.clone(), cx));
}

fn page_at(stood: &Stood) -> Option<At> {
    stood.0.get(&[named_id("page")][..]).copied()
}

#[gpui_kit::test]
fn a_page_stands_where_it_was_left_as_its_rows_arrive(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, left) = left_at(cx, -600.);
    returned(&tree, &mut native, &left);
    for (rows, at) in [(5, 0.), (10, -100.), (40, -600.)] {
        shown(&tree, &mut native, page(rows));
        assert_eq!(scrolled(&tree, &mut native), Some(at), "{rows} rows");
    }
    reader_scrolls_to(&tree, &mut native, -200.);
    shown(&tree, &mut native, page(50));
    assert_eq!(
        scrolled(&tree, &mut native),
        Some(-200.),
        "once there, it is the reader's"
    );
}

#[gpui_kit::test]
fn a_reader_who_scrolls_before_the_rows_arrive_stays_where_they_went(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native, left) = left_at(cx, -600.);
    returned(&tree, &mut native, &left);
    shown(&tree, &mut native, page(15));
    assert_eq!(scrolled(&tree, &mut native), Some(-300.));
    reader_scrolls_to(&tree, &mut native, -120.);
    shown(&tree, &mut native, page(40));
    assert_eq!(scrolled(&tree, &mut native), Some(-120.));
}

#[gpui_kit::test]
fn where_the_view_scrolls_its_page_it_stands(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, left) = left_at(cx, -600.);
    returned(&tree, &mut native, &left);
    shown(&tree, &mut native, page(15));
    tree.update(&mut native, |tree, cx| {
        let page = [named_id("page")];
        tree.scroll_command(&page, ScrollRequest::Absolute(0., 0.), cx)
            .expect("the page is a scroller")
    });
    shown(&tree, &mut native, page(40));
    assert_eq!(scrolled(&tree, &mut native), Some(0.));
}

#[gpui_kit::test]
fn a_page_left_before_its_rows_arrive_is_kept_where_it_was_to_stand(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native, left) = left_at(cx, -600.);
    returned(&tree, &mut native, &left);
    shown(&tree, &mut native, page(10));
    let short = stood(&tree, &native);
    assert_eq!(page_at(&short), Some(At::Offset { x: 0., y: -600. }));
    reader_scrolls_to(&tree, &mut native, -40.);
    let moved = stood(&tree, &native);
    assert_eq!(page_at(&moved), Some(At::Offset { x: 0., y: -40. }));
}

#[gpui_kit::test]
fn a_page_that_followed_its_end_follows_it_again(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(cx, true);
    posted(&tree, &mut native, true);
    let left = stood(&tree, &native);
    assert_eq!(page_at(&left), Some(At::End));
    let all_of = |end, count| wire::ListCommand::Splice {
        start: 0,
        end,
        count,
    };
    let other = follow::page(1, false, 3, vec![all_of(21, 1)]);
    shown(&tree, &mut native, other);
    assert_eq!(scrolled(&tree, &mut native), Some(0.));
    returned(&tree, &mut native, &left);
    let grown = follow::page(30, true, 4, vec![all_of(1, 30)]);
    shown(&tree, &mut native, grown);
    assert_eq!(scrolled(&tree, &mut native), Some(-1060.));
}

#[gpui_kit::test]
fn a_step_back_in_the_view_stands_what_it_draws_anew_and_leaves_what_stayed_on_screen(
    cx: &mut gpui_kit::TestAppContext,
) {
    let split = |right: &str| {
        let scroller = |key: &str| {
            let tall = div().w_full().flex_none().h(px(2000.)).style().clone();
            let mut scroller = div().w(px(200.)).h_full().flex().flex_col();
            scroller.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
            let rows = container_with_style(&format!("{key}-rows"), tall, []);
            container_with_style(key, scroller.style().clone(), [rows])
        };
        let columns = div().size_full().flex().style().clone();
        container_with_style("page", columns, [scroller("list"), scroller(right)])
    };
    let at = |tree: &Entity<ViewTree>, native: &gpui_kit::VisualTestContext, key: &str| {
        let path = [named_id("page"), named_id(key)];
        tree.read_with(native, |tree, _| tree.scrolled_for_test(&path))
    };
    let scrolls = |tree: &Entity<ViewTree>, native: &mut _, key: &str, y: f32| {
        let path = [named_id("page"), named_id(key)];
        tree.update(native, |tree, cx| {
            let handle = &tree.scrolls.get(&path[..]).expect("it scrolls").handle;
            handle.set_offset(point(px(0.), px(y)));
            cx.notify();
        })
    };
    let (tree, mut native) = opened(cx, false);
    shown(&tree, &mut native, split("log"));
    scrolls(&tree, &mut native, "list", -100.);
    scrolls(&tree, &mut native, "log", -600.);
    let left = stood(&tree, &native);
    tree.update(&mut native, |tree, _| tree.leaves());
    shown(&tree, &mut native, split("commit"));
    scrolls(&tree, &mut native, "list", -400.);
    tree.update(&mut native, |tree, cx| {
        tree.replace_touched(split("log"), &[], crate::runtime::Touched::Whole, cx);
        tree.uncovers(left, cx);
    });
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    assert_eq!(at(&tree, &native, "log"), Some(-600.));
    assert_eq!(at(&tree, &native, "list"), Some(-400.));
}

fn stepped_back(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    stood: &Stood,
    root: wire::Node,
) {
    tree.update(native, |tree, _| tree.leaves());
    shown(tree, native, page(40));
    tree.update(native, |tree, cx| {
        tree.replace_touched(root, &[], crate::runtime::Touched::Whole, cx);
        tree.uncovers(stood.clone(), cx);
    });
    for _ in 0..3 {
        native.update(crate::render::draw_frame);
        native.run_until_parked();
    }
}

#[gpui_kit::test]
fn a_step_back_in_the_view_stands_a_list_too_unless_its_frame_says_where(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, false);
    let to = |item_ix, offset_in_item| {
        wire::ListCommand::ScrollTo(wire::ListOffset {
            item_ix,
            offset_in_item,
        })
    };
    shown(&tree, &mut native, messages(40, 1, vec![to(8, 12.)]));
    assert_eq!(top_of(&tree, &native), (8, 12.));
    let left = stood(&tree, &native);
    stepped_back(&tree, &mut native, &left, messages(40, 1, Vec::new()));
    assert_eq!(top_of(&tree, &native), (8, 12.));
    let told = messages(40, 1, vec![to(20, 0.)]);
    stepped_back(&tree, &mut native, &left, told);
    assert_eq!(top_of(&tree, &native), (20, 0.));

    shown(&tree, &mut native, uniform_node("files", 200, 0..6));
    files_scrolled_to(&tree, &mut native, -480.);
    let left = stood(&tree, &native);
    let files = uniform_node("files", 200, 18..26);
    stepped_back(&tree, &mut native, &left, files.clone());
    assert_eq!(files_at(&tree, &native), -480.);
    let mut told = files;
    if let wire::Node::UniformList { scroll_request, .. } = &mut told {
        *scroll_request = Some(wire::list::UniformListScrollRequest {
            index: 40,
            strategy: wire::list::UniformListScrollStrategy::Top,
            offset: 0,
            strict: true,
        });
    }
    stepped_back(&tree, &mut native, &left, told);
    assert_eq!(files_at(&tree, &native), -960.);
}

#[gpui_kit::test]
fn a_reader_who_scrolls_a_returned_list_before_its_row_arrives_is_not_taken_back(
    cx: &mut gpui_kit::TestAppContext,
) {
    let window_of = |rows: std::ops::Range<u64>| {
        let mut list = messages(40, 1, Vec::new());
        if let wire::Node::List {
            range_start,
            children,
            ..
        } = &mut list
        {
            *range_start = rows.start as usize;
            *children = children[rows.start as usize..rows.end as usize].to_vec();
        }
        list
    };
    let (tree, mut native) = opened(cx, false);
    shown(&tree, &mut native, messages(40, 1, Vec::new()));
    let list = |tree: &ViewTree| (tree.variable_lists.values().next()).map(|it| it.state.clone());
    let state = tree.read_with(&native, |tree, _| list(tree).expect("the list"));
    state.scroll_to(gpui_kit::ListOffset {
        item_ix: 20,
        offset_in_item: px(0.),
    });
    let left = stood(&tree, &native);
    shown(&tree, &mut native, page(2));
    returned(&tree, &mut native, &left);
    shown(&tree, &mut native, window_of(0..5));
    assert_eq!(top_of(&tree, &native).0, 20, "its row is asked for");
    native.simulate_event(gpui_kit::ScrollEvent {
        position: point(px(60.), px(60.)),
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(200.))),
        ..Default::default()
    });
    native.update(crate::render::draw_frame);
    let went = top_of(&tree, &native);
    assert!(went.0 < 20, "{went:?}");
    shown(&tree, &mut native, window_of(10..30));
    assert!(top_of(&tree, &native).0 < 20, "and stays there");
}

fn messages(rows: u64, revision: u64, commands: Vec<wire::ListCommand>) -> wire::Node {
    let style = div().size_full().style().clone();
    let row = |key: u64| {
        let style = div().w_full().h(px(40.)).style().clone();
        container_with_style(&format!("message-{key}"), style, [])
    };
    wire::Node::List {
        id: named_id("messages"),
        path: vec![named_id("messages")],
        item_count: rows as usize,
        alignment: wire::ListAlignment::Top,
        overdraw: 32.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: false,
        revision,
        commands,
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(style),
        interactivity: Default::default(),
        children: (0..rows).map(row).collect(),
    }
}

fn top_of(tree: &Entity<ViewTree>, native: &gpui_kit::VisualTestContext) -> (usize, f32) {
    tree.read_with(native, |tree, _| {
        let list = tree.variable_lists.values().next().expect("the list");
        let top = list.state.logical_scroll_top();
        (top.item_ix, f32::from(top.offset_in_item))
    })
}

#[gpui_kit::test]
fn a_list_stands_at_the_row_it_was_left_at_unless_its_view_says_where(
    cx: &mut gpui_kit::TestAppContext,
) {
    let of = |rows: u64, was: u64, revision, scrolls: Option<wire::ListCommand>| {
        let splice = wire::ListCommand::Splice {
            start: 0,
            end: was as usize,
            count: rows as usize,
        };
        let commands = std::iter::once(splice).chain(scrolls).collect();
        messages(rows, revision, commands)
    };
    let to = |item_ix, offset_in_item| {
        wire::ListCommand::ScrollTo(wire::ListOffset {
            item_ix,
            offset_in_item,
        })
    };
    let (tree, mut native) = opened(cx, false);
    shown(&tree, &mut native, messages(40, 1, Vec::new()));
    let scrolled = of(40, 40, 2, Some(to(8, 12.)));
    shown(&tree, &mut native, scrolled);
    assert_eq!(top_of(&tree, &native), (8, 12.));
    let left = stood(&tree, &native);
    shown(&tree, &mut native, of(3, 40, 3, None));
    returned(&tree, &mut native, &left);
    shown(&tree, &mut native, of(5, 3, 4, None));
    assert_eq!(top_of(&tree, &native), (0, 0.), "its row is not here yet");
    shown(&tree, &mut native, of(40, 5, 5, None));
    assert_eq!(top_of(&tree, &native), (8, 12.));
    shown(&tree, &mut native, of(3, 40, 6, None));
    returned(&tree, &mut native, &left);
    let commanded = of(40, 3, 7, Some(to(20, 0.)));
    shown(&tree, &mut native, commanded);
    assert_eq!(top_of(&tree, &native), (20, 0.));
}

fn files_at(tree: &Entity<ViewTree>, native: &gpui_kit::VisualTestContext) -> f32 {
    tree.read_with(native, |tree, _| {
        let list = tree.uniform_lists.values().next().expect("the list");
        f32::from(list.scroll.0.borrow().base_handle.offset().y)
    })
}

fn files_scrolled_to(tree: &Entity<ViewTree>, native: &mut gpui_kit::VisualTestContext, y: f32) {
    tree.update(native, |tree, cx| {
        let list = tree.uniform_lists.values().next().expect("the list");
        let handle = list.scroll.0.borrow().base_handle.clone();
        handle.set_offset(point(px(0.), px(y)));
        cx.notify();
    });
    shown(tree, native, uniform_node("files", 200, 18..26));
    assert_eq!(files_at(tree, native), y);
}

#[gpui_kit::test]
fn a_uniform_list_stands_where_it_was_left(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(cx, false);
    shown(&tree, &mut native, uniform_node("files", 200, 0..6));
    files_scrolled_to(&tree, &mut native, -480.);
    let left = stood(&tree, &native);
    shown(&tree, &mut native, uniform_node("files", 3, 0..3));
    assert_eq!(files_at(&tree, &native), 0.);
    returned(&tree, &mut native, &left);
    shown(&tree, &mut native, uniform_node("files", 200, 18..26));
    assert_eq!(files_at(&tree, &native), -480.);
}
