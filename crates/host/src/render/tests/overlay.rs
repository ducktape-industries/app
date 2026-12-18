//! The Overlay node's layer: a press outside what it shows is its own.
use super::*;

const DISMISS: u32 = 7;
const ROW: u32 = 42;
const ITEM: u32 = 43;

fn clicking(key: &str, name: &str, handler: u32) -> wire::Node {
    let mut node = button(key, name);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut node {
        interactivity.get_or_insert_default().on_click = Some(handler);
    }
    node
}

fn page(open: bool) -> wire::Node {
    let mut children = vec![container("base", [clicking("row", "Message", ROW)])];
    if open {
        let mut menu = container("menu", [clicking("item", "Copy", ITEM)]);
        if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut menu {
            interactivity.get_or_insert_default().occlude = true;
        }
        children.push(wire::Node::Deferred {
            priority: 1,
            content: Box::new(wire::Node::Anchored {
                anchor: wire::Anchor::TopLeft,
                fit: wire::AnchoredFitMode::SnapToWindow,
                position: Some([200., 150.]),
                position_mode: wire::AnchoredPositionMode::Window,
                offset: None,
                children: vec![menu],
            }),
        });
    }
    let overlay = wire::Node::Overlay {
        id: named_id("actions"),
        label: None,
        on_dismiss: Some(DISMISS),
        children,
        style: crate::render::test_style(div().size_full().style().clone()),
    };
    sized("root", overlay, Some(fill()), Some(fill()))
}

fn press(native: &mut gpui_kit::VisualTestContext, x: f32, y: f32) {
    let at = point(px(x), px(y));
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    native.simulate_mouse_up(at, MouseButton::Left, Default::default());
}

fn heard(events: &RefCell<Vec<wire::Event>>) -> Vec<String> {
    events
        .borrow_mut()
        .drain(..)
        .filter_map(|event| match event {
            wire::Event::Click { handler, .. } => Some(format!("click {handler}")),
            wire::Event::Message(DISMISS) => Some("dismiss".into()),
            _ => None,
        })
        .collect()
}

#[gpui_kit::test]
fn a_press_outside_a_menu_dismisses_it_and_reaches_nothing_under_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(page(false)));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    press(&mut native, 20., 12.);
    assert_eq!(
        heard(&events),
        [format!("click {ROW}")],
        "shut, the press clicks the row"
    );

    tree.update(&mut native, |tree, cx| tree.replace(page(true), &[], cx));
    native.update(crate::render::draw_frame);
    press(&mut native, 20., 12.);
    assert_eq!(heard(&events), ["dismiss"], "open, it only closes the menu");
    press(&mut native, 210., 160.);
    assert_eq!(heard(&events), [format!("click {ITEM}")], "the item's own");
}

fn dialog(open: bool) -> wire::Node {
    let mut children = vec![container("base", [clicking("row", "Message", ROW)])];
    if open {
        children.push(container("dialog", [clicking("item", "Copy", ITEM)]));
    }
    let overlay = wire::Node::Overlay {
        id: named_id("form"),
        label: None,
        on_dismiss: Some(DISMISS),
        children,
        style: crate::render::test_style(div().size_full().style().clone()),
    };
    sized("root", overlay, Some(fill()), Some(fill()))
}

struct Beside {
    tree: Entity<ViewTree>,
    pressed: Rc<RefCell<usize>>,
}

impl Render for Beside {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let pressed = self.pressed.clone();
        div()
            .size_full()
            .flex()
            .child(div().w(px(200.)).h_full().child(self.tree.clone()))
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .on_mouse_down(MouseButton::Left, move |_, _, _| *pressed.borrow_mut() += 1),
            )
    }
}

fn opened_beside_a_pane(
    page: fn(bool) -> wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (
    Entity<ViewTree>,
    Rc<RefCell<usize>>,
    gpui_kit::VisualTestContext,
) {
    cx.update(gpui_kit::init);
    let pressed = Rc::new(RefCell::new(0));
    let counted = pressed.clone();
    let window = cx.open_window(size(px(400.), px(300.)), move |_, cx| Beside {
        tree: cx.new(|cx| {
            let mut tree = ViewTree::new(page(false));
            tree.set_over_window(true, cx);
            tree
        }),
        pressed: counted,
    });
    let tree = window
        .update(cx, |beside, _, _| beside.tree.clone())
        .unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    tree.update(&mut native, |tree, cx| tree.replace(page(true), &[], cx));
    native.update(crate::render::draw_frame);
    (tree, pressed, native)
}

#[gpui_kit::test]
fn a_press_beside_its_pane_dismisses_a_menu_and_lands_where_it_was_made(
    cx: &mut gpui_kit::TestAppContext,
) {
    let (tree, pressed, mut native) = opened_beside_a_pane(page, cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    press(&mut native, 20., 12.);
    assert_eq!(heard(&events), ["dismiss"], "in its pane, once");
    press(&mut native, 210., 160.);
    assert_eq!(
        heard(&events),
        [format!("click {ITEM}")],
        "its item, drawn past its pane, is its own"
    );
    press(&mut native, 350., 280.);
    assert_eq!(heard(&events), ["dismiss"], "beside its pane, it closes");
    assert_eq!(
        *pressed.borrow(),
        1,
        "and the press lands where it was made"
    );
}

#[gpui_kit::test]
fn a_press_beside_its_pane_leaves_a_dialog_open(cx: &mut gpui_kit::TestAppContext) {
    let (tree, pressed, mut native) = opened_beside_a_pane(dialog, cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    press(&mut native, 350., 280.);
    assert!(
        heard(&events).is_empty(),
        "a dialog is modal to its pane alone"
    );
    assert_eq!(*pressed.borrow(), 1);
}

fn framed(picture: (f32, f32)) -> wire::Node {
    let bar = |key: &str| {
        let style = div().w(px(120.)).h(px(40.)).flex_none().style().clone();
        container_with_style(key, style, [])
    };
    let mut bounded = div()
        .w(px(picture.0))
        .h(px(picture.1))
        .min_w_0()
        .min_h_0()
        .max_w_full()
        .max_h_full();
    let picture = container_with_style("picture", bounded.style().clone(), []);
    let mut room = div()
        .min_w_0()
        .min_h_0()
        .w_full()
        .flex()
        .items_center()
        .justify_center();
    let room = container_with_style("room", room.style().clone(), [picture]);
    let mut frame = div()
        .min_w_0()
        .min_h_0()
        .flex()
        .flex_col()
        .items_center()
        .gap_2();
    let frame = container_with_style(
        "frame",
        frame.style().clone(),
        [bar("header"), room, bar("buttons")],
    );
    let mut layer = div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p(px(24.));
    let overlay = wire::Node::Overlay {
        id: named_id("whole"),
        label: None,
        on_dismiss: Some(DISMISS),
        children: vec![container("base", []), frame],
        style: crate::render::test_style(layer.style().clone()),
    };
    sized("root", overlay, Some(fill()), Some(fill()))
}

#[gpui_kit::test]
fn a_modal_bigger_than_its_layer_shrinks_into_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (right, bottom) = (px(376.5), px(276.5));
    for picture in [(4000., 1000.), (1000., 4000.), (96., 96.)] {
        let window = cx.open_window(size(px(400.), px(300.)), |_, _| {
            ViewTree::new(framed(picture))
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        let mut bounds = |key: &'static str| {
            native.update(|window, _| window.find(crate::render::view_id(key)).bounds())
        };
        for key in ["frame", "header", "room", "picture", "buttons"] {
            let drawn = bounds(key);
            let inside = drawn.left() >= px(23.5)
                && drawn.top() >= px(23.5)
                && drawn.right() <= right
                && drawn.bottom() <= bottom;
            assert!(inside, "{picture:?}: {key} at {drawn:?} leaves the layer");
        }
        let drawn = bounds("picture").size;
        let own = drawn.width <= px(picture.0) && drawn.height <= px(picture.1);
        assert!(own, "{picture:?} drawn past its own size: {drawn:?}");
        if picture.0 < 300. {
            assert_eq!(drawn, size(px(picture.0), px(picture.1)), "it fits at 1:1");
        }
    }
}
