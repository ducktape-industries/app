//! A rich text's links are one Tab stop: the arrows pick one, Enter presses
//! it as a pointer would, Tab moves on.
use super::*;

fn open(
    cx: &mut gpui_kit::TestAppContext,
    root: wire::Node,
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

fn press(
    tree: &Entity<ViewTree>,
    native: &mut gpui_kit::VisualTestContext,
    stroke: &'static str,
) -> Option<String> {
    native.update(|window, cx| match stroke {
        "tab" => window.focus_next(cx),
        _ => {
            window.dispatch_keystroke(Keystroke::parse(stroke).unwrap(), cx);
        }
    });
    native.run_until_parked();
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let tree = tree.read(cx);
        match tree
            .links
            .values()
            .find(|links| links.focus.is_focused(window))
        {
            Some(links) => Some(format!("link {}", links.picked.get())),
            None => keys_at(tree, window),
        }
    })
}

#[gpui_kit::test]
fn tab_reaches_the_links_the_arrows_pick_one_and_enter_presses_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let root = axis_container("root", Axis::Column, [rich(), button("next", "Next")]);
    let (tree, mut native) = open(cx, root);
    let (events, _subscription) = emitted(&tree, &mut native);
    let mut press = |stroke| press(&tree, &mut native, stroke);
    assert_eq!(press("tab").as_deref(), Some("link 0"));
    assert_eq!(press("right").as_deref(), Some("link 1"));
    assert_eq!(press("right").as_deref(), Some("link 1"));
    assert_eq!(press("home").as_deref(), Some("link 0"));
    assert_eq!(press("end").as_deref(), Some("link 1"));
    assert_eq!(press("left").as_deref(), Some("link 0"));
    assert_eq!(press("left").as_deref(), Some("link 0"));
    assert_eq!(press("down").as_deref(), Some("link 1"));
    assert_eq!(press("up").as_deref(), Some("link 0"));
    assert!(events.borrow().is_empty(), "picking presses nothing");
    press("enter");
    assert_eq!(
        events.borrow().as_slice(),
        [wire::Event::Select {
            handler: 72,
            index: 0
        }]
    );
    assert_eq!(
        press("tab").as_deref(),
        Some("root/next"),
        "one Tab stop, not one per link: Tab leaves the text"
    );
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.take_activation().is_some(),
            "Enter is a real gesture, as a click is"
        );
    });
}

#[gpui_kit::test]
fn the_keys_arriving_at_the_links_redraw_a_cached_view(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = axis_container("root", Axis::Column, [rich(), button("next", "Next")]);
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(root)))
    });
    let seat = window.root(cx).unwrap();
    let tree = seat.read_with(cx, |seat, _| seat.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let settle = |native: &mut gpui_kit::VisualTestContext| {
        for _ in 0..3 {
            native.update(|window, cx| {
                seat.update(cx, |_, cx| cx.notify());
                window.draw(cx).clear(cx);
            });
            native.run_until_parked();
        }
        tree.read_with(native, |tree, _| tree.renders)
    };
    let still = settle(&mut native);
    assert_eq!(settle(&mut native), still, "a still view replays");
    native.update(|window, cx| window.focus_next(cx));
    let arrived = settle(&mut native);
    assert!(arrived > still, "the keys arriving redraw");
    assert_eq!(settle(&mut native), arrived, "then the view is still again");
    native.update(|window, cx| window.focus_next(cx));
    assert!(settle(&mut native) > arrived, "the keys leaving redraw");
}

#[gpui_kit::test]
fn a_rich_text_without_links_is_no_tab_stop(cx: &mut gpui_kit::TestAppContext) {
    let wire::Node::RichText {
        id,
        style,
        text,
        runs,
        font_family_overrides,
        ..
    } = rich()
    else {
        unreachable!()
    };
    let plain = wire::Node::RichText {
        id,
        style,
        text,
        runs,
        font_family_overrides,
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
    };
    let (tree, mut native) = open(cx, plain);
    assert_eq!(press(&tree, &mut native, "tab"), None);
    assert!(native.update(|window, cx| window.focused(cx)).is_none());
}

#[gpui_kit::test]
fn space_on_a_link_box_presses_its_link_and_does_not_reach_the_composite_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    const KEYS: u32 = 9;
    let mut grid = axis_container("messages", Axis::Column, [rich()]);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut grid {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.role = Some(gpui_kit::Role::Grid);
        interactivity.aria.label = Some("Messages".into());
        interactivity.focusable = true;
        interactivity.tab_stop = Some(true);
        interactivity.on_key_down = Some(KEYS);
    }
    let (tree, mut native) = open(cx, grid);
    let (events, _subscription) = emitted(&tree, &mut native);
    assert_eq!(
        press(&tree, &mut native, "tab").as_deref(),
        Some("messages")
    );
    assert_eq!(press(&tree, &mut native, "tab").as_deref(), Some("link 0"));
    press(&tree, &mut native, "space");
    press(&tree, &mut native, "x");
    let heard: Vec<String> = events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            wire::Event::KeyDown {
                handler: KEYS,
                event,
                ..
            } => Some(event.clone().into_gpui().keystroke.key),
            wire::Event::Select { handler: 72, index } => Some(format!("link {index}")),
            _ => None,
        })
        .collect();
    assert_eq!(
        heard,
        ["link 0", "x"],
        "Space pressed the link and stayed in the box"
    );
}
