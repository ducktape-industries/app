//! The Overlay node's layer: a press outside what it shows is its own, and a modal marked the whole
//! screen goes on past its pane.
use super::*;
use crate::contract::testing::haptics_played_for_test;
use view_wire::methods::Haptic;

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
    haptics_played_for_test();
    press(&mut native, 20., 12.);
    assert_eq!(heard(&events), ["dismiss"], "open, it only closes the menu");
    assert_eq!(haptics_played_for_test(), [Haptic::Touch]);
    press(&mut native, 210., 160.);
    assert_eq!(heard(&events), [format!("click {ITEM}")], "the item's own");
    assert!(haptics_played_for_test().is_empty(), "the view says it");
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

const MENU: u32 = 0xff00ff;

/// A menu of a pane 200 wide, half of it past the pane, in the pane or in a dialog there. What holds
/// it goes down as it closes.
fn leaves(open: bool, in_a_dialog: bool) -> wire::Node {
    let menu = wire::Node::Deferred {
        priority: 1,
        content: Box::new(wire::Node::Anchored {
            anchor: wire::Anchor::TopLeft,
            fit: wire::AnchoredFitMode::SnapToWindow,
            position: Some([150., 20.]),
            position_mode: wire::AnchoredPositionMode::Window,
            offset: None,
            children: vec![menu_that_goes()],
        }),
    };
    let down = div().mt(px(if open { 0. } else { 40. })).style().clone();
    let page = container_with_style("page", down, open.then_some(menu));
    let page = match in_a_dialog {
        true => wire::Node::Overlay {
            id: named_id("form"),
            label: Some("Form".into()),
            on_dismiss: Some(DISMISS),
            children: vec![container("base", []), page],
            style: crate::render::test_style(div().size_full().style().clone()),
        },
        false => page,
    };
    sized("root", page, Some(fill()), Some(fill()))
}

fn menu_that_goes() -> wire::Node {
    let drawn = div().w(px(100.)).h(px(50.));
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("menu")),
        style: crate::render::test_style(drawn.bg(rgb(MENU)).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            motion: Some(Box::new(wire::Motion {
                exit: Some(wire::Exit {
                    timing: wire::Timing {
                        duration_ms: 200,
                        ..Default::default()
                    },
                    ..Default::default()
                }),
                ..Default::default()
            })),
            ..Default::default()
        })),
        children: Vec::new(),
    })
}

/// How far right the menu is painted, and from how far down.
fn painted_to(native: &mut gpui_kit::VisualTestContext) -> Option<[f32; 2]> {
    native.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads();
        let menu = quads
            .iter()
            .find(|quad| quad.background.as_solid() == Some(rgb(MENU).into()))?;
        let shown = menu.bounds.intersect(&menu.content_mask.bounds);
        let right = shown.origin.x.0 + shown.size.width.0;
        Some([right, shown.origin.y.0].map(|side| side / scale))
    })
}

#[gpui_kit::test]
fn a_menu_past_its_pane_leaves_whole(cx: &mut gpui_kit::TestAppContext) {
    for in_a_dialog in [false, true] {
        let page = match in_a_dialog {
            true => |open| leaves(open, true),
            false => |open| leaves(open, false),
        };
        let (tree, _, mut native) = opened_beside_a_pane(page, cx);
        let stood = Some([250., 20.]);
        assert_eq!(painted_to(&mut native), stood, "open, past its pane");
        tree.update(&mut native, |tree, cx| tree.replace(page(false), &[], cx));
        native.update(crate::render::draw_frame);
        assert_eq!(
            painted_to(&mut native),
            stood,
            "in a dialog: {in_a_dialog}; it leaves where it stood"
        );
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(400));
        for _ in 0..2 {
            native.update(crate::render::refresh_and_draw);
        }
        assert_eq!(painted_to(&mut native), None, "and is gone");
    }
}

const DIALOG: u32 = 0x00ffff;

#[derive(Clone, Copy)]
enum Over {
    Menu,
    /// In the menu's own overlay, in its place.
    Card,
    Dialog,
    /// A modal: lower in the layer than any overlay.
    Sheet,
}

/// A page with `shown` over it, all in one layer.
fn under(shown: &[Over]) -> wire::Node {
    let shown = shown.iter().map(|over| {
        let drawn = |id| {
            let mut fills = div().size_full().min_h(px(40.)).bg(rgb(DIALOG));
            container_with_style(id, fills.style().clone(), [])
        };
        let (id, shown) = match over {
            Over::Menu => ("menu-layer", menu_that_goes()),
            Over::Card => ("menu-layer", drawn("card")),
            Over::Dialog => ("dialog-layer", drawn("dialog")),
            Over::Sheet => {
                return wire::Node::Sheet {
                    id: named_id("sheet"),
                    label: Some("Browse".into()),
                    style: crate::render::test_style(gpui_kit::StyleRefinement::default()),
                    detents: vec![1.],
                    on_dismiss: Some(DISMISS),
                    docks_below: Some(0.),
                    child: Box::new(drawn("browse")),
                };
            }
        };
        wire::Node::Overlay {
            id: named_id(id),
            label: None,
            on_dismiss: Some(DISMISS),
            children: vec![container(&format!("{id}-base"), []), shown],
            style: crate::render::test_style(div().size_full().style().clone()),
        }
    });
    let page = container("page", shown);
    sized("root", page, Some(fill()), Some(fill()))
}

#[gpui_kit::test]
fn a_menu_goes_under_what_it_opened_and_over_what_it_was_opened_in(
    cx: &mut gpui_kit::TestAppContext,
) {
    use Over::{Card, Dialog, Menu, Sheet};
    cx.update(gpui_kit::init);
    let menus: [(&str, &[&[Over]], u32); 7] = [
        ("opens a dialog", &[&[Menu], &[Dialog]], DIALOG),
        (
            "goes once the dialog is there",
            &[&[Menu], &[Menu, Dialog], &[Dialog]],
            DIALOG,
        ),
        ("opens a sheet", &[&[Menu], &[Sheet]], DIALOG),
        ("opens a card in its own place", &[&[Menu], &[Card]], DIALOG),
        (
            "is in a dialog",
            &[&[Dialog], &[Dialog, Menu], &[Dialog]],
            MENU,
        ),
        (
            "is over a sheet",
            &[&[Sheet], &[Sheet, Menu], &[Sheet]],
            MENU,
        ),
        (
            "is in a dialog as a sheet comes under that",
            &[&[Dialog], &[Dialog, Menu], &[Sheet, Dialog]],
            MENU,
        ),
    ];
    for (menu, drawn, lies_over) in menus {
        let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(under(&[])));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        for shown in drawn {
            tree.update(&mut native, |tree, cx| tree.replace(under(shown), &[], cx));
            native.update(crate::render::draw_frame);
        }
        let painted = native.update(|window, _| {
            let quads = window.painted_quads();
            let colours = quads.iter().filter_map(|quad| quad.background.as_solid());
            let of = |colour: gpui_kit::Hsla| {
                [MENU, DIALOG]
                    .into_iter()
                    .find(|own| colour == rgb(*own).into())
            };
            colours.filter_map(of).collect::<Vec<_>>()
        });
        assert!(painted.contains(&MENU), "{menu}, on its way: {painted:x?}");
        assert!(painted.contains(&DIALOG), "{menu}: {painted:x?}");
        assert_eq!(painted.last(), Some(&lies_over), "{menu}: {painted:x?}");
    }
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

#[gpui_kit::test]
fn a_modal_stands_where_its_layer_aligns_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let layer = || div().size_full().flex().p(px(20.));
    let (left, middle, right) = (20., 180., 340.);
    let (top, centre, bottom) = (20., 140., 260.);
    for (mut layer, at) in [
        (layer(), (left, top)),
        (layer().justify_end(), (right, top)),
        (layer().items_start().justify_center(), (middle, top)),
        (layer().items_center(), (left, centre)),
        (layer().items_center().justify_center(), (middle, centre)),
        (layer().items_end().justify_end(), (right, bottom)),
        (layer().flex_col().items_end(), (right, top)),
        (
            layer().flex_col().items_center().justify_end(),
            (middle, bottom),
        ),
    ] {
        let card = div().w(px(40.)).h(px(20.)).style().clone();
        let overlay = wire::Node::Overlay {
            id: named_id("whole"),
            label: None,
            on_dismiss: Some(DISMISS),
            children: vec![
                container("base", []),
                container_with_style("card", card, []),
            ],
            style: crate::render::test_style(layer.style().clone()),
        };
        let window = cx.open_window(size(px(400.), px(300.)), |_, _| {
            ViewTree::new(sized("root", overlay, Some(fill()), Some(fill())))
        });
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        let drawn = native.update(|window, _| window.find(crate::render::view_id("card")).bounds());
        let card = size(px(40.), px(20.));
        assert_eq!(drawn, Bounds::new(point(px(at.0), px(at.1)), card));
    }
}

const PINCHED: u32 = 44;

pub(super) fn photo(marked: bool) -> wire::Node {
    let ground = div().absolute().inset_0().style().clone();
    let name = div().w(px(40.)).h(px(20.)).style().clone();
    let mut photo = container_with_style(
        "photo",
        div().relative().size_full().style().clone(),
        [
            container_with_style("ground", ground, []),
            container_with_style("name", name, []),
        ],
    );
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut photo {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_pinch = Some(PINCHED);
        interactivity.full_bleed = marked.then_some(wire::FullBleed { dark: true });
    }
    let overlay = wire::Node::Overlay {
        id: named_id("whole"),
        label: None,
        on_dismiss: None,
        children: vec![container("base", []), photo],
        style: crate::render::test_style(div().size_full().style().clone()),
    };
    let pane = sized("pane", overlay, Some(fill()), Some(fill()));
    sized("root", pane, Some(fill()), Some(fill()))
}

struct Phone(Entity<ViewTree>);

impl Render for Phone {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(px(50.))
            .pb(px(30.))
            .child(div().w_full().flex_1().min_h_0().child(self.0.clone()))
    }
}

#[gpui_kit::test]
fn a_photo_marked_the_whole_screen_goes_under_the_clock_and_the_home_bar(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    crate::contract::testing::touch_first_for_test(true);
    let screen = gpui_kit::Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.)));
    let pane = gpui_kit::Bounds::new(point(px(0.), px(50.)), size(px(400.), px(220.)));
    for (marked, drawn) in [(true, screen), (false, pane)] {
        let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
            Phone(cx.new(|cx| {
                let mut tree = ViewTree::new(photo(marked));
                let past = gpui_kit::Edges {
                    top: px(50.),
                    bottom: px(30.),
                    ..Default::default()
                };
                tree.set_screen_past(past, cx);
                tree
            }))
        });
        let tree = (window.update(cx, |phone, _, _| phone.0.clone())).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let (events, _subscription) = emitted(&tree, &mut native);
        native.update(crate::render::draw_frame);
        native.run_until_parked();
        native.update(crate::render::draw_frame);
        let mut bounds = |key: &'static str| {
            native.update(|window, _| window.find(crate::render::view_id(key)).bounds())
        };
        assert_eq!(bounds("photo"), drawn, "marked: {marked}");
        assert_eq!(bounds("ground"), drawn, "marked: {marked}");
        assert_eq!(bounds("name").top(), px(50.), "marked: {marked}");
        let (mark, pinched) = native.update(|window, cx| {
            let tree = tree.read(cx);
            (tree.full_bleed(), tree.pinched(window, cx))
        });
        assert_eq!(mark, marked.then_some(wire::FullBleed { dark: true }));
        assert_eq!(pinched, [drawn], "marked: {marked}");
        native.simulate_event(gpui_kit::PinchEvent {
            position: point(px(200.), px(150.)),
            delta: 0.5,
            phase: gpui_kit::TouchPhase::Moved,
            ..Default::default()
        });
        let heard = events.borrow_mut().drain(..).any(|event| {
            matches!(event, wire::Event::Pinch { handler: PINCHED, event, .. } if event.delta == 0.5)
        });
        assert!(heard, "marked: {marked}");
        tree.update(&mut native, |_, cx| cx.notify());
        native.update(crate::render::draw_frame);
        let photo =
            native.update(|window, _| window.find(crate::render::view_id("photo")).bounds());
        assert_eq!(photo, drawn, "drawn again, its owner unchanged");
        let mark = tree.read_with(&native, |tree, _| tree.full_bleed());
        assert_eq!(mark, marked.then_some(wire::FullBleed { dark: true }));
    }
    crate::contract::testing::touch_first_for_test(false);
}
