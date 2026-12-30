use super::*;

#[gpui_kit::test]
fn primitive_canvas_paints_in_the_first_frame_and_after_a_move(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let command = wire::CanvasCommand::Draw {
        shape: wire::CanvasShape::Rectangle {
            position: [10., 10.],
            size: [40., 30.],
            radius: [4.; 4],
        },
        fill: Some(crate::render::gpui_of::from_app::hsla(
            gpui_kit::rgb(0xff0000).into(),
        )),
        stroke: None,
        even_odd: false,
    };
    let mut canvas_style = div().w(px(100.)).h(px(80.));
    let node = wire::Node::Canvas {
        commands: vec![command.clone()],
        style: crate::render::test_style(canvas_style.style().clone()),
    };
    let window = cx.open_window(size(px(100.), px(80.)), |_, _| ViewTree::new(node));
    let tree = window.root(cx).unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
        assert!(
            !window.painted_quads().is_empty(),
            "no asynchronous image load needed"
        );
        tree.update(cx, |tree, cx| {
            let mut moved = tree.tree.root().clone();
            if let wire::Node::Canvas { commands, .. } = &mut moved
                && let wire::CanvasCommand::Draw {
                    shape: wire::CanvasShape::Rectangle { position, .. },
                    ..
                } = &mut commands[0]
            {
                *position = [40., 25.];
            }
            tree.replace(moved, &[], cx);
        });
        window.draw(cx).clear(cx);
        assert!(
            !window.painted_quads().is_empty(),
            "moving keeps visible native geometry"
        );
    })
    .unwrap();
    let mut complex = vec![command];
    complex.push(wire::CanvasCommand::Pop);
    assert!(
        !native_canvas_commands(&complex),
        "transform stacks keep the complete SVG renderer"
    );
}

#[gpui_kit::test]
fn container_focus_is_native_and_handoff_never_reuses_retired_handles(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct Host {
        tree: Entity<ViewTree>,
        keys: std::rc::Rc<std::cell::Cell<usize>>,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let keys = self.keys.clone();
            div()
                .capture_key_down(move |_, _, cx| {
                    keys.set(keys.get() + 1);
                    cx.stop_propagation();
                })
                .child(self.tree.clone())
        }
    }
    cx.update(gpui_kit::init);
    let menu = || container("menu", [text("label", "A real menu, without an input")]);
    let keys = std::rc::Rc::new(std::cell::Cell::new(0));
    let window = cx.open_window(size(px(500.), px(300.)), |_, cx| Host {
        tree: cx.new(|_| ViewTree::new(menu())),
        keys: keys.clone(),
    });
    let host = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let tree = host.read_with(&native, |host, _| host.tree.clone());
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            assert!(tree.fields.is_empty());
            let target = vec![named_id("menu")];
            tree.execute_widget_command(wire::WidgetCommand::Focus { target }, window, cx)
                .unwrap();
        })
    });
    native.update(crate::render::draw_frame);
    let retired = native.update(|window, cx| {
        tree.read_with(cx, |tree, _| {
            let target = vec![named_id("menu")];
            assert!(tree.target_focused(&target, window));
            tree.focus_targets[&target].1.clone()
        })
    });
    native.update(|window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx)
    });
    assert_eq!(
        keys.get(),
        1,
        "focused menu participates in native key capture"
    );
    native.update(|_, cx| {
        let saved = tree.update(cx, |tree, _| tree.take_presentation());
        host.update(cx, |host, cx| {
            host.tree = cx.new(|_| ViewTree::new(menu()).with_presentation(saved));
            cx.notify();
        });
    });
    native.update(crate::render::draw_frame);
    let replacement = host.read_with(&native, |host, _| host.tree.clone());
    native.update(|window, cx| {
        replacement.read_with(cx, |tree, _| {
            assert!(tree.target_focused(&[named_id("menu")], window));
            assert!(
                !retired.is_focused(window),
                "handoff uses a fresh native handle"
            );
        })
    });
    native.update(|window, cx| {
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx)
    });
    assert_eq!(keys.get(), 2);
    native.update(|window, cx| {
        replacement.update(cx, |tree, cx| {
            tree.replace(text("closed", "menu closed"), &[], cx);
            assert!(tree.focus_targets.is_empty());
            assert!(!tree.target_focused(&[named_id("menu")], window));
        })
    });
    native.update(crate::render::draw_frame);
    native.update(|window, cx| {
        retired.focus(window, cx);
        window.dispatch_keystroke(gpui_kit::Keystroke::parse("escape").unwrap(), cx);
    });
    assert_eq!(
        keys.get(),
        2,
        "retired menu has no current native dispatch path"
    );
}

#[gpui_kit::test]
fn text_respects_parent_width_and_keeps_nowrap_inside_its_box(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let text = |key: &str, content: String, width, nowrap| {
        let mut element = div().min_w_0().max_w_full().text_size(px(14.));
        element.style().size.width = width;
        element = if nowrap {
            element.truncate().flex_shrink_0()
        } else {
            element.whitespace_normal()
        };
        wire::Node::Text(view_wire::TextNode {
            id: Some(named_id(key)),
            style: crate::render::test_style(element.style().clone()),
            content,
            transform: None,
        })
    };
    let paragraph = text(
        "paragraph",
        "A long description with words that must wrap within the available parent width. "
            .repeat(8),
        None,
        false,
    );
    let row = axis_container(
        "row",
        Axis::Row,
        [
            text("height", "17968".into(), None, true),
            text("hash", "0123456789abcdef".repeat(16), Some(fill()), false),
            text("count", "12 ops".into(), None, true),
        ],
    );
    let mut header = row.clone();
    if let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut header {
        *children = vec![
            text("label", "Header".into(), None, true),
            wire::Node::Container(view_wire::ContainerNode {
                id: None,
                style: crate::render::test_style(sized_style(Some(fill()), None)),
                interactivity: Default::default(),
                children: vec![],
            }),
            text("actions", "New page".into(), Some(fixed(100.)), true),
        ];
    }
    let mut reference = row.clone();
    if let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut reference {
        *children = vec![text("reference", "Header".into(), None, true)];
    }
    let mut root = axis_container("column", Axis::Column, [paragraph, row, reference, header]);
    if let wire::Node::Container(view_wire::ContainerNode { style, .. }) = &mut root {
        let mut root_style = div()
            .flex()
            .flex_col()
            .w_full()
            .min_w_0()
            .min_h_0()
            .gap(px(8.))
            .max_w(px(620.));
        *style = crate::render::test_style(root_style.style().clone());
    }
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id("wrapping-parent")),
        style: crate::render::test_style(div().w_full().style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_click: Some(1),
            ..Default::default()
        })),
        children: vec![root],
    });
    let window = cx.open_window(size(px(800.), px(500.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.update(|window, _| {
        let bounds = |key: &'static str| window.find(crate::render::view_id(key)).bounds();
        let button_bounds = bounds("wrapping-parent");
        let (paragraph, hash, count) = (bounds("paragraph"), bounds("hash"), bounds("count"));
        assert!(
            button_bounds.bottom() >= hash.bottom(),
            "an auto-height clickable must show every wrapped line"
        );
        assert!(bounds("height").right() <= hash.left());
        assert_eq!(
            bounds("label").size.width,
            bounds("reference").size.width,
            "intrinsic labels cannot lose letters to a Fill spacer"
        );
        assert!(paragraph.size.width <= px(620.));
        assert!(
            paragraph.size.height > hash.size.height,
            "default wrapping creates multiple lines"
        );
        assert!(hash.right() <= count.left());
        assert!(
            hash.size.height > bounds("reference").size.height,
            "WordOrGlyph must override a native Button's inherited nowrap"
        );
        assert!(count.right() <= paragraph.left() + px(620.));
    });
    let mut nowrap = div().truncate();
    assert_eq!(nowrap.style().overflow.x, Some(gpui_kit::Overflow::Hidden));
    assert!(
        nowrap.text_style().text_overflow.is_some(),
        "the native text shaper must truncate glyphs, not only the containing box"
    );
}

#[gpui_kit::test]
fn sensor_preserves_linear_fill_bounds(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let root = wire::Node::Sensor {
        id: named_id("viewport"),
        on_bounds: Some(1),
        child: Box::new({
            let mut content = axis_container(
                "content",
                Axis::Column,
                [wire::Node::Container(view_wire::ContainerNode {
                    id: None,
                    style: crate::render::test_style(sized_style(
                        Some(fixed(20.)),
                        Some(fixed(5.)),
                    )),
                    interactivity: Default::default(),
                    children: vec![],
                })],
            );
            if let wire::Node::Container(view_wire::ContainerNode { style, .. }) = &mut content {
                *style = crate::render::test_style(
                    div().flex().flex_col().w_full().h_full().style().clone(),
                );
            }
            content
        }),
        style: crate::render::test_style(sized_style(Some(fill()), Some(fill()))),
    };
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        assert_eq!(
            tree.sensors[&vec![named_id("viewport")]].told,
            Some(Bounds::new(point(px(0.), px(0.)), size(px(400.), px(300.))))
        );
    });
}

fn measured(width: f32) -> wire::Node {
    let boxed = div().w(px(width)).h(px(60.)).flex_none().style().clone();
    wire::Node::Sensor {
        id: named_id("measured"),
        on_bounds: Some(7),
        style: crate::render::plain_style(),
        child: Box::new(container_with_style("box", boxed, [])),
    }
}

pub(super) fn told(
    events: &RefCell<Vec<wire::Event>>,
    native: &mut gpui_kit::VisualTestContext,
) -> Vec<[f32; 4]> {
    native.update(crate::render::draw_frame);
    let bounds = |event| match event {
        wire::Event::Bounds {
            handler: 7,
            x,
            y,
            width,
            height,
        } => Some([x, y, width, height]),
        _ => None,
    };
    events.borrow_mut().drain(..).filter_map(bounds).collect()
}

#[gpui_kit::test]
fn a_sensor_tells_its_bounds_at_first_sight_and_when_they_differ(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let row = |before: f32, width: f32| {
        let spacer = div().w(px(before)).h(px(10.)).flex_none().style().clone();
        container_with_style(
            "row",
            div().flex().flex_row().items_start().style().clone(),
            [container_with_style("before", spacer, []), measured(width)],
        )
    };
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| {
        ViewTree::new(wire::Node::empty())
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    tree.update(&mut native, |tree, cx| {
        tree.replace(row(50., 100.), &[], cx)
    });
    assert_eq!(told(&events, &mut native), [[50., 0., 100., 60.]]);
    assert!(told(&events, &mut native).is_empty(), "nothing changed");
    tree.update(&mut native, |tree, cx| {
        tree.replace(row(80., 100.), &[], cx)
    });
    assert_eq!(
        told(&events, &mut native),
        [[80., 0., 100., 60.]],
        "moved, the same size"
    );
    tree.update(&mut native, |tree, cx| {
        tree.replace(row(80., 120.), &[], cx)
    });
    assert_eq!(
        told(&events, &mut native),
        [[80., 0., 120., 60.]],
        "resized in place"
    );
}

struct Shifted {
    tree: Entity<ViewTree>,
    left: f32,
}

impl Render for Shifted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let full = gpui_kit::StyleRefinement::default().size_full();
        let seat = div().size_full().pl(px(self.left));
        seat.child(self.tree.clone().cached(full))
    }
}

#[gpui_kit::test]
fn a_sensor_in_a_pane_that_moved_tells_its_new_bounds(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let row = container_with_style(
        "row",
        div().flex().flex_row().items_start().style().clone(),
        [measured(100.)],
    );
    let window = cx.open_window(size(px(400.), px(300.)), |_, cx| Shifted {
        tree: cx.new(|_| ViewTree::new(wire::Node::empty())),
        left: 0.,
    });
    let seat = window.root(cx).unwrap();
    let tree = seat.read_with(cx, |seat, _| seat.tree.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    tree.update(&mut native, |tree, cx| tree.replace(row, &[], cx));
    assert_eq!(told(&events, &mut native), [[0., 0., 100., 60.]]);
    seat.update(&mut native, |seat, cx| {
        seat.left = 30.;
        cx.notify();
    });
    assert_eq!(told(&events, &mut native), [[30., 0., 100., 60.]]);
    assert!(told(&events, &mut native).is_empty(), "nothing changed");
}

#[gpui_kit::test]
fn a_sensor_out_of_view_is_told_again_at_its_next_sight(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let clipped = |height: f32| {
        let clip = div().flex().flex_row().items_start().w(px(200.));
        let clip = clip.h(px(height)).overflow_hidden().style().clone();
        container_with_style("clip", clip, [measured(100.)])
    };
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| {
        ViewTree::new(wire::Node::empty())
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    tree.update(&mut native, |tree, cx| tree.replace(clipped(80.), &[], cx));
    assert_eq!(told(&events, &mut native), [[0., 0., 100., 60.]]);
    tree.update(&mut native, |tree, cx| tree.replace(clipped(0.), &[], cx));
    assert!(told(&events, &mut native).is_empty(), "out of view");
    tree.update(&mut native, |tree, cx| tree.replace(clipped(80.), &[], cx));
    assert_eq!(
        told(&events, &mut native),
        [[0., 0., 100., 60.]],
        "in view again"
    );
}

#[gpui_kit::test]
fn a_sensor_back_in_the_tree_tells_its_bounds_again(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let row = |sensor: Option<wire::Node>| {
        let row = div().flex().flex_row().items_start().style().clone();
        container_with_style("row", row, sensor)
    };
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| {
        ViewTree::new(wire::Node::empty())
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    let with = row(Some(measured(100.)));
    tree.update(&mut native, |tree, cx| tree.replace(with.clone(), &[], cx));
    assert_eq!(told(&events, &mut native), [[0., 0., 100., 60.]]);
    tree.update(&mut native, |tree, cx| tree.replace(row(None), &[], cx));
    assert!(told(&events, &mut native).is_empty(), "out of the tree");
    tree.update(&mut native, |tree, cx| tree.replace(with, &[], cx));
    assert_eq!(
        told(&events, &mut native),
        [[0., 0., 100., 60.]],
        "in the tree again"
    );
}

#[gpui_kit::test]
fn a_sensor_given_a_listener_tells_its_bounds_then(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let row = |heard: bool| {
        let mut sensor = measured(100.);
        if let wire::Node::Sensor { on_bounds, .. } = &mut sensor {
            *on_bounds = on_bounds.filter(|_| heard);
        }
        let row = div().flex().flex_row().items_start().style().clone();
        container_with_style("row", row, [sensor])
    };
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| {
        ViewTree::new(wire::Node::empty())
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let (events, _subscription) = emitted(&tree, &mut native);
    for sight in ["the first listener", "a listener again"] {
        tree.update(&mut native, |tree, cx| tree.replace(row(false), &[], cx));
        assert!(told(&events, &mut native).is_empty(), "nothing listens");
        tree.update(&mut native, |tree, cx| tree.replace(row(true), &[], cx));
        assert_eq!(told(&events, &mut native), [[0., 0., 100., 60.]], "{sight}");
    }
}

#[gpui_kit::test]
fn a_scrolling_container_keeps_its_handle_at_its_own_id(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let scroll_style = || {
        let mut style = div().flex().flex_col().style().clone();
        style.overflow.y = Some(gpui_kit::Overflow::Scroll);
        style.size.width = Some(fixed(300.));
        style.size.height = Some(fixed(200.));
        style.min_size.height = Some(fixed(200.));
        style
    };
    let rows = |tag: &str, n: usize| -> Vec<wire::Node> {
        (0..n)
            .map(|i| {
                sized(
                    &format!("{tag}-row-{i}"),
                    text(&format!("{tag}-t-{i}"), "x"),
                    Some(fixed(300.)),
                    Some(fixed(100.)),
                )
            })
            .collect()
    };
    let banner = || {
        sized(
            "banner",
            text("bt", "b"),
            Some(fixed(300.)),
            Some(fixed(50.)),
        )
    };
    let root = |with_banner: bool, n: usize| {
        container(
            "main",
            with_banner
                .then(banner)
                .into_iter()
                .chain([container_with_style("list", scroll_style(), rows("a", n))]),
        )
    };
    let window = cx.open_window(size(px(400.), px(600.)), |_, _| {
        ViewTree::new(root(false, 10))
    });
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let path = vec![named_id("main"), named_id("list")];
    assert_eq!(
        native.update(|window, _| window.find(crate::render::view_id("list")).bounds().size),
        size(px(300.), px(200.)),
        "the bar leaves the scroller's layout alone"
    );
    tree.read_with(&native, |tree, _| {
        assert_eq!(tree.scrolls[&path].handle.max_offset().y, px(800.));
        tree.scrolls[&path]
            .handle
            .set_offset(point(px(0.), px(-300.)));
    });
    native.update(crate::render::draw_frame);
    tree.update(&mut native, |tree, cx| {
        tree.replace(root(true, 12), &[], cx)
    });
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        assert_eq!(tree.scrolls[&path].handle.offset().y, px(-300.));
        assert_eq!(tree.scrolls[&path].handle.max_offset().y, px(1000.));
    });
    tree.update(&mut native, |tree, cx| {
        tree.replace(container("main", [banner()]), &[], cx)
    });
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        assert!(
            tree.scrolls.is_empty(),
            "a removed scroller's handle is dropped"
        );
    });
    let anonymous = |tag: &str, n: usize| {
        wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(scroll_style()),
            interactivity: Default::default(),
            children: rows(tag, n),
        })
    };
    tree.update(&mut native, |tree, cx| {
        tree.replace(
            container("main", [anonymous("b", 10), anonymous("c", 20)]),
            &[],
            cx,
        )
    });
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        assert!(tree.scrolls.is_empty(), "id-less scrollers share no handle");
    });
}

#[gpui_kit::test]
fn a_snap_to_the_end_lands_at_the_end_of_the_rows_laid_out_after_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let scroll_style = || {
        let mut style = div().flex().flex_col().style().clone();
        style.overflow.y = Some(gpui_kit::Overflow::Scroll);
        style.size.width = Some(fixed(300.));
        style.size.height = Some(fixed(200.));
        style.min_size.height = Some(fixed(200.));
        style
    };
    let rows = |n: usize| -> Vec<wire::Node> {
        (0..n)
            .map(|i| {
                sized(
                    &format!("row-{i}"),
                    text(&format!("t-{i}"), "x"),
                    Some(fixed(300.)),
                    Some(fixed(100.)),
                )
            })
            .collect()
    };
    let root = |n: usize| {
        container(
            "main",
            [container_with_style("list", scroll_style(), rows(n))],
        )
    };
    let window = cx.open_window(size(px(400.), px(600.)), |_, _| ViewTree::new(root(1)));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    let path = vec![named_id("main"), named_id("list")];
    tree.read_with(&native, |tree, _| {
        assert_eq!(
            tree.scrolls[&path].handle.max_offset().y,
            px(0.),
            "one row fits"
        );
    });
    let answer = native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            let snapped = tree.execute_widget_command(
                wire::WidgetCommand::SnapEnd {
                    target: path.clone(),
                },
                window,
                cx,
            );
            tree.replace(root(12), &[], cx);
            snapped
        })
    });
    assert!(answer.is_ok(), "{answer:?}");
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        assert_eq!(tree.scrolls[&path].handle.max_offset().y, px(1000.));
        assert_eq!(
            tree.scrolls[&path].handle.offset().y,
            px(-1000.),
            "the end of the rows that landed after the snap, not of the frame before"
        );
    });
    native.update(crate::render::draw_frame);
    tree.read_with(&native, |tree, _| {
        assert_eq!(
            tree.scrolls[&path].handle.offset().y,
            px(-1000.),
            "it stays at the end"
        );
    });
}

#[gpui_kit::test]
fn truncated_text_draws_its_line_breaks_on_one_line(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let text = |key: &str, content: &str| {
        wire::Node::Text(view_wire::TextNode {
            id: Some(named_id(key)),
            style: crate::render::test_style(div().style().clone()),
            content: content.into(),
            transform: None,
        })
    };
    let parent = |truncated: bool, child: wire::Node| {
        let mut element = div().w(px(300.)).text_size(px(14.));
        element = if truncated {
            element.truncate()
        } else {
            element.whitespace_normal()
        };
        wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::test_style(element.style().clone()),
            interactivity: Default::default(),
            children: vec![child],
        })
    };
    let three_lines = "first line\nsecond line\r\nthird line";
    let root = axis_container(
        "column",
        Axis::Column,
        [
            parent(true, text("folded", three_lines)),
            parent(true, text("reference", "first line")),
            parent(false, text("wrapping", three_lines)),
        ],
    );
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| ViewTree::new(root));
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.update(|window, _| {
        let bounds = |key: &'static str| window.find(crate::render::view_id(key)).bounds();
        assert_eq!(
            bounds("folded").size.height,
            bounds("reference").size.height,
            "truncated text draws its line breaks on one line"
        );
        assert!(
            bounds("wrapping").size.height > bounds("reference").size.height,
            "wrapping text keeps its line breaks"
        );
    });
}

#[gpui_kit::test]
fn the_ground_under_code_covers_each_row_it_is_drawn_on(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let words = "said let answer = forty_two plainly";
    let code = 5..27;
    let wire::Node::RichText {
        id,
        runs,
        font_family_overrides,
        ..
    } = super::rich()
    else {
        unreachable!("a rich text")
    };
    let said = wire::Node::RichText {
        id,
        style: crate::render::test_style(div().w(px(120.)).style().clone()),
        text: words.into(),
        runs,
        font_family_overrides,
        clickable_ranges: Vec::new(),
        on_click: None,
        on_hover: None,
        tooltip: None,
        code_line: None,
        language: None,
        marks: vec![wire::TextMark {
            range: code.into(),
            mark: wire::Mark::Code,
        }]
        .into(),
        drawn_ranges: Default::default(),
        children: Vec::new(),
        aux_ranges: Default::default(),
    };
    let column = div().w(px(120.)).style().clone();
    let column = container_with_style("column", column, [said]);
    let window = cx.open_window(size(px(400.), px(300.)), |_, _| {
        ViewTree::new(container("root", [column]))
    });
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    native.update(|window, cx| {
        let ground = crate::theme::hsla(crate::theme::palette(cx).code);
        let text = window.find(crate::render::view_id("column")).bounds();
        let mut rows: Vec<Bounds<gpui_kit::ScaledPixels>> = (window.painted_quads().into_iter())
            .filter(|quad| quad.background.as_solid() == Some(ground))
            .map(|quad| quad.bounds)
            .collect();
        rows.dedup();
        assert!(rows.len() > 1, "the code wraps: {rows:?}");
        let scale = window.scale_factor();
        let within = text.scale(scale);
        for (above, below) in rows.iter().zip(&rows[1..]) {
            assert!(below.origin.y >= above.bottom() - gpui_kit::ScaledPixels(1.));
            assert_eq!(
                below.origin.x, within.origin.x,
                "a later row starts at the text's edge"
            );
        }
        assert!(
            rows[0].origin.x > within.origin.x,
            "the words before it have no ground"
        );
        let pad = px(design::spacing::HAIR as f32).scale(scale);
        assert!((rows.iter()).all(|row| row.right() <= within.right() + pad));
    });
}
