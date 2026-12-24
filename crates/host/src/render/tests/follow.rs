use super::*;
use crate::render::commands::ScrollRequest;
use crate::runtime::Touched;

fn row(key: u64) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Integer(key)),
        style: crate::render::test_style(div().w_full().h(px(40.)).style().clone()),
        interactivity: Default::default(),
        children: vec![],
    })
}

pub(super) fn page(
    rows: u64,
    follows_tail: bool,
    revision: u64,
    commands: Vec<wire::ListCommand>,
) -> wire::Node {
    let rows: Vec<wire::Node> = (0..rows).map(row).collect();
    let talk = wire::Node::List {
        id: named_id("talk"),
        path: vec![named_id("page"), named_id("talk")],
        item_count: rows.len(),
        alignment: wire::ListAlignment::Top,
        overdraw: 32.,
        sizing: wire::ListSizingBehavior::Infer,
        following_tail: follows_tail,
        revision,
        commands,
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().w_full().flex_none().style().clone()),
        interactivity: Default::default(),
        children: rows,
    };
    let above = container_with_style(
        "above",
        div().w_full().flex_none().h(px(100.)).style().clone(),
        [],
    );
    let composer = container_with_style(
        "composer",
        div().w_full().flex_none().h(px(60.)).style().clone(),
        [],
    );
    let mut scroller = div().size_full().flex().flex_col();
    scroller.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    container_with_style("page", scroller.style().clone(), [above, talk, composer])
}

fn spliced(from: u64, rows: u64) -> wire::ListCommand {
    wire::ListCommand::Splice {
        start: from as usize,
        end: from as usize,
        count: (rows - from) as usize,
    }
}

fn grown(rows: u64, from: u64, follows_tail: bool, revision: u64) -> wire::Node {
    page(rows, follows_tail, revision, vec![spliced(from, rows)])
}

fn draw(native: &mut gpui_kit::VisualTestContext) {
    native.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.simulate_next_frame(cx);
    });
    native.run_until_parked();
}

pub(super) fn opened(
    cx: &mut gpui_kit::TestAppContext,
    follows_tail: bool,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let root = page(20, follows_tail, 1, Vec::new());
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(root)))
    });
    let seat = window.root(cx).unwrap();
    let tree = seat.read_with(cx, |seat, _| seat.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        window.activate_window();
        seat.update(cx, |_, cx| cx.notify());
    });
    for _ in 0..4 {
        draw(&mut native);
    }
    (tree, native)
}

pub(super) fn shown(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    root: wire::Node,
) {
    native.update(|_, cx| {
        tree.update(cx, |tree, cx| {
            tree.replace_touched(root, &[], Touched::Whole, cx)
        })
    });
    for _ in 0..4 {
        draw(native);
    }
}

pub(super) fn posted(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    follows_tail: bool,
) {
    let post = vec![spliced(20, 21), wire::ListCommand::ScrollToEnd];
    shown(tree, native, page(21, follows_tail, 2, post));
}

pub(super) fn scrolled(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> Option<f32> {
    tree.read_with(native, |tree, _| {
        tree.scrolled_for_test(&[named_id("page")])
    })
}

pub(super) fn reader_scrolls_to(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    y: f32,
) {
    native.update(|_, cx| {
        tree.update(cx, |tree, cx| {
            let page = tree
                .scrolls
                .get(&[named_id("page")][..])
                .expect("the page scrolls");
            page.handle.set_offset(point(px(0.), px(y)));
            cx.notify();
        })
    });
    for _ in 0..2 {
        draw(native);
    }
}

#[gpui_kit::test]
fn a_post_in_a_list_that_follows_its_tail_takes_the_page_to_its_end_and_keeps_it_there(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, true);
    posted(&tree, &mut native, true);
    assert_eq!(
        scrolled(&tree, &mut native),
        Some(-700.),
        "the page ends under the composer that follows the list"
    );
    shown(&tree, &mut native, grown(25, 21, true, 3));
    assert_eq!(
        scrolled(&tree, &mut native),
        Some(-860.),
        "rows that arrive keep the page at its end"
    );
}

#[gpui_kit::test]
fn a_reader_off_the_end_pauses_the_follow_and_back_at_the_end_resumes_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, true);
    posted(&tree, &mut native, true);
    reader_scrolls_to(&tree, &mut native, -300.);
    shown(&tree, &mut native, grown(25, 21, true, 3));
    assert_eq!(
        scrolled(&tree, &mut native),
        Some(-300.),
        "a reader who left the end stays where they are"
    );
    reader_scrolls_to(&tree, &mut native, -860.);
    shown(&tree, &mut native, grown(30, 25, true, 4));
    assert_eq!(
        scrolled(&tree, &mut native),
        Some(-1060.),
        "back at the end, the page follows it again"
    );
}

#[gpui_kit::test]
fn the_view_placing_its_scroller_ends_the_follow(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(cx, true);
    posted(&tree, &mut native, true);
    native.update(|_, cx| {
        tree.update(cx, |tree, cx| {
            let page = [named_id("page")];
            tree.scroll_command(&page, ScrollRequest::Absolute(0., 0.), cx)
                .expect("the page is a scroller")
        })
    });
    shown(&tree, &mut native, grown(25, 21, true, 3));
    assert_eq!(
        scrolled(&tree, &mut native),
        Some(0.),
        "the view put its page at the top, and rows that arrive leave it there"
    );
}

#[gpui_kit::test]
fn a_page_that_opens_follows_nothing(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(cx, true);
    assert_eq!(scrolled(&tree, &mut native), Some(0.));
    shown(&tree, &mut native, grown(25, 20, true, 2));
    assert_eq!(
        scrolled(&tree, &mut native),
        Some(0.),
        "no end was asked for, so the page stays at its top"
    );
}

#[gpui_kit::test]
fn a_post_in_a_list_that_follows_no_tail_shows_its_row_and_nothing_follows(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, false);
    posted(&tree, &mut native, false);
    assert_eq!(
        scrolled(&tree, &mut native),
        Some(-640.),
        "the least move that shows the last row"
    );
    shown(&tree, &mut native, grown(25, 21, false, 3));
    assert_eq!(scrolled(&tree, &mut native), Some(-640.), "nothing follows");
}

#[gpui_kit::test]
fn the_overlay_tracks_the_page_not_the_position_of_its_content(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = opened(cx, true);
    let with_overlay = |when| {
        let mut root = page(20, true, 1, Vec::new());
        let wire::Node::Container(body) = &mut root else {
            unreachable!()
        };
        let mut action = div().absolute().bottom_0().w_full().h(px(40.));
        body.children
            .push(wire::Node::Container(wire::ContainerNode {
                id: Some(named_id("action")),
                style: crate::render::test_style(action.style().clone()),
                interactivity: Some(Box::new(wire::Interactivity {
                    scroll_overlay: Some(when),
                    ..Default::default()
                })),
                children: Vec::new(),
            }));
        root
    };
    let bottom = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, _| {
            window
                .try_find(crate::render::view_id("action"))
                .map(|action| action.bounds().bottom())
        })
    };
    shown(
        &tree,
        &mut native,
        with_overlay(wire::ScrollOverlay::BeforeEnd),
    );
    reader_scrolls_to(&tree, &mut native, -100.);
    assert_eq!(bottom(&mut native), Some(px(300.)));
    reader_scrolls_to(&tree, &mut native, -660.);
    assert_eq!(bottom(&mut native), None);
    assert_eq!(scrolled(&tree, &mut native), Some(-660.));
    shown(
        &tree,
        &mut native,
        with_overlay(wire::ScrollOverlay::Always),
    );
    assert_eq!(bottom(&mut native), Some(px(300.)));
}

#[gpui_kit::test]
fn a_deferred_panel_and_an_unnamed_scroll_box_resolve_their_own_controls(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = opened(cx, true);
    let panel = |id, when, scrolls, control: &'static str| {
        let mut style = div().w_full().h(px(180.)).p(px(20.)).flex().flex_col();
        if scrolls {
            style.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
        }
        let action = wire::Node::Container(wire::ContainerNode {
            id: Some(named_id(control)),
            style: crate::render::test_style(
                div()
                    .absolute()
                    .bottom_0()
                    .w_full()
                    .h(px(40.))
                    .style()
                    .clone(),
            ),
            interactivity: Some(Box::new(wire::Interactivity {
                scroll_overlay: Some(when),
                ..Default::default()
            })),
            children: Vec::new(),
        });
        wire::Node::Container(wire::ContainerNode {
            id,
            style: crate::render::test_style(style.style().clone()),
            interactivity: None,
            children: vec![row(1), action],
        })
    };
    let bottom = |native: &mut gpui_kit::VisualTestContext, control: &'static str| {
        native.update(|window, _| {
            window
                .try_find(crate::render::view_id(control))
                .map(|action| action.bounds().bottom())
        })
    };
    let always = wire::ScrollOverlay::Always;
    let before = wire::ScrollOverlay::BeforeEnd;
    shown(&tree, &mut native, panel(None, always, true, "anonymous"));
    assert_eq!(bottom(&mut native, "anonymous"), Some(px(180.)));
    shown(
        &tree,
        &mut native,
        panel(Some(named_id("padded")), before, true, "fitting"),
    );
    tree.read_with(&native, |tree, _| {
        let scroll = &tree.scrolls[&[named_id("padded")][..]].handle;
        assert_eq!(scroll.max_offset().y, px(0.));
    });
    assert_eq!(bottom(&mut native, "fitting"), None);
    let deferred = |content| wire::Node::Deferred {
        priority: 0,
        content: Box::new(content),
    };
    shown(
        &tree,
        &mut native,
        deferred(panel(None, always, false, "outside")),
    );
    assert_eq!(bottom(&mut native, "outside"), None);
    shown(
        &tree,
        &mut native,
        deferred(panel(None, before, true, "ended")),
    );
    assert_eq!(bottom(&mut native, "ended"), None);
    shown(
        &tree,
        &mut native,
        deferred(panel(None, always, true, "inside")),
    );
    assert_eq!(bottom(&mut native, "inside"), Some(px(180.)));
}
