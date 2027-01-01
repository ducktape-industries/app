//! What is drawn of a view on its way. It does as Chat, Files and Pages do: it hears where to go, and
//! keeps its home up until it has read the place.
use super::super::awaited::Awaited;
use super::super::first_frame_tests::{Opened, frames_in_order, open};
use super::super::*;
use super::*;
use crate::history::Stood;
use crate::runtime::kernel::{asked_for_test, writes_for_test};
use crate::runtime::{Network, Topic, return_to, route_to};
use gpui_kit::{Entity, Styled as _, TestAppContext, VisualTestContext, div};
use std::cell::RefCell;
use std::rc::Rc;

fn marks_as_read_still(page: &str) -> wire::Frame {
    let mut frame = shows(page, None);
    if let Some(wire::Node::Container(page)) = &mut frame.root {
        page.interactivity = Some(Box::new(wire::Interactivity {
            aria: wire::Aria {
                busy: true,
                ..Default::default()
            },
            ..Default::default()
        }));
    }
    frame
}

fn shows(page: &str, step: Option<Navigation>) -> wire::Frame {
    let names = |step| wire::Request {
        id: 7,
        kind: "host.navigate".into(),
        payload: wire::encode(&step),
    };
    wire::Frame {
        root: Some(wire::Node::Container(view_wire::ContainerNode {
            id: Some(wire::ElementIdWire::Name(page.into())),
            style: crate::render::test_style(div().size_full().style().clone()),
            interactivity: Default::default(),
            children: Vec::new(),
        })),
        requests: step.map(names).into_iter().collect(),
        ..Default::default()
    }
}

struct Screen {
    network: Arc<Network>,
    program: &'static str,
    seat: Entity<Seat>,
    mounted: Arc<Mutex<Mounted>>,
    drawn: Rc<RefCell<Vec<(u64, u64)>>>,
    native: VisualTestContext,
}

impl Screen {
    /// Its view was drawn at its home, asked something there that nobody answers, and draws `frames`
    /// from its second tick on.
    fn at_home(
        cx: &mut TestAppContext,
        program: &'static str,
        frames: impl IntoIterator<Item = wire::Frame>,
    ) -> Self {
        let network = Network::new();
        let mut all = vec![shows("home", None)];
        all.extend(frames);
        frames_in_order(&network, program, 320, &all);
        let (seat, drawn, mounted, Opened { native, .. }) = open(&network, cx, program);
        match &mut lock(&mounted).slot {
            Slot::Ready(view) => {
                let capabilities = &mut view.listing.capabilities;
                capabilities.push(wire::methods::Capability::Host);
                view.subscribers.add(Topic::Route, 98);
                view.subscribers.add(Topic::Return, 99);
            }
            _ => panic!("not seated"),
        }
        let screen = Self {
            network,
            program,
            seat,
            mounted,
            drawn,
            native,
        };
        drop(screen.asks(8));
        assert_eq!(screen.ticks_drawn(), [1]);
        screen
    }

    /// What its view asks and waits for: the answer comes as it is called.
    fn asks(&self, id: u64) -> impl FnOnce() + use<> {
        let mut locked = lock(&self.mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("not seated");
        };
        let says = asked_for_test(view, id);
        move || says(Ok(Vec::new()))
    }

    fn still_writes(&self, id: u64) {
        let mut locked = lock(&self.mounted);
        let Slot::Ready(view) = &mut locked.slot else {
            panic!("not seated");
        };
        writes_for_test(view, id);
    }

    fn is_sent(&mut self, until: Until, to: impl FnOnce(&Network, &'static str, u64)) {
        let (network, program) = (&self.network, self.program);
        self.seat.update(&mut self.native, |seat, cx| {
            to(network, program, seat.instance());
            seat.goes_elsewhere(until, cx);
        });
    }

    fn goes_on(&mut self) {
        self.native.run_until_parked();
    }

    fn is_out_of_sight(&mut self, hidden: bool) {
        let placed = Placed {
            hidden,
            ..Placed::default()
        };
        self.seat
            .update(&mut self.native, |seat, cx| seat.set_placed(placed, cx));
        self.goes_on();
    }

    fn is_on_its_way(&self) -> bool {
        let loads = |seat: &Seat| seat.standin().is_some_and(|standin| standin.loads());
        self.seat.read_with(&self.native, |seat, _| loads(seat))
    }

    fn has_come(&self) -> bool {
        self.seat.read_with(&self.native, |seat, _| seat.has_come())
    }

    fn goes_before_what_nobody_opened(&self) -> bool {
        Awaited::is_held_on(&self.network)
    }

    /// The tick each drawing of it was of.
    fn ticks_drawn(&self) -> Vec<u64> {
        let mut ticks: Vec<u64> = self.drawn.borrow().iter().map(|(tick, _)| *tick).collect();
        ticks.dedup();
        ticks
    }
}

fn a_room(network: &Network, program: &'static str, instance: u64) {
    route_to(network, program, instance, "room".into());
}

#[gpui_kit::test]
fn a_screen_that_comes_in_is_drawn_once_its_view_names_the_place(cx: &mut TestAppContext) {
    let room = Navigation::Visit(b"room".to_vec());
    let frames = [
        shows("home", None),
        shows("home", None),
        shows("room", Some(room)),
        shows("room", None),
    ];
    let mut screen = Screen::at_home(cx, "way-names-the-place-test", frames);
    screen.is_sent(Until::ItStandsThere, a_room);
    let read = screen.asks(9);
    screen.goes_on();
    assert!(screen.is_on_its_way(), "it reads the room, its home up");
    screen.is_sent(Until::ItStandsThere, a_room);
    screen.goes_on();
    assert!(screen.is_on_its_way(), "sent there again as it reads");
    drop(screen.asks(10));
    read();
    screen.goes_on();
    assert!(!screen.is_on_its_way(), "what the room shows is read there");
    let drawn = screen.ticks_drawn();
    assert!(drawn.starts_with(&[1, 4]), "{drawn:?}");
}

/// As Chat does: it names the room in the tick it hears of it, which comes before its pane is drawn.
#[gpui_kit::test]
fn a_view_that_goes_there_out_of_sight_is_there_once_it_draws(cx: &mut TestAppContext) {
    let room = Navigation::Visit(b"room".to_vec());
    let frames = [
        shows("home", Some(room)),
        shows("home", None),
        shows("room", None),
    ];
    let mut screen = Screen::at_home(cx, "way-out-of-sight-test", frames);
    screen.is_out_of_sight(true);
    screen.is_sent(Until::ItStandsThere, a_room);
    screen.goes_on();
    assert!(screen.is_on_its_way(), "what it drew last is its home");
    drop(screen.asks(9));
    screen.is_out_of_sight(false);
    assert!(!screen.is_on_its_way(), "what the room shows is read there");
    assert_eq!(screen.ticks_drawn(), [1, 4]);
}

#[gpui_kit::test]
fn a_view_that_has_not_ended_its_frame_is_still_on_its_way(cx: &mut TestAppContext) {
    let busy = wire::Frame {
        busy: true,
        ..shows("home", None)
    };
    let mut screen = Screen::at_home(cx, "way-busy-test", [busy, shows("room", None)]);
    screen.is_sent(Until::ItStandsThere, a_room);
    screen.goes_on();
    assert!(!screen.is_on_its_way());
    assert_eq!(screen.ticks_drawn(), [1, 3], "it asks for the room next");
}

#[gpui_kit::test]
fn a_place_without_a_name_is_reached_as_nothing_more_is_read(cx: &mut TestAppContext) {
    let home = Navigation::Replace(b"home".to_vec());
    let frames = [
        shows("home", Some(home)),
        shows("home", None),
        shows("gone", None),
    ];
    let mut screen = Screen::at_home(cx, "way-without-a-name-test", frames);
    screen.is_sent(Until::ItStandsThere, a_room);
    let read = screen.asks(9);
    screen.goes_on();
    assert!(screen.is_on_its_way(), "it named where it comes from");
    read();
    screen.goes_on();
    assert!(!screen.is_on_its_way());
    assert_eq!(screen.ticks_drawn(), [1, 4]);
}

#[gpui_kit::test]
fn a_screen_back_at_a_place_is_drawn_once_its_view_names_that_one(cx: &mut TestAppContext) {
    let room = Navigation::Replace(b"room".to_vec());
    let frames = [shows("room", Some(room)), shows("room", None)];
    let mut screen = Screen::at_home(cx, "way-back-at-a-place-test", frames);
    screen.is_sent(Until::ItStandsThere, |network, program, instance| {
        return_to(
            network,
            program,
            instance,
            b"room".to_vec(),
            Stood::default(),
        );
    });
    drop(screen.asks(9));
    screen.goes_on();
    assert!(!screen.is_on_its_way());
    let drawn = screen.ticks_drawn();
    assert!(drawn.starts_with(&[1, 2]), "{drawn:?}");
}

#[gpui_kit::test]
fn a_frame_is_drawn_once_its_view_heard_where_to_go(cx: &mut TestAppContext) {
    let mut screen = Screen::at_home(cx, "way-in-a-frame-test", [shows("room", None)]);
    screen.is_sent(Until::ItHeardWhere, a_room);
    assert!(screen.is_on_its_way());
    drop(screen.asks(9));
    screen.goes_on();
    assert!(!screen.is_on_its_way(), "it says itself that it reads");
    assert_eq!(screen.ticks_drawn(), [1, 2]);
}

#[gpui_kit::test]
fn a_screen_has_come_once_its_view_has_read_all_it_shows(cx: &mut TestAppContext) {
    let room = Navigation::Visit(b"room".to_vec());
    let frames = [
        shows("room", Some(room)),
        shows("room", None),
        shows("room", None),
    ];
    let mut screen = Screen::at_home(cx, "way-reads-all-test", frames);
    assert!(screen.has_come(), "its home, before it asked for more");
    screen.is_sent(Until::ItStandsThere, a_room);
    assert!(!screen.has_come());
    let read = screen.asks(9);
    screen.goes_on();
    assert!(!screen.is_on_its_way(), "it named the room");
    assert!(
        !screen.has_come(),
        "what is in the room is still to be read"
    );
    read();
    screen.goes_on();
    assert!(
        screen.has_come(),
        "what it asked at home is no part of the room"
    );
}

#[gpui_kit::test]
fn a_screen_goes_before_what_nobody_opened_while_somebody_waits_for_it(cx: &mut TestAppContext) {
    let room = Navigation::Visit(b"room".to_vec());
    let frames = [
        shows("room", Some(room)),
        shows("room", None),
        shows("room", None),
    ];
    let mut screen = Screen::at_home(cx, "way-goes-first-test", frames);
    assert!(!screen.goes_before_what_nobody_opened(), "its home stands");
    screen.is_sent(Until::ItStandsThere, a_room);
    let read = screen.asks(9);
    screen.goes_on();
    assert!(screen.goes_before_what_nobody_opened());
    screen.is_out_of_sight(true);
    assert!(
        !screen.goes_before_what_nobody_opened(),
        "nobody looks at it"
    );
    screen.is_out_of_sight(false);
    assert!(screen.goes_before_what_nobody_opened());
    read();
    screen.goes_on();
    assert!(!screen.goes_before_what_nobody_opened(), "it has come");
}

#[gpui_kit::test]
fn a_screen_has_come_as_its_view_marks_no_part_of_it_as_read_still(cx: &mut TestAppContext) {
    let frames = [marks_as_read_still("room"), shows("room", None)];
    let mut screen = Screen::at_home(cx, "way-marks-what-it-reads-test", frames);
    screen.is_sent(Until::ItHeardWhere, a_room);
    screen.goes_on();
    assert!(!screen.is_on_its_way());
    assert!(!screen.has_come(), "its view says that it still reads");
    let read = screen.asks(9);
    drop(screen.asks(10));
    read();
    screen.goes_on();
    assert!(screen.has_come(), "what it reads yet it marks nowhere");
}

#[gpui_kit::test]
fn a_screen_has_come_before_what_its_view_writes_is_kept(cx: &mut TestAppContext) {
    let mut screen = Screen::at_home(cx, "way-writes-on-test", [shows("room", None)]);
    screen.is_sent(Until::ItHeardWhere, a_room);
    screen.still_writes(9);
    screen.goes_on();
    assert!(screen.has_come());
}
