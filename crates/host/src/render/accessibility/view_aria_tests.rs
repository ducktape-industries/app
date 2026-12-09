//! What the renderers make of the view's own `Interactivity`: the Tab
//! stops, the composites' claims on the keys, and a divider's keys.
use super::*;
use crate::render::tests::{emitted, keys_at};
use gpui_kit::accesskit;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Role, size};

const PARENT_FOCUS: u64 = 7;
const WORDS: &str = "Named by text";

fn key(name: &str) -> wire::ElementIdWire {
    wire::ElementIdWire::Name(name.into())
}

fn text(id: &str) -> wire::Node {
    wire::Node::Text(view_wire::TextNode {
        id: Some(key(id)),
        style: crate::render::plain_style(),
        content: WORDS.into(),
        transform: None,
    })
}

fn boxed() -> gpui_kit::StyleRefinement {
    div().w(px(200.)).h(px(96.)).style().clone()
}

#[derive(Debug)]
enum Site {
    ResizeHandle,
    List,
}

fn child(site: &Site, interactivity: wire::Interactivity) -> wire::Node {
    match site {
        Site::ResizeHandle => wire::Node::ResizeHandle {
            id: key("child"),
            style: crate::render::test_style(boxed()),
            interactivity: Some(Box::new(interactivity)),
            on_press: None,
            on_release: None,
            on_drag: None,
            cursor: None,
            content: Box::new(text("child-text")),
            hold: None,
        },
        Site::List => wire::Node::List {
            id: key("rows"),
            path: vec![key("rows")],
            item_count: 1,
            alignment: wire::ListAlignment::Top,
            overdraw: 0.,
            sizing: wire::ListSizingBehavior::Auto,
            following_tail: false,
            revision: 0,
            commands: Vec::new(),
            request_handler: 1,
            scroll_handler: None,
            range_start: 0,
            style: crate::render::test_style(boxed()),
            interactivity: Some(Box::new(interactivity)),
            children: vec![text("child-text")],
        },
    }
}

fn sanitized(root: wire::Node) -> wire::Node {
    let mut frame = wire::Frame {
        root: Some(root),
        ..Default::default()
    };
    crate::render::sanitize_whole(&mut frame).expect("the host takes the tree");
    frame.root.expect("the tree stays")
}

fn open(
    cx: &mut gpui_kit::TestAppContext,
    root: wire::Node,
) -> (Entity<ViewTree>, gpui_kit::VisualTestContext) {
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    (tree, native)
}

#[gpui_kit::test]
fn a_tracked_handle_the_view_makes_a_tab_stop_takes_tab(cx: &mut gpui_kit::TestAppContext) {
    let button = |key_name: &str, focus: u64, tab_stop: Option<bool>| {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(key(key_name)),
            style: crate::render::test_style(div().w(px(80.)).h(px(40.)).style().clone()),
            interactivity: Some(Box::new(wire::Interactivity {
                role: Some(Role::Button),
                focusable: true,
                focus_handle: Some(focus),
                tab_stop,
                aria: wire::Aria {
                    author_id: Some(key_name.into()),
                    label: Some(key_name.into()),
                    ..Default::default()
                },
                ..Default::default()
            })),
            children: Vec::new(),
        })
    };
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(key("row")),
        style: crate::render::test_style(div().flex().w(px(280.)).h(px(80.)).style().clone()),
        interactivity: Default::default(),
        children: vec![button("skipped", 1, None), button("stop", 2, Some(true))],
    });
    let (tree, mut native) = open(cx, sanitized(root));
    native.update(|window, cx| {
        window.focus_next(cx);
        crate::render::draw_frame(window, cx);
        let stop = tree
            .read(cx)
            .view_focus_for_test(2)
            .expect("the stop has a handle");
        assert!(stop.is_focused(window), "Tab reaches the view's tab stop");
    });
}

fn pressable_after_tab(cx: &mut gpui_kit::TestAppContext, tab_stop: Option<bool>) -> bool {
    let button = wire::Node::Container(view_wire::ContainerNode {
        id: Some(key("press")),
        style: crate::render::test_style(div().w(px(80.)).h(px(40.)).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            role: Some(Role::Button),
            focusable: true,
            tab_stop,
            on_click: Some(7),
            aria: wire::Aria {
                author_id: Some("press".into()),
                label: Some("Rename".into()),
                ..Default::default()
            },
            ..Default::default()
        })),
        children: Vec::new(),
    });
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(key("row")),
        style: crate::render::test_style(div().flex().w(px(280.)).h(px(80.)).style().clone()),
        interactivity: Default::default(),
        children: vec![button],
    });
    let (tree, mut native) = open(cx, sanitized(root));
    native.update(|window, cx| {
        window.focus_next(cx);
        crate::render::draw_frame(window, cx);
        keys_at(tree.read(cx), window).as_deref() == Some("row/press")
    })
}

#[gpui_kit::test]
fn a_lowered_focusable_with_tab_stop_takes_tab(cx: &mut gpui_kit::TestAppContext) {
    assert!(pressable_after_tab(cx, Some(true)));
}

#[gpui_kit::test]
fn tab_skips_a_raw_focusable_without_tab_stop(cx: &mut gpui_kit::TestAppContext) {
    assert!(
        !pressable_after_tab(cx, None),
        "Tab skips a focusable the wire left out"
    );
}

#[gpui_kit::test]
fn a_container_the_view_focuses_by_id_stays_a_tab_stop(cx: &mut gpui_kit::TestAppContext) {
    let stop = |key_name: &str, role: Role| {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(key(key_name)),
            style: crate::render::test_style(div().w(px(80.)).h(px(40.)).style().clone()),
            interactivity: Some(Box::new(wire::Interactivity {
                role: Some(role),
                focusable: true,
                tab_stop: Some(true),
                aria: wire::Aria {
                    author_id: Some(key_name.into()),
                    label: Some(key_name.into()),
                    ..Default::default()
                },
                ..Default::default()
            })),
            children: Vec::new(),
        })
    };
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(key("row")),
        style: crate::render::test_style(div().flex().w(px(280.)).h(px(80.)).style().clone()),
        interactivity: Default::default(),
        children: vec![stop("menu", Role::Menu), stop("next", Role::Button)],
    });
    let (tree, mut native) = open(cx, sanitized(root));
    let focused = |native: &mut gpui_kit::VisualTestContext| {
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            keys_at(tree.read(cx), window)
        })
    };
    native.update(|window, cx| {
        tree.update(cx, |tree, cx| {
            let target = vec![key("row"), key("menu")];
            tree.execute_widget_command(wire::WidgetCommand::Focus { target }, window, cx)
                .unwrap();
        });
    });
    assert_eq!(
        focused(&mut native).as_deref(),
        Some("row/menu"),
        "the view focused it"
    );
    native.update(|window, cx| window.focus_next(cx));
    assert_eq!(focused(&mut native).as_deref(), Some("row/next"));
    native.update(|window, cx| window.focus_next(cx));
    assert_eq!(
        focused(&mut native).as_deref(),
        Some("row/menu"),
        "Tab comes back round to the container it focused"
    );
}

fn claiming_composite(id: &str, role: Role, item: Role) -> wire::Node {
    let rows = (0..3)
        .map(|n| {
            let row = format!("{id}-{n}");
            wire::Node::Container(view_wire::ContainerNode {
                id: Some(key(&row)),
                style: crate::render::test_style(div().w(px(60.)).h(px(20.)).style().clone()),
                interactivity: Some(Box::new(wire::Interactivity {
                    role: Some(item),
                    aria: wire::Aria {
                        author_id: Some(row.clone().into()),
                        label: Some(row.into()),
                        selected: Some(n == 1),
                        active_descendant: n == 1,
                        ..Default::default()
                    },
                    on_click: Some(20 + n),
                    ..Default::default()
                })),
                children: Vec::new(),
            })
        })
        .collect();
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(key(id)),
        style: crate::render::test_style(div().flex().w(px(200.)).h(px(20.)).style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            role: Some(role),
            focusable: true,
            tab_stop: Some(true),
            on_key_down: Some(9),
            aria: wire::Aria {
                author_id: Some(id.into()),
                label: Some(id.into()),
                ..Default::default()
            },
            ..Default::default()
        })),
        children: rows,
    })
}

#[gpui_kit::test]
fn a_held_pane_over_two_claiming_composites_lets_neither_claim(cx: &mut gpui_kit::TestAppContext) {
    struct Pane {
        view: Entity<ViewTree>,
        own: gpui_kit::FocusHandle,
    }
    impl Render for Pane {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .id("pane")
                .role(Role::Group)
                .aria_label("Held window")
                .track_focus(&self.own)
                .size_full()
                .child(self.view.clone())
        }
    }
    let root = wire::Node::Container(view_wire::ContainerNode {
        id: Some(key("screen")),
        style: crate::render::test_style(
            div()
                .flex()
                .flex_col()
                .w(px(280.))
                .h(px(80.))
                .style()
                .clone(),
        ),
        interactivity: Default::default(),
        children: vec![
            claiming_composite("tabs", Role::TabList, Role::Tab),
            claiming_composite("files", Role::ListBox, Role::ListBoxOption),
        ],
    });
    let root = sanitized(root);
    let claims = |node: &wire::Node| {
        let mut claims = 0;
        super::super::commands::walk_authored_paths(node, None, &mut Vec::new(), &mut |node, _| {
            if let wire::Node::Container(view_wire::ContainerNode {
                interactivity: Some(interactivity),
                ..
            }) = node
            {
                claims += usize::from(interactivity.aria.active_descendant);
            }
        });
        claims
    };
    let kept = claims(&root);
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| Pane {
        view: cx.new(|_| ViewTree::new(root)),
        own: cx.focus_handle(),
    });
    let pane = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(|window, cx| {
        let own = pane.read(cx).own.clone();
        own.focus(window, cx);
        crate::render::draw_frame(window, cx);
        crate::render::draw_frame(window, cx);
        assert!(own.is_focused(window), "the pane holds the keys");
    });
    let claimed = pane.read_with(&native, |pane, cx| pane.view.read(cx).claimed.clone());
    assert_eq!(
        claimed,
        Vec::<AuthoredPath>::new(),
        "no composite holds the keys"
    );
    assert_eq!(kept, 2, "the sanitizer keeps a claim per composite");
}

fn two_composites(around: Option<&str>) -> wire::Node {
    let composites = vec![
        claiming_composite("tabs", Role::TabList, Role::Tab),
        claiming_composite("files", Role::ListBox, Role::ListBoxOption),
    ];
    let interactivity = around.map(|name| {
        Box::new(wire::Interactivity {
            role: Some(Role::Group),
            focusable: true,
            tab_stop: Some(true),
            aria: wire::Aria {
                author_id: Some(name.into()),
                label: Some(name.into()),
                ..Default::default()
            },
            ..Default::default()
        })
    });
    sanitized(wire::Node::Container(view_wire::ContainerNode {
        id: Some(key("screen")),
        style: crate::render::test_style(
            div()
                .flex()
                .flex_col()
                .w(px(280.))
                .h(px(80.))
                .style()
                .clone(),
        ),
        interactivity,
        children: composites,
    }))
}

fn focus_on(
    tree: &Entity<ViewTree>,
    native: &mut impl gpui_kit::AppContext,
    target: Vec<wire::ElementIdWire>,
) {
    native
        .with_window(tree.entity_id(), |window, cx| {
            tree.update(cx, |tree, cx| {
                tree.execute_widget_command(wire::WidgetCommand::Focus { target }, window, cx)
                    .unwrap();
            });
            crate::render::draw_frame(window, cx);
        })
        .expect("the tree is drawn in a window");
}

fn claimed(tree: &Entity<ViewTree>, native: &impl gpui_kit::AppContext) -> Vec<AuthoredPath> {
    tree.read_with(native, |tree, _| tree.claimed.clone())
}

fn row(composite: &str, n: usize) -> AuthoredPath {
    vec![
        key("screen"),
        key(composite),
        key(&format!("{composite}-{n}")),
    ]
}

#[gpui_kit::test]
fn a_claim_counts_only_while_its_own_composite_holds_the_keys(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = open(cx, two_composites(None));
    assert_eq!(
        claimed(&tree, &native),
        Vec::<AuthoredPath>::new(),
        "with the keys nowhere, no row claims"
    );
    for composite in ["files", "tabs"] {
        focus_on(&tree, &mut native, vec![key("screen"), key(composite)]);
        assert_eq!(
            claimed(&tree, &native),
            vec![row(composite, 1)],
            "{composite} holds the keys: its row alone claims"
        );
    }
}

#[gpui_kit::test]
fn a_composite_named_by_a_view_focus_handle_gates_its_rows(cx: &mut gpui_kit::TestAppContext) {
    const FILES: u64 = 5;
    cx.update(gpui_kit::init);
    let mut root = two_composites(None);
    let wire::Node::Container(view_wire::ContainerNode { children, .. }) = &mut root else {
        unreachable!()
    };
    let Some(wire::Node::Container(view_wire::ContainerNode {
        interactivity: Some(files),
        ..
    })) = children.get_mut(1)
    else {
        unreachable!()
    };
    files.focusable = false;
    files.focus_handle = Some(FILES);
    let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(root));
    let tree = window.root(cx).unwrap();
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    assert_eq!(
        claimed(&tree, &native),
        Vec::<AuthoredPath>::new(),
        "with the keys nowhere, no row claims"
    );
    let files = tree.read_with(&native, |tree, _| tree.view_focus_targets[&FILES].clone());
    native.update(|window, cx| {
        window.focus(&files, cx);
        crate::render::draw_frame(window, cx);
    });
    assert_eq!(claimed(&tree, &native), vec![row("files", 1)]);
}

#[gpui_kit::test]
fn a_composite_focused_again_in_a_new_tree_claims_on_its_first_frame(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct Host(Entity<ViewTree>);
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| {
        Host(cx.new(|_| ViewTree::new(two_composites(None))))
    });
    let host = window.root(cx).unwrap();
    let tree = host.read_with(cx, |host, _| host.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    focus_on(&tree, &mut native, vec![key("screen"), key("files")]);
    let fresh = native.update(|window, cx| {
        let saved = tree.read_with(cx, |tree, cx| tree.presentation(window, cx));
        let fresh = cx.new(|_| ViewTree::new(two_composites(None)).with_presentation(saved));
        host.update(cx, |host, cx| {
            host.0 = fresh.clone();
            cx.notify();
        });
        crate::render::draw_frame(window, cx);
        fresh
    });
    assert_eq!(
        claimed(&fresh, &native),
        vec![row("files", 1)],
        "the new tree's first frame gives files the keys back and lowers its claim"
    );
}

#[gpui_kit::test]
fn a_focused_box_around_two_composites_lets_neither_claim(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native) = open(cx, two_composites(Some("Board")));
    focus_on(&tree, &mut native, vec![key("screen")]);
    assert_eq!(
        claimed(&tree, &native),
        Vec::<AuthoredPath>::new(),
        "the box holds the keys, not a composite inside it"
    );
    focus_on(&tree, &mut native, vec![key("screen"), key("files")]);
    assert_eq!(claimed(&tree, &native), vec![row("files", 1)]);
}

#[gpui_kit::test]
fn a_cached_view_lowers_its_claim_again_as_the_keys_move_between_composites(
    cx: &mut gpui_kit::TestAppContext,
) {
    struct Cached(Entity<ViewTree>);
    impl Render for Cached {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                gpui_kit::AnyView::from(self.0.clone())
                    .cached(gpui_kit::StyleRefinement::default().size_full()),
            )
        }
    }
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(300.), px(200.)), |_, cx| {
        Cached(cx.new(|_| ViewTree::new(two_composites(None))))
    });
    let tree = window
        .root(cx)
        .unwrap()
        .read_with(cx, |cached, _| cached.0.clone());
    let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::draw_frame);
    focus_on(&tree, &mut native, vec![key("screen"), key("files")]);
    native.run_until_parked();
    assert_eq!(claimed(&tree, &native), vec![row("files", 1)]);
    let tabs = tree.read_with(&native, |tree, _| {
        tree.focus_targets[&vec![key("screen"), key("tabs")]]
            .1
            .clone()
    });
    native.update(|window, cx| {
        window.focus(&tabs, cx);
        crate::render::draw_frame(window, cx);
    });
    native.run_until_parked();
    native.update(crate::render::draw_frame);
    assert_eq!(
        claimed(&tree, &native),
        vec![row("tabs", 1)],
        "the keys moved to tabs with no write from the view: the claim moved with them"
    );
}

mod phase_two {
    use super::*;

    fn phase_two(role: Role) -> wire::Interactivity {
        wire::Interactivity {
            role: Some(role),
            aria: wire::Aria {
                author_id: Some("child".into()),
                label: Some("Phase two".into()),
                live: Some(accesskit::Live::Polite),
                busy: true,
                required: true,
                read_only: true,
                invalid: Some(accesskit::Invalid::Spelling),
                has_popup: Some(accesskit::HasPopup::Menu),
                current: Some(accesskit::AriaCurrent::Page),
                custom_actions: vec![(3, "Pin".into())],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[gpui_kit::test]
    fn a_resize_handle_takes_focus_and_keys(cx: &mut gpui_kit::TestAppContext) {
        let divider = wire::Interactivity {
            role: Some(Role::Splitter),
            focusable: true,
            tab_stop: Some(true),
            on_key_down: Some(9),
            aria: wire::Aria {
                author_id: Some("child".into()),
                label: Some("Resize the list".into()),
                orientation: Some(accesskit::Orientation::Vertical),
                ..Default::default()
            },
            ..Default::default()
        };
        let root = child(&Site::ResizeHandle, divider);
        let (tree, mut native) = open(cx, root);
        let (events, _subscription) = emitted(&tree, &mut native);
        native.update(|window, cx| window.focus_next(cx));
        native.simulate_keystrokes("left");
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            assert_eq!(
                keys_at(tree.read(cx), window).as_deref(),
                Some("child"),
                "Tab reaches the divider"
            );
        });
        assert!(
            events
                .borrow()
                .iter()
                .any(|event| matches!(event, wire::Event::KeyDown { handler: 9, .. })),
            "{:?}",
            events.borrow()
        );
    }

    #[gpui_kit::test]
    fn a_dividers_arrows_move_its_pane_by_eight_or_thirty_two(cx: &mut gpui_kit::TestAppContext) {
        const ROUTE: u32 = 9;
        let panes = |width: f32| {
            let named = |role: Role, label: &str| wire::Interactivity {
                role: Some(role),
                aria: wire::Aria {
                    label: Some(label.into()),
                    ..Default::default()
                },
                ..Default::default()
            };
            let pane = wire::Node::Container(view_wire::ContainerNode {
                id: Some(key("list-pane")),
                style: crate::render::test_style(
                    div().w(px(width)).h_full().flex_shrink_0().style().clone(),
                ),
                interactivity: Some(Box::new(named(Role::Group, "List"))),
                children: Vec::new(),
            });
            let divider = wire::Node::ResizeHandle {
                id: key("list-resize"),
                style: crate::render::test_style(div().w(px(1.)).h_full().style().clone()),
                interactivity: Some(Box::new(wire::Interactivity {
                    focusable: true,
                    tab_stop: Some(true),
                    on_key_down: Some(ROUTE),
                    aria: wire::Aria {
                        orientation: Some(accesskit::Orientation::Vertical),
                        ..named(Role::Splitter, "Resize the list").aria
                    },
                    ..named(Role::Splitter, "Resize the list")
                })),
                on_press: None,
                on_release: None,
                on_drag: None,
                hold: None,
                cursor: None,
                content: Box::new(wire::Node::Container(view_wire::ContainerNode {
                    id: Some(key("list-rule")),
                    style: crate::render::test_style(div().w(px(1.)).h_full().style().clone()),
                    interactivity: Default::default(),
                    children: Vec::new(),
                })),
            };
            sanitized(wire::Node::Container(view_wire::ContainerNode {
                id: Some(key("panes")),
                style: crate::render::test_style(
                    div().flex().w(px(600.)).h(px(200.)).style().clone(),
                ),
                interactivity: Default::default(),
                children: vec![pane, divider],
            }))
        };
        cx.update(gpui_kit::init);
        let window = cx.open_window(size(px(640.), px(240.)), |_, _| ViewTree::new(panes(200.)));
        let tree = window.root(cx).unwrap();
        let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
        let (events, _subscription) = emitted(&tree, &mut native);
        let wide = |native: &mut gpui_kit::VisualTestContext| {
            native.update(|window, cx| {
                crate::render::draw_frame(window, cx);
                (
                    window
                        .find(crate::render::view_id("list-pane"))
                        .bounds()
                        .size
                        .width
                        .as_f32() as i64,
                    keys_at(tree.read(cx), window),
                )
            })
        };
        native.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            window.focus_next(cx);
        });
        let mut width = 200.;
        let divider = Some("panes/list-resize".to_owned());
        assert_eq!(wide(&mut native), (200, divider.clone()));
        for (keystroke, moved) in [("right", 208), ("shift-right", 240), ("left", 232)] {
            native.simulate_keystrokes(keystroke);
            for event in events.borrow_mut().drain(..) {
                let wire::Event::KeyDown {
                    handler: ROUTE,
                    event,
                    ..
                } = event
                else {
                    continue;
                };
                let event = event.into_gpui();
                let step = match event.keystroke.modifiers.shift {
                    true => 32.,
                    false => 8.,
                };
                width += match event.keystroke.key.as_str() {
                    "left" => -step,
                    "right" => step,
                    _ => 0.,
                };
                native.update(|_, cx| {
                    tree.update(cx, |tree, cx| tree.replace(panes(width), &[], cx))
                });
            }
            assert_eq!(
                wide(&mut native),
                (moved, divider.clone()),
                "after {keystroke}"
            );
        }
    }

    #[gpui_kit::test]
    fn a_view_focus_handle_on_a_divider_or_a_list_survives_a_frame(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        for site in [Site::ResizeHandle, Site::List] {
            let focused = wire::Interactivity {
                focus_handle: Some(PARENT_FOCUS),
                ..phase_two(Role::Button)
            };
            let root = child(&site, focused);
            let again = root.clone();
            let window = cx.open_window(size(px(300.), px(200.)), |_, _| ViewTree::new(root));
            let tree = window.root(cx).unwrap();
            let mut native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
            native.update(|window, cx| {
                crate::render::draw_frame(window, cx);
                let handle = tree.read(cx).view_focus_targets[&PARENT_FOCUS].clone();
                tree.update(cx, |tree, cx| tree.replace(again, &[], cx));
                crate::render::draw_frame(window, cx);
                assert!(
                    tree.read(cx).view_focus_targets[&PARENT_FOCUS] == handle,
                    "{site:?} made its handle anew"
                );
            });
        }
    }
}
