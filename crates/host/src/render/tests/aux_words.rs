//! The words of a text that hear aux clicks (`aux_ranges`): a right press, a held finger, the Menu key
//! and a reader's ask on them are theirs, and no node around the text hears it. One beside them is the
//! node's around the text, as ever.
use super::links::{linked, links_told, open, press};
use super::long_press::{heard, hearing, hold};
use super::*;
use gpui_kit::accesskit::{Action, ActionRequest, TreeId};

const TEXT: &str = "Read the docs or the code";
const LINKS: [&str; 2] = ["the docs", "the code"];
const ROW: u32 = 70;
const PRESSED: u32 = 71;
const KEYS: u32 = 73;
const CODE: u32 = 82;

/// A row that hears every press, around a text whose second link hears aux clicks.
fn row(words: wire::Node) -> wire::Node {
    let row = container_with_style("row", div().size_full().style().clone(), [words]);
    let mut row = hearing(row, None, Some(ROW));
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut row {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_mouse_down = Some(PRESSED);
        interactivity.on_key_down = Some(KEYS);
    }
    row
}

fn hearing_the_code() -> wire::Node {
    let mut words = linked(TEXT, &LINKS, div().w_full().style().clone());
    if let wire::Node::RichText { aux_ranges, .. } = &mut words {
        *aux_ranges = Box::new([(17..25, CODE)]);
    }
    words
}

fn middle_of(link: usize, native: &mut gpui_kit::VisualTestContext) -> Point<Pixels> {
    native.update(|window, _| window.simulate_a11y());
    links_told(native)[link].stands.center()
}

fn right_press(native: &mut gpui_kit::VisualTestContext, at: Point<Pixels>) {
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Right, Default::default());
    native.simulate_mouse_up(at, MouseButton::Right, Default::default());
    native.update(crate::render::draw_frame);
}

/// Each press the view heard: whose route it came by, and whether it was an aux click.
fn pressed(events: &RefCell<Vec<wire::Event>>) -> Vec<(u32, bool)> {
    let heard = events.take().into_iter().filter_map(|event| match event {
        wire::Event::AuxClick { handler, .. } => Some((handler, true)),
        wire::Event::MouseDown { handler, .. }
        | wire::Event::Select { handler, .. }
        | wire::Event::KeyDown { handler, .. } => Some((handler, false)),
        _ => None,
    });
    heard.collect()
}

#[gpui_kit::test]
fn a_right_press_on_the_words_is_theirs_as_the_button_goes_down(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = open(cx, row(hearing_the_code()));
    let (events, _subscription) = emitted(&tree, &mut native);
    let (docs, code) = (middle_of(0, &mut native), middle_of(1, &mut native));
    native.simulate_mouse_move(code, None, Default::default());
    native.simulate_mouse_down(code, MouseButton::Right, Default::default());
    let at = match events.borrow().as_slice() {
        [
            wire::Event::AuxClick {
                handler: CODE,
                event: wire::click::Click::Mouse { up, .. },
            },
        ] => up.position,
        other => panic!("{other:?}"),
    };
    assert_eq!(
        crate::render::gpui_of::point(at, crate::render::gpui_of::pixels),
        code,
        "it says where"
    );
    native.simulate_mouse_up(code, MouseButton::Right, Default::default());
    assert_eq!(pressed(&events), [(CODE, true)], "the row hears none of it");
    for beside in [docs, point(px(200.), px(200.))] {
        right_press(&mut native, beside);
        assert_eq!(pressed(&events), [(PRESSED, false), (ROW, true)]);
    }
    native.simulate_mouse_move(code, None, Default::default());
    native.simulate_click(code, Default::default());
    assert_eq!(pressed(&events), [(PRESSED, false), (72, false)]);
}

#[gpui_kit::test]
fn a_finger_held_on_the_words_is_theirs_and_clicks_nothing(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = open(cx, row(hearing_the_code()));
    let (events, _subscription) = emitted(&tree, &mut native);
    let (docs, code) = (middle_of(0, &mut native), middle_of(1, &mut native));
    for (at, hears) in [(code, "aux 82"), (docs, "aux 70"), (code, "aux 82")] {
        hold(&mut native, at);
        let selects = |event: &wire::Event| matches!(event, wire::Event::Select { .. });
        assert!(!events.borrow().iter().any(selects), "the lift opens none");
        assert_eq!(heard(&events), [hears]);
        events.borrow_mut().clear();
    }
}

#[gpui_kit::test]
fn the_menu_key_or_a_readers_ask_on_a_link_is_its_aux_click(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = open(cx, row(hearing_the_code()));
    let (events, _subscription) = emitted(&tree, &mut native);
    middle_of(1, &mut native);
    press(&tree, &mut native, "tab");
    for asks in ["menu", "shift-f10"] {
        for (link, hears) in [("home", (KEYS, false)), ("end", (CODE, true))] {
            press(&tree, &mut native, link);
            events.borrow_mut().clear();
            press(&tree, &mut native, asks);
            assert_eq!(
                pressed(&events),
                [hears],
                "{asks} on the link at the {link}"
            );
        }
    }
    let code = links_told(&mut native)[1].clone();
    let ask = ActionRequest {
        action: Action::ShowContextMenu,
        target_tree: TreeId::ROOT,
        target_node: code.id,
        data: None,
    };
    native.update(|window, cx| window.simulate_a11y_action(ask, cx));
    let events = events.take();
    let [
        wire::Event::AuxClick {
            handler: CODE,
            event: wire::click::Click::Keyboard { bounds, .. },
        },
    ] = events.as_slice()
    else {
        panic!("{events:?}")
    };
    let middle = crate::render::gpui_of::point(bounds.center(), crate::render::gpui_of::pixels);
    assert!(code.stands.contains(&middle), "it says where they stand");
}

#[gpui_kit::test]
fn words_that_no_click_opens_hear_an_aux_click_all_the_same(cx: &mut gpui_kit::TestAppContext) {
    let mut words = linked(TEXT, &[], div().w_full().style().clone());
    if let wire::Node::RichText {
        aux_ranges,
        on_click,
        ..
    } = &mut words
    {
        *aux_ranges = Box::new([(0..4, CODE)]);
        *on_click = None;
    }
    let (tree, mut native) = open(cx, row(words));
    let (events, _subscription) = emitted(&tree, &mut native);
    right_press(&mut native, point(px(5.), px(10.)));
    assert_eq!(pressed(&events), [(CODE, true)]);
}
