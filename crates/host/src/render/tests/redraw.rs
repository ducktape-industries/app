//! What of a pane one change draws again: the owner it stands in and those around that one, never
//! their siblings; and that what the window shows of the rest is what drawing it anew would show.
use super::*;
use gpui_kit::{Bounds, Hsla, ScaledPixels, VisualTestContext};
use std::collections::BTreeMap;

pub(super) const RED: u32 = 0xff0000;
pub(super) const GREEN: u32 = 0x00ff00;
pub(super) const BLUE: u32 = 0x0000ff;

fn column(style: Div) -> gpui_kit::StyleRefinement {
    let mut column = style.flex().flex_col();
    column.style().clone()
}

pub(super) fn row(key: &str, colour: u32, lines: usize) -> wire::Node {
    let part = |name: &str| format!("{key}-{name}");
    let bar = div().w_full().h(px(6.)).bg(rgb(colour)).style().clone();
    container_with_style(
        key,
        column(div().w_full().flex_none().p(px(2.))),
        [
            container_with_style(&part("bar"), bar, []),
            text(&part("text"), vec!["said"; lines].join("\n")),
        ],
    )
}

pub(super) fn pane(rows: Vec<wire::Node>, over: Vec<wire::Node>) -> wire::Node {
    let mut scroller = div().w_full().flex_1().min_h_0();
    scroller.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let mut children = vec![
        row("head", GREEN, 1),
        container_with_style("rows", column(scroller), rows),
        row("foot", GREEN, 1),
    ];
    children.extend(over);
    container_with_style("page", column(div().size_full()), children)
}

fn rows(colours: &[(&str, u32)]) -> Vec<wire::Node> {
    (colours.iter())
        .map(|(key, colour)| row(key, *colour, 1))
        .collect()
}

fn plain() -> Vec<wire::Node> {
    rows(&[("ada", RED), ("grace", RED), ("mary", RED), ("jean", RED)])
}

/// A tree seated as the shell seats one: cached, with the window's selection and pointer over it.
struct Shell(Entity<ViewTree>);

impl Render for Shell {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let tree = self.0.clone();
        div()
            .size_full()
            .child(gpui_kit::base::TextSelectionLayer)
            .child(crate::render::pointer::Layer)
            .child(tree.cached(gpui_kit::StyleRefinement::default().size_full()))
    }
}

pub(super) fn seated(
    root: wire::Node,
    cx: &mut gpui_kit::TestAppContext,
) -> (Entity<ViewTree>, VisualTestContext) {
    let window = cx.open_window(size(px(300.), px(400.)), |_, cx| {
        Shell(cx.new(|_| ViewTree::new(root)))
    });
    let tree = window.read_with(cx, |seat, _| seat.0.clone()).unwrap();
    let mut native = VisualTestContext::from_window(window.into(), cx);
    native.update(crate::render::refresh_and_draw);
    native.run_until_parked();
    (tree, native)
}

pub(super) fn arrives_with_no_input(
    tree: &Entity<ViewTree>,
    next: &wire::Node,
    native: &mut VisualTestContext,
) {
    let next = next.clone();
    native.update(|_, cx| {
        tree.update(cx, |tree, cx| tree.replace(next, &[], cx));
    });
    native.run_until_parked();
}

pub(super) fn renders(
    tree: &Entity<ViewTree>,
    native: &VisualTestContext,
) -> BTreeMap<String, u64> {
    tree.read_with(native, |tree, cx| {
        (tree.boundary_renders(cx).into_iter())
            .map(|(path, renders)| (crate::render::inspect::address(&path), renders))
            .collect()
    })
}

pub(super) fn owners_drawn_since(
    before: &BTreeMap<String, u64>,
    tree: &Entity<ViewTree>,
    native: &VisualTestContext,
) -> Vec<String> {
    (renders(tree, native).into_iter())
        .filter(|(path, renders)| before.get(path) != Some(renders))
        .map(|(path, _)| path.rsplit('/').next().unwrap_or_default().to_owned())
        .collect()
}

/// Each box painted, and how much of it is seen.
pub(super) type Shown = Vec<(Bounds<ScaledPixels>, Bounds<ScaledPixels>, Option<Hsla>)>;

pub(super) fn shown(native: &mut VisualTestContext) -> Shown {
    native.update(|window, _| {
        (window.painted_quads().into_iter())
            .map(|quad| {
                (
                    quad.bounds,
                    quad.bounds.intersect(&quad.content_mask.bounds),
                    quad.background.as_solid(),
                )
            })
            .collect()
    })
}

pub(super) fn painted(colour: u32, native: &mut VisualTestContext) -> usize {
    let colour = Some(rgb(colour).into());
    let shown = shown(native).into_iter();
    shown.filter(|(.., ground)| *ground == colour).count()
}

#[gpui_kit::test]
fn a_change_in_one_row_draws_that_row_and_none_beside_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (tree, mut native) = seated(pane(plain(), Vec::new()), cx);
    let before = renders(&tree, &native);
    let mut next = plain();
    next[1] = row("grace", BLUE, 1);
    arrives_with_no_input(&tree, &pane(next, Vec::new()), &mut native);
    assert_eq!(
        owners_drawn_since(&before, &tree, &native),
        ["grace-bar"],
        "the bar that changed"
    );
    assert_eq!(painted(BLUE, &mut native), 1);
    assert_eq!(painted(RED, &mut native), 3, "the rows beside it stay");
}

#[gpui_kit::test]
fn a_change_in_one_row_of_a_list_draws_that_row_and_none_beside_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let listed = |rows: Vec<wire::Node>| {
        let list = wire::Node::List {
            id: named_id("messages"),
            path: vec![named_id("page"), named_id("messages")],
            item_count: rows.len(),
            alignment: wire::ListAlignment::Top,
            overdraw: 0.,
            sizing: wire::ListSizingBehavior::Auto,
            following_tail: false,
            revision: 0,
            commands: Vec::new(),
            request_handler: 41,
            scroll_handler: None,
            range_start: 0,
            style: crate::render::test_style(div().w_full().flex_1().style().clone()),
            interactivity: Default::default(),
            children: rows,
        };
        container_with_style(
            "page",
            column(div().size_full()),
            [row("head", GREEN, 1), list],
        )
    };
    let (tree, mut native) = seated(listed(plain()), cx);
    let before = renders(&tree, &native);
    let mut next = plain();
    next[2] = row("mary", BLUE, 1);
    arrives_with_no_input(&tree, &listed(next), &mut native);
    assert_eq!(owners_drawn_since(&before, &tree, &native), ["mary-bar"]);
    assert_eq!(painted(BLUE, &mut native), 1);
    assert_eq!(painted(RED, &mut native), 3);
}

#[gpui_kit::test]
fn a_motion_in_one_row_draws_that_row_and_none_beside_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let moving = |colour: u32| {
        let mut rows = plain();
        let mut turning = row("grace", colour, 1);
        let wire::Node::Container(turning_row) = &mut turning else {
            unreachable!("a row is a container")
        };
        if let wire::Node::Container(bar) = &mut turning_row.children[0] {
            bar.interactivity = Some(Box::new(wire::Interactivity {
                motion: Some(Box::new(wire::Motion {
                    change: Some(wire::Timing {
                        duration_ms: 200,
                        delay_ms: 0,
                        curve: Default::default(),
                    }),
                    ..Default::default()
                })),
                ..Default::default()
            }));
        }
        rows[1] = turning;
        pane(rows, Vec::new())
    };
    let (tree, mut native) = seated(moving(RED), cx);
    native.update(|_, cx| cx.set_reduce_motion(false));
    arrives_with_no_input(&tree, &moving(BLUE), &mut native);
    let mut played = 0;
    for _ in 0..8 {
        native
            .executor()
            .advance_clock(std::time::Duration::from_millis(50));
        let before = renders(&tree, &native);
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.run_until_parked();
        let drawn = owners_drawn_since(&before, &tree, &native);
        if !drawn.is_empty() {
            assert_eq!(drawn, ["grace-bar"], "frame {played}");
            played += 1;
        }
    }
    assert!(played > 1, "it played over {played} frames");
    assert_eq!(painted(BLUE, &mut native), 1, "it landed");
}

/// A message with the card of what it links, in a list that scrolls. The card is as tall before its
/// words are read as after, and until then a mark that pulses stands for them.
fn linking(is_read: bool) -> wire::Node {
    let pulses = wire::Interactivity {
        motion: Some(Box::new(wire::Motion {
            repeat: Some(wire::Repeat {
                pose: wire::Pose {
                    style: Some(crate::render::test_style(
                        div().opacity(0.2).style().clone(),
                    )),
                    ..Default::default()
                },
                timing: wire::Timing {
                    duration_ms: 300,
                    ..Default::default()
                },
                ..Default::default()
            }),
            ..Default::default()
        })),
        ..Default::default()
    };
    let to_come = div().size(px(16.)).bg(rgb(GREEN)).style().clone();
    let mut to_come = container_with_style("to-come", to_come, []);
    if let wire::Node::Container(to_come) = &mut to_come {
        to_come.interactivity = Some(Box::new(pulses));
    }
    let words = match is_read {
        false => vec![to_come],
        true => vec![text("title", "A title"), text("caption", "Who said what")],
    };
    let opens = div().flex_1().min_h(px(80.)).justify_center().bg(rgb(BLUE));
    let mark = div().flex_none().size(px(16.)).bg(rgb(GREEN));
    let mark = container_with_style("mark", { mark }.style().clone(), []);
    let mut head = div().flex().items_center().px(px(12.)).py(px(6.));
    let head = wire::Node::Container(view_wire::ContainerNode {
        id: None,
        style: crate::render::test_style(head.style().clone()),
        interactivity: Default::default(),
        children: vec![container_with_style("open", column(opens), words), mark],
    });
    let card = div().w_full().flex_none().border_1().border_color(rgb(RED));
    let message = container_with_style(
        "message",
        column(div().w_full().flex_none().p(px(16.))),
        [
            text("body", "said"),
            container_with_style("card", column(card), [head]),
        ],
    );
    let mut rows = vec![row("above", RED, 9), message];
    rows.extend((0..8).map(|at| row(&format!("below-{at}"), RED, 2)));
    pane(rows, Vec::new())
}

/// What pulsed in the card was painted by how much of it was in sight, and so is the card for all it
/// tells the message around it. Where the whole window is drawn as the list scrolls, the card is taken
/// around its words then.
#[gpui_kit::test]
fn the_words_of_a_card_that_were_read_late_go_where_the_list_scrolls_the_card(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    for steps in [[150., -40.], [40., 110.], [170., -170.]] {
        let (tree, mut native) = seated(linking(false), cx);
        native.update(|_, cx| cx.set_reduce_motion(false));
        native.update(crate::render::refresh_and_draw);
        let before = renders(&tree, &native);
        arrives_with_no_input(&tree, &linking(true), &mut native);
        assert_eq!(owners_drawn_since(&before, &tree, &native), ["open"]);

        let before = renders(&tree, &native);
        for down in steps {
            native.update(|window, cx| {
                let scroll = gpui_kit::ScrollEvent {
                    position: gpui_kit::point(px(150.), px(200.)),
                    delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-down))),
                    ..Default::default()
                };
                window.dispatch_event(gpui_kit::PlatformInput::Scroll(scroll), cx);
                let shell = window.root::<Shell>().flatten().expect("the shell");
                shell.update(cx, |_, cx| cx.notify());
            });
            native.run_until_parked();
        }
        let mut drawn = owners_drawn_since(&before, &tree, &native);
        let scrolled = shown(&mut native);
        native.update(crate::render::refresh_and_draw);
        native.run_until_parked();
        assert_eq!(scrolled, shown(&mut native), "{steps:?}");
        drawn.retain(|owner| ["card", "open"].contains(&owner.as_str()));
        assert_eq!(drawn, [""; 0], "{steps:?}");
    }
}

/// The body is told at every step of a drag of the pane's edge, after the pane was drawn at that
/// width, and a sheet docks by it.
#[gpui_kit::test]
fn another_body_draws_what_holds_a_sheet_and_nothing_where_none_is_open(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    for has_a_sheet in [false, true] {
        let opener = has_a_sheet.then(|| sheet(BLUE));
        let page = pane([opener.into_iter().collect(), plain()].concat(), Vec::new());
        let (tree, mut native) = seated(page, cx);
        let drawn = |native: &VisualTestContext| {
            let whole = tree.read_with(native, |tree, _| tree.renders);
            whole + renders(&tree, native).into_values().sum::<u64>()
        };
        for (width, is_another) in [(300., true), (280., true), (280., false)] {
            let before = drawn(&native);
            tree.update(&mut native, |tree, cx| {
                tree.set_body(Some((width, 400.)), cx)
            });
            native.run_until_parked();
            let draws = drawn(&native) != before;
            assert_eq!(draws, has_a_sheet & is_another, "{has_a_sheet}, {width}");
        }
    }
}

#[gpui_kit::test]
fn a_card_that_opens_or_closes_over_a_pane_leaves_what_is_beside_it_as_it_was_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let card = || wire::Node::Deferred {
        priority: 1,
        content: Box::new(row("card", BLUE, 1)),
    };
    let in_a_row = |is_open: bool| {
        let held = [row("held", RED, 1)].into_iter();
        let held = held.chain(is_open.then(card));
        let holder = container_with_style("holder", column(div().w_full()), held);
        pane([vec![holder], plain()].concat(), Vec::new())
    };
    let in_the_page = |is_open: bool| pane(plain(), is_open.then(card).into_iter().collect());
    let is_beside = |owner: &String| {
        let rows = ["head", "held", "ada", "grace", "mary", "jean", "foot"];
        rows.iter().any(|row| owner.starts_with(row))
    };
    let places: [&dyn Fn(bool) -> wire::Node; 2] = [&in_a_row, &in_the_page];
    for (place, with_a_card) in places.into_iter().enumerate() {
        for is_over_window in [false, true] {
            let (tree, mut native) = seated(with_a_card(false), cx);
            tree.update(&mut native, |tree, cx| {
                tree.set_over_window(is_over_window, cx)
            });
            native.run_until_parked();
            for is_open in [true, false, true] {
                let before = renders(&tree, &native);
                arrives_with_no_input(&tree, &with_a_card(is_open), &mut native);
                assert_eq!(painted(BLUE, &mut native), is_open as usize);
                let mut drawn = owners_drawn_since(&before, &tree, &native);
                drawn.retain(is_beside);
                let case = (place, is_over_window, is_open);
                assert!(drawn.is_empty(), "{drawn:?} where {case:?}");
            }
        }
    }
}

fn tinted(key: &str, row_at: &str) -> wire::Node {
    let mut node = row(key, RED, 1);
    let tints = key == row_at;
    if let Some(wire::Node::Container(row)) = tints.then_some(&mut node) {
        row.interactivity = Some(Box::new(wire::Interactivity {
            hover: Some(crate::render::test_style(
                div().bg(rgb(BLUE)).style().clone(),
            )),
            ..Default::default()
        }));
    }
    node
}

#[gpui_kit::test]
fn the_pointer_over_one_row_draws_that_row_and_none_beside_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let names = ["ada", "grace", "mary"];
    let page = pane(names.map(|key| tinted(key, key)).into(), Vec::new());
    let (tree, mut native) = seated(page, cx);
    let head = native.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads().into_iter();
        let mut tops = quads
            .filter(|quad| quad.background.as_solid() == Some(rgb(RED).into()))
            .map(|quad| quad.bounds.origin.y.0 / scale);
        [tops.next().unwrap(), tops.next().unwrap()]
    });
    let before = renders(&tree, &native);
    native.simulate_mouse_move(point(px(50.), px(head[0] + 1.)), None, Default::default());
    native.run_until_parked();
    assert_eq!(painted(BLUE, &mut native), 1, "the row lights up");
    let first = owners_drawn_since(&before, &tree, &native);
    assert!(
        first
            .iter()
            .all(|key| key == "rows" || key.starts_with("ada")),
        "{first:?}"
    );
    let before = renders(&tree, &native);
    native.simulate_mouse_move(point(px(50.), px(head[1] + 1.)), None, Default::default());
    native.run_until_parked();
    assert_eq!(painted(BLUE, &mut native), 1, "and hands over to the next");
    let second = owners_drawn_since(&before, &tree, &native);
    assert!(second.iter().any(|key| key.starts_with("grace")));
    assert!(
        !second.iter().any(|key| key.starts_with("mary")),
        "{second:?}"
    );
}

fn over(key: &str, node: wire::Node) -> wire::Node {
    let place = div()
        .absolute()
        .top(px(40.))
        .left(px(40.))
        .w(px(120.))
        .style()
        .clone();
    container_with_style(key, place, [node])
}

fn menu(colour: u32) -> wire::Node {
    let layer = wire::Node::Deferred {
        priority: 1,
        content: Box::new(over("menu", row("copy", colour, 1))),
    };
    container("opener", [layer])
}

pub(super) fn sheet(colour: u32) -> wire::Node {
    let sheet = wire::Node::Sheet {
        id: named_id("actions"),
        label: None,
        style: crate::render::plain_style(),
        docks_below: None,
        detents: vec![0.5],
        on_dismiss: Some(7),
        child: Box::new(row("rename", colour, 1)),
    };
    container("holder", [sheet])
}

fn faded(key: &str, children: Vec<wire::Node>) -> wire::Node {
    let dim = column(div().w_full().flex_none().opacity(0.5));
    container_with_style(key, dim, children)
}

fn steps() -> Vec<(&'static str, wire::Node)> {
    let none = Vec::new;
    let changed = |at: usize, node: wire::Node| {
        let mut rows = plain();
        rows[at] = node;
        rows
    };
    let grown = || changed(0, row("ada", RED, 3));
    let entered = || {
        let mut rows = grown();
        rows.insert(0, row("hedy", BLUE, 2));
        rows
    };
    let turned = || {
        let mut rows = entered();
        rows.swap(1, 3);
        rows
    };
    let group = |colour: u32| {
        let mut rows = turned();
        let inside = vec![row("ada", RED, 3), row("jean", colour, 1)];
        rows.truncate(3);
        rows.push(faded("aside", inside));
        rows
    };
    vec![
        (
            "a bar changes colour",
            pane(changed(2, row("mary", BLUE, 1)), none()),
        ),
        (
            "another does, and the first goes back",
            pane(changed(3, row("jean", BLUE, 1)), none()),
        ),
        (
            "a row grows and pushes those under it",
            pane(grown(), none()),
        ),
        ("a row comes in first", pane(entered(), none())),
        ("two rows change places", pane(turned(), none())),
        ("rows go under a dim box", pane(group(RED), none())),
        ("one of them changes there", pane(group(BLUE), none())),
        ("a menu opens over them", pane(group(BLUE), vec![menu(RED)])),
        (
            "a row changes under it",
            pane(group(GREEN), vec![menu(RED)]),
        ),
        (
            "the menu changes over them",
            pane(group(GREEN), vec![menu(BLUE)]),
        ),
        (
            "a sheet takes its place",
            pane(group(GREEN), vec![sheet(RED)]),
        ),
        (
            "a row changes behind it",
            pane(group(RED), vec![sheet(RED)]),
        ),
        (
            "the sheet changes over them",
            pane(group(RED), vec![sheet(BLUE)]),
        ),
        ("it closes", pane(group(RED), none())),
        ("the rows leave", pane(none(), none())),
        ("and are back", pane(plain(), none())),
    ]
}

#[gpui_kit::test]
fn what_a_pane_keeps_is_what_drawing_it_anew_would_show(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let first = pane(plain(), Vec::new());
    let (kept, mut keeps) = seated(first.clone(), cx);
    let (anew, mut draws) = seated(first, cx);
    let check = |step: &str, keeps: &mut VisualTestContext, draws: &mut VisualTestContext| {
        draws.update(crate::render::refresh_and_draw);
        draws.run_until_parked();
        let (kept, anew) = (shown(keeps), shown(draws));
        assert!(!anew.is_empty(), "{step}: nothing is drawn");
        assert_eq!(kept, anew, "{step}");
    };
    check("at first", &mut keeps, &mut draws);
    for (step, next) in steps() {
        arrives_with_no_input(&kept, &next, &mut keeps);
        arrives_with_no_input(&anew, &next, &mut draws);
        check(step, &mut keeps, &mut draws);
    }
    for native in [&mut keeps, &mut draws] {
        native.simulate_resize(size(px(260.), px(320.)));
        native.run_until_parked();
    }
    check("the window narrows", &mut keeps, &mut draws);
    let sizes = [Some(21), None];
    for points in sizes {
        keeps.update(|_, cx| {
            cx.set_global(crate::session::TextSize::of_points(points));
            #[expect(clippy::disallowed_methods, reason = "what a new text size does")]
            cx.refresh_windows();
        });
        keeps.run_until_parked();
        check("the text size changes", &mut keeps, &mut draws);
    }
}

fn depths_roles_and_names_told(native: &mut VisualTestContext) -> Vec<(usize, String, String)> {
    let json = native
        .update(|window, _| window.debug_a11y_tree_json())
        .expect("an accessibility tree");
    let tree: serde_json::Value = serde_json::from_str(&json).unwrap();
    let nodes = tree["nodes"].as_object().unwrap();
    let mut spoken = Vec::new();
    let mut left = vec![(0, tree["root"].as_str().expect("a root"))];
    while let Some((depth, key)) = left.pop() {
        let node = &nodes[key];
        let said = |field: &str| node["aria"][field].as_str().unwrap_or_default().to_owned();
        spoken.push((depth, said("role"), said("label")));
        let children = node["children"].as_array().into_iter().flatten().rev();
        left.extend(children.filter_map(|child| Some((depth + 1, child.as_str()?))));
    }
    spoken
}

#[gpui_kit::test]
fn a_reader_is_told_of_the_rows_that_were_kept(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let named = |names: &[&str]| {
        let rows = names.iter().map(|name| {
            let mut row = row(name, RED, 1);
            if let wire::Node::Container(row) = &mut row {
                let interactivity = row.interactivity.get_or_insert_default();
                interactivity.role = Some(gpui_kit::Role::ListItem);
                interactivity.aria.label = Some((*name).into());
            }
            row
        });
        pane(rows.collect(), Vec::new())
    };
    let first = named(&["ada", "grace", "mary"]);
    let (kept, mut keeps) = seated(first.clone(), cx);
    let (anew, mut draws) = seated(first, cx);
    for native in [&mut keeps, &mut draws] {
        native.update(|window, _| window.simulate_a11y());
        native.run_until_parked();
    }
    for names in [
        vec!["ada", "jean", "mary"],
        vec!["hedy", "ada", "jean", "mary"],
        vec!["hedy", "jean", "mary"],
    ] {
        let next = named(&names);
        arrives_with_no_input(&kept, &next, &mut keeps);
        arrives_with_no_input(&anew, &next, &mut draws);
        draws.update(crate::render::refresh_and_draw);
        let told = depths_roles_and_names_told(&mut keeps);
        let listed = told.iter().filter(|(_, role, _)| role == "ListItem");
        let listed: Vec<&str> = listed.map(|(_, _, label)| label.as_str()).collect();
        assert_eq!(listed, names);
        assert_eq!(told, depths_roles_and_names_told(&mut draws));
    }
}

#[gpui_kit::test]
fn a_new_look_reaches_every_owner(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (tree, mut native) = seated(pane(plain(), Vec::new()), cx);
    let before = renders(&tree, &native);
    assert!(before.len() > 4, "{before:?}");
    #[expect(clippy::disallowed_methods, reason = "what a new look does")]
    native.update(|_, cx| cx.refresh_windows());
    native.run_until_parked();
    assert_eq!(
        owners_drawn_since(&before, &tree, &native).len(),
        before.len(),
        "a theme and a text size are set for every window at once"
    );
}

#[gpui_kit::test]
fn a_drag_from_a_line_that_came_in_first_copies_it_first(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let said = |words: &[&str]| {
        let said = words.iter().map(|word| {
            let line = super::selection::paragraph(&format!("{word}-line"), word);
            container_with_style(word, div().w_full().flex_none().style().clone(), [line])
        });
        container_with_style("room", column(div().size_full()), said)
    };
    let (tree, mut native) = seated(said(&["beta", "gamma"]), cx);
    let next = said(&["alpha", "beta", "gamma"]);
    arrives_with_no_input(&tree, &next, &mut native);
    let (from, to) = (point(px(1.), px(10.)), point(px(290.), px(50.)));
    native.simulate_mouse_move(from, None, Default::default());
    native.simulate_mouse_down(from, MouseButton::Left, Default::default());
    native.simulate_mouse_move(to, Some(MouseButton::Left), Default::default());
    native.run_until_parked();
    native.simulate_mouse_up(to, MouseButton::Left, Default::default());
    native.run_until_parked();
    let copied = native.update(crate::render::pointer::selected_text);
    assert_eq!(
        copied.split_whitespace().collect::<Vec<_>>(),
        ["alpha", "beta", "gamma"]
    );
}

#[gpui_kit::test]
fn the_inner_of_two_tooltips_answers_after_only_the_outer_box_was_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.update(gpui_kit::init);
    let tipped = |request: u32| {
        Some(Box::new(wire::Interactivity {
            tooltip: Some(wire::Tooltip {
                request,
                hoverable: false,
            }),
            ..Default::default()
        }))
    };
    let page = |colour: u32| {
        let mut inner = row("inner", RED, 1);
        if let wire::Node::Container(inner) = &mut inner {
            inner.interactivity = tipped(52);
        }
        let ground = div().w_full().bg(rgb(colour)).style().clone();
        let mut outer = container_with_style("outer", ground, [inner]);
        if let wire::Node::Container(outer) = &mut outer {
            outer.interactivity = tipped(51);
        }
        container_with_style("page", div().size_full().style().clone(), [outer])
    };
    let (tree, mut native) = seated(page(GREEN), cx);
    let before = renders(&tree, &native);
    arrives_with_no_input(&tree, &page(BLUE), &mut native);
    assert_eq!(owners_drawn_since(&before, &tree, &native), ["outer"]);
    let (events, _heard) = emitted(&tree, &mut native);
    native.simulate_mouse_move(point(px(20.), px(10.)), None, Default::default());
    native.run_until_parked();
    let asked: Vec<u32> = (events.borrow().iter())
        .filter_map(|event| match event {
            wire::Event::TooltipRequest { request, .. } => Some(*request),
            _ => None,
        })
        .collect();
    assert_eq!(asked, [52]);
}
