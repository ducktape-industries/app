use super::*;

#[gpui_kit::test]
fn a_wrapped_notice_neither_starves_its_column_nor_its_neighbours_paint(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let refusal = "Couldn’t read this room: indexer: view: unknown field `viewer_handles`, \
         expected one of `channel_id`, `before_seq`, `limit` at line 1 column 118";
    let mut error_text_style = div().w_full().whitespace_normal();
    let error_text = wire::Node::Text(view_wire::TextNode {
        id: Some(named_id("error-text")),
        style: crate::render::test_style(error_text_style.style().clone()),
        content: refusal.into(),
        transform: None,
    });
    let mut notice_style = div()
        .p_2()
        .bg(rgb(0x5b2430))
        .border(px(1.))
        .border_color(rgb(0xf06a6a))
        .rounded(px(4.));
    let notice = container_with_style("error", notice_style.style().clone(), [error_text]);
    let mut room_column = axis_container(
        "room-column",
        Axis::Column,
        [
            rule("header-rule", Axis::Row),
            notice,
            wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: crate::render::test_style(sized_style(None, Some(fill()))),
                interactivity: Default::default(),
                children: vec![],
            }),
            sized(
                "composer",
                container("composer-content", [wire::Node::empty()]),
                Some(fill()),
                Some(fixed(60.)),
            ),
        ],
    );
    if let wire::Node::Container(view_wire::ContainerNode { style, .. }) = &mut room_column {
        *style = crate::render::test_style(
            div()
                .flex()
                .flex_col()
                .w_full()
                .h_full()
                .gap(px(8.))
                .style()
                .clone(),
        );
    }
    let room = sized("room", room_column, Some(fill()), Some(fill()));
    let mut sidebar_style = div()
        .w(px(236.))
        .min_w(px(236.))
        .h_full()
        .min_h_0()
        .bg(rgb(0x252833))
        .overflow_hidden();
    let mut workspace_row = axis_container(
        "workspace-row",
        Axis::Row,
        [
            container_with_style(
                "sidebar",
                sidebar_style.style().clone(),
                [wire::Node::empty()],
            ),
            rule("sidebar-resize", Axis::Column),
            room,
        ],
    );
    if let wire::Node::Container(view_wire::ContainerNode { style, .. }) = &mut workspace_row {
        *style = crate::render::test_style(
            div()
                .flex()
                .flex_row()
                .w_full()
                .h_full()
                .gap(px(8.))
                .style()
                .clone(),
        );
    }
    let room = sized("workspace", workspace_row, Some(fill()), Some(fill()));
    let root = wire::Node::Sensor {
        id: named_id("viewport"),
        on_bounds: Some(1),
        style: crate::render::test_style(sized_style(Some(fill()), Some(fill()))),
        child: Box::new(wire::Node::Container(view_wire::ContainerNode {
            id: Some(named_id("press-area")),
            style: crate::render::test_style(sized_style(Some(fill()), Some(fill()))),
            interactivity: Some(Box::new(wire::Interactivity {
                on_click: Some(2),
                ..Default::default()
            })),
            children: vec![room],
        })),
    };
    let window = cx.open_window(size(px(800.), px(600.)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(root)))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    let mut bounds = |key: &'static str| {
        native.update(|window, _| window.find(crate::render::view_id(key)).bounds())
    };
    let (sidebar, error, composer) = (bounds("sidebar"), bounds("error"), bounds("composer"));
    assert_eq!(sidebar.size, size(px(236.), px(600.)), "{sidebar:?}");
    assert!(
        error.size.height < px(200.) && error.size.height > px(20.),
        "the notice wraps to a few lines: {error:?}"
    );
    assert_eq!(
        composer.origin.y,
        px(540.),
        "the Fill space pushes the composer to the bottom: {composer:?}"
    );
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        let quads = window.painted_quads();
        let scale = window.scale_factor();
        let surface = |w: f32, h: f32| {
            quads
                .iter()
                .filter(|quad| {
                    quad.bounds.size.width.as_f32() == w * scale
                        && quad.bounds.size.height.as_f32() == h * scale
                })
                .count()
        };
        assert_eq!(surface(236., 600.), 1, "the sidebar surface: {quads:?}");
        let rules = quads
            .iter()
            .filter(|quad| quad.bounds.size.height.as_f32() == 600. * scale)
            .filter(|quad| quad.bounds.size.width.as_f32() <= scale)
            .count();
        assert_eq!(rules, 1, "the sidebar-resize rule: {quads:?}");
    });
}

#[gpui_kit::test]
fn a_text_unfolded_from_its_first_lines_wraps_to_its_end(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let screen = |lines: Option<usize>| {
        let mut answer = div().w_full().whitespace_normal();
        if let Some(lines) = lines {
            answer = answer.line_clamp(lines);
        }
        let answer = wire::Node::Text(view_wire::TextNode {
            id: Some(named_id("answer")),
            style: crate::render::test_style(answer.style().clone()),
            content: "The three repos are relinked. ".repeat(12),
            transform: None,
        });
        container_with_style("screen", sized_style(Some(fill()), Some(fill())), [answer])
    };
    let window = cx.open_window(size(px(200.), px(900.)), |_, _| {
        ViewTree::new(screen(Some(2)))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let mut height = |lines: Option<usize>| {
        tree.update(&mut native, |tree, cx| tree.replace(screen(lines), &[], cx));
        native.update(crate::render::draw_frame);
        native.update(crate::render::draw_frame);
        let answer = crate::render::view_id("answer");
        let bounds = native.update(|window, _| window.find(answer).bounds());
        bounds.size.height
    };
    let folded = height(Some(2));
    let unfolded = height(None);
    assert!(
        unfolded > folded * 3.,
        "every line of it shows: {folded:?} folded, {unfolded:?} unfolded"
    );
    assert_eq!(height(Some(2)), folded, "and it folds again");
}

#[gpui_kit::test]
fn styled_container_uses_native_interactivity_and_typed_identity(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let mut base = div().w(px(120.)).h(px(40.)).bg(rgb(0x20242c));
    let mut hover = div().bg(rgb(0x303846));
    let mut active = div().bg(rgb(0x405060));
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("interactive")),
        style: crate::render::test_style(base.style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            role: Some(gpui_kit::Role::Button),
            aria: Default::default(),
            focusable: true,
            group: Some("card".into()),
            hover: Some(crate::render::test_style(hover.style().clone())),
            active: Some(crate::render::test_style(active.style().clone())),
            group_hover: Some(wire::GroupRefinement {
                group: "card".into(),
                style: crate::render::test_style(hover.style().clone()),
            }),
            group_active: Some(wire::GroupRefinement {
                group: "card".into(),
                style: crate::render::test_style(active.style().clone()),
            }),
            on_click: Some(42),
            ..Default::default()
        })),
        children: vec![text("interactive-label", "Click")],
    });
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let handle = window.into();
    let mut native = gpui_kit::VisualTestContext::from_window(handle, cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.update(crate::render::draw_frame);
    native.update(|window, cx| window.click(crate::render::view_id("interactive"), cx));
    assert!(events.borrow().iter().any(|event| matches!(
        event,
        wire::Event::Click {
            handler: 42,
            event: wire::click::Click::Mouse { .. }
        }
    )));
    let label = native.update(|window, _| {
        window
            .find(crate::render::view_id("interactive-label"))
            .path()
            .to_vec()
    });
    assert!(
        label.ends_with(&[
            crate::render::view_id("interactive"),
            crate::render::view_id("interactive-label")
        ]),
        "{label:?}"
    );
}

#[gpui_kit::test]
fn container_interactivity_emits_native_pointer_and_key_payloads(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("events")),
        style: crate::render::test_style(sized_style(Some(fixed(120.)), Some(fixed(60.)))),
        interactivity: Some(Box::new(wire::Interactivity {
            focusable: true,
            on_mouse_down: Some(10),
            capture_mouse_down: Some(11),
            on_key_down: Some(12),
            ..Default::default()
        })),
        children: vec![text("event-label", "Events")],
    });
    let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    native.update(crate::render::draw_frame);
    native.update(|window, cx| window.click(crate::render::view_id("events"), cx));
    native.update(|window, cx| {
        let modifiers = gpui_kit::Modifiers {
            shift: true,
            ..Default::default()
        };
        window.dispatch_event(
            MouseDownEvent {
                position: point(px(20.), px(20.)),
                button: MouseButton::Left,
                modifiers,
                click_count: 3,
                first_mouse: true,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("shift-a").unwrap(),
                is_held: true,
                prefer_character_input: true,
            }
            .to_platform_input(),
            cx,
        );
        crate::render::draw_frame(window, cx);
    });
    let events = events.borrow();
    assert!(events.iter().any(|event| matches!(
        event,
        wire::Event::MouseDown {
            handler: 10,
            phase: wire::DispatchPhase::Bubble,
            event: wire::interactivity::MouseDown {
                button: wire::click::MouseButton::Left,
                click_count: 3,
                first_mouse: true,
                modifiers,
                ..
            }
        } if modifiers.shift
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        wire::Event::MouseDown {
            handler: 11,
            phase: wire::DispatchPhase::Capture,
            ..
        }
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        wire::Event::KeyDown {
            handler: 12,
            event: wire::interactivity::KeyDown {
                repeat: true,
                prefer_character_input: true,
                ..
            },
            ..
        }
    )));
}

#[gpui_kit::test]
fn an_unchanged_view_tree_is_not_drawn_again(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let bare = |children: Vec<wire::Node>| {
        wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(div().p_2().style().clone()),
            interactivity: Default::default(),
            children,
        })
    };
    let paragraph = wire::Node::RichText {
        id: Some(named_id("line")),
        style: crate::render::test_style(div().h(px(20.)).style().clone()),
        text: "a line".into(),
        runs: wire::RichTextRuns::Highlights(Vec::new()),
        font_family_overrides: Vec::new(),
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: Default::default(),
    };
    let root = container_with_style(
        "card",
        div().w(px(200.)).h(px(100.)).style().clone(),
        [bare(vec![bare(vec![paragraph])])],
    );
    struct Seat(Entity<ViewTree>);
    impl Render for Seat {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(gpui_kit::base::TextSelectionLayer)
                .child(
                    self.0
                        .clone()
                        .cached(gpui_kit::StyleRefinement::default().size_full()),
                )
        }
    }
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| {
        Seat(cx.new(|_| ViewTree::new(root)))
    });
    let seat = window.root(cx).unwrap();
    let tree = seat.read_with(cx, |seat, _| seat.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let frame = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            seat.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        native.run_until_parked();
    };
    for _ in 0..3 {
        frame(&mut native);
    }
    let settled = tree.read_with(&native, |tree, _| tree.renders);
    for _ in 0..5 {
        frame(&mut native);
    }
    assert_eq!(tree.read_with(&native, |tree, _| tree.renders), settled);
    let card = native.update(|window, _| window.find(crate::render::view_id("card")).bounds());
    assert_eq!(card.size, size(px(200.), px(100.)));
}

fn claiming_list(claim: usize) -> wire::Node {
    let rows = (0..10).map(|n| {
        let mut row = container_with_style(
            &format!("row-{n}"),
            div().h(px(40.)).flex_shrink_0().style().clone(),
            [],
        );
        if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut row {
            let interactivity = interactivity.get_or_insert_default();
            interactivity.role = Some(gpui_kit::Role::ListBoxOption);
            interactivity.aria.label = Some(format!("Row {n}").into());
            interactivity.aria.selected = Some(false);
            interactivity.aria.active_descendant = n == claim;
        }
        row
    });
    let mut style = div()
        .flex()
        .flex_col()
        .w(px(200.))
        .h(px(100.))
        .style()
        .clone();
    style.overflow.y = Some(gpui_kit::Overflow::Scroll);
    let mut list = container_with_style("list", style, rows);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut list {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.role = Some(gpui_kit::Role::ListBox);
        interactivity.aria.label = Some("Rows".into());
        interactivity.focusable = true;
        interactivity.tab_stop = Some(true);
    }
    list
}

#[gpui_kit::test]
fn a_claimed_row_below_the_fold_is_scrolled_into_view(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(claiming_list(7))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let shown = |native: &mut gpui_kit::VisualTestContext, claim: usize| {
        native.update(|window, cx| {
            for _ in 0..3 {
                crate::render::draw_frame(window, cx);
            }
            let row = window
                .find(crate::render::view_id(format!("row-{claim}")))
                .bounds();
            tree.read_with(cx, |tree, _| {
                let list = &tree.scrolls[&vec![named_id("list")]].handle;
                let (view, offset) = (list.bounds(), f32::from(list.offset().y));
                let (top, bottom) = (row.top() - view.top(), row.bottom() - view.top());
                (offset, f32::from(top), f32::from(bottom))
            })
        })
    };
    assert_eq!(
        shown(&mut native, 7),
        (-220., 60., 100.),
        "opened on row 7 (280..320), it sits on the bottom edge"
    );
    let claim = |native: &mut gpui_kit::VisualTestContext, row: usize| {
        tree.update(native, |tree, cx| tree.replace(claiming_list(row), &[], cx));
    };
    claim(&mut native, 3);
    assert_eq!(
        shown(&mut native, 3),
        (-120., 0., 40.),
        "row 3 (120..160) sits on the top edge"
    );
    claim(&mut native, 8);
    assert_eq!(
        shown(&mut native, 8),
        (-260., 60., 100.),
        "row 8 (320..360) sits on the bottom edge"
    );
    tree.read_with(&native, |tree, _| {
        tree.scrolls[&vec![named_id("list")]]
            .handle
            .set_offset(gpui_kit::point(px(0.), px(-100.)))
    });
    assert_eq!(
        shown(&mut native, 8).0,
        -100.,
        "a claim that stays does not pull the scroller back"
    );
}

fn page_over_a_line() -> wire::Node {
    let places = (0..3).map(|n| {
        let mut place = container_with_style(
            &format!("place-{n}"),
            div().size(px(40.)).flex_shrink_0().style().clone(),
            [],
        );
        if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut place {
            let interactivity = interactivity.get_or_insert_default();
            interactivity.role = Some(gpui_kit::Role::ListBoxOption);
            interactivity.aria.label = Some(format!("Place {n}").into());
            interactivity.aria.selected = Some(n == 2);
            interactivity.aria.active_descendant = n == 2;
        }
        place
    });
    let style = div().flex().flex_shrink_0().style().clone();
    let mut line = container_with_style("line", style, places);
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut line {
        let interactivity = interactivity.get_or_insert_default();
        interactivity.role = Some(gpui_kit::Role::ListBox);
        interactivity.aria.label = Some("Places".into());
        interactivity.aria.orientation = Some(gpui_kit::accesskit::Orientation::Horizontal);
        interactivity.focusable = true;
        interactivity.tab_stop = Some(true);
    }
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
fn a_page_goes_to_a_place_along_a_line_only_once_the_line_has_the_keys(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| {
        ViewTree::new(page_over_a_line())
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let stands = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            for _ in 0..3 {
                crate::render::draw_frame(window, cx);
            }
            tree.read_with(cx, |tree, _| {
                f32::from(tree.scrolls[&vec![named_id("page")]].handle.offset().y)
            })
        })
    };
    let to_the_line = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            tree.update(cx, |tree, cx| {
                let target = vec![named_id("page"), named_id("line")];
                tree.execute_widget_command(wire::WidgetCommand::Focus { target }, window, cx)
                    .unwrap();
            })
        })
    };
    assert_eq!(stands(&mut native), 0., "it opens at its top");
    to_the_line(&mut native);
    assert_eq!(
        stands(&mut native),
        -240.,
        "the place (300..340) sits on the bottom edge"
    );
    native.update(|window, cx| window.blur(cx));
    tree.read_with(&native, |tree, _| {
        tree.scrolls[&vec![named_id("page")]]
            .handle
            .set_offset(gpui_kit::point(px(0.), px(0.)))
    });
    assert_eq!(
        stands(&mut native),
        0.,
        "a line without the keys leaves the page be"
    );
    to_the_line(&mut native);
    assert_eq!(
        stands(&mut native),
        -240.,
        "the keys are back, and so is the page"
    );
}

#[gpui_kit::test]
fn a_sideways_scroller_draws_a_bar_that_drags_it_sideways(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let wide = sized(
        "wide",
        wire::Node::empty(),
        Some(fixed(600.)),
        Some(fixed(40.)),
    );
    let mut frame = sized_style(Some(fixed(200.)), Some(fixed(60.)));
    frame.overflow.x = Some(gpui_kit::Overflow::Scroll);
    let table = container_with_style("table", frame, [wide]);
    let window = cx.open_window(size(px(240.), px(96.)), |_, _| ViewTree::new(table));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    let offset = |native: &mut gpui_kit::VisualTestContext| {
        tree.read_with(native, |tree, _| {
            let handle = &tree.scrolls.get(&vec![named_id("table")]).unwrap().handle;
            f32::from(handle.offset().x)
        })
    };
    assert_eq!(offset(&mut native), 0.);
    let thumb = point(px(20.), px(50.));
    native.simulate_mouse_move(thumb, None, Default::default());
    native.simulate_mouse_down(thumb, gpui_kit::MouseButton::Left, Default::default());
    native.update(crate::render::draw_frame);
    native.simulate_mouse_move(
        point(px(150.), px(50.)),
        gpui_kit::MouseButton::Left,
        Default::default(),
    );
    native.update(crate::render::draw_frame);
    native.run_until_parked();
    let moved = offset(&mut native);
    assert!(
        moved < 0.,
        "dragging the bar scrolls the table sideways: {moved}"
    );
}
