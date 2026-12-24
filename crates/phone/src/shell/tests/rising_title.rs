//! The main view's title goes up into the shell's header: the network's name gives way to it, the
//! mark beside it still opens the networks, and the row's own button is pressed up there.
use super::*;
use ducktape_host::contract::testing::touch_first_for_test;
use ducktape_host::render::{draw_frame, test_style, view_id};
use gpui_kit::size;
use view_wire as wire;

const MAIN: &str = "phone-rising-title";
const ADDS: u32 = 9;

fn node(
    key: &str,
    mut style: gpui_kit::Div,
    interactivity: wire::Interactivity,
    children: Vec<wire::Node>,
) -> wire::Node {
    wire::Node::Container(wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(key.into())),
        style: test_style(style.style().clone()),
        interactivity: Some(Box::new(interactivity)),
        children,
    })
}

fn view() -> wire::Node {
    let heading = wire::Interactivity {
        role: Some(gpui_kit::Role::Heading),
        ..Default::default()
    };
    let words = div().w(px(90.)).h(px(41.)).text_size(px(34.));
    let words = node("words", words, heading, Vec::new());
    let lead = node("lead", div().flex_1(), Default::default(), vec![words]);
    let adds = wire::Interactivity {
        on_click: Some(ADDS),
        ..Default::default()
    };
    let add = node("add", div().size(px(36.)).flex_none(), adds, Vec::new());
    let rises = wire::Interactivity {
        title_row: Some(wire::TitleRow {
            back: false,
            rises: true,
        }),
        ..Default::default()
    };
    let row = div().flex().flex_none().items_center().w_full();
    let row = row.h(px(look::HEADER)).pl(px(16.)).pr(px(16.));
    let row = node("row", row, rises, vec![lead, add]);
    let below = div().w_full().flex_none().h(px(1000.));
    let below = node("below", below, Default::default(), Vec::new());
    let mut page = div().size_full().flex().flex_col();
    page.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let page = node("page", page, Default::default(), vec![row, below]);
    node("view", div().size_full(), Default::default(), vec![page])
}

fn bounds(key: &str, cx: &mut VisualTestContext) -> gpui_kit::Bounds<gpui_kit::Pixels> {
    cx.update(|window, cx| {
        draw_frame(window, cx);
        window.find(view_id(key)).bounds()
    })
}

fn scroll(by: f32, cx: &mut VisualTestContext) {
    use gpui_kit::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase};
    let steps = [
        (0., TouchPhase::Started),
        (by, TouchPhase::Moved),
        (0., TouchPhase::Ended),
    ];
    for (by, touch_phase) in steps {
        cx.simulate_event(ScrollEvent {
            position: point(px(160.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            touch_phase,
            source: ScrollSource::Touch,
            ..Default::default()
        });
    }
    run_out(cx);
}

#[gpui_kit::test]
fn the_main_views_title_takes_the_networks_names_place(cx: &mut TestAppContext) {
    touch_first_for_test(true);
    let (root, stack, cx) = phone(cx);
    cx.simulate_resize(size(px(320.), px(640.)));
    let shared = root.read_with(cx, |root, _| root.shared.clone());
    let network = &shared.net.network;
    let frame = wire::Frame {
        root: Some(view()),
        ..Default::default()
    };
    ducktape_host::runtime::seat_ticking_for_test(network, MAIN, 320, &[frame]);
    let desk = wire::manifest::Place {
        route: "desk".into(),
        icon: "icons/house.svg".into(),
        name: "Desk".into(),
    };
    ducktape_host::runtime::name_places_for_test(network, MAIN, &[desk]);
    sidebar_role(&shared, MAIN, cx);
    for _ in 0..4 {
        run_out(cx);
    }
    assert_eq!(stack.read_with(cx, |stack, _| stack.tab()), Tab::Main);

    let mark = px(look::gap::SM + look::SMALL_BUTTON);
    let networks = |cx: &mut VisualTestContext| {
        let bounds = cx.debug_bounds("home/networks");
        bounds.expect("the way to the networks")
    };
    let resting = networks(cx);
    assert!(resting.size.width > mark, "the name is beside the mark");
    assert_eq!(bounds("view", cx).top(), resting.top());
    assert_eq!(bounds("row", cx).top(), resting.bottom());

    scroll(-look::HEADER, cx);
    let row = bounds("row", cx);
    assert_eq!(row.top(), resting.top(), "the title is in the header");
    let risen = networks(cx);
    assert_eq!(risen.size.width, mark, "the name gave way");
    let words = bounds("words", cx);
    assert_eq!(words.left(), risen.right() + px(look::gap::LG));

    let add = bounds("add", cx);
    cx.simulate_click(add.center(), gpui_kit::Modifiers::none());
    run_out(cx);
    let presses = |cx: &mut VisualTestContext| {
        run_out(cx);
        (ducktape_host::runtime::ticks_for_test(network, MAIN).iter())
            .flatten()
            .filter(|event| matches!(event, wire::Event::Click { handler: ADDS, .. }))
            .count()
    };
    assert_eq!(presses(cx), 1, "the button went up with its row");
    cx.simulate_click(risen.center(), gpui_kit::Modifiers::none());
    run_out(cx);
    assert!(
        cx.debug_bounds("networks").is_some(),
        "the mark opens the networks"
    );
    root.update(cx, |root, cx| root.close_switch(cx));
    run_out(cx);

    cx.simulate_resize(size(px(320.), px(2000.)));
    for _ in 0..2 {
        run_out(cx);
    }
    assert_eq!(bounds("row", cx).top(), resting.bottom());
    assert_eq!(
        networks(cx).size.width,
        resting.size.width,
        "the page fits again, and the name is back"
    );
    touch_first_for_test(false);
}
