//! The title row a view marks: padded alike at both ends on every host, and on a shell that has
//! controls the first one of the screen holds them, inside it, through a page change too.
use super::*;

const WIDTH: f32 = 390.;

fn marked(key: &str, back: bool) -> wire::Node {
    let mut row = div().h(px(56.)).w_full().flex().pl(px(8.)).pr(px(96.));
    let words = container_with_style(
        &format!("{key}-words"),
        div().flex_1().h(px(20.)).style().clone(),
        [],
    );
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(row.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            title_row: Some(wire::TitleRow { back, rises: false }),
            ..Default::default()
        })),
        children: vec![words],
    })
}

fn page(key: &str, depth: u32, children: Vec<wire::Node>) -> wire::Node {
    let page = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(sized_style(Some(fill()), Some(fill()))),
        interactivity: Some(Box::new(wire::Interactivity {
            page: Some(depth),
            ..Default::default()
        })),
        children,
    });
    sized("view", page, Some(fill()), Some(fill()))
}

fn controls() -> RowEnds {
    std::rc::Rc::new(|end, _| {
        let name = match end {
            RowEnd::Back => "back",
            RowEnd::More => "more",
        };
        let control = div().id(name).size(px(44.)).flex_none();
        control
            .debug_selector(move || name.to_owned())
            .into_any_element()
    })
}

fn open(
    cx: &mut gpui_kit::TestAppContext,
    ends: Option<RowEnds>,
    first: wire::Node,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(WIDTH), px(844.)), |_, cx| {
        let mut tree = ViewTree::new(first);
        tree.set_row_ends(ends, cx);
        tree
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    (tree, native)
}

fn words(native: &mut gpui_kit::VisualTestContext, row: &str) -> (f32, f32) {
    native.update(|window, _| {
        let words = named_id(&format!("{row}-words")).to_gpui().unwrap();
        let bounds = window
            .find(crate::render::gpui_of::element_id(&words))
            .bounds();
        (f32::from(bounds.left()), f32::from(bounds.right()))
    })
}

#[gpui_kit::test]
fn a_shell_with_no_controls_pads_a_marked_row_alike_at_both_ends(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, mut native) = open(cx, None, page("room", 0, vec![marked("row", false)]));
    assert_eq!(words(&mut native, "row"), (8., WIDTH - 8.));
    assert!(!tree.read_with(&native, |tree, _| tree.holds_row_ends()));
    assert!(native.debug_bounds("more").is_none());
}

#[gpui_kit::test]
fn the_first_marked_row_of_the_screen_holds_the_shells_controls(cx: &mut gpui_kit::TestAppContext) {
    let rows = vec![marked("first", false), marked("second", false)];
    let (tree, mut native) = open(cx, Some(controls()), page("room", 0, rows));
    assert!(tree.read_with(&native, |tree, _| tree.holds_row_ends()));
    assert_eq!(words(&mut native, "first"), (52., WIDTH - 52.));
    assert_eq!(words(&mut native, "second"), (8., WIDTH - 8.));

    let own = page("room", 0, vec![marked("first", true)]);
    tree.update(&mut native, |tree, cx| tree.replace(own, &[], cx));
    native.update(crate::render::draw_frame);
    assert_eq!(
        words(&mut native, "first"),
        (8., WIDTH - 52.),
        "a row that draws its own Back gets no other"
    );

    let bare = page("room", 0, vec![text("words", "no row")]);
    tree.update(&mut native, |tree, cx| tree.replace(bare, &[], cx));
    assert!(!tree.read_with(&native, |tree, _| tree.holds_row_ends()));
}

#[gpui_kit::test]
fn the_controls_leave_a_row_nothing_else_changed(cx: &mut gpui_kit::TestAppContext) {
    let second = marked("second", false);
    let room_for_a_row = div().h(px(56.)).w_full().style().clone();
    let blank = container_with_style("blank", room_for_a_row, []);
    let alone = page("room", 0, vec![blank, second.clone()]);
    let (tree, mut native) = open(cx, Some(controls()), alone);
    assert_eq!(words(&mut native, "second"), (52., WIDTH - 52.));

    let after_another = page("room", 0, vec![marked("first", false), second]);
    let page_alone = crate::runtime::Touched::At(vec![vec![0]]);
    tree.update(&mut native, |tree, cx| {
        tree.replace_touched(after_another, &[], page_alone, cx)
    });
    native.run_until_parked();
    assert_eq!(words(&mut native, "first"), (52., WIDTH - 52.));
    assert_eq!(words(&mut native, "second"), (8., WIDTH - 8.));

    tree.update(&mut native, |tree, cx| tree.set_row_ends(None, cx));
    native.run_until_parked();
    assert_eq!(words(&mut native, "first"), (8., WIDTH - 8.));
}

#[gpui_kit::test]
fn a_page_sliding_off_keeps_the_controls_it_had(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let rooms = page("rooms", 0, vec![marked("rooms-row", false)]);
    let (tree, mut native) = open(cx, Some(controls()), rooms);
    let room = page("room", 1, vec![marked("room-row", true)]);
    tree.update(&mut native, |tree, cx| tree.replace(room, &[], cx));
    native.update(crate::render::draw_frame);
    assert!(tree.read_with(&native, |tree, _| tree.page_moving()));
    let leaving = tree
        .read_with(&native, |tree, _| tree.leaving_page())
        .unwrap();
    assert!(leaving.read_with(&native, |tree, _| tree.holds_row_ends()));
    assert_eq!(words(&mut native, "rooms-row"), (52., WIDTH - 52.));
    crate::contract::testing::touch_first_for_test(false);
}
