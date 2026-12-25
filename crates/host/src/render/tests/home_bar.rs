//! A page that ends in a scroller goes on under the system's home bar, and what lies over a page
//! covers it there. A page that ends in anything else ends above it.
use super::*;
use gpui_kit::{Bounds, Pixels};

const WIDTH: f32 = 402.;
const BODY: f32 = 600.;
const HOME_BAR: f32 = 34.;
const SCREEN: f32 = BODY + HOME_BAR;
const HEADER: f32 = 56.;
const COMPOSER: f32 = 50.;
const ROW: f32 = 40.;
const ROWS: usize = 30;
const LAST_ROW: u32 = 0x00ff00;

fn node(key: &str, mut style: gpui_kit::Div, children: Vec<wire::Node>) -> wire::Node {
    container_with_style(key, style.style().clone(), children)
}

fn row(at: usize) -> wire::Node {
    let row = div().w_full().flex_none().h(px(ROW));
    let row = match at + 1 == ROWS {
        true => row.bg(rgb(LAST_ROW)),
        false => row,
    };
    node(&format!("row-{at}"), row, Vec::new())
}

fn scrolls(mut style: gpui_kit::Div) -> wire::Node {
    style.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    node(
        "list",
        style.flex().flex_col(),
        (0..ROWS).map(row).collect(),
    )
}

fn fills_the_rest() -> wire::Node {
    scrolls(div().flex_1().min_h_0())
}

fn virtual_list() -> wire::Node {
    wire::Node::List {
        id: named_id("list"),
        path: vec![named_id("page"), named_id("list")],
        item_count: ROWS,
        alignment: wire::ListAlignment::Top,
        overdraw: 0.,
        sizing: wire::ListSizingBehavior::Auto,
        following_tail: false,
        revision: 0,
        commands: Vec::new(),
        request_handler: 41,
        scroll_handler: None,
        range_start: 0,
        style: crate::render::test_style(div().flex_1().min_h_0().style().clone()),
        interactivity: Default::default(),
        children: (0..ROWS).map(row).collect(),
    }
}

fn header() -> wire::Node {
    let header = div().w_full().flex_none().h(px(HEADER));
    node("header", header, Vec::new())
}

fn composer() -> wire::Node {
    let composer = div().w_full().flex_none().h(px(COMPOSER));
    node("composer", composer, Vec::new())
}

fn button_over_the_page() -> wire::Node {
    let button = div().absolute().right_0().bottom_0().size(px(44.));
    node("over", button, Vec::new())
}

fn column(children: Vec<wire::Node>) -> wire::Node {
    let column = div().relative().size_full().flex().flex_col();
    node("page", column, children)
}

struct Phone {
    tree: Entity<ViewTree>,
}

impl Render for Phone {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let body = div().w_full().h(px(BODY)).child(self.tree.clone());
        div().size_full().child(body)
    }
}

struct Shown {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
}

fn shown(cx: &mut gpui_kit::TestAppContext, page: wire::Node) -> Shown {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(WIDTH), px(SCREEN)), |_, cx| Phone {
        tree: cx.new(|cx| {
            let mut tree = ViewTree::new(page);
            tree.set_body(Some((WIDTH, BODY)), cx);
            tree.set_home_bar(px(HOME_BAR), cx);
            tree
        }),
    });
    let phone = window.root(cx).unwrap();
    let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let tree = phone.read_with(&native, |phone, _| phone.tree.clone());
    let mut shown = Shown { tree, native };
    shown.draw();
    (shown.native).update(|window, cx| window.simulate_next_frame(cx));
    shown.draw();
    shown
}

impl Shown {
    fn draw(&mut self) {
        self.native.update(crate::render::draw_frame);
        self.native.run_until_parked();
    }

    fn show(&mut self, page: wire::Node) {
        let shows = |tree: &mut ViewTree, cx: &mut Context<ViewTree>| tree.replace(page, &[], cx);
        self.tree.update(&mut self.native, shows);
        self.draw();
    }

    fn bounds(&mut self, key: &str) -> Bounds<Pixels> {
        let id = crate::render::view_id(key);
        self.native.update(|window, _| window.find(id).bounds())
    }

    fn bottom(&mut self, key: &str) -> f32 {
        f32::from(self.bounds(key).bottom())
    }

    fn scroll_by(&mut self, by: f32) {
        self.native.simulate_event(gpui_kit::ScrollEvent {
            position: point(px(200.), px(300.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(-by))),
            ..Default::default()
        });
        self.draw();
    }

    fn last_row_is_cut_at(&mut self) -> f32 {
        self.native.update(|window, _| {
            let quads = window.painted_quads();
            let last = (quads.iter())
                .find(|quad| quad.background.as_solid() == Some(rgb(LAST_ROW).into()))
                .expect("the last row is painted");
            last.content_mask.bounds.bottom().0 / window.scale_factor()
        })
    }

    fn done(self) {
        crate::contract::testing::touch_first_for_test(false);
    }
}

fn goes_on_and_ends_clear(cx: &mut gpui_kit::TestAppContext, page: wire::Node) {
    let mut page = shown(cx, page);
    assert_eq!(page.bottom("header"), HEADER);
    page.scroll_by(ROW * ROWS as f32);
    let last = format!("row-{}", ROWS - 1);
    assert_eq!(page.bottom(&last), BODY, "the last row ends above it");
    assert_eq!(page.last_row_is_cut_at(), SCREEN, "and is not cut there");
    page.scroll_by(-ROW);
    assert_eq!(page.bottom(&last), BODY + ROW, "a row goes on under it");
    page.done();
}

#[gpui_kit::test]
fn a_page_that_ends_in_a_scroller_goes_on_under_the_home_bar(cx: &mut gpui_kit::TestAppContext) {
    let over = button_over_the_page();
    goes_on_and_ends_clear(cx, column(vec![header(), fills_the_rest(), over]));
}

#[gpui_kit::test]
fn a_scroller_that_fills_a_box_of_the_page_goes_on_too(cx: &mut gpui_kit::TestAppContext) {
    let body = div().flex_1().min_h_0();
    let body = node("body", body, vec![scrolls(div().size_full())]);
    goes_on_and_ends_clear(cx, column(vec![header(), body]));
}

#[gpui_kit::test]
fn a_list_that_draws_its_rows_as_they_come_goes_on_too(cx: &mut gpui_kit::TestAppContext) {
    goes_on_and_ends_clear(cx, column(vec![header(), virtual_list()]));
}

#[gpui_kit::test]
fn what_the_page_ends_in_or_floats_stands_above_the_home_bar(cx: &mut gpui_kit::TestAppContext) {
    let over = button_over_the_page();
    let mut page = shown(cx, column(vec![header(), fills_the_rest(), over.clone()]));
    assert_eq!(page.bottom("list"), SCREEN);
    assert_eq!(page.bottom("over"), BODY);

    page.show(column(vec![header(), fills_the_rest(), composer(), over]));
    assert_eq!(page.bottom("composer"), BODY);
    assert_eq!(
        page.bottom("list"),
        BODY - COMPOSER,
        "it ends the page no more"
    );

    page.show(column(vec![header(), fills_the_rest()]));
    assert_eq!(page.bottom("list"), SCREEN, "and does again");
    page.done();
}

#[gpui_kit::test]
fn a_page_ends_where_its_pane_does_with_no_home_bar_below(cx: &mut gpui_kit::TestAppContext) {
    let mut page = shown(cx, column(vec![header(), fills_the_rest()]));
    let set = |page: &mut Shown, home_bar: f32| {
        let set = |tree: &mut ViewTree, cx: &mut Context<ViewTree>| {
            tree.set_home_bar(px(home_bar), cx);
        };
        page.tree.update(&mut page.native, set);
        page.draw();
    };
    set(&mut page, 0.);
    assert_eq!(page.bottom("list"), BODY, "a keyboard stands there");
    set(&mut page, HOME_BAR);
    assert_eq!(page.bottom("list"), SCREEN);
    page.done();
}

#[gpui_kit::test]
fn a_row_brought_into_sight_stands_above_the_home_bar(cx: &mut gpui_kit::TestAppContext) {
    let mut page = shown(cx, column(vec![header(), fills_the_rest()]));
    let far = ROWS / 2 + 3;
    let row = page.bounds(&format!("row-{far}"));
    let brings = |tree: &mut ViewTree, cx: &mut Context<ViewTree>| {
        let path = [named_id("page"), named_id("list"), named_id("row")];
        let wanted = crate::runtime::Reveal::Row {
            top: f32::from(row.top()),
            bottom: f32::from(row.bottom()),
        };
        tree.reveal_around(&path, 0, wanted, cx);
    };
    page.tree.update(&mut page.native, brings);
    page.draw();
    assert_eq!(page.bottom(&format!("row-{far}")), BODY);
    page.done();
}

#[gpui_kit::test]
fn a_sheet_covers_the_page_down_to_the_end_of_the_screen(cx: &mut gpui_kit::TestAppContext) {
    const PRESSED: u32 = 7;
    let mut rows = fills_the_rest();
    let wire::Node::Container(list) = &mut rows else {
        unreachable!()
    };
    for row in &mut list.children {
        let wire::Node::Container(row) = row else {
            unreachable!()
        };
        row.interactivity = Some(Box::new(wire::Interactivity {
            on_click: Some(PRESSED),
            ..Default::default()
        }));
    }
    let sheet = wire::Node::Sheet {
        id: named_id("menu"),
        label: Some("Menu".into()),
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: None,
        docks_below: None,
        child: Box::new(node("menu-rows", div().w_full().h(px(200.)), Vec::new())),
    };
    let under = column(vec![header(), rows.clone()]);
    let mut page = shown(cx, under);
    let presses = Rc::new(std::cell::Cell::new(0));
    let heard = presses.clone();
    let tree = page.tree.clone();
    let _hears = page.native.update(|_, cx| {
        cx.subscribe(&tree, move |_, event: &wire::Event, _| {
            if matches!(
                event,
                wire::Event::Click {
                    handler: PRESSED,
                    ..
                }
            ) {
                heard.set(heard.get() + 1);
            }
        })
    });
    let on_the_home_bar = point(px(100.), px(BODY + HOME_BAR / 2.));
    page.native
        .simulate_click(on_the_home_bar, Default::default());
    assert_eq!(presses.get(), 1, "a row there is pressed as any other");

    page.show(column(vec![header(), rows, sheet]));
    for _ in 0..60 {
        let frame = std::time::Duration::from_millis(16);
        page.native.executor().advance_clock(frame);
        page.native.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        page.draw();
    }
    assert_eq!(page.bottom("menu-rows"), BODY, "its own end is above it");
    page.native
        .simulate_click(on_the_home_bar, Default::default());
    assert_eq!(presses.get(), 1, "the sheet is over the row there");
    page.done();
}

#[gpui_kit::test]
fn both_pages_of_a_page_change_go_on_under_the_home_bar(cx: &mut gpui_kit::TestAppContext) {
    let paged = |key: &str, depth: u32, children: Vec<wire::Node>| {
        let mut page = node(key, div().size_full().flex().flex_col(), children);
        let wire::Node::Container(marked) = &mut page else {
            unreachable!()
        };
        marked.interactivity = Some(Box::new(wire::Interactivity {
            page: Some(depth),
            ..Default::default()
        }));
        node("view", div().size_full(), vec![page])
    };
    let mut page = shown(cx, paged("rooms", 0, vec![header(), fills_the_rest()]));
    assert_eq!(page.bottom("list"), SCREEN);
    let talk = scrolls(div().flex_1().min_h_0());
    page.show(paged("room", 1, vec![talk, composer()]));
    let moving = |page: &Shown| {
        page.tree
            .read_with(&page.native, |tree, _| tree.page_moving())
    };
    assert!(moving(&page));
    let left = page.tree.read_with(&page.native, |tree, _| {
        tree.leaving_page().expect("the page that goes")
    });
    let under = page.native.update(|_, cx| {
        let list = [named_id("rooms"), named_id("list")];
        left.read(cx).scrolls[&list[..]].handle.bounds()
    });
    assert_eq!(f32::from(under.bottom()), SCREEN);
    assert_eq!(page.bottom("composer"), BODY);
    page.done();
}
