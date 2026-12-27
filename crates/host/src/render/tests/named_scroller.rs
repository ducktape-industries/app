//! A box under the rows it names as its scroller: a wheel over it moves them, and what makes it
//! taller moves them in the drawing that draws it so. And a box around the rows that says it leads
//! them.
use super::alone::{display_frames, painted, seated};
use super::embedded::wheel;
use super::field_height::areas;
use super::*;
use gpui_kit::{EntityInputHandler as _, VisualTestContext};

const ROWS: usize = 20;
const ROW: f32 = 20.;
const SEEN: f32 = 100.;
const PAST: f32 = ROWS as f32 * ROW - SEEN;
const LAST: u32 = 0x112233;
const READ: u32 = 0x445566;

fn rows() -> Vec<wire::Node> {
    let row = |at: usize| {
        let row = div().w_full().flex_none().h(px(ROW));
        let mut row = match ROWS - at {
            1 => row.bg(rgb(LAST)),
            12 => row.bg(rgb(READ)),
            _ => row,
        };
        container_with_style(&format!("row-{at}"), row.style().clone(), [])
    };
    (0..ROWS).map(row).collect()
}

fn list(alignment: wire::ListAlignment, path: &[&str], mut look: Div) -> wire::Node {
    let mut list = super::variable_list::variable_list_node(ROWS, alignment, 0, rows());
    if let wire::Node::List {
        id,
        path: at,
        style,
        ..
    } = &mut list
    {
        *id = named_id("rows");
        *at = path.iter().map(|name| named_id(name)).collect();
        *style = crate::render::test_style(look.style().clone());
    }
    list
}

fn even_list(path: &[&str], mut look: Div) -> wire::Node {
    look.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    wire::Node::UniformList {
        id: named_id("rows"),
        path: path.iter().map(|name| named_id(name)).collect(),
        route: 1,
        style: crate::render::test_style(look.style().clone()),
        interactivity: Default::default(),
        count: ROWS,
        measure_index: 0,
        sizing: wire::list::UniformListSizing::Auto,
        horizontal_sizing: wire::list::UniformListHorizontalSizing::FitList,
        y_flipped: false,
        scroll_request: None,
        revision: 0,
        indices: (0..ROWS as u32).collect(),
        children: rows(),
    }
}

fn scrolling_box(mut look: Div) -> wire::Node {
    look.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    container_with_style("rows", look.flex().flex_col().style().clone(), rows())
}

fn moves(named: &str, mut foot: wire::Node) -> wire::Node {
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut foot {
        interactivity.get_or_insert_default().scrolls = Some(named_id(named));
    }
    foot
}

fn leads(named: &str, mut around: wire::Node) -> wire::Node {
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut around {
        interactivity.get_or_insert_default().leads = Some(named_id(named));
    }
    around
}

fn block(key: &str, height: f32) -> wire::Node {
    let block = div().w_full().flex_none().h(px(height)).style().clone();
    container_with_style(key, block, [])
}

fn in_a_page(rows: wire::Node, foot: wire::Node) -> wire::Node {
    let mut page = div().size_full().flex().flex_col();
    page.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let below = block("below", 400.);
    container_with_style("page", page.style().clone(), [rows, foot, below])
}

fn stands(tree: &Entity<ViewTree>, native: &VisualTestContext) -> [f32; 2] {
    tree.read_with(native, |tree, _| {
        ["rows", "page"].map(|name| {
            let named = tree.scroller_named(&named_id(name), &[]);
            let (_, scroller) = named.expect("the scroller is drawn");
            -f32::from(scroller.offset().y)
        })
    })
}

#[gpui_kit::test]
fn a_wheel_over_a_box_moves_the_scroller_it_names_and_at_its_end_the_one_around_the_box(
    cx: &mut gpui_kit::TestAppContext,
) {
    let look = || div().w_full().flex_none().h(px(SEEN));
    let path = ["page", "rows"];
    let kinds = [
        list(wire::ListAlignment::Top, &path, look()),
        even_list(&path, look()),
        scrolling_box(look()),
    ];
    let over_the_foot = point(px(150.), px(SEEN + 40.));
    for (kind, rows) in kinds.into_iter().enumerate() {
        let foot = moves("rows", block("foot", 60.));
        let (tree, mut native) = seated(in_a_page(rows, foot), cx);
        let mut turned = |up: f32| {
            wheel(&mut native, over_the_foot, up);
            stands(&tree, &native)
        };
        assert_eq!(turned(-30.), [30., 0.], "kind {kind}: the rows it names");
        assert_eq!(turned(-1000.), [PAST, 0.], "kind {kind}: to their end");
        assert_eq!(turned(-30.), [PAST, 30.], "kind {kind}: then the page");
    }
}

#[gpui_kit::test]
fn a_box_that_names_no_scroller_there_is_leaves_the_wheel_to_the_one_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let look = div().w_full().flex_none().h(px(SEEN));
    let rows = list(wire::ListAlignment::Top, &["page", "rows"], look);
    let foot = moves("nothing", block("foot", 60.));
    let (tree, mut native) = seated(in_a_page(rows, foot), cx);
    wheel(&mut native, point(px(150.), px(SEEN + 40.)), -30.);
    assert_eq!(stands(&tree, &native), [0., 30.]);
}

#[gpui_kit::test]
fn a_wheel_up_over_rows_brings_the_start_of_the_box_that_leads_them_first(
    cx: &mut gpui_kit::TestAppContext,
) {
    let look = || div().w_full().flex_none().h(px(SEEN));
    let path = ["page", "opened", "rows"];
    let kinds = [
        list(wire::ListAlignment::Top, &path, look()),
        even_list(&path, look()),
        scrolling_box(look()),
    ];
    for (kind, rows) in kinds.into_iter().enumerate() {
        let column = div().w_full().flex_none().flex().flex_col().style().clone();
        let opened = container_with_style("opened", column, [block("post", 60.), rows]);
        let (tree, mut native) = seated(in_a_page(block("above", 100.), leads("rows", opened)), cx);
        let mut turned = |down: f32, up: f32| {
            wheel(&mut native, point(px(150.), px(down)), up);
            stands(&tree, &native)
        };
        assert_eq!(turned(20., -120.), [0., 120.], "kind {kind}: over the page");
        assert_eq!(
            turned(100., -50.),
            [50., 120.],
            "kind {kind}: down the rows"
        );
        assert_eq!(turned(100., 30.), [40., 100.], "kind {kind}: up, both");
        assert_eq!(turned(100., 30.), [10., 100.], "kind {kind}: up the rows");
    }
}

#[gpui_kit::test]
fn a_full_field_in_a_box_takes_the_wheel_before_the_rows_the_box_names(
    cx: &mut gpui_kit::TestAppContext,
) {
    let look = div().w_full().flex_none().h(px(SEEN));
    let rows = list(wire::ListAlignment::Top, &["page", "rows"], look);
    let lines = "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight";
    let short = div().w_full().flex_none().max_h(px(60.)).style().clone();
    let holds_it = div().w_full().flex_none().style().clone();
    let field = area("draft", None, lines, short);
    let foot = moves("rows", container_with_style("foot", holds_it, [field]));
    let (tree, mut native) = seated(in_a_page(rows, foot), cx);
    let field = native.update(|_, cx| areas(&tree, cx).swap_remove(0));
    let mut turned = |up: f32| {
        wheel(&mut native, point(px(150.), px(SEEN + 20.)), up);
        let [rows, _] = stands(&tree, &native);
        let field = field.read_with(&native, |field, _| -f32::from(field.scroll_offset().y));
        (field, rows)
    };
    let (start, _) = turned(1000.);
    assert_eq!(start, 0.);
    assert_eq!(turned(-20.), (20., 0.), "the field has room");
    let (end, rows) = turned(-1000.);
    assert!(end > 20., "the field goes to its end: {end}");
    assert_eq!(rows, 0.);
    assert_eq!(turned(-20.), (end, 20.), "and then the rows go");
}

fn room() -> wire::Node {
    let look = div().w_full().flex_1().min_h_0();
    let rows = list(wire::ListAlignment::Bottom, &["room", "rows"], look);
    let grows = div().w_full().flex_none().style().clone();
    let field = area("draft", None, "", grows.clone());
    let foot = moves("rows", container_with_style("foot", grows, [field]));
    let room = div().size_full().flex().flex_col().style().clone();
    container_with_style("room", room, [rows, foot])
}

/// Where a row ends and the field begins in each picture shown, from the one before a line is
/// broken in the field, with no answer from the view.
fn as_a_line_is_broken(
    row: u32,
    scrolled_up: f32,
    cx: &mut gpui_kit::TestAppContext,
) -> Vec<[f32; 2]> {
    let (tree, mut native) = seated(room(), cx);
    let field = native.update(|_, cx| areas(&tree, cx).swap_remove(0));
    native.update(|window, cx| field.update(cx, |field, cx| field.focus(window, cx)));
    let over_the_rows = point(px(150.), px(50.));
    wheel(&mut native, over_the_rows, scrolled_up);
    display_frames(4, &native);
    let stands = |native: &mut VisualTestContext| {
        let row = painted(native, row).bottom();
        let field = field.read_with(native, |field, _| field.input_bounds().top());
        [row, field].map(f32::from)
    };
    let mut pictures = vec![stands(&mut native)];
    native.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_text_in_range(None, "one\ntwo", window, cx);
        })
    });
    native.run_until_parked();
    for _ in 0..4 {
        display_frames(1, &native);
        pictures.push(stands(&mut native));
    }
    let unlike = native.update(|window, cx| window.unlike_drawn_whole(cx));
    assert!(unlike.is_empty(), "{unlike:#?}");
    pictures
}

#[gpui_kit::test]
fn a_line_broken_in_a_box_moves_the_rows_over_it_in_the_same_picture(
    cx: &mut gpui_kit::TestAppContext,
) {
    let pictures = as_a_line_is_broken(LAST, 0., cx);
    let [_, field] = pictures[0];
    let [_, grown] = *pictures.last().expect("a picture");
    assert!(grown < field, "the field takes a line more: {pictures:?}");
    let covered = pictures.iter().filter(|[row, field]| row != field).count();
    assert_eq!(
        covered, 0,
        "the last row ends where the field begins: {pictures:?}"
    );
}

#[gpui_kit::test]
fn a_line_broken_in_a_box_leaves_a_reader_higher_up_on_their_row(
    cx: &mut gpui_kit::TestAppContext,
) {
    let pictures = as_a_line_is_broken(READ, 150., cx);
    let [[stood, field], .., [_, grown]] = pictures[..] else {
        panic!("the picture before and those after: {pictures:?}");
    };
    assert!(grown < field, "the field takes a line more: {pictures:?}");
    assert!(
        pictures.iter().all(|[row, _]| *row == stood),
        "{pictures:?}"
    );
}
