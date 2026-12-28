//! What says the address it opens, pressed with the secondary key held: the tree opens it by itself, and
//! neither its view nor the row around it hears a press.
use super::*;

const ROOM: &str = "duck://chat/general";
const DOCS: &str = "duck://pages/7";

fn open(
    root: wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    (tree, native)
}

fn pressable(node: &mut wire::Node, handler: u32) -> &mut wire::Interactivity {
    let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = node else {
        unreachable!()
    };
    let interactivity = interactivity.get_or_insert_default();
    interactivity.on_click = Some(handler);
    interactivity
}

/// A row that stands for a room and holds `child`.
fn row(child: wire::Node) -> wire::Node {
    let style = div().w_full().h(px(40.)).style().clone();
    let mut row = container_with_style("row", style, [child]);
    pressable(&mut row, 8).resource = Some(ROOM.into());
    row
}

/// Words that are, all of them, a link to `address`.
fn linked(address: &str) -> wire::Node {
    let mut words = rich();
    if let wire::Node::RichText {
        clickable_ranges,
        marks,
        ..
    } = &mut words
    {
        *clickable_ranges = std::iter::once(0..25).collect();
        *marks = Box::new([wire::TextMark {
            range: (0..25).into(),
            mark: wire::Mark::Link(address.into()),
        }]);
    }
    words
}

/// What `tree` opened by itself, and whether Shift was held at it.
type Opens = Rc<RefCell<Vec<(String, bool)>>>;

fn opens(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
) -> (Opens, Subscription) {
    let opens = Opens::default();
    let heard = opens.clone();
    let subscription = native.update(|_, cx| {
        cx.subscribe(tree, move |_, opened: &web::Opened, _| {
            let opened = (opened.link.clone(), opened.held.shift);
            heard.borrow_mut().push(opened)
        })
    });
    (opens, subscription)
}

/// The handlers the view heard a press at.
fn heard(events: &RefCell<Vec<wire::Event>>) -> Vec<u32> {
    let pressed = |event: &wire::Event| match event {
        wire::Event::Click { handler, .. } | wire::Event::Select { handler, .. } => Some(*handler),
        _ => None,
    };
    events.borrow().iter().filter_map(pressed).collect()
}

#[gpui_kit::test]
fn a_row_opens_what_it_stands_for_and_a_button_in_it_keeps_its_own_press(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::Modifiers;
    let mut hide = button("hide", "Hide");
    pressable(&mut hide, 7).consumes_click = true;
    let (tree, mut native) = open(row(hide), cx);
    let (events, _events) = emitted(&tree, &mut native);
    let (opens, _opens) = opens(&tree, &mut native);
    let (on_the_row, on_the_button) = (point(px(300.), px(20.)), point(px(20.), px(10.)));

    native.simulate_click(on_the_row, Modifiers::none());
    assert_eq!((heard(&events), opens.borrow().len()), (vec![8], 0));
    native.simulate_click(on_the_row, Modifiers::control());
    native.simulate_click(on_the_row, Modifiers::control_shift());
    let asked = [(ROOM.to_owned(), false), (ROOM.to_owned(), true)];
    assert_eq!(opens.borrow().as_slice(), asked);
    assert_eq!(heard(&events), [8], "its view hears of neither");
    native.simulate_click(on_the_button, Modifiers::control());
    assert_eq!(heard(&events), [8, 7]);
    assert_eq!(opens.borrow().len(), 2, "the button is not the row");
}

#[gpui_kit::test]
fn a_link_in_the_words_of_a_row_opens_and_the_row_does_not(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::Modifiers;
    let (tree, mut native) = open(row(linked(DOCS)), cx);
    let (events, _events) = emitted(&tree, &mut native);
    let (opens, _opens) = opens(&tree, &mut native);
    native.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::control());
    native.simulate_click(point(px(5.), px(5.)), Modifiers::control());
    native.update(|window, cx| {
        let links = tree.read(cx).links.values().next();
        let keys = links.expect("the words are a link").focus.clone();
        window.focus(&keys, cx);
        crate::render::draw_frame(window, cx);
        window.dispatch_keystroke(Keystroke::parse("ctrl-enter").unwrap(), cx);
    });
    native.run_until_parked();
    let twice = [(DOCS.to_owned(), false), (DOCS.to_owned(), false)];
    assert_eq!(opens.borrow().as_slice(), twice, "a click, then Enter");
    assert_eq!(heard(&events), [0u32; 0]);
}

/// A path written in a page is an address only once its view has made it one.
#[gpui_kit::test]
fn a_link_that_is_no_address_is_its_views_with_the_key_held_at_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    use gpui_kit::Modifiers;
    let (tree, mut native) = open(linked("notes/today.md"), cx);
    let (events, _events) = emitted(&tree, &mut native);
    let (opens, _opens) = opens(&tree, &mut native);
    native.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::control());
    native.simulate_click(point(px(5.), px(5.)), Modifiers::control());
    assert_eq!((heard(&events), opens.borrow().len()), (vec![72], 0));
    let held = tree.read_with(&native, |tree, _| tree.take_held());
    assert!(
        held.secondary,
        "what it asks for next opens as the key says"
    );
}

/// The view of a page follows a link in its words when the button comes up, by the keys held at the press.
#[gpui_kit::test]
fn a_press_in_a_field_says_the_keys_held_at_it(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::Modifiers;
    let page = area(
        "page",
        Some("Page"),
        "See the plan",
        sized_style(Some(fill()), Some(fill())),
    );
    let root = sized("root", page, Some(fill()), Some(fill()));
    let (tree, mut native) = open(root, cx);
    for (keys, is_held) in [(Modifiers::none(), false), (Modifiers::control(), true)] {
        native.simulate_click(point(px(200.), px(150.)), keys);
        let (pressed, held) = tree.read_with(&native, |tree, _| {
            (tree.take_activation().is_some(), tree.take_held())
        });
        assert_eq!((pressed, held.secondary), (true, is_held));
    }
}
