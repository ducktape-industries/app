//! What a letter costs as it comes to a long page: the row it is typed in, however many stand beside
//! it. What a menu costs as it opens or closes there: itself. What a page costs as it opens: going
//! through it once. And what is kept of a page from frame to frame is what the page holds.
use super::redraw::seated;
use super::*;
use crate::allocations::watching;

const TENS: usize = 30;
const HUNDREDS: usize = 300;
const THOUSANDS: usize = 6_000;

fn list(path: &[&str], rows: Vec<wire::Node>) -> wire::Node {
    let path: Vec<_> = path.iter().map(|key| named_id(key)).collect();
    wire::Node::List {
        id: path.last().expect("a list has a name").clone(),
        path,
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
        style: crate::render::test_style(div().w_full().h(px(200.)).style().clone()),
        interactivity: Default::default(),
        children: rows,
    }
}

/// The blocks of memory `tree` asks for as it takes `now`, which `moved` tells from what it shows.
fn blocks_asked(
    tree: &Entity<ViewTree>,
    now: Arc<wire::Held>,
    moved: &wire::Moved,
    native: &mut gpui_kit::VisualTestContext,
) -> usize {
    let next = Tree {
        held: now,
        styles: test_styles(),
        given: Default::default(),
        is_boxed: false,
    };
    let asked = native.update(|_, cx| {
        tree.update(cx, |tree, cx| {
            let ((), asked) = watching(|| tree.replace_moved(next, &[], moved, cx));
            asked.blocks
        })
    });
    native.run_until_parked();
    asked
}

fn page(children: Vec<wire::Node>) -> wire::Node {
    let look = div().size_full().flex().flex_col().style().clone();
    container_with_style("page", look, children)
}

/// A field whose arrows walk the list `walks`, as each block of a page has one for its menu.
fn field(walks: &str) -> wire::Node {
    let look = gpui_kit::StyleRefinement::default();
    let mut field = area("field", Some("Words"), "words", look);
    if let wire::Node::Field { options, .. } = &mut field {
        options.walks = Some(named_id(walks));
    }
    field
}

/// The name of the line at `at` is a block of memory of its own: whatever goes through a page by the
/// names of its lines, copies them or lets them go asks for one a line.
fn line(at: usize) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Path(format!("line-{at}").into_bytes())),
        style: crate::render::test_style(div().w_full().h(px(20.)).style().clone()),
        interactivity: None,
        children: vec![text("words", "words"), field("menu")],
    })
}

fn blocks_asked_by_a_letter(
    lines: usize,
    is_in_a_table: bool,
    cx: &mut gpui_kit::TestAppContext,
) -> usize {
    let lines = (0..lines).map(line).collect();
    let (body, path) = match is_in_a_table {
        true => {
            let lines = list(&["page", "tables", "lines"], lines);
            (list(&["page", "tables"], vec![lines]), vec![1, 0, 3, 0])
        }
        false => (list(&["page", "lines"], lines), vec![1, 3, 0]),
    };
    let first = page(vec![text("title", "page"), body]);
    let mut now = Arc::new(wire::Held::new(first.clone()));
    let (tree, mut native) = seated(first, cx);
    let mut asked = 0;
    let mut before = Vec::new();
    for words in ["words, w", "words, wo"] {
        let typed = wire::Patch::Props {
            path: path.clone(),
            node: text("words", words),
        };
        let held = wire::Held::clone(&now);
        let (held, moved, _) = held.apply(vec![typed], &test_styles()).unwrap();
        before.push(std::mem::replace(&mut now, Arc::new(held)));
        asked = blocks_asked(&tree, now.clone(), &moved, &mut native);
    }
    asked
}

#[gpui_kit::test]
fn a_letter_costs_its_line_however_many_stand_beside_it(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    for is_in_a_table in [false, true] {
        let [few, many] =
            [HUNDREDS, THOUSANDS].map(|lines| blocks_asked_by_a_letter(lines, is_in_a_table, cx));
        assert!(
            many < few + THOUSANDS - HUNDREDS,
            "{few} blocks beside hundreds of lines and {many} beside thousands, table: {is_in_a_table}"
        );
    }
}

fn with_a_menu(lines: usize, is_open: bool) -> wire::Node {
    let lines = (0..lines).map(|at| button(&format!("line-{at}"), "words"));
    let beside = match is_open {
        true => container("menu", [button("open", "Open"), button("remove", "Remove")]),
        false => button("rail", "Contents"),
    };
    page(vec![container("lines", lines), beside])
}

fn blocks_asked_by_a_menu(lines: usize, opens: bool, cx: &mut gpui_kit::TestAppContext) -> usize {
    let (was, now) = (with_a_menu(lines, !opens), with_a_menu(lines, opens));
    let (tree, mut native) = seated(was, cx);
    let line = |at: usize| {
        ["page", "lines", &format!("line-{at}")]
            .map(named_id)
            .to_vec()
    };
    let before = native.update(|_, cx| {
        tree.update(cx, |tree, cx| {
            for at in 0..lines {
                let kind = std::mem::discriminant(tree.tree.find(&line(at)).expect("a line"));
                (tree.focus_targets.entry(line(at))).or_insert_with(|| (kind, cx.focus_handle()));
            }
            tree.tree.clone()
        })
    });
    let now = Arc::new(wire::Held::new(now));
    let moved = wire::Moved::between(&before, &now);
    blocks_asked(&tree, now, &moved, &mut native)
}

#[gpui_kit::test]
fn a_menu_costs_itself_however_many_lines_take_the_keys(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    for opens in [true, false] {
        let [few, many] = [TENS, HUNDREDS].map(|lines| blocks_asked_by_a_menu(lines, opens, cx));
        assert!(
            many < few + HUNDREDS - TENS,
            "{few} blocks beside tens of lines and {many} beside hundreds, opens: {opens}"
        );
    }
}

/// A page of `lines` that stand deep in it: whatever goes through them copies the names above each,
/// a block of memory a name.
fn deep(lines: usize) -> wire::Node {
    let named = |name: String, children| {
        wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Path(name.into_bytes())),
            style: crate::render::plain_style(),
            interactivity: None,
            children,
        })
    };
    let lines = (0..lines).map(|at| named(format!("line-{at}"), Vec::new()));
    let body = named("lines".into(), lines.collect());
    let above = (0..16).fold(body, |held, at| named(format!("above-{at}"), vec![held]));
    page(vec![above])
}

/// What a page that opens may ask for, by what going through it once does: that once, and as much
/// again for what is kept of each line, with room to spare.
const TIMES: usize = 4;

#[gpui_kit::test]
fn a_page_is_gone_through_once_as_it_opens(cx: &mut gpui_kit::TestAppContext) {
    cx.update(gpui_kit::init);
    let (was, now) = (deep(0), Arc::new(wire::Held::new(deep(HUNDREDS))));
    let moved = wire::Moved::between(&wire::Held::new(was.clone()), &now);
    let ((), once) = watching(|| moved.each_in(&now, &mut |_, _| {}));
    let (tree, mut native) = seated(was, cx);
    let asked = blocks_asked(&tree, now, &moved, &mut native);
    assert!(
        asked < TIMES * once.blocks,
        "{asked} blocks for a page gone through once with {}",
        once.blocks
    );
}

/// A row with all that is kept by what each frame moved: a handle, a tooltip, a name that takes it
/// from one place to another, and a page of the web.
fn kept(key: &str, id: u32, children: Vec<wire::Node>) -> wire::Node {
    let motion = wire::Motion {
        moves: Some(wire::Moves {
            name: Some(format!("name-{id}")),
            ..Default::default()
        }),
        ..Default::default()
    };
    let web = wire::Node::Web {
        id: named_id("web"),
        url: "https://example.com".into(),
        style: crate::render::plain_style(),
        revision: 0,
        commands: Vec::new(),
        on_state: None,
        serves: Vec::new(),
        on_socket: None,
        retired_on_open: None,
    };
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::plain_style(),
        interactivity: Some(Box::new(wire::Interactivity {
            focus_handle: Some(id.into()),
            tooltip: Some(wire::Tooltip {
                request: id,
                hoverable: false,
            }),
            motion: Some(Box::new(motion)),
            ..Default::default()
        })),
        children: [vec![web], children].concat(),
    })
}

fn sheet() -> wire::Node {
    wire::Node::Sheet {
        id: named_id("sheet"),
        label: None,
        style: crate::render::plain_style(),
        docks_below: None,
        detents: vec![0.5],
        on_dismiss: Some(7),
        child: Box::new(kept("in-the-sheet", 9, Vec::new())),
    }
}

fn steps() -> Vec<(&'static str, wire::Node)> {
    let row = |key: &str, id: u32| kept(key, id, vec![text("words", key)]);
    let said = |key: &str, id: u32, words: &str| kept(key, id, vec![text("words", words)]);
    let cells = |keys: [(&str, u32); 2]| {
        let cells = keys.map(|(key, id)| row(key, id));
        list(&["page", "rows", "table", "cells"], cells.to_vec())
    };
    let unnamed = || {
        wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::plain_style(),
            interactivity: None,
            children: vec![text("aside", "aside")],
        })
    };
    let table = || kept("table", 4, vec![cells([("x", 5), ("y", 6)])]);
    let turned = || kept("table", 4, vec![cells([("y", 6), ("x", 5)])]);
    let under = || kept("table", 4, vec![unnamed(), cells([("y", 6), ("x", 5)])]);
    let rows = |rows| {
        let rows = list(&["page", "rows"], rows);
        page(vec![text("title", "page"), rows])
    };
    let with_a_sheet = |sheet: wire::Node| {
        let rows = list(&["page", "rows"], vec![row("c", 3), under()]);
        page(vec![text("title", "page"), rows, sheet])
    };
    vec![
        ("at first", rows(vec![row("a", 1), row("b", 2), table()])),
        (
            "a letter is typed",
            rows(vec![row("a", 1), said("b", 2, "b!"), table()]),
        ),
        (
            "a row comes in first",
            rows(vec![row("c", 3), row("a", 1), said("b", 2, "b!"), table()]),
        ),
        (
            "two rows change places",
            rows(vec![row("c", 3), said("b", 2, "b!"), row("a", 1), table()]),
        ),
        (
            "a row takes what another was known by",
            rows(vec![row("c", 3), said("b", 1, "b!"), table()]),
        ),
        (
            "two are known by the same",
            rows(vec![row("c", 3), said("b", 3, "b!"), table()]),
        ),
        (
            "and one again",
            rows(vec![row("c", 3), said("b", 2, "b!"), table()]),
        ),
        (
            "cells of the table change places",
            rows(vec![row("c", 3), said("b", 2, "b!"), turned()]),
        ),
        (
            "a box without a name comes before them",
            rows(vec![row("c", 3), said("b", 2, "b!"), under()]),
        ),
        ("a row leaves", rows(vec![row("c", 3), under()])),
        ("a sheet lies over them", with_a_sheet(sheet())),
        ("it goes", rows(vec![row("c", 3), under()])),
        ("the rows leave", rows(Vec::new())),
        (
            "a field walks a list that is not there",
            page(vec![field("menu")]),
        ),
        (
            "the list comes",
            page(vec![field("menu"), container("menu", [])]),
        ),
        (
            "another field walks it too",
            page(vec![
                field("menu"),
                container("menu", []),
                container("aside", [field("menu")]),
            ]),
        ),
        (
            "the first walks another list",
            page(vec![
                field("people"),
                container("menu", []),
                container("aside", [field("menu")]),
            ]),
        ),
        ("the fields leave", page(vec![container("menu", [])])),
        (
            "and are back",
            rows(vec![row("a", 1), row("b", 2), table()]),
        ),
    ]
}

#[gpui_kit::test]
fn what_is_kept_of_a_page_is_what_the_page_holds(cx: &mut gpui_kit::TestAppContext) {
    let tree = cx.update(|cx| cx.new(|_| ViewTree::new(page(Vec::new()))));
    for (step, next) in steps() {
        let anew = ViewTree::new(next.clone());
        cx.update(|cx| {
            tree.update(cx, |tree, cx| {
                tree.replace(next.clone(), &[], cx);
                assert_eq!(tree.index, anew.index, "{step}");
                assert_eq!(tree.placed, anew.placed, "{step}");
                assert!(tree.motions.has_the_names_of(&next), "{step}");
            })
        });
    }
}
