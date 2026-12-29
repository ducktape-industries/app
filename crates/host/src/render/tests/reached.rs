//! What the keyboard reaches: brought into sight as the keys come to it, and moved by them (AX-132).
use super::keys::acts;
use super::*;
use gpui_kit::Role;

fn stop(key: &str, height: f32) -> wire::Node {
    let mut node = button(key, key);
    if let wire::Node::Container(view_wire::ContainerNode { style, .. }) = &mut node {
        let tall = div().w_full().h(px(height)).flex_none().style().clone();
        *style = crate::render::test_style(tall);
    }
    node
}

fn scroller(key: &str, children: Vec<wire::Node>) -> wire::Node {
    let mut style = div().size_full().flex().flex_col();
    style.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    container_with_style(key, style.style().clone(), children)
}

fn words(key: &str, height: f32) -> wire::Node {
    let tall = div().w_full().h(px(height)).flex_none().style().clone();
    container_with_style(key, tall, [text("words", key)])
}

struct Shown {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
}

impl Shown {
    fn new(root: wire::Node, cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(300.), px(400.)), |_, _| {
            ViewTree::new(root).with_keys_grant(true)
        });
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(|window, _| window.activate_window());
        let mut shown = Self { tree, native };
        shown.draws();
        shown
    }

    fn draws(&mut self) {
        for _ in 0..3 {
            self.native.update(crate::render::draw_frame);
            self.native.run_until_parked();
        }
    }

    fn focus(&mut self, path: &[&str]) {
        let target = path.iter().map(|key| named_id(key)).collect();
        let command = wire::WidgetCommand::Focus { target };
        self.native.update(|window, cx| {
            self.tree.update(cx, |tree, cx| {
                tree.execute_widget_command(command, window, cx).unwrap();
            });
        });
        self.draws();
    }

    fn a_key(&mut self, key: &str) {
        self.native.simulate_keystrokes(key);
        self.draws();
    }

    fn a_pointer(&mut self) {
        self.a_pointer_at(5.);
    }

    fn a_pointer_at(&mut self, down: f32) {
        let at = point(px(5.), px(down));
        self.native
            .simulate_mouse_move(at, None, gpui_kit::Modifiers::none());
    }

    fn wheel(&mut self, by: f32) {
        self.native.simulate_event(gpui_kit::ScrollEvent {
            position: point(px(5.), px(5.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
        self.draws();
    }

    fn shows(&mut self, root: wire::Node) {
        self.tree
            .update(&mut self.native, |tree, cx| tree.replace(root, &[], cx));
        self.draws();
    }

    fn tabs(&mut self) {
        self.native.update(|window, cx| window.focus_next(cx));
        self.draws();
    }

    fn scrolled(&self, path: &[&str]) -> Option<f32> {
        let path: Vec<_> = path.iter().map(|key| named_id(key)).collect();
        self.tree
            .read_with(&self.native, |tree, _| tree.scrolled_for_test(&path))
    }

    fn first_row(&self, path: &[&str]) -> usize {
        let path: Vec<_> = path.iter().map(|key| named_id(key)).collect();
        self.tree.read_with(&self.native, |tree, _| {
            tree.variable_lists[&path]
                .state
                .logical_scroll_top()
                .item_ix
        })
    }
}

fn held(height: f32, rows: impl IntoIterator<Item = wire::Node>) -> wire::Node {
    let mut held = div().w_full().h(px(height)).flex_none().flex().flex_col();
    held.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    container_with_style("held", held.style().clone(), rows)
}

fn three_held() -> wire::Node {
    held(200., ["one", "two", "three"].map(|key| stop(key, 150.)))
}

fn six_stops() -> wire::Node {
    let stops = ["one", "two", "three", "four", "five", "six"];
    scroller("page", stops.map(|key| stop(key, 150.)).to_vec())
}

#[gpui_kit::test]
fn a_control_the_keys_come_to_is_brought_into_sight(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(six_stops(), cx);
    shown.a_key("a");
    shown.focus(&["page", "six"]);
    assert_eq!(shown.scrolled(&["page"]), Some(-500.));
    shown.focus(&["page", "two"]);
    assert_eq!(shown.scrolled(&["page"]), Some(-150.));
}

#[gpui_kit::test]
fn a_control_the_keys_come_to_is_brought_into_sight_by_every_scroller_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let page = vec![words("over", 300.), three_held(), words("under", 300.)];
    let mut shown = Shown::new(scroller("page", page), cx);
    shown.a_key("a");
    shown.focus(&["page", "held", "three"]);
    assert_eq!(shown.scrolled(&["page", "held"]), Some(-250.));
    assert_eq!(shown.scrolled(&["page"]), Some(-100.));
}

#[gpui_kit::test]
fn a_control_already_shown_is_not_brought_back_from_where_the_reader_went(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut shown = Shown::new(six_stops(), cx);
    shown.a_key("a");
    shown.focus(&["page", "one"]);
    shown.a_key("pagedown");
    let read = shown.scrolled(&["page"]);
    assert!(read < Some(-300.), "{read:?}");
    shown.tree.update(&mut shown.native, |_, cx| cx.notify());
    shown.draws();
    assert_eq!(shown.scrolled(&["page"]), read);
}

#[gpui_kit::test]
fn a_press_moves_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(six_stops(), cx);
    shown.a_pointer();
    shown.focus(&["page", "six"]);
    assert_eq!(shown.scrolled(&["page"]), Some(0.));
    shown.a_key("a");
    assert_eq!(shown.scrolled(&["page"]), Some(0.), "a key pressed on it");
}

const BOXES_THAT_HAVE_EITHER_DRAWN_FIRST: std::ops::Range<usize> = 0..8;
const IN_SIGHT_AND_FAR_BELOW: [f32; 2] = [300., 900.];

fn grown(boxes: usize, to: f32, row: wire::Node) -> wire::Node {
    let over = (0..boxes).map(|at| words(&format!("box {at}"), 10.));
    let rows = over.chain([words("grows", to), row, words("under", 900.)]);
    let all = div().size_full().flex().flex_col().style().clone();
    container_with_style("root", all, [scroller("page", rows.collect())])
}

fn flush_with_the_foot_of(height: f32, boxes: usize, grown: f32) -> Option<f32> {
    Some(400. - (boxes as f32 * 10. + grown + height))
}

fn marked(key: &str, is_marked: bool) -> wire::Node {
    let mut row = words(key, 40.);
    let acts = acts(&mut row);
    acts.role = Some(Role::Group);
    acts.aria.active_descendant = is_marked;
    row
}

#[gpui_kit::test]
fn a_marked_row_is_gone_to_where_what_grew_over_it_in_that_frame_has_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    for tall in IN_SIGHT_AND_FAR_BELOW {
        for boxes in BOXES_THAT_HAVE_EITHER_DRAWN_FIRST {
            let mut shown = Shown::new(grown(boxes, tall, marked("row", false)), cx);
            shown.shows(grown(boxes, tall + 84., marked("row", true)));
            let flush = flush_with_the_foot_of(40., boxes, tall + 84.);
            let at = shown.scrolled(&["root", "page"]);
            assert_eq!(at, flush, "under {boxes} boxes and {tall}");
        }
    }
}

#[gpui_kit::test]
fn a_list_that_shows_its_marked_row_stays_as_what_grew_over_both_moves_them(
    cx: &mut gpui_kit::TestAppContext,
) {
    let list = |mark: Option<usize>| {
        held(
            120.,
            (0..6).map(|at| marked(&format!("row {at}"), mark == Some(at))),
        )
    };
    for tall in IN_SIGHT_AND_FAR_BELOW {
        for boxes in BOXES_THAT_HAVE_EITHER_DRAWN_FIRST {
            let mut shown = Shown::new(grown(boxes, tall, list(None)), cx);
            shown.shows(grown(boxes, tall + 84., list(Some(2))));
            let at = shown.scrolled(&["root", "page", "held"]);
            assert_eq!(at, Some(0.), "under {boxes} boxes and {tall}");
        }
    }
}

fn keys_come_as_it_grows(
    holds: impl Fn() -> wire::Node,
    to: &[&str],
    height: f32,
    cx: &mut gpui_kit::TestAppContext,
) {
    for tall in IN_SIGHT_AND_FAR_BELOW {
        for boxes in BOXES_THAT_HAVE_EITHER_DRAWN_FIRST {
            let mut shown = Shown::new(grown(boxes, tall, holds()), cx);
            shown.a_key("a");
            let target = to.iter().map(|key| named_id(key)).collect();
            shown.native.update(|window, cx| {
                shown.tree.update(cx, |tree, cx| {
                    let command = wire::WidgetCommand::Focus { target };
                    tree.execute_widget_command(command, window, cx).unwrap();
                    tree.replace(grown(boxes, tall + 84., holds()), &[], cx);
                });
            });
            shown.draws();
            let flush = flush_with_the_foot_of(height, boxes, tall + 84.);
            let at = shown.scrolled(&["root", "page"]);
            assert_eq!(at, flush, "under {boxes} boxes and {tall}");
        }
    }
}

#[gpui_kit::test]
fn a_control_the_keys_come_to_is_gone_to_where_what_grew_over_it_in_that_frame_has_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    keys_come_as_it_grows(|| stop("row", 40.), &["root", "page", "row"], 40., cx);
}

#[gpui_kit::test]
fn a_control_in_a_scroller_is_gone_to_where_what_grew_over_both_in_that_frame_has_them(
    cx: &mut gpui_kit::TestAppContext,
) {
    let last = ["root", "page", "held", "three"];
    keys_come_as_it_grows(three_held, &last, 200., cx);
}

fn rows_of(name: &str, rows: &[u32], mark: u32, picked: Option<u32>) -> Vec<wire::Node> {
    let drawn = rows.iter().map(|&at| {
        let mut row = words(&format!("{name} {at}"), 40.);
        let acts = acts(&mut row);
        acts.role = Some(Role::ListBoxOption);
        acts.on_click = Some(at);
        acts.aria.label = Some(format!("{name} {at}").into());
        acts.aria.selected = Some(picked == Some(at));
        acts.aria.active_descendant = at == mark;
        row
    });
    drawn.collect()
}

fn list_of(name: &str, mut style: gpui_kit::Div, rows: Vec<wire::Node>) -> wire::Node {
    let mut list = container_with_style(name, style.style().clone(), rows);
    let acts = acts(&mut list);
    acts.role = Some(Role::ListBox);
    acts.aria.label = Some(name.to_owned().into());
    acts.focusable = true;
    acts.tab_stop = Some(true);
    list
}

fn listed(name: &str, mark: u32, picked: Option<u32>) -> wire::Node {
    let rows: Vec<u32> = (0..12).collect();
    let style = div().w_full().flex().flex_col().flex_none();
    list_of(name, style, rows_of(name, &rows, mark, picked))
}

/// A list that shows three rows and scrolls to the others. Each slides to its place as the rows over
/// it go.
fn scrolled_list(rows: &[u32], mark: u32, picked: Option<u32>) -> wire::Node {
    let mut rows = rows_of("ours", rows, mark, picked);
    for row in &mut rows {
        let timing = wire::Timing {
            duration_ms: 200,
            ..Default::default()
        };
        acts(row).motion = Some(Box::new(wire::Motion {
            moves: Some(wire::Moves {
                timing,
                ..Default::default()
            }),
            ..Default::default()
        }));
    }
    let mut style = div().w_full().h(px(120.)).flex().flex_col().flex_none();
    style.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    list_of("ours", style, rows)
}

fn all_but(gone: &[u32]) -> Vec<u32> {
    (0..12).filter(|row| !gone.contains(row)).collect()
}

#[gpui_kit::test]
fn a_mark_the_pointer_moves_scrolls_no_list_that_is_open(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(scrolled_list(&all_but(&[]), 0, None), cx);
    let list = ["ours"];
    shown.a_pointer();
    shown.wheel(-100.);
    assert_eq!(shown.scrolled(&list), Some(-100.));
    shown.shows(scrolled_list(&all_but(&[]), 5, None));
    let over_it = "the pointer goes over the row the bottom edge cuts";
    assert_eq!(shown.scrolled(&list), Some(-100.), "{over_it}");
    shown.shows(scrolled_list(&all_but(&[5]), 0, None));
    let taken_away = "the marked row is taken away, so the arrows begin at the first";
    assert_eq!(shown.scrolled(&list), Some(-100.), "{taken_away}");
    shown.shows(scrolled_list(&all_but(&[5]), 2, Some(2)));
    let under_it = "the row under the pointer, which the top edge cuts, is picked";
    assert_eq!(shown.scrolled(&list), Some(-100.), "{under_it}");
    shown.shows(scrolled_list(&all_but(&[5]), 1, Some(1)));
    let elsewhere = "a press elsewhere picked a row out of sight, 40..80";
    assert_eq!(shown.scrolled(&list), Some(-40.), "{elsewhere}");
    shown.a_pointer_at(130.);
    shown.shows(scrolled_list(&all_but(&[5]), 4, Some(4)));
    let below_it = "a press below the list picked the row it hides there, 160..200";
    assert_eq!(shown.scrolled(&list), Some(-80.), "{below_it}");
    shown.a_key("a");
    shown.shows(scrolled_list(&all_but(&[5]), 6, None));
    assert_eq!(shown.scrolled(&list), Some(-120.), "the arrow's, 200..240");
}

#[gpui_kit::test]
fn a_row_that_slides_into_sight_as_the_keys_come_to_it_scrolls_nothing(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut shown = Shown::new(scrolled_list(&all_but(&[]), 4, None), cx);
    let list = ["ours"];
    assert_eq!(shown.scrolled(&list), Some(-80.), "it opens at 160..200");
    shown.a_key("a");
    for gone in [&[4][..], &[4, 5], &[4, 5, 6]] {
        let next = gone.len() as u32 + 4;
        shown.shows(scrolled_list(&all_but(gone), next, None));
        let stood = "it comes to rest where the one taken away stood";
        assert_eq!(shown.scrolled(&list), Some(-80.), "{next}: {stood}");
    }
}

#[gpui_kit::test]
fn a_page_of_two_lists_opens_at_its_top_and_goes_to_the_one_a_key_reaches(
    cx: &mut gpui_kit::TestAppContext,
) {
    let lists = vec![listed("ours", 0, None), listed("theirs", 0, None)];
    let mut shown = Shown::new(scroller("page", lists), cx);
    let page = ["page"];
    assert_eq!(shown.scrolled(&page), Some(0.), "nobody is in either");
    shown.a_key("a");
    shown.focus(&["page", "theirs"]);
    assert_eq!(
        shown.scrolled(&page),
        Some(-120.),
        "its first row, 480..520"
    );
    shown.focus(&["page", "ours"]);
    assert_eq!(shown.scrolled(&page), Some(0.), "and back");
}

#[gpui_kit::test]
fn a_page_opens_at_the_picked_row_of_a_list_it_scrolls(cx: &mut gpui_kit::TestAppContext) {
    let lists = vec![listed("ours", 0, None), listed("theirs", 3, Some(3))];
    let shown = Shown::new(scroller("page", lists), cx);
    assert_eq!(shown.scrolled(&["page"]), Some(-240.), "the row, 600..640");
}

#[gpui_kit::test]
fn a_row_pressed_far_from_the_marked_one_stays_under_the_pointer(
    cx: &mut gpui_kit::TestAppContext,
) {
    let lists = |mark: u32| {
        let lists = vec![listed("ours", mark, None), listed("theirs", 0, None)];
        scroller("page", lists)
    };
    let mut shown = Shown::new(lists(0), cx);
    let (events, _subscription) = emitted(&shown.tree, &mut shown.native);
    let on_the_eleventh = point(px(50.), px(120.));
    shown.native.simulate_event(gpui_kit::ScrollEvent {
        position: on_the_eleventh,
        delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-300.))),
        ..Default::default()
    });
    shown.draws();
    let page = ["page"];
    assert_eq!(shown.scrolled(&page), Some(-300.));
    let (left, none) = (gpui_kit::MouseButton::Left, gpui_kit::Modifiers::none());
    (shown.native).simulate_mouse_down(on_the_eleventh, left, none);
    shown.draws();
    let holder = shown.native.update(|window, cx| {
        let tree = shown.tree.read(cx);
        keys_at(tree, window)
    });
    assert_eq!(holder.as_deref(), Some("page/ours"));
    assert_eq!(shown.scrolled(&page), Some(-300.), "the press");
    (shown.native).simulate_mouse_up(on_the_eleventh, left, none);
    shown.draws();
    assert_eq!(shown.scrolled(&page), Some(-300.), "and its release");
    let pressed = |event: &wire::Event| match event {
        wire::Event::Click { handler, .. } => Some(*handler),
        _ => None,
    };
    let pressed: Vec<_> = events.borrow().iter().filter_map(pressed).collect();
    assert_eq!(pressed, [10]);
    shown.a_key("a");
    assert_eq!(shown.scrolled(&page), Some(-300.), "no other row is marked");
    (shown.tree).update(&mut shown.native, |tree, cx| {
        tree.replace(lists(1), &[], cx)
    });
    shown.draws();
    assert_eq!(shown.scrolled(&page), Some(-40.), "the arrow's row, 40..80");
}

fn a_line_of(
    places: std::ops::Range<u32>,
    picked: u32,
    size: gpui_kit::Size<Pixels>,
    style: gpui_kit::StyleRefinement,
) -> wire::Node {
    let places = places.map(|n| {
        let mut place = container_with_style(
            &format!("place-{n}"),
            (div().w(size.width).h(size.height).flex_shrink_0())
                .style()
                .clone(),
            [],
        );
        if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut place {
            let interactivity = interactivity.get_or_insert_default();
            interactivity.role = Some(gpui_kit::Role::ListBoxOption);
            interactivity.aria.label = Some(format!("Place {n}").into());
            interactivity.aria.selected = Some(n == picked);
            interactivity.aria.active_descendant = n == picked;
        }
        place
    });
    let mut line = container_with_style("line", style, places);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut line {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.role = Some(gpui_kit::Role::ListBox);
        interactivity.aria.label = Some("Places".into());
        interactivity.aria.orientation = Some(gpui_kit::accesskit::Orientation::Horizontal);
        interactivity.focusable = true;
        interactivity.tab_stop = Some(true);
    }
    line
}

fn a_strip_with(picked: u32) -> wire::Node {
    let mut style = div().flex().w(px(200.)).h(px(40.)).style().clone();
    style.overflow.x = Some(gpui_kit::Overflow::Scroll);
    a_line_of(0..5, picked, size(px(80.), px(40.)), style)
}

#[gpui_kit::test]
fn a_strip_has_the_picked_one_whole_in_sight_the_pointer_on_it_or_not(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut shown = Shown::new(a_strip_with(4), cx);
    let along = |shown: &Shown| {
        shown.tree.read_with(&shown.native, |tree, _| {
            f32::from(tree.scrolls[&vec![named_id("line")]].handle.offset().x)
        })
    };
    assert_eq!(along(&shown), -200., "it opens at 320..400");
    shown.a_pointer();
    shown.shows(a_strip_with(0));
    assert_eq!(along(&shown), 0.);
    shown.shows(a_strip_with(2));
    assert_eq!(along(&shown), -40., "the least that shows 160..240");
    shown.shows(a_strip_with(0));
    assert_eq!(along(&shown), 0., "it was cut under the pointer");
}

fn page_over_a_line() -> wire::Node {
    let style = div().flex().flex_shrink_0().style().clone();
    let line = a_line_of(0..3, 2, size(px(40.), px(40.)), style);
    let above = div().h(px(300.)).flex_shrink_0().style().clone();
    let mut style = div()
        .flex()
        .flex_col()
        .w(px(200.))
        .h(px(100.))
        .style()
        .clone();
    style.overflow.y = Some(gpui_kit::Overflow::Scroll);
    container_with_style(
        "page",
        style,
        [container_with_style("above", above, []), line],
    )
}

#[gpui_kit::test]
fn a_page_goes_to_a_place_along_a_line_only_once_a_key_brings_the_keys_to_the_line(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut shown = Shown::new(page_over_a_line(), cx);
    let (page, line) = (["page"], ["page", "line"]);
    assert_eq!(shown.scrolled(&page), Some(0.), "it opens at its top");
    shown.a_pointer();
    shown.focus(&line);
    assert_eq!(shown.scrolled(&page), Some(0.), "a pointer brought them");
    shown.native.update(|window, cx| window.blur(cx));
    shown.a_key("a");
    shown.focus(&line);
    let on_the_bottom_edge = Some(-240.);
    assert_eq!(shown.scrolled(&page), on_the_bottom_edge, "300..340");
    shown.native.update(|window, cx| window.blur(cx));
    shown.tree.read_with(&shown.native, |tree, _| {
        let page = &tree.scrolls[&vec![named_id("page")]];
        page.handle.set_offset(point(px(0.), px(0.)));
    });
    shown.draws();
    assert_eq!(shown.scrolled(&page), Some(0.), "a line without the keys");
    shown.focus(&line);
    assert_eq!(shown.scrolled(&page), on_the_bottom_edge, "they are back");
}

#[gpui_kit::test]
fn a_control_in_a_menu_moves_nothing_under_the_menu(cx: &mut gpui_kit::TestAppContext) {
    let menu = wire::Node::Deferred {
        priority: 1,
        content: Box::new(stop("copy", 40.)),
    };
    let mut rows = vec![words("above", 900.)];
    rows.push(container("opens", [menu]));
    let mut shown = Shown::new(scroller("page", rows), cx);
    shown.a_key("a");
    shown.focus(&["page", "opens", "copy"]);
    assert_eq!(shown.scrolled(&["page"]), Some(0.));
}

#[gpui_kit::test]
fn what_a_sheet_has_no_room_for_is_scrolled_to_in_the_sheet(cx: &mut gpui_kit::TestAppContext) {
    let verbs = ["one", "two", "three", "four", "five", "six"].map(|key| stop(key, 150.));
    let sheet = wire::Node::Sheet {
        id: named_id("actions"),
        label: Some("Message actions".into()),
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: None,
        docks_below: None,
        child: Box::new(container("verbs", verbs)),
    };
    let page = scroller("page", vec![words("above", 900.), sheet]);
    let mut shown = Shown::new(page, cx);
    shown.a_key("a");
    shown.focus(&["page", "actions", "verbs", "six"]);
    let in_the_sheet = shown.scrolled(&["page", "actions"]);
    assert!(in_the_sheet < Some(-500.), "{in_the_sheet:?}");
    assert_eq!(shown.scrolled(&["page"]), Some(0.));
    shown.a_key("home");
    assert_eq!(shown.scrolled(&["page", "actions"]), Some(0.));
}

#[gpui_kit::test]
fn a_page_with_nothing_to_press_is_a_stop_and_is_read_by_keys(cx: &mut gpui_kit::TestAppContext) {
    let mut shown = Shown::new(scroller("page", vec![words("all of it", 1000.)]), cx);
    shown.tabs();
    shown.a_key("end");
    assert_eq!(shown.scrolled(&["page"]), Some(-600.));
    shown.a_key("home");
    assert_eq!(shown.scrolled(&["page"]), Some(0.));
}

fn forty_rows_of(item_count: usize, alignment: wire::ListAlignment) -> wire::Node {
    let rows: Vec<_> = (0..40)
        .map(|row| words(&format!("row {row}"), 50.))
        .collect();
    let list = wire::Node::List {
        id: named_id("talk"),
        path: vec![named_id("page"), named_id("talk")],
        item_count,
        alignment,
        overdraw: 0.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: false,
        revision: 1,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children: rows,
    };
    container_with_style("page", div().size_full().style().clone(), [list])
}

#[gpui_kit::test]
fn a_list_is_read_by_keys_past_the_rows_it_has_measured(cx: &mut gpui_kit::TestAppContext) {
    let list = ["page", "talk"];
    let mut shown = Shown::new(forty_rows_of(40, wire::ListAlignment::Top), cx);
    shown.tabs();
    shown.a_key("pagedown");
    let second = shown.first_row(&list);
    assert!((5..=8).contains(&second), "one page: {second}");
    shown.a_key("pagedown");
    let third = shown.first_row(&list);
    assert!(
        (second + 5..=second + 8).contains(&third),
        "another: {third}"
    );
    shown.a_key("end");
    assert_eq!(shown.first_row(&list), 32);
    shown.a_key("pageup");
    let up = shown.first_row(&list);
    assert!((24..32).contains(&up), "a page up from the end: {up}");
    shown.a_key("home");
    assert_eq!(shown.first_row(&list), 0);
}

#[gpui_kit::test]
fn home_and_end_go_over_rows_nobody_measured_and_a_page_is_a_page_between_them(
    cx: &mut gpui_kit::TestAppContext,
) {
    let list = ["page", "talk"];
    for alignment in [wire::ListAlignment::Top, wire::ListAlignment::Bottom] {
        let mut shown = Shown::new(forty_rows_of(400, alignment), cx);
        shown.tabs();
        shown.a_key("home");
        assert_eq!(shown.first_row(&list), 0);
        shown.a_key("end");
        shown.a_key("pageup");
        let up = shown.first_row(&list);
        assert!((375..388).contains(&up), "a page up from the end: {up}");
        shown.a_key("home");
        assert_eq!(shown.first_row(&list), 0);
    }
}

#[gpui_kit::test]
fn the_ring_a_view_says_is_the_apps_and_is_over_what_the_control_holds(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (plate, disc) = (gpui_kit::red(), gpui_kit::blue());
    let lined = div().shadow(vec![crate::a11y::ring(plate)]);
    let bordered = div().border_2().border_color(disc);
    let filled = |key: &str, said: gpui_kit::Div, ground: gpui_kit::Div| {
        let mut control = stop(key, 40.);
        if let wire::Node::Container(view_wire::ContainerNode {
            interactivity,
            children,
            ..
        }) = &mut control
        {
            let style = |mut drawn: gpui_kit::Div| drawn.style().clone();
            let said = crate::render::test_style(style(said));
            interactivity.get_or_insert_default().focus_visible = Some(said);
            children.push(container_with_style(
                "ground",
                style(ground.size_full()),
                [],
            ));
        }
        control
    };
    let page = vec![
        filled("send", lined, div().bg(plate)),
        filled("play", bordered, div().rounded_full().bg(disc)),
    ];
    let mut shown = Shown::new(scroller("page", page), cx);
    for (control, ground) in [("send", plate), ("play", disc)] {
        let over_it = |shown: &mut Shown| ring_over(ground.into(), &mut shown.native);
        shown.a_pointer();
        shown.focus(&["page", control]);
        assert!(over_it(&mut shown).is_empty(), "no key was pressed");
        shown.a_key("a");
        assert_eq!(over_it(&mut shown), ink_beside_its_opposite(cx));
    }
}
