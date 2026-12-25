//! What stays at a scroller's top while the rest goes on under it, and the title row that goes up
//! into the bar a shell keeps, by how far the page stands from its start and by nothing else.
use super::axis_lock::finger;
use super::redraw::{owners_drawn_since, renders};
use super::*;
use crate::render::{Bar, Risen, TitleRoom};
use gpui_kit::TouchPhase::{Ended, Moved, Started};
use std::collections::BTreeSet;
use std::time::Duration;

const WIDTH: f32 = 300.;
const HEIGHT: f32 = 400.;
const TITLE: f32 = 56.;
const NOW: f32 = 44.;
const STRIP: f32 = 44.;
const ROW: f32 = 40.;

const HEADING: u32 = 0xff0000;
const FIRST_ROW: u32 = 0x00ff00;

const FIRST_ROW_PRESSED: u32 = 7;
const ADD_PRESSED: u32 = 8;

const BAR: Bar = Bar {
    height: px(TITLE),
    lead: px(64.),
    words: px(17.),
    middle_of_the_words: px(20.),
};

fn node(
    key: &str,
    mut style: gpui_kit::Div,
    interactivity: wire::Interactivity,
    children: Vec<wire::Node>,
) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(named_id(key)),
        style: crate::render::test_style(style.style().clone()),
        interactivity: Some(Box::new(interactivity)),
        children,
    })
}

fn title() -> wire::Node {
    title_after(None)
}

fn title_after(before: Option<wire::Node>) -> wire::Node {
    let words = div().w(px(90.)).h(px(41.)).text_size(px(34.));
    let heading = wire::Interactivity {
        role: Some(gpui_kit::Role::Heading),
        ..Default::default()
    };
    let words = node("words", words.bg(rgb(HEADING)), heading, Vec::new());
    let lead = node(
        "lead",
        div().flex().items_center().flex_1(),
        Default::default(),
        before.into_iter().chain([words]).collect(),
    );
    let add = node(
        "add",
        div().size(px(36.)).flex_none(),
        wire::Interactivity {
            on_click: Some(ADD_PRESSED),
            ..Default::default()
        },
        Vec::new(),
    );
    let row = div().flex().flex_none().items_center();
    let rises = wire::Interactivity {
        title_row: Some(wire::TitleRow {
            back: false,
            rises: true,
        }),
        ..Default::default()
    };
    node(
        "title",
        row.h(px(TITLE)).w_full().pl(px(16.)).pr(px(16.)),
        rises,
        vec![lead, add],
    )
}

fn list(rows: usize, strip: bool, claim: Option<usize>) -> wire::Node {
    let full = |height: f32| div().w_full().flex_none().h(px(height));
    let now = node("now", full(NOW), Default::default(), Vec::new());
    let stays = wire::Interactivity {
        stays: true,
        ..Default::default()
    };
    let strip = strip.then(|| node("strip", full(STRIP), stays, Vec::new()));
    let row = |at: usize| {
        let mut interactivity = wire::Interactivity {
            role: Some(gpui_kit::Role::ListBoxOption),
            ..Default::default()
        };
        interactivity.aria.label = Some(format!("Row {at}").into());
        interactivity.aria.selected = Some(false);
        interactivity.aria.active_descendant = claim == Some(at);
        let style = match at {
            0 => {
                interactivity.on_click = Some(FIRST_ROW_PRESSED);
                full(ROW).bg(rgb(FIRST_ROW))
            }
            _ => full(ROW),
        };
        node(&format!("row-{at}"), style, interactivity, Vec::new())
    };
    let mut list = div().size_full().flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let mut interactivity = wire::Interactivity {
        role: Some(gpui_kit::Role::ListBox),
        focusable: true,
        tab_stop: Some(true),
        ..Default::default()
    };
    interactivity.aria.label = Some("Rows".into());
    let above = [title(), now].into_iter().chain(strip);
    node(
        "list",
        list,
        interactivity,
        above.chain((0..rows).map(row)).collect(),
    )
}

fn page(key: &str, depth: u32, list: wire::Node) -> wire::Node {
    let paged = wire::Interactivity {
        page: Some(depth),
        ..Default::default()
    };
    node(key, div().size_full(), paged, vec![list])
}

fn with_a_sheet(mut page: wire::Node) -> wire::Node {
    let holds = div().w_full().h(px(2000.));
    let holds = node("holds", holds, Default::default(), Vec::new());
    let sheet = wire::Node::Sheet {
        id: named_id("menu"),
        label: Some("Menu".into()),
        style: crate::render::plain_style(),
        detents: Vec::new(),
        on_dismiss: None,
        docks_below: None,
        child: Box::new(holds),
    };
    if let wire::Node::Container(page) = &mut page {
        page.children.push(sheet);
    }
    page
}

struct Shown {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
}

fn shown(cx: &mut gpui_kit::TestAppContext, bar: Option<Bar>, list: wire::Node) -> Shown {
    crate::contract::testing::touch_first_for_test(true);
    cx.update(gpui_kit::init);
    let window = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, cx| {
        let mut tree = ViewTree::new(page("desk", 0, list));
        tree.set_bar(bar, cx);
        tree
    });
    let tree = window.root(cx).unwrap();
    let native = gpui_kit::VisualTestContext::from_window(window.into(), cx);
    let mut shown = Shown { tree, native };
    shown.draw();
    shown
}

impl Shown {
    fn draw(&mut self) {
        self.native.update(crate::render::draw_frame);
        self.native.run_until_parked();
    }

    fn scroller(&self) -> gpui_kit::ScrollHandle {
        let list = vec![named_id("desk"), named_id("list")];
        self.tree
            .read_with(&self.native, |tree, _| tree.scrolls[&list].handle.clone())
    }

    fn scrolled(&self) -> f32 {
        f32::from(-self.scroller().offset().y)
    }

    fn scroll_to(&mut self, at: f32) {
        let by = self.scrolled() - at;
        self.native.simulate_event(gpui_kit::ScrollEvent {
            position: point(px(150.), px(300.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
        self.draw();
        assert_eq!(self.scrolled(), at, "the wheel moves the page");
    }

    fn drag_up(&mut self, by: f32) {
        let at = |gone: f32| point(px(150.), px(300. - gone));
        finger(&mut self.native, Started, at(0.));
        finger(&mut self.native, Moved, at(by / 2.));
        finger(&mut self.native, Moved, at(by));
        finger(&mut self.native, Ended, at(by));
    }

    fn frame(&mut self) {
        let frame = Duration::from_millis(10);
        self.native.executor().advance_clock(frame);
        self.native.update(|window, cx| {
            window.simulate_next_frame(cx);
        });
        self.draw();
    }

    fn bounds(&mut self, key: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        let id = crate::render::view_id(key);
        self.native.update(|window, _| window.find(id).bounds())
    }

    fn top(&mut self, key: &str) -> f32 {
        f32::from(self.bounds(key).top())
    }

    fn painted(&mut self, color: u32) -> gpui_kit::Quad {
        self.native.update(|window, _| {
            let quads = window.painted_quads();
            let painted = (quads.into_iter())
                .find(|quad| quad.background.as_solid() == Some(rgb(color).into()));
            painted.expect("it paints")
        })
    }

    fn first_row_seen_from(&mut self) -> f32 {
        let row = self.painted(FIRST_ROW);
        let seen = row.bounds.intersect(&row.content_mask.bounds);
        let scale = self.native.update(|window, _| window.scale_factor());
        seen.top().0 / scale
    }

    fn words_scaled_by(&mut self) -> f32 {
        let words = self.painted(HEADING);
        words.transformation.rotation_scale[0][0]
    }

    fn words_stand_at(&mut self) -> f32 {
        let words = self.painted(HEADING);
        let scale = self.native.update(|window, _| window.scale_factor());
        let middle = words.bounds.center();
        let middle = point(px(middle.x.0), px(middle.y.0));
        f32::from(words.transformation.apply(middle).y) / scale
    }

    fn title_room(&self) -> Option<TitleRoom> {
        self.risen().and_then(|risen| risen.room_as_last_drawn)
    }

    fn risen(&self) -> Option<Risen> {
        self.tree.read_with(&self.native, |tree, cx| tree.risen(cx))
    }

    fn done(self) {
        crate::contract::testing::touch_first_for_test(false);
    }
}

#[gpui_kit::test]
fn a_strip_that_stays_covers_what_goes_on_under_it(cx: &mut gpui_kit::TestAppContext) {
    let mut desk = shown(cx, None, list(20, true, None));
    assert_eq!(
        desk.top("title"),
        0.,
        "with no bar the row is the first one"
    );
    assert_eq!(desk.risen(), None);
    assert_eq!(desk.top("strip"), TITLE + NOW);
    assert_eq!(desk.first_row_seen_from(), TITLE + NOW + STRIP);

    desk.scroll_to(120.);
    assert_eq!(desk.top("title"), -120., "the row goes with the page");
    assert_eq!(desk.top("strip"), 0.);
    assert_eq!(desk.top("row-0"), 24.);
    assert_eq!(desk.first_row_seen_from(), STRIP);

    let presses = Rc::new(std::cell::Cell::new(0));
    let heard = presses.clone();
    let tree = desk.tree.clone();
    let _hears = desk.native.update(|_, cx| {
        cx.subscribe(&tree, move |_, event: &wire::Event, _| {
            if let wire::Event::Click { handler, .. } = event {
                assert_eq!(*handler, FIRST_ROW_PRESSED);
                heard.set(heard.get() + 1);
            }
        })
    });
    let press = |desk: &mut Shown, y: f32| {
        let at = point(px(150.), px(y));
        desk.native.simulate_click(at, Default::default());
    };
    press(&mut desk, 34.);
    assert_eq!(presses.get(), 0, "the row is under the strip there");
    press(&mut desk, 54.);
    assert_eq!(presses.get(), 1, "and in sight here");
    desk.done();
}

#[gpui_kit::test]
fn a_scroll_under_what_stays_draws_the_rows_it_cuts_and_none_out_of_sight(
    cx: &mut gpui_kit::TestAppContext,
) {
    const ROWS: usize = 60;
    let mut desk = shown(cx, Some(BAR), list(ROWS, true, None));
    let first = f32::from(BAR.height) + TITLE + NOW + STRIP;
    let mut was = 0.;
    for at in [12., 28., 90., 130., 210., 610.] {
        let before = renders(&desk.tree, &desk.native);
        desk.scroll_to(at);
        let drawn = owners_drawn_since(&before, &desk.tree, &desk.native).into_iter();
        let drawn: BTreeSet<_> = drawn.filter(|name| name.starts_with("row-")).collect();
        let top = |row: &usize| first + *row as f32 * ROW;
        let passes = |row: &usize| top(row) - at < HEIGHT && top(row) + ROW - was > TITLE + STRIP;
        let is_whole =
            |row: &usize, at: f32| top(row) - at >= TITLE + STRIP && top(row) + ROW - at <= HEIGHT;
        let is_cut = |row: &usize| !(is_whole(row, was) && is_whole(row, at));
        let passed: Vec<_> = (0..ROWS).filter(passes).collect();
        let named = |row: usize| format!("row-{row}");
        let cut: BTreeSet<_> = (passed.iter().copied().filter(is_cut)).map(named).collect();
        let passed: BTreeSet<_> = passed.into_iter().map(named).collect();
        assert!(
            cut.is_subset(&drawn),
            "from {was} to {at}: {drawn:?}, not {cut:?}"
        );
        assert!(
            drawn.is_subset(&passed),
            "from {was} to {at}: {drawn:?}, not {passed:?}"
        );
        was = at;
    }
    desk.done();
}

#[gpui_kit::test]
fn the_cut_over_the_rows_stands_still_while_the_page_scrolls(cx: &mut gpui_kit::TestAppContext) {
    let mut desk = shown(cx, Some(BAR), list(20, true, None));
    let first = f32::from(BAR.height) + TITLE + NOW + STRIP;
    for at in [0., 12., 28., 90., 115., 130.] {
        desk.scroll_to(at);
        let seen_from = (first - at).max(TITLE + STRIP);
        assert_eq!(desk.first_row_seen_from(), seen_from, "at {at}");
    }
    desk.done();
}

#[gpui_kit::test]
fn the_title_row_goes_up_into_the_bar_as_the_page_scrolls(cx: &mut gpui_kit::TestAppContext) {
    let mut desk = shown(cx, Some(BAR), list(20, true, None));
    let add = f32::from(desk.bounds("add").left());
    let room = Some(TitleRoom {
        from: BAR.lead,
        to: desk.bounds("add").left(),
    });
    for (at, top, left, scale, middle) in [
        (0., 56., 16., 1., 84.),
        (28., 28., 58., 0.75, 52.),
        (56., 0., 64., 0.5, 20.),
        (200., 0., 64., 0.5, 20.),
    ] {
        desk.scroll_to(at);
        assert_eq!(desk.top("title"), top, "at {at}");
        assert_eq!(f32::from(desk.bounds("words").left()), left, "at {at}");
        assert_eq!(desk.words_scaled_by(), scale, "at {at}");
        assert_eq!(desk.words_stand_at(), middle, "at {at}");
        assert_eq!(f32::from(desk.bounds("add").left()), add, "at {at}");
        let by = (at / 56.).min(1.);
        let risen = Risen {
            by,
            alone: false,
            room_as_last_drawn: room,
        };
        assert_eq!(desk.risen(), Some(risen), "at {at}");
        let strip = (56. + TITLE + NOW - at).max(TITLE);
        assert_eq!(desk.top("strip"), strip, "at {at}");
    }

    desk.tree
        .update(&mut desk.native, |tree, cx| tree.set_bar(None, cx));
    desk.scroll_to(0.);
    assert_eq!(desk.top("title"), 0., "the bar is gone, and its room");
    assert_eq!(desk.words_scaled_by(), 1.);
    assert_eq!(desk.risen(), None);
    desk.done();
}

#[gpui_kit::test]
fn a_title_has_the_room_between_what_its_row_keeps_before_and_after_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let back = node(
        "back",
        div().size(px(44.)).flex_none(),
        Default::default(),
        Vec::new(),
    );
    let mut list = list(20, false, None);
    if let wire::Node::Container(list) = &mut list {
        list.children[0] = title_after(Some(back));
    }
    let mut desk = shown(cx, Some(BAR), list);
    let to = desk.bounds("add").left();
    let from = BAR.lead + px(44.);
    for at in [0., 20., 56.] {
        desk.scroll_to(at);
        assert_eq!(desk.title_room(), Some(TitleRoom { from, to }), "at {at}");
    }
    assert_eq!(desk.bounds("words").left(), from);

    desk.native
        .simulate_resize(size(px(WIDTH + 100.), px(HEIGHT)));
    desk.draw();
    let to = to + px(100.);
    assert_eq!(
        desk.title_room(),
        Some(TitleRoom { from, to }),
        "a wider screen"
    );
    desk.done();
}

#[gpui_kit::test]
fn a_page_with_no_strip_has_nothing_under_its_title(cx: &mut gpui_kit::TestAppContext) {
    let desk = shown(cx, Some(BAR), list(20, false, None));
    assert_eq!(desk.risen().map(|risen| risen.alone), Some(true));
    desk.done();
}

#[gpui_kit::test]
fn a_finger_never_leaves_the_title_between_its_two_places(cx: &mut gpui_kit::TestAppContext) {
    let mut desk = shown(cx, Some(BAR), list(20, true, None));
    for (from, by, rests) in [(0., 20., 0.), (0., 40., 56.), (0., 100., 100.)] {
        desk.scroll_to(from);
        desk.drag_up(by);
        assert_eq!(desk.scrolled(), from + by, "the page goes with the finger");
        for _ in 0..30 {
            desk.frame();
        }
        let off = desk.scrolled() - rests;
        assert!(off.abs() < 0.001, "let go at {by}: {off} from {rests}");
    }
    desk.done();
}

#[gpui_kit::test]
fn a_page_a_little_longer_than_the_screen_takes_its_title_all_the_way(
    cx: &mut gpui_kit::TestAppContext,
) {
    let rows_in = |height: f32| ((height - 2. * TITLE - NOW) / ROW) as usize;
    let mut desk = shown(cx, Some(BAR), list(rows_in(HEIGHT) + 1, false, None));
    desk.drag_up(100.);
    for _ in 0..30 {
        desk.frame();
    }
    assert_eq!(desk.scrolled(), 56.);

    let fits = page("desk", 0, list(rows_in(HEIGHT), false, None));
    desk.tree
        .update(&mut desk.native, |tree, cx| tree.replace(fits, &[], cx));
    desk.draw();
    assert_eq!(desk.scrolled(), 0., "a page that fits does not scroll");
    assert_eq!(desk.top("title"), 56.);
    desk.done();
}

#[gpui_kit::test]
fn a_claimed_row_is_shown_clear_of_what_stays(cx: &mut gpui_kit::TestAppContext) {
    let mut desk = shown(cx, Some(BAR), list(20, true, None));
    desk.scroll_to(500.);
    let claims = page("desk", 0, list(20, true, Some(3)));
    desk.tree
        .update(&mut desk.native, |tree, cx| tree.replace(claims, &[], cx));
    for _ in 0..3 {
        desk.draw();
    }
    assert_eq!(desk.top("row-3"), TITLE + STRIP);
    desk.done();
}

#[gpui_kit::test]
fn the_bar_goes_from_one_page_to_the_next_as_one_moves_over_the_other(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut desk = shown(cx, Some(BAR), list(20, true, None));
    desk.scroll_to(56.);
    let next = page("rooms", 1, list(20, true, None));
    desk.tree
        .update(&mut desk.native, |tree, cx| tree.replace(next, &[], cx));
    desk.draw();
    let by = |desk: &Shown| desk.risen().expect("both pages have the row").by;
    assert_eq!(by(&desk), 1., "the page that goes still shows whole");
    desk.native
        .executor()
        .advance_clock(Duration::from_millis(90));
    desk.frame();
    assert!((0.01..0.99).contains(&by(&desk)), "{}", by(&desk));
    desk.native
        .executor()
        .advance_clock(crate::motion::idiom().push.duration);
    desk.frame();
    assert_eq!(by(&desk), 0.);
    desk.done();
}

#[gpui_kit::test]
fn a_sheet_stands_below_the_bar_and_no_press_goes_to_the_row_in_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let desk = || page("desk", 0, list(20, true, None));
    let mut shown = shown(cx, Some(BAR), list(20, true, None));
    shown.scroll_to(TITLE);
    let (events, _subscription) = emitted(&shown.tree, &mut shown.native);
    let presses_after = |shown: &mut Shown, root: wire::Node| {
        (shown.tree).update(&mut shown.native, |tree, cx| tree.replace(root, &[], cx));
        for _ in 0..100 {
            shown.frame();
        }
        let add = shown.bounds("add").center();
        assert!(add.y < px(TITLE), "the row is in the bar");
        shown.native.simulate_click(add, Default::default());
        let events = events.borrow();
        (events.iter())
            .filter(|event| {
                matches!(
                    event,
                    wire::Event::Click {
                        handler: ADD_PRESSED,
                        ..
                    }
                )
            })
            .count()
    };
    assert_eq!(presses_after(&mut shown, with_a_sheet(desk())), 0);
    let handle = 1. + crate::render::sheet::HANDLE_BAND;
    assert_eq!(shown.top("holds"), TITLE + handle, "as tall as it may be");
    assert_eq!(presses_after(&mut shown, desk()), 1, "with the sheet gone");
    shown.done();
}
