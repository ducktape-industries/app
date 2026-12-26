use super::*;
use crate::contract::testing::touch_first_for_test;
use gpui_kit::TouchPhase::{Cancelled, Ended, Moved, Started};
use gpui_kit::{TouchEvent, TouchId, TouchPhase};
use std::time::Duration;

const QUICKLY: Duration = Duration::from_millis(8);
const SLOWLY: Duration = Duration::from_millis(60);
const PRESSED: u32 = 31;
const HALF: f32 = 422.;

fn touch(native: &mut gpui_kit::VisualTestContext, phase: TouchPhase, y: f32) {
    touch_by(native, 1, phase, y);
}

fn touch_by(native: &mut gpui_kit::VisualTestContext, finger: u64, phase: TouchPhase, y: f32) {
    touch_at(native, finger, phase, (195., y));
}

fn touch_at(
    native: &mut gpui_kit::VisualTestContext,
    finger: u64,
    phase: TouchPhase,
    (x, y): (f32, f32),
) {
    native.simulate_event(TouchEvent {
        id: TouchId(finger),
        phase,
        position: point(px(x), px(y)),
        predicted_position: None,
        force: None,
        ..Default::default()
    });
    native.update(crate::render::draw_frame);
}

fn top(native: &mut gpui_kit::VisualTestContext) -> Pixels {
    native.update(|window, _| window.find(crate::render::view_id("rows")).bounds().top())
}

#[gpui_kit::test]
fn a_finger_drag_tracks_the_handle_and_dismisses(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native, events, _subscription) = open(cx, 390., 844.);
    let before = top(&mut native);
    touch(&mut native, Started, 432.);
    touch(&mut native, Moved, 600.);
    assert_eq!(top(&mut native), before + px(168.));
    assert_eq!(dismissals(&events), 0);
    touch(&mut native, Ended, 800.);
    assert_eq!(dismissals(&events), 1);
}

#[gpui_kit::test]
fn a_finger_drag_rests_at_the_existing_detents(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
    touch(&mut native, Started, 432.);
    touch(&mut native, Moved, 40.);
    touch(&mut native, Ended, 40.);
    assert_eq!(rest(&tree, &native), Some(1));
    touch(&mut native, Started, 10.);
    touch(&mut native, Moved, 500.);
    touch(&mut native, Ended, 500.);
    assert_eq!(rest(&tree, &native), Some(0));
    assert_eq!(dismissals(&events), 0);
}

#[gpui_kit::test]
fn a_cancelled_finger_drag_returns_without_dismissal(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
    let before = top(&mut native);
    touch(&mut native, Started, 432.);
    touch(&mut native, Moved, 800.);
    assert!(top(&mut native) > before);
    touch(&mut native, Cancelled, 800.);
    assert_eq!(dismissals(&events), 0);
    assert_eq!(rest(&tree, &native), Some(0));
    assert_eq!(top(&mut native), before);
    touch(&mut native, Started, 432.);
    touch(&mut native, Ended, 800.);
    assert_eq!(dismissals(&events), 1);
}

#[gpui_kit::test]
fn a_body_pan_does_not_dismiss(cx: &mut gpui_kit::TestAppContext) {
    let (_tree, mut native, events, _subscription) = open(cx, 390., 844.);
    let before = top(&mut native);
    touch(&mut native, Started, 600.);
    touch(&mut native, Moved, 800.);
    touch(&mut native, Ended, 800.);
    assert_eq!(top(&mut native), before);
    assert_eq!(dismissals(&events), 0);
}

#[gpui_kit::test]
fn a_finger_that_went_nowhere_on_the_handle_closes_the_sheet_and_one_that_travelled_lands(
    cx: &mut gpui_kit::TestAppContext,
) {
    type Path = &'static [(f32, f32)];
    const AT: (f32, f32) = (195., 432.);
    let paths: [(&str, Path, usize); 5] = [
        ("one point", &[AT], 1),
        (
            "a finger that trembles",
            &[AT, (197., 435.), (194., 431.)],
            1,
        ),
        ("a short drag", &[AT, (195., 452.)], 0),
        ("there and back", &[AT, (195., 452.), AT], 0),
        ("along the handle", &[AT, (260., 432.)], 0),
    ];
    for (what, path, closed) in paths {
        let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
        let before = top(&mut native);
        touch_at(&mut native, 1, Started, path[0]);
        for at in &path[1..] {
            touch_at(&mut native, 1, Moved, *at);
        }
        touch_at(&mut native, 1, Ended, path[path.len() - 1]);
        assert_eq!(dismissals(&events), closed, "{what}");
        if closed == 0 {
            assert_eq!(rest(&tree, &native), Some(0), "{what}");
            assert_eq!(top(&mut native), before, "{what}");
        }
    }
}

#[gpui_kit::test]
fn a_press_on_the_handle_of_a_sheet_nothing_closes_leaves_it(cx: &mut gpui_kit::TestAppContext) {
    let (tree, mut native, events, _subscription) = open(cx, 390., 844.);
    let mut stays = page(true);
    make_it_stay(&mut stays);
    tree.update(&mut native, |tree, cx| tree.replace(stays, &[], cx));
    native.update(crate::render::draw_frame);
    let before = top(&mut native);
    touch(&mut native, Started, 432.);
    touch(&mut native, Ended, 432.);
    assert_eq!(top(&mut native), before);
    assert_eq!(dismissals(&events), 0);
}

fn make_it_stay(node: &mut wire::Node) {
    if let wire::Node::Sheet { on_dismiss, .. } = node {
        *on_dismiss = None;
        return;
    }
    for child in node.children_mut() {
        make_it_stay(child);
    }
}

fn page_over(content: wire::Node) -> wire::Node {
    let mut root = page(true);
    let mut content = Some(content);
    put_in_the_sheet(&mut root, &mut content);
    root
}

fn put_in_the_sheet(node: &mut wire::Node, content: &mut Option<wire::Node>) {
    if let wire::Node::Sheet { child, .. } = node {
        **child = content.take().expect("one sheet");
        return;
    }
    for child in node.children_mut() {
        put_in_the_sheet(child, content);
    }
}

/// A title row with a button in it, over a list longer than the sheet at its tallest.
fn titled_list() -> wire::Node {
    let mut close = sized("close", button("face", "Close"), Some(fill()), Some(fill()));
    if let wire::Node::Container(view_wire::ContainerNode { interactivity, .. }) = &mut close {
        interactivity.get_or_insert_default().on_click = Some(PRESSED);
    }
    let title = div().w_full().h(px(44.)).flex_none().style().clone();
    let mut list = div().w_full().flex_1().min_h_0().flex().flex_col();
    list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let long = div().w_full().h(px(3000.)).flex_none().style().clone();
    container_with_style(
        "discussion",
        div().size_full().flex().flex_col().style().clone(),
        [
            container_with_style("title", title, [close]),
            container_with_style(
                "list",
                list.style().clone(),
                [container_with_style("long", long, [])],
            ),
        ],
    )
}

struct Phone {
    tree: Entity<ViewTree>,
    native: gpui_kit::VisualTestContext,
    events: Rc<RefCell<Vec<wire::Event>>>,
    _hears: Subscription,
}

impl Phone {
    fn with_the_sheet_up(cx: &mut gpui_kit::TestAppContext) -> Self {
        touch_first_for_test(true);
        let (tree, mut native, events, _hears) = open(cx, 390., 844.);
        tree.update(&mut native, |tree, cx| {
            tree.replace(page_over(titled_list()), &[], cx)
        });
        let mut phone = Self {
            tree,
            native,
            events,
            _hears,
        };
        phone.runs_out();
        assert_eq!(phone.top(), HALF);
        phone
    }

    fn passes(&mut self, time: Duration) {
        self.native.executor().advance_clock(time);
        self.native.update(crate::render::draw_frame);
    }

    fn runs_out(&mut self) {
        self.native.update(crate::render::draw_frame);
        self.passes(crate::motion::idiom().sheet.duration);
        self.native.update(crate::render::draw_frame);
    }

    fn at(&mut self, key: &str) -> f32 {
        let id = crate::render::view_id(key);
        (self.native).update(|window, _| f32::from(window.find(id).bounds().top()))
    }

    /// The panel's top edge: the title stands under its border and the handle's band.
    fn top(&mut self) -> f32 {
        self.at("title") - crate::render::sheet::HANDLE_BAND - 1.
    }

    fn list(&mut self) -> f32 {
        self.at("long") - self.at("list")
    }

    fn drags(&mut self, path: &[f32], a_step: Duration) {
        let (first, rest) = path.split_first().expect("a path");
        touch(&mut self.native, Started, *first);
        self.goes_on(rest, a_step);
    }

    fn goes_on(&mut self, path: &[f32], a_step: Duration) {
        for y in path {
            self.native.executor().advance_clock(a_step);
            touch(&mut self.native, Moved, *y);
        }
    }

    fn lets_go(&mut self, y: f32, after: Duration) {
        self.native.executor().advance_clock(after);
        touch(&mut self.native, Ended, y);
    }

    fn throws(&mut self, path: &[f32], a_step: Duration) {
        self.drags(path, a_step);
        self.lets_go(*path.last().expect("a path"), a_step);
    }

    fn rests_at(&self) -> Option<usize> {
        rest(&self.tree, &self.native)
    }

    fn presses(&self) -> usize {
        let is_a_press = |event: &&wire::Event| {
            matches!(
                event,
                wire::Event::Click {
                    handler: PRESSED,
                    ..
                }
            )
        };
        self.events.borrow().iter().filter(is_a_press).count()
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        touch_first_for_test(false);
    }
}

const TITLE: f32 = HALF + 45.;
const LIST: f32 = HALF + 200.;

#[gpui_kit::test]
fn the_title_row_moves_the_sheet_and_a_button_in_it_still_presses(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut phone = Phone::with_the_sheet_up(cx);
    phone.throws(&[TITLE], SLOWLY);
    assert_eq!(phone.presses(), 1, "a tap is the button's");
    phone.drags(&[TITLE, TITLE - 100., TITLE - 260.], SLOWLY);
    assert_eq!(phone.presses(), 1, "a drag is not");
    assert_eq!(phone.top(), HALF - 260., "the sheet is under the finger");
    phone.lets_go(TITLE - 260., SLOWLY);
    assert_eq!(phone.rests_at(), Some(1));
    assert_eq!(phone.presses(), 1);
}

#[gpui_kit::test]
fn a_short_flick_goes_the_way_it_was_thrown(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::with_the_sheet_up(cx);
    let up = [TITLE, TITLE - 12., TITLE - 24., TITLE - 36., TITLE - 48.];
    phone.throws(&up, SLOWLY);
    assert_eq!(
        phone.rests_at(),
        Some(0),
        "moved so little slowly, it goes back"
    );
    phone.runs_out();
    assert_eq!(phone.top(), HALF);

    phone.throws(&up, QUICKLY);
    assert_eq!(phone.rests_at(), Some(1), "thrown up, it goes up");
    phone.runs_out();
    assert_eq!(phone.top(), 0.);

    phone.throws(&[45., 57., 69., 81., 93.], QUICKLY);
    assert_eq!(
        phone.rests_at(),
        Some(0),
        "thrown down, it goes to the half"
    );
    assert_eq!(dismissals(&phone.events), 0);
    phone.runs_out();

    let down = [TITLE, TITLE + 12., TITLE + 24., TITLE + 36., TITLE + 48.];
    phone.throws(&down, QUICKLY);
    assert_eq!(dismissals(&phone.events), 1, "and from the half it closes");
}

#[gpui_kit::test]
fn a_flick_on_the_handle_counts_as_one_on_the_title(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::with_the_sheet_up(cx);
    let handle = HALF + 10.;
    phone.drags(&[handle, handle - 3.], QUICKLY);
    assert_eq!(
        phone.top(),
        HALF - 3.,
        "the handle follows from the first point"
    );
    phone.goes_on(&[handle - 15., handle - 27., handle - 39.], QUICKLY);
    phone.lets_go(handle - 39., QUICKLY);
    assert_eq!(phone.rests_at(), Some(1));
}

#[gpui_kit::test]
fn a_finger_that_stops_before_it_lets_go_throws_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::with_the_sheet_up(cx);
    phone.drags(&[TITLE, TITLE + 20., TITLE + 40., TITLE + 60.], QUICKLY);
    phone.lets_go(TITLE + 60., SLOWLY);
    assert_eq!(phone.rests_at(), Some(0));
    assert_eq!(dismissals(&phone.events), 0);
}

#[gpui_kit::test]
fn a_miss_just_over_the_sheet_moves_it_and_a_tap_there_closes_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut phone = Phone::with_the_sheet_up(cx);
    let over = HALF - 12.;
    phone.drags(&[over, over - 40., over - 300.], SLOWLY);
    assert_eq!(phone.top(), HALF - 300.);
    phone.lets_go(over - 300., SLOWLY);
    assert_eq!(phone.rests_at(), Some(1));
    assert_eq!(dismissals(&phone.events), 0);
    phone.throws(&[60., 320., 480.], SLOWLY);
    phone.runs_out();
    assert_eq!(phone.top(), HALF);
    phone.throws(&[over], SLOWLY);
    assert_eq!(dismissals(&phone.events), 1);
}

#[gpui_kit::test]
fn a_list_at_its_top_hands_its_pull_to_the_sheet(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::with_the_sheet_up(cx);
    phone.drags(&[LIST, LIST - 100., LIST - 300.], SLOWLY);
    assert_eq!(phone.top(), HALF - 300., "it grows before the list scrolls");
    assert_eq!(phone.list(), 0.);
    phone.lets_go(LIST - 300., SLOWLY);
    phone.runs_out();
    assert_eq!((phone.top(), phone.list()), (0., 0.));

    phone.throws(&[LIST, LIST - 100., LIST - 300.], SLOWLY);
    assert_eq!(phone.top(), 0., "at its tallest the list scrolls");
    assert_eq!(phone.list(), -300.);

    phone.throws(&[LIST, LIST + 40., LIST + 100.], SLOWLY);
    assert_eq!(phone.top(), 0., "a list with room back takes its own pull");
    assert_eq!(phone.list(), -200.);
    phone.throws(&[LIST, LIST + 100., LIST + 220.], SLOWLY);
    assert_eq!((phone.top(), phone.list()), (0., 0.));

    phone.drags(&[LIST, LIST + 40., LIST + 120.], SLOWLY);
    assert_eq!(phone.top(), 120., "at its top the sheet comes down");
    assert_eq!(phone.list(), 0.);
}

#[gpui_kit::test]
fn a_sheet_thrown_down_goes_on_from_the_finger_until_its_view_drops_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut phone = Phone::with_the_sheet_up(cx);
    let down = [TITLE, TITLE + 20., TITLE + 40., TITLE + 60., TITLE + 80.];
    phone.throws(&down, QUICKLY);
    assert_eq!(dismissals(&phone.events), 1);
    let mut last = phone.top();
    assert_eq!(last, HALF + 80., "it starts under the finger");
    for _ in 0..3 {
        phone.passes(QUICKLY);
        let next = phone.top();
        assert!(
            next > last + 4.,
            "thrown, it slowed at once: {last} -> {next}"
        );
        last = next;
    }
    phone.tree.update(&mut phone.native, |tree, cx| {
        tree.replace(page(false), &[], cx)
    });
    phone.native.update(crate::render::draw_frame);
    let dropped = phone.top();
    assert!(
        (dropped - last).abs() < 1.,
        "it jumped: {last} -> {dropped}"
    );
    phone.passes(QUICKLY);
    assert!(
        phone.top() > dropped,
        "its view dropped it and it stood still"
    );
    phone.runs_out();
    let title = crate::render::view_id("title");
    let is_gone = (phone.native).update(|window, _| window.try_find(title).is_none());
    assert!(is_gone);
}

#[gpui_kit::test]
fn a_sheet_its_view_keeps_comes_back_up(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::with_the_sheet_up(cx);
    phone.throws(&[TITLE, TITLE + 150., TITLE + 300.], SLOWLY);
    assert_eq!(dismissals(&phone.events), 1);
    phone.runs_out();
    assert!(phone.top() > HALF, "it stayed open and never went down");
    phone.runs_out();
    assert_eq!(phone.top(), HALF);
    phone.throws(&[TITLE, TITLE - 150., TITLE - 300.], SLOWLY);
    assert_eq!(phone.rests_at(), Some(1), "and takes a hand again");
}

#[gpui_kit::test]
fn a_second_finger_and_a_cancelled_pull_close_nothing(cx: &mut gpui_kit::TestAppContext) {
    let mut phone = Phone::with_the_sheet_up(cx);
    phone.drags(&[TITLE, TITLE + 60.], SLOWLY);
    touch_by(&mut phone.native, 2, Started, LIST);
    touch_by(&mut phone.native, 2, Moved, LIST + 200.);
    touch_by(&mut phone.native, 2, Ended, LIST + 200.);
    assert_eq!(phone.top(), HALF + 60., "the first finger holds it");
    touch(&mut phone.native, Moved, TITLE + 360.);
    assert_eq!(phone.top(), HALF + 360.);
    touch(&mut phone.native, Cancelled, TITLE + 360.);
    phone.runs_out();
    assert_eq!(phone.top(), HALF);
    assert_eq!(dismissals(&phone.events), 0);
}
