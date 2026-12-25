//! A seat beside its window's history, as a shell holds them: a page left by a link, one left by the
//! reader's own press and one left by Back each stand where they were left as the reader returns to them.
use super::super::first_frame_tests::{Opened, frames_in_order, open, ticks_of};
use super::super::*;
use super::*;
use crate::history::{Arrival, History, Return};
use crate::perf::draws::told::{drawn_for, listen};
use crate::runtime::{Topic, Turn};
use gpui_kit::{InputEvent as _, Styled as _, TestAppContext, VisualTestContext, div, px};
use std::cell::RefCell;
use std::rc::Rc;

fn container(key: &str, style: gpui_kit::StyleRefinement, children: Vec<wire::Node>) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(key.into())),
        style: crate::render::test_style(style),
        interactivity: Default::default(),
        children,
    })
}

fn page(height: f32, step: Option<Navigation>) -> wire::Frame {
    page_of("page", height, step)
}

fn page_of(key: &str, height: f32, step: Option<Navigation>) -> wire::Frame {
    let rows = div().w_full().flex_none().h(px(height)).style().clone();
    let mut scroller = div().size_full().flex().flex_col();
    scroller.style().overflow.y = Some(gpui_kit::Overflow::Scroll);
    let rows = vec![container("rows", rows, Vec::new())];
    let names = |step| wire::Request {
        id: 7,
        kind: "host.navigate".into(),
        payload: wire::encode(&step),
    };
    wire::Frame {
        root: Some(container(key, scroller.style().clone(), rows)),
        requests: step.map(names).into_iter().collect(),
        ..Default::default()
    }
}

struct Desk {
    network: Arc<crate::runtime::Network>,
    program: &'static str,
    seat: Entity<Seat>,
    mounted: Arc<Mutex<Mounted>>,
    window: Rc<RefCell<History>>,
    native: VisualTestContext,
    _told: gpui_kit::Subscription,
}

impl Desk {
    fn open(cx: &mut TestAppContext, program: &'static str, frames: &[wire::Frame]) -> Self {
        let network = crate::runtime::Network::new();
        frames_in_order(&network, program, 320, frames);
        let (seat, _, mounted, Opened { mut native, .. }) = open(&network, cx, program);
        match &mut lock(&mounted).slot {
            Slot::Ready(view) => {
                view.listing
                    .capabilities
                    .push(wire::methods::Capability::Host);
                view.subscribers.add(Topic::Session, 97);
                view.subscribers.add(Topic::Route, 98);
                view.subscribers.add(Topic::Return, 99);
            }
            _ => panic!("not seated"),
        }
        let instance = seat.read_with(&native, |seat, _| seat.instance());
        let window = Rc::new(RefCell::new(History::default()));
        window.borrow_mut().arrive(instance, Arrival::Front);
        window.borrow_mut().replace(instance, b"one".to_vec());
        let told = window.clone();
        let _told = native.update(|_, cx| {
            cx.subscribe(&seat, move |seat, Turn(intents), cx| {
                let mut window = told.borrow_mut();
                for intent in intents {
                    match intent {
                        Intent::Left(stood) => window.left_at(instance, stood.clone()),
                        Intent::Navigate(Navigation::Visit(at)) => {
                            window.visit(instance, at.clone())
                        }
                        Intent::Navigate(Navigation::Replace(at)) => {
                            if let Some(stood) = window.replace(instance, at.clone()) {
                                seat.update(cx, |seat, cx| seat.stepped_back_to(stood, cx));
                            }
                        }
                        _ => {}
                    }
                }
            })
        });
        let mut desk = Self {
            network,
            program,
            seat,
            mounted,
            window,
            native,
            _told,
        };
        desk.draws();
        desk
    }

    fn draws(&mut self) {
        for _ in 0..3 {
            self.native.update(|window, cx| window.draw(cx).clear(cx));
            self.native.run_until_parked();
        }
    }

    fn instance(&self) -> u64 {
        self.seat.read_with(&self.native, |seat, _| seat.instance())
    }

    fn reader_scrolls_by(&mut self, y: f32) {
        let event = gpui_kit::ScrollEvent {
            position: gpui_kit::point(px(200.), px(150.)),
            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(y))),
            ..Default::default()
        };
        self.native.update(|window, cx| {
            let _ = window.dispatch_event(event.to_platform_input(), cx);
        });
        self.draws();
    }

    fn follows_a_link(&mut self, route: &str) {
        let instance = self.instance();
        self.window.borrow_mut().arrive(instance, Arrival::Link);
        crate::runtime::route_to(&self.network, self.program, instance, route.into());
        self.draws();
    }

    fn hears_an_answer(&mut self, answer: &str) {
        let props = crate::runtime::props(true, answer, "", None, "");
        self.seat
            .update(&mut self.native, |seat, cx| seat.set_props(props, cx));
        self.draws();
    }

    fn goes_back(&mut self) -> Vec<u8> {
        let back = self.window.borrow_mut().back();
        let place = self.is_led_to(back);
        self.draws();
        place
    }

    fn goes_forward(&mut self) -> Vec<u8> {
        let forward = self.window.borrow_mut().forward();
        let place = self.is_led_to(forward);
        self.draws();
        place
    }

    fn is_led_to(&mut self, led: Return) -> Vec<u8> {
        let instance = self.instance();
        let Return::Restore(seat, place) = led else {
            panic!("no place of this seat to return to: {led:?}")
        };
        assert_eq!(seat, instance);
        let stood = self.window.borrow().stood();
        let to = place.clone();
        crate::runtime::return_to(&self.network, self.program, instance, to, stood);
        place
    }

    fn stands(&self) -> Option<f32> {
        self.seat.read_with(&self.native, |seat, cx| {
            let page = [wire::ElementIdWire::Name("page".into())];
            seat.tree()?.read(cx).scrolled_for_test(&page)
        })
    }
}

fn visit(place: &[u8]) -> Option<Navigation> {
    Some(Navigation::Visit(place.to_vec()))
}

fn replace(place: &[u8]) -> Option<Navigation> {
    Some(Navigation::Replace(place.to_vec()))
}

#[gpui_kit::test]
fn the_draw_of_another_page_is_told_apart_from_a_change_in_it(cx: &mut TestAppContext) {
    cx.update(listen);
    let frames = [page(2000., None), page(500., None), page(400., None)];
    let mut desk = Desk::open(cx, "visits-drawn", &frames);
    drawn_for("open");
    desk.follows_a_link("two");
    assert!(!drawn_for("open").is_empty(), "the link's page");
    desk.hears_an_answer("more");
    assert_eq!(ticks_of(&desk.mounted), 3);
    assert!(!drawn_for("program").is_empty(), "what came into it");
}

#[gpui_kit::test]
fn back_from_a_link_stands_the_page_where_the_link_was_pressed(cx: &mut TestAppContext) {
    let frames = [
        page(2000., None),
        page(500., visit(b"two")),
        page(2000., replace(b"one")),
    ];
    let mut desk = Desk::open(cx, "visits-link", &frames);
    desk.reader_scrolls_by(-700.);
    assert_eq!(desk.stands(), Some(-700.));
    desk.follows_a_link("two");
    assert_eq!(ticks_of(&desk.mounted), 2, "the link's page");
    assert_eq!(desk.stands(), Some(-200.), "a shorter page, at its end");
    assert_eq!(desk.goes_back(), b"one");
    assert_eq!(ticks_of(&desk.mounted), 3, "the page returned to");
    assert_eq!(desk.stands(), Some(-700.));
}

#[gpui_kit::test]
fn a_link_s_page_drawn_before_it_names_its_place_takes_nothing_from_the_one_left(
    cx: &mut TestAppContext,
) {
    let frames = [
        page(2000., None),
        page(500., None),
        page(500., None),
        page(500., visit(b"two")),
        page(2000., replace(b"one")),
    ];
    let mut desk = Desk::open(cx, "visits-late", &frames);
    desk.reader_scrolls_by(-700.);
    for press in ["the link", "the link, pressed again"] {
        desk.follows_a_link("two");
        assert_eq!(desk.stands(), Some(-200.), "{press}: drawn, not named yet");
    }
    desk.hears_an_answer("named");
    assert_eq!(ticks_of(&desk.mounted), 4, "its place is named");
    assert_eq!(desk.goes_back(), b"one");
    assert_eq!(desk.stands(), Some(-700.));
}

#[gpui_kit::test]
fn a_link_that_led_nowhere_takes_nothing_from_where_the_next_is_pressed(cx: &mut TestAppContext) {
    let frames = [
        page(2000., None),
        page(2000., None),
        page(500., visit(b"two")),
        page(2000., replace(b"one")),
    ];
    let mut desk = Desk::open(cx, "visits-nowhere", &frames);
    desk.reader_scrolls_by(-300.);
    desk.follows_a_link("one");
    assert_eq!(desk.stands(), Some(-300.), "the page it was pressed in");
    desk.reader_scrolls_by(-400.);
    desk.follows_a_link("two");
    assert_eq!(desk.goes_back(), b"one");
    assert_eq!(desk.stands(), Some(-700.));
}

#[gpui_kit::test]
fn a_reader_who_scrolls_while_a_link_is_on_its_way_returns_to_where_they_went(
    cx: &mut TestAppContext,
) {
    let frames = [
        page(2000., None),
        page(2000., None),
        page(500., visit(b"two")),
        page(2000., replace(b"one")),
    ];
    let mut desk = Desk::open(cx, "visits-slow", &frames);
    desk.follows_a_link("two");
    desk.reader_scrolls_by(-400.);
    desk.hears_an_answer("arrived");
    assert_eq!(desk.goes_back(), b"one");
    assert_eq!(desk.stands(), Some(-400.));
}

#[gpui_kit::test]
fn a_page_opened_over_another_and_closed_by_its_view_uncovers_it_where_it_was_left(
    cx: &mut TestAppContext,
) {
    let frames = [
        page(2000., None),
        page_of("commit", 500., visit(b"two")),
        page(2000., replace(b"one")),
    ];
    let mut desk = Desk::open(cx, "visits-closed", &frames);
    desk.reader_scrolls_by(-700.);
    desk.hears_an_answer("opened");
    assert_eq!(desk.stands(), None, "the page over it");
    desk.hears_an_answer("closed");
    assert_eq!(ticks_of(&desk.mounted), 3);
    assert_eq!(desk.stands(), Some(-700.));
}

#[gpui_kit::test]
fn forward_stands_the_page_back_left_where_it_was_left(cx: &mut TestAppContext) {
    let frames = [
        page(2000., None),
        page(2000., visit(b"two")),
        page(2000., replace(b"one")),
        page(2000., replace(b"two")),
        page(2000., replace(b"one")),
    ];
    let mut desk = Desk::open(cx, "visits-forward", &frames);
    desk.reader_scrolls_by(-700.);
    desk.follows_a_link("two");
    desk.reader_scrolls_by(400.);
    assert_eq!(
        desk.stands(),
        Some(-300.),
        "read on from where the link left it"
    );
    assert_eq!(desk.goes_back(), b"one");
    assert_eq!(desk.stands(), Some(-700.));
    assert_eq!(desk.goes_forward(), b"two");
    assert_eq!(desk.stands(), Some(-300.));
    assert_eq!(desk.goes_back(), b"one");
    assert_eq!(desk.stands(), Some(-700.));
}

#[gpui_kit::test]
fn a_page_its_view_closed_is_gone_forward_to_where_it_was_left(cx: &mut TestAppContext) {
    let frames = [
        page(2000., None),
        page(2000., visit(b"two")),
        page(2000., replace(b"one")),
        page(2000., replace(b"two")),
    ];
    let mut desk = Desk::open(cx, "visits-closed-forward", &frames);
    desk.hears_an_answer("opened");
    desk.reader_scrolls_by(-500.);
    desk.hears_an_answer("closed");
    assert!(!desk.window.borrow().leads_back());
    desk.reader_scrolls_by(300.);
    assert_eq!(desk.goes_forward(), b"two");
    assert_eq!(desk.stands(), Some(-500.));
}

#[gpui_kit::test]
fn the_place_a_view_shows_as_it_is_returned_there_takes_no_step(cx: &mut TestAppContext) {
    let frames = [
        page(2000., None),
        page(2000., visit(b"two")),
        page(2000., visit(b"three")),
        page(2000., replace(b"one")),
        page(2000., replace(b"two")),
    ];
    let mut desk = Desk::open(cx, "visits-quick", &frames);
    desk.follows_a_link("two");
    desk.follows_a_link("three");
    let first = desk.window.borrow_mut().back();
    assert_eq!(first, Return::Restore(desk.instance(), b"two".to_vec()));
    assert_eq!(desk.goes_back(), b"one");
    let instance = desk.instance();
    let second = desk.window.borrow_mut().forward();
    desk.is_led_to(second);
    let third = desk.window.borrow_mut().forward();
    assert_eq!(third, Return::Restore(instance, b"three".to_vec()));
    desk.draws();
    assert_eq!(ticks_of(&desk.mounted), 5, "the view shows two, late");
    assert_eq!(
        desk.window.borrow().place_of(instance),
        Some(b"three".to_vec())
    );
    assert_eq!(
        desk.window.borrow_mut().back(),
        Return::Restore(instance, b"two".to_vec())
    );
}
