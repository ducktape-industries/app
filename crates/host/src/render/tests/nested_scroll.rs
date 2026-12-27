//! A turn of the wheel or a swipe on a trackpad that runs a scroller to its end goes on in the
//! scroller around it, with the pointer where it was. One that goes up over a scroller led by the box
//! it stands in brings that box into sight first.
use super::axis_lock::finger;
use super::*;
use crate::perf::draws::told;
use gpui_kit::TouchPhase::{self, Ended, Moved, Started};
use gpui_kit::{FollowMode, ListAlignment, ListOffset, ListState, ScrollHandle, VisualTestContext};

const WINDOW: f32 = 300.;
const HEAD: f32 = 50.;
const ROOM: f32 = 250.;
const FOOT: f32 = 500.;
const LEAD: f32 = 40.;
const THREAD: f32 = 150.;
const TAIL: f32 = 400.;
const REPLY: f32 = 20.;
const OVER_THE_THREAD: f32 = 120.;

/// A page, a list in it and a list in one of that list's rows.
struct Nest {
    page: ScrollHandle,
    room: ListState,
    thread: ListState,
    replies: Rc<[f32]>,
}

impl Render for Nest {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let block = |height: f32| div().flex_none().w_full().h(px(height));
        let (thread, replies) = (self.thread.clone(), self.replies.clone());
        let room = gpui_kit::list(self.room.clone(), move |at, _, _| {
            let replies = replies.clone();
            let thread = gpui_kit::list(thread.clone(), move |at, _, _| {
                block(replies[at]).into_any_element()
            });
            match at {
                0 => block(LEAD).into_any_element(),
                1 => thread.w_full().h(px(THREAD)).into_any_element(),
                _ => block(TAIL).into_any_element(),
            }
        });
        div()
            .id("page")
            .size_full()
            .flex()
            .flex_col()
            .overflow_y_scroll()
            .track_scroll(&self.page)
            .child(block(HEAD))
            .child(room.w_full().flex_none().h(px(ROOM)))
            .child(block(FOOT))
    }
}

fn at(mut down: f32, rows: &[f32]) -> ListOffset {
    let mut item_ix = 0;
    while down >= rows[item_ix] {
        down -= rows[item_ix];
        item_ix += 1;
    }
    ListOffset {
        item_ix,
        offset_in_item: px(down),
    }
}

struct Opened {
    nest: Entity<Nest>,
    native: VisualTestContext,
}

impl Opened {
    fn with(replies: Vec<f32>, follow: FollowMode, cx: &mut gpui_kit::TestAppContext) -> Self {
        let thread = ListState::new(replies.len(), ListAlignment::Top, px(0.)).measure_all();
        thread.set_follow_mode(follow);
        let nest = Nest {
            page: ScrollHandle::new(),
            room: ListState::new(3, ListAlignment::Top, px(0.)).measure_all(),
            thread,
            replies: replies.into(),
        };
        let window = cx.open_window(size(px(WINDOW), px(WINDOW)), |_, _| nest);
        let nest = window.root(cx).unwrap();
        let mut opened = Self {
            nest,
            native: VisualTestContext::from_window(window.into(), cx),
        };
        opened.draw();
        opened
    }

    fn draw(&mut self) {
        self.native.update(|window, cx| {
            crate::render::refresh_and_draw(window, cx);
            window.simulate_next_frame(cx);
            crate::render::draw_frame(window, cx);
        });
        self.native.run_until_parked();
    }

    fn stand(&mut self, [thread, room, page]: [f32; 3]) {
        self.nest.update(&mut self.native, |nest, _| {
            nest.thread.scroll_to(at(thread, &nest.replies));
            nest.room.scroll_to(at(room, &[LEAD, THREAD, TAIL]));
            nest.page.set_offset(point(px(0.), px(-page)));
        });
        self.draw();
        assert_eq!(self.stands(), [thread, room, page]);
    }

    fn stands(&mut self) -> [f32; 3] {
        self.nest.read_with(&self.native, |nest, _| {
            let thread = nest.thread.scroll_px_offset_for_scrollbar();
            let room = nest.room.scroll_px_offset_for_scrollbar();
            [thread, room, nest.page.offset()].map(|offset| -f32::from(offset.y))
        })
    }

    fn scroll(&mut self, touch_phase: TouchPhase, delta: gpui_kit::ScrollDelta) {
        let event = gpui_kit::ScrollEvent {
            position: point(px(WINDOW / 2.), px(OVER_THE_THREAD)),
            delta,
            touch_phase,
            ..Default::default()
        };
        self.native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
            crate::render::draw_frame(window, cx);
        });
        self.native.run_until_parked();
    }

    fn turn(&mut self, lines: f32) {
        self.scroll(Moved, gpui_kit::ScrollDelta::Lines(point(0., lines)));
    }

    fn swipe(&mut self, phase: TouchPhase, by: f32) {
        self.scroll(phase, gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by))));
    }

    fn swiped(&mut self, steps: &[f32]) -> Vec<[f32; 3]> {
        self.swipe(Started, 0.);
        let stood = steps.iter().map(|by| {
            self.swipe(Moved, *by);
            self.stands()
        });
        let stood = stood.collect();
        self.swipe(Ended, 0.);
        stood
    }
}

fn even() -> Vec<f32> {
    vec![REPLY; 20]
}

#[gpui_kit::test]
fn one_swipe_goes_on_from_each_scroller_into_the_one_around_it(cx: &mut gpui_kit::TestAppContext) {
    let mut nest = Opened::with(even(), FollowMode::Normal, cx);
    assert_eq!(
        nest.swiped(&[-200., -200., -200., -200., -60., 20.]),
        [
            [200., 0., 0.],
            [250., 0., 0.],
            [250., 200., 0.],
            [250., 340., 0.],
            [250., 340., 60.],
            [250., 340., 40.],
        ],
        "down, and back by the one that moved last"
    );
    nest.stand([100., 30., 20.]);
    assert_eq!(
        nest.swiped(&[80., 80., 80., 80., 80.]),
        [
            [20., 30., 20.],
            [0., 30., 20.],
            [0., 0., 20.],
            [0., 0., 0.],
            [0., 0., 0.],
        ],
        "and up"
    );
}

#[gpui_kit::test]
fn a_swipe_the_room_took_leaves_the_thread_that_comes_under_it_still(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut nest = Opened::with(even(), FollowMode::Normal, cx);
    nest.stand([100., 200., 0.]);
    assert_eq!(
        nest.swiped(&[100., 100., 100.]),
        [[100., 100., 0.], [100., 0., 0.], [100., 0., 0.]]
    );
}

#[gpui_kit::test]
fn a_turn_of_the_wheel_over_a_list_at_its_end_moves_the_one_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let uneven = |count: usize| (0..count).map(|at| 21. + (at * 7 % 13) as f32).collect();
    let mut kept_the_wheel = Vec::new();
    for count in 10..40 {
        let mut nest = Opened::with(uneven(count), FollowMode::Tail, cx);
        nest.native.simulate_scale_factor_change(1.5);
        nest.nest
            .update(&mut nest.native, |nest, _| nest.thread.remeasure());
        nest.draw();
        nest.turn(-1.);
        if nest.stands()[1] == 0. {
            kept_the_wheel.push(count);
        }
    }
    assert_eq!(kept_the_wheel, [0; 0], "lists of so many rows");
}

#[gpui_kit::test]
fn a_finger_keeps_the_scroller_it_took_and_the_next_one_moves_the_one_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    crate::contract::testing::touch_first_for_test(true);
    let mut nest = Opened::with(even(), FollowMode::Normal, cx);
    nest.stand([210., 0., 0.]);
    let drag = |nest: &mut Opened| {
        let at = |y: f32| point(px(WINDOW / 2.), px(y));
        finger(&mut nest.native, Started, at(200.));
        for y in [180., 160., 140., 120.] {
            finger(&mut nest.native, Moved, at(y));
        }
        let stands = nest.stands();
        finger(&mut nest.native, Ended, at(120.));
        stands
    };
    assert_eq!(drag(&mut nest), [250., 0., 0.]);
    let [thread, room, page] = drag(&mut nest);
    crate::contract::testing::touch_first_for_test(false);
    assert_eq!([thread, page], [250., 0.]);
    assert!(room > 0.);
}

/// A room of three rows. The one between is a post over its thread, and leads the thread.
struct Led {
    room: ListState,
    thread: ListState,
    post: f32,
}

const ABOVE: f32 = 400.;

impl Led {
    fn scroll_to(&self, down: f32, cx: &mut Context<Self>) {
        let rows = [ABOVE, self.post + THREAD, ABOVE];
        self.room.scroll_to(at(down, &rows));
        cx.notify();
    }
}

impl Render for Led {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let block = |height: f32| div().flex_none().w_full().h(px(height));
        let (thread, post) = (self.thread.clone(), self.post);
        let room = gpui_kit::list(self.room.clone(), move |at, _, _| {
            let led = thread.scroll_target();
            let replies = gpui_kit::list(thread.clone(), move |_, _, _| {
                block(REPLY).into_any_element()
            });
            let opened = (div().relative().w_full().flex().flex_col())
                .child(block(post))
                .child(replies.w_full().flex_none().h(px(THREAD)))
                .child(crate::render::wheel::leads(move |_| Some(led)));
            match at {
                1 => opened.into_any_element(),
                _ => block(ABOVE).into_any_element(),
            }
        });
        div().size_full().child(room.size_full())
    }
}

/// What the window holds the room by, which is drawn again alone when it moves, as a network's view
/// is.
struct Around(Entity<Led>);

impl Render for Around {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.0.clone().retained())
    }
}

/// The window draws once after each event, unless several come [at once](Self::moves_at_once).
struct Leading {
    led: Entity<Led>,
    native: VisualTestContext,
}

impl Leading {
    /// The thread stands at its end, and begins `at` in the window.
    fn with(replies: usize, post: f32, at: f32, cx: &mut gpui_kit::TestAppContext) -> Self {
        let rows = |count| ListState::new(count, ListAlignment::Top, px(0.)).measure_all();
        let led = Led {
            room: rows(3),
            thread: rows(replies),
            post,
        };
        let led = cx.update(|cx| cx.new(|_| led));
        let held = led.clone();
        let window = cx.open_window(size(px(WINDOW), px(WINDOW)), move |_, _| Around(held));
        let native = VisualTestContext::from_window(window.into(), cx);
        native.run_until_parked();
        let mut leading = Self { led, native };
        let end = (replies as f32 * REPLY - THREAD).max(0.);
        leading.led.update(&mut leading.native, |led, cx| {
            led.thread.scroll_to(self::at(end, &vec![REPLY; replies]));
            led.scroll_to(ABOVE + post - at, cx);
        });
        leading.native.run_until_parked();
        leading
    }

    /// How far the thread is scrolled, and where in the window its post begins.
    fn stands(&self) -> [f32; 2] {
        self.led.read_with(&self.native, |led, _| {
            let scrolled = |list: &ListState| -list.scroll_px_offset_for_scrollbar().y;
            let post = px(ABOVE) - scrolled(&led.room);
            [scrolled(&led.thread), post].map(f32::from)
        })
    }

    fn hears(&mut self, events: &[(TouchPhase, gpui_kit::ScrollDelta)]) {
        self.native.update(|window, cx| {
            for (touch_phase, delta) in events {
                let event = gpui_kit::ScrollEvent {
                    position: point(px(WINDOW / 2.), px(OVER_THE_THREAD)),
                    delta: *delta,
                    touch_phase: *touch_phase,
                    ..Default::default()
                };
                let _ = window.dispatch_event(event.to_platform_input(), cx);
            }
        });
        self.native.run_until_parked();
    }

    fn moves_at_once(&mut self, steps: &[f32]) {
        let steps = steps.iter().map(|by| point(px(0.), px(*by)));
        let steps = steps.map(|by| (Moved, gpui_kit::ScrollDelta::Pixels(by)));
        self.hears(&steps.collect::<Vec<_>>());
    }

    fn turned(&mut self, lines: f32) -> [f32; 2] {
        self.hears(&[(Moved, gpui_kit::ScrollDelta::Lines(point(0., lines)))]);
        self.stands()
    }

    fn swiped(&mut self, steps: &[f32]) -> Vec<[f32; 2]> {
        self.hears(&[(Started, Default::default())]);
        let stood = steps.iter().map(|by| {
            self.moves_at_once(&[*by]);
            self.stands()
        });
        let stood = stood.collect();
        self.hears(&[(Ended, Default::default())]);
        stood
    }
}

#[gpui_kit::test]
fn a_swipe_up_over_a_thread_brings_its_post_into_sight_and_goes_on_in_the_thread(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(20, 60., 20., cx);
    assert_eq!(thread.stands(), [250., -40.]);
    assert_eq!(
        thread.swiped(&[30., 30., 100., 200., 70.]),
        [[250., -10.], [230., 0.], [130., 0.], [0., 0.], [0., 70.]],
        "the room, by the step that brings the post both, the thread, and the room again"
    );
    let mut thread = Leading::with(20, 60., 20., cx);
    thread.swiped(&[100.]);
    assert_eq!(
        thread.swiped(&[-30., 10., -200.]),
        [[220., 0.], [210., 0.], [250., 0.]],
        "with the post in sight the thread has the swipe"
    );
}

#[gpui_kit::test]
fn a_swipe_down_over_a_thread_moves_the_thread_wherever_its_post_is(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(20, 60., 20., cx);
    thread.swiped(&[90.]);
    assert_eq!(thread.stands(), [200., 0.]);
    let led = thread.led.clone();
    led.update(&mut thread.native, |led, cx| led.scroll_to(ABOVE + 40., cx));
    thread.native.run_until_parked();
    assert_eq!(
        thread.swiped(&[-30., -30., -30.]),
        [[230., -40.], [250., -40.], [250., -70.]]
    );
}

#[gpui_kit::test]
fn a_swipe_that_turns_back_before_the_post_is_in_sight_stays_with_the_room(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(20, 60., 20., cx);
    assert_eq!(
        thread.swiped(&[30., -20., 50.]),
        [[250., -10.], [250., -30.], [230., 0.]]
    );
}

#[gpui_kit::test]
fn steps_that_come_between_two_frames_bring_the_post_no_further_than_into_sight(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(20, 60., 20., cx);
    thread.hears(&[(Started, Default::default())]);
    thread.moves_at_once(&[30., 30., 30.]);
    assert_eq!(thread.stands(), [200., 0.]);
}

#[gpui_kit::test]
fn a_swipe_shown_by_the_room_drawn_alone_brings_the_post_all_the_way(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(20, 60., 20., cx);
    thread.native.update(|_, cx| told::listen(cx));
    told::drawn();
    assert_eq!(
        thread.swiped(&[10., 10., 10., 10., 10.]),
        [
            [250., -30.],
            [250., -20.],
            [250., -10.],
            [250., 0.],
            [240., 0.]
        ]
    );
    let draws = told::drawn();
    assert!(draws.len() >= 5, "{draws:?}");
    assert!(
        draws.iter().all(|draw| draw.whole.is_none()),
        "the window was drawn whole: {draws:?}"
    );
}

#[gpui_kit::test]
fn a_turn_of_the_wheel_over_a_thread_brings_its_post_into_sight_first(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(20, 60., 20., cx);
    assert_eq!(thread.turned(1.), [250., -20.]);
    assert_eq!(thread.turned(3.), [210., 0.], "the rest of a turn");
    assert_eq!(thread.turned(1.), [190., 0.]);
}

#[gpui_kit::test]
fn of_a_post_too_tall_to_stand_over_the_pointer_its_end_is_brought(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(20, 400., 20., cx);
    assert_eq!(thread.stands(), [250., -380.]);
    let foot_at_the_pointer = OVER_THE_THREAD - 400.;
    assert_eq!(
        thread.swiped(&[60., 60., 100.]),
        [
            [250., -320.],
            [230., foot_at_the_pointer],
            [130., foot_at_the_pointer],
        ]
    );
}

#[gpui_kit::test]
fn a_thread_that_shows_all_its_replies_leaves_every_swipe_to_the_room(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(3, 60., 20., cx);
    assert_eq!(
        thread.swiped(&[30., 30., 30.]),
        [[0., -10.], [0., 20.], [0., 50.]]
    );
}

#[gpui_kit::test]
fn a_swipe_the_room_took_brings_no_post_and_goes_on_in_no_thread(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut thread = Leading::with(20, 60., -50., cx);
    assert_eq!(
        thread.swiped(&[30., 30., 100.]),
        [[250., -80.], [250., -50.], [250., 50.]]
    );
}

#[gpui_kit::test]
fn a_finger_over_a_thread_moves_the_thread_wherever_its_post_is(cx: &mut gpui_kit::TestAppContext) {
    crate::contract::testing::touch_first_for_test(true);
    let mut thread = Leading::with(20, 60., 20., cx);
    let at = |y: f32| point(px(WINDOW / 2.), px(y));
    finger(&mut thread.native, Started, at(60.));
    for y in [80., 100., 120., 140.] {
        finger(&mut thread.native, Moved, at(y));
    }
    let [replies, post] = thread.stands();
    finger(&mut thread.native, Ended, at(140.));
    crate::contract::testing::touch_first_for_test(false);
    assert!(replies < 250., "{replies}");
    assert_eq!(post, -40.);
}

/// One scroller in another. Both scroll as `ways` says, and the inner one has 30 pixels to go.
struct Pair {
    inner: ScrollHandle,
    outer: ScrollHandle,
    ways: fn([Scroller; 2]) -> [Scroller; 2],
}
type Scroller = gpui_kit::Stateful<gpui_kit::Div>;

impl Render for Pair {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let sized = |width: f32, height: f32| div().flex_none().w(px(width)).h(px(height));
        let inner = sized(200., 50.).id("inner").child(sized(230., 80.));
        let outer = div().id("outer").flex().size_full();
        let [inner, outer] = (self.ways)([inner, outer]);
        outer
            .track_scroll(&self.outer)
            .child(inner.track_scroll(&self.inner))
            .child(sized(400., 400.))
    }
}

struct Paired {
    native: VisualTestContext,
    scrollers: [ScrollHandle; 2],
}

impl Paired {
    fn scrolls(
        ways: fn([Scroller; 2]) -> [Scroller; 2],
        cx: &mut gpui_kit::TestAppContext,
    ) -> Self {
        let scrollers = [ScrollHandle::new(), ScrollHandle::new()];
        let [inner, outer] = scrollers.clone();
        let pair = Pair { inner, outer, ways };
        let window = cx.open_window(size(px(WINDOW), px(100.)), |_, _| pair);
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        Self { native, scrollers }
    }

    fn scrolled(&mut self, touch_phase: TouchPhase, x: f32, y: f32) -> [(f32, f32); 2] {
        let event = gpui_kit::ScrollEvent {
            position: point(px(20.), px(20.)),
            delta: gpui_kit::ScrollDelta::Pixels(point(px(x), px(y))),
            touch_phase,
            ..Default::default()
        };
        self.native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
            crate::render::draw_frame(window, cx);
        });
        self.scrollers.clone().map(|scroller| {
            let offset = scroller.offset();
            (-f32::from(offset.x), -f32::from(offset.y))
        })
    }
}

#[gpui_kit::test]
fn a_wheel_that_turns_a_strip_sideways_goes_on_in_the_strip_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut strips = Paired::scrolls(|both| both.map(|strip| strip.overflow_x_scroll()), cx);
    assert_eq!(strips.scrolled(Moved, 0., -40.), [(30., 0.), (0., 0.)]);
    assert_eq!(strips.scrolled(Moved, 0., -40.), [(30., 0.), (40., 0.)]);
}

#[gpui_kit::test]
fn a_swipe_that_turns_a_strip_goes_on_only_in_one_that_lets_itself_be_turned(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut strips = Paired::scrolls(|both| both.map(|strip| strip.overflow_x_scroll()), cx);
    strips.scrolled(Started, 0., -40.);
    assert_eq!(strips.scrolled(Moved, 0., -40.), [(30., 0.), (40., 0.)]);
    let restricted = |[inner, outer]: [Scroller; 2]| {
        let outer = outer.overflow_x_scroll().restrict_scroll_to_axis();
        [inner.overflow_x_scroll(), outer]
    };
    let mut strips = Paired::scrolls(restricted, cx);
    strips.scrolled(Started, 0., -40.);
    assert_eq!(strips.scrolled(Moved, 0., -40.), [(30., 0.), (0., 0.)]);
}

#[gpui_kit::test]
fn a_canvas_at_its_end_hands_what_is_around_it_one_axis(cx: &mut gpui_kit::TestAppContext) {
    let canvas = |[mut inner, outer]: [Scroller; 2]| {
        inner.style().allow_concurrent_scroll = Some(true);
        [inner.overflow_scroll(), outer.overflow_scroll()]
    };
    let mut canvas = Paired::scrolls(canvas, cx);
    assert_eq!(
        canvas.scrolled(Started, -10., -40.),
        [(10., 30.), (0., 0.)],
        "the canvas goes both ways at once"
    );
    assert_eq!(canvas.scrolled(Moved, -4., -10.), [(10., 30.), (0., 10.)]);
}

struct FullField {
    tree: Entity<ViewTree>,
    native: VisualTestContext,
}

impl FullField {
    fn in_a_list(cx: &mut gpui_kit::TestAppContext) -> Self {
        cx.update(gpui_kit::init);
        let field = area(
            "draft",
            None,
            "one\ntwo\nthree\nfour\nfive\nsix\nseven\neight",
            div().w_full().max_h(px(60.)).flex_none().style().clone(),
        );
        let mut list = div().w_full().h(px(100.)).flex().flex_col();
        list.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
        let row = |at: usize| {
            let style = div().w_full().h(px(40.)).flex_none().style().clone();
            container_with_style(&format!("row-{at}"), style, [])
        };
        let rows = [field].into_iter().chain((0..6).map(row));
        let root = container_with_style("list", list.style().clone(), rows);
        let window = cx.open_window(size(px(200.), px(100.)), |_, _| ViewTree::new(root));
        let tree = window.root(cx).unwrap();
        let mut native = VisualTestContext::from_window(window.into(), cx);
        native.update(crate::render::draw_frame);
        native.update(|window, cx| {
            let front = wire::WidgetCommand::CursorFront {
                target: vec![named_id("list"), named_id("draft")],
            };
            tree.update(cx, |tree, cx| {
                tree.execute_widget_command(front, window, cx)
            })
            .unwrap();
        });
        native.update(crate::render::draw_frame);
        Self { tree, native }
    }

    fn scrolled(
        &mut self,
        at: f32,
        touch_phase: TouchPhase,
        delta: gpui_kit::ScrollDelta,
    ) -> [Pixels; 2] {
        self.native.update(|window, cx| {
            let event = gpui_kit::ScrollEvent {
                position: point(px(20.), px(at)),
                delta,
                touch_phase,
                ..Default::default()
            };
            let _ = window.dispatch_event(event.to_platform_input(), cx);
            crate::render::draw_frame(window, cx);
        });
        self.native.run_until_parked();
        self.native.update(|window, cx| {
            let fields = &self.tree.read(cx).fields;
            let crate::render::inputs::Engine::Area(state) =
                &fields.values().next().expect("the field").engine
            else {
                unreachable!("a growing field is an area")
            };
            let row = window.find(crate::render::view_id("row-0")).bounds();
            [state.read(cx).scroll_offset().y, row.origin.y]
        })
    }
}

#[gpui_kit::test]
fn a_wheel_over_a_full_field_leaves_the_list_around_it_still(cx: &mut gpui_kit::TestAppContext) {
    let mut full = FullField::in_a_list(cx);
    let mut notch = |at: f32, by: f32| {
        let lines = gpui_kit::ScrollDelta::Lines(point(0., by));
        full.scrolled(at, Moved, lines)
    };
    let [_, still] = notch(20., 0.);
    let [field, list] = notch(20., -1.);
    assert!(field < px(0.), "the field under the wheel moves");
    assert_eq!(list, still, "and the list around it does not");
    let [after, list] = notch(80., -1.);
    assert_eq!(after, field);
    assert!(list < still, "beside the field the list moves");
}

#[gpui_kit::test]
fn a_swipe_over_a_field_at_its_end_goes_on_in_the_list_around_it(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut full = FullField::in_a_list(cx);
    let mut swipe = |phase: TouchPhase, by: f32| {
        let pixels = gpui_kit::ScrollDelta::Pixels(point(px(0.), px(by)));
        full.scrolled(20., phase, pixels)
    };
    let [_, still] = swipe(Started, 0.);
    let [end, list] = swipe(Moved, -500.);
    assert!(end < px(0.), "the field goes to its end");
    assert_eq!(list, still);
    assert_eq!(swipe(Moved, -10.), [end, still - px(10.)]);
}
