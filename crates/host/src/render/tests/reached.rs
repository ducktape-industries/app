//! What the keyboard reaches: brought into sight as the keys come to it, and moved by them (AX-132).
use super::*;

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
        let at = point(px(5.), px(5.));
        self.native
            .simulate_mouse_move(at, None, gpui_kit::Modifiers::none());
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

fn forty_rows() -> wire::Node {
    let rows: Vec<_> = (0..40)
        .map(|row| words(&format!("row {row}"), 50.))
        .collect();
    let list = wire::Node::List {
        id: named_id("talk"),
        path: vec![named_id("page"), named_id("talk")],
        item_count: rows.len(),
        alignment: wire::ListAlignment::Top,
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
    let mut shown = Shown::new(forty_rows(), cx);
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
