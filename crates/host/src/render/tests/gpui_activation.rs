use super::*;

#[gpui_kit::test]
fn native_gpui_click_grants_one_user_activation(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut root = container_with_style("action", div().size_full().style().clone(), []);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut root {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_click = Some(71);
        interactivity.on_aux_click = Some(72);
    }
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        assert!(tree.take_activation().is_none());
    });
    native.update(|window, cx| window.click(crate::render::view_id("action"), cx));
    let observed_events = events.borrow();
    let _event = observed_events
        .iter()
        .find(|event| matches!(event, wire::Event::Click { handler: 71, .. }))
        .expect("native click delivers the actual click payload");
    tree.read_with(&native, |tree, _| {
        assert!(tree.take_activation().is_some());
        assert!(tree.take_activation().is_none());
    });
    drop(observed_events);
    native.simulate_mouse_down(
        point(px(60.), px(40.)),
        gpui_kit::MouseButton::Right,
        Default::default(),
    );
    native.simulate_mouse_up(
        point(px(60.), px(40.)),
        gpui_kit::MouseButton::Right,
        Default::default(),
    );
    let events = events.borrow();
    let _event = events
        .iter()
        .find(|event| matches!(event, wire::Event::AuxClick { handler: 72, .. }))
        .expect("native auxiliary click delivers its click payload");
    tree.read_with(&native, |tree, _| {
        assert!(tree.take_activation().is_some());
        assert!(tree.take_activation().is_none());
    });
}

#[gpui_kit::test]
fn native_rich_text_click_grants_one_user_activation(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = wire::Node::RichText {
        id: Some(named_id("link")),
        style: crate::render::plain_style(),
        text: "Open link".into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: std::iter::once(0..9).collect(),
        on_click: Some(72),
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    };
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| assert!(tree.take_activation().is_none()));
    native.simulate_mouse_move(point(px(5.), px(5.)), None, Default::default());
    native.simulate_mouse_down(point(px(5.), px(5.)), MouseButton::Left, Default::default());
    native.simulate_mouse_up(point(px(5.), px(5.)), MouseButton::Left, Default::default());
    let events = events.borrow();
    let _event = events
        .iter()
        .find(|event| {
            matches!(
                event,
                wire::Event::Select {
                    handler: 72,
                    index: 0
                }
            )
        })
        .expect("native text range click");
    tree.read_with(&native, |tree, _| {
        assert!(tree.take_activation().is_some());
        assert!(tree.take_activation().is_none());
    });
}

#[gpui_kit::test]
fn a_link_pressed_and_released_before_the_next_frame_is_pressed(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = wire::Node::RichText {
        id: Some(named_id("link")),
        style: crate::render::plain_style(),
        text: "Open link".into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: std::iter::once(0..9).collect(),
        on_click: Some(72),
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    };
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.simulate_mouse_move(point(px(5.), px(5.)), None, Default::default());
    native.update(|window, cx| {
        let position = point(px(5.), px(5.));
        window.dispatch_event(
            gpui_kit::PlatformInput::MouseDown(gpui_kit::MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        window.dispatch_event(
            gpui_kit::PlatformInput::MouseUp(gpui_kit::MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
            }),
            cx,
        );
    });
    assert!(
        events.borrow().iter().any(|event| matches!(
            event,
            wire::Event::Select {
                handler: 72,
                index: 0
            }
        )),
        "a tap whose down and up arrive before a frame is drawn presses the link"
    );
    tree.read_with(&native, |tree, _| {
        assert!(tree.take_activation().is_some());
    });
}

#[gpui_kit::test]
fn a_key_activates_the_view_and_escape_does_not(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let mut root = container_with_style("keys", div().size_full().style().clone(), []);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut root {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_key_down = Some(5);
        interactivity.focusable = true;
        interactivity.tab_stop = Some(true);
    }
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        window.focus_next(cx);
    });
    let press = |native: &mut gpui_kit::VisualTestContext, key: &'static str| {
        native.update(|window, cx| {
            window.dispatch_keystroke(gpui_kit::Keystroke::parse(key).unwrap(), cx);
        });
    };
    press(&mut native, "escape");
    assert!(
        events
            .borrow()
            .iter()
            .any(|event| matches!(event, wire::Event::KeyDown { handler: 5, .. })),
        "the key reached the handler"
    );
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.take_activation().is_none(),
            "Escape activated the view"
        );
    });
    press(&mut native, "a");
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.take_activation().is_some(),
            "a key did not activate the view"
        );
    });
}

#[gpui_kit::test]
fn a_consumed_press_stops_at_the_node_that_consumes_it(cx: &mut gpui_kit::TestAppContext) {
    const CARD: u32 = 81;
    const LINK: u32 = 82;
    const KEYS: u32 = 83;
    cx.update(gpui_kit::init);
    let mut link = button("link", "block 12");
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut link {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_click = Some(LINK);
        interactivity.consumes_click = true;
        interactivity.consumes_keys = vec!["enter".into(), "space".into()];
    }
    let mut card = container_with_style("card", div().size_full().style().clone(), [link]);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut card {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.on_click = Some(CARD);
        interactivity.on_key_down = Some(KEYS);
    }
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| ViewTree::new(card));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.update(|window, cx| window.click(crate::render::view_id("link"), cx));
    native.update(|window, cx| {
        window.focus_next(cx);
        crate::render::draw_frame(window, cx);
    });
    for key in ["space", "enter", "x"] {
        native.update(|window, cx| {
            let keystroke = gpui_kit::Keystroke::parse(key).unwrap();
            window.dispatch_keystroke(keystroke.clone(), cx);
            window.dispatch_event(
                gpui_kit::PlatformInput::KeyUp(gpui_kit::KeyUpEvent { keystroke }),
                cx,
            );
        });
        native.run_until_parked();
    }
    let heard: Vec<String> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::Click { handler, .. } => Some(format!("click {handler}")),
            wire::Event::KeyDown {
                handler: KEYS,
                event,
                ..
            } => Some(event.clone().into_gpui().keystroke.key),
            _ => None,
        })
        .collect();
    assert_eq!(
        heard,
        ["click 82", "click 82", "click 82", "x"],
        "the link took its presses, the card and the composite none"
    );
}

fn link_in_a_clickable_row() -> wire::Node {
    let link = wire::Node::RichText {
        id: Some(named_id("link")),
        style: crate::render::plain_style(),
        text: "Open link".into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: std::iter::once(0..9).collect(),
        on_click: Some(72),
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    };
    let mut row = container_with_style("row", div().size_full().style().clone(), [link]);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut row {
        interactivity.get_or_insert_default().on_click = Some(71);
    }
    row
}

fn place_a_link_press_holds(
    text_size: Option<crate::session::TextSize>,
    cx: &mut gpui_kit::TestAppContext,
) -> Option<(f32, f32)> {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(120.), px(80.)), |_, _| {
        ViewTree::new(link_in_a_clickable_row())
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    tree.update(&mut native, |tree, cx| tree.set_text_size(text_size, cx));
    native.update(crate::render::draw_frame);
    let at = point(px(6.), px(6.));
    native.simulate_mouse_move(at, None, Default::default());
    native.simulate_mouse_down(at, MouseButton::Left, Default::default());
    native.simulate_mouse_up(at, MouseButton::Left, Default::default());
    let events = events.borrow();
    assert!(
        events.iter().any(|event| matches!(
            event,
            wire::Event::Select {
                handler: 72,
                index: 0
            }
        )),
        "the link is pressed"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, wire::Event::Click { handler: 71, .. })),
        "the row under the link hears the same press"
    );
    tree.read_with(&native, |tree, _| tree.take_held().at)
}

#[gpui_kit::test]
fn a_link_pressed_in_a_clickable_row_keeps_where_it_was_pressed(cx: &mut gpui_kit::TestAppContext) {
    assert_eq!(place_a_link_press_holds(None, cx), Some((6., 6.)));
}

#[gpui_kit::test]
fn the_place_of_a_press_is_in_the_views_pixels(cx: &mut gpui_kit::TestAppContext) {
    let larger = crate::session::TextSize::at(23);
    let zoom = larger.expect("23 points is a text size").scale();
    let (x, y) = place_a_link_press_holds(larger, cx).expect("a pointer press has a place");
    assert!(
        (x - 6. / zoom).abs() < 0.01 && (y - 6. / zoom).abs() < 0.01,
        "({x}, {y}) at zoom {zoom}"
    );
}
