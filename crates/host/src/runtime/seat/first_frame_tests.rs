//! A view's first frame, in the seat harness: what the view knew when it
//! drew it. Every test logs the view's `ticks` and `frame_rev` at each
//! render of its tree (`render::Drawn`), so "which frame was drawn, and
//! when" is read off the log, not reasoned, and reads the events each
//! tick carried (`View::ticked_with`).
use super::*;
use gpui_kit::{
    Entity, IntoElement, ParentElement as _, Render, Styled as _, Subscription, TestAppContext,
    VisualTestContext, div, px, size,
};
use std::cell::RefCell;
use std::rc::Rc;

fn instance() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

type DrawnLog = Rc<RefCell<Vec<(u64, u64)>>>;

const WINDOW: (f32, f32) = (400., 300.);

struct Root {
    seat: Entity<Seat>,
    mounted: Arc<Mutex<Mounted>>,
    drawn: DrawnLog,
    _watch: Subscription,
    _hears: Subscription,
}

impl Render for Root {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let seat = self.seat.read(cx);
        if let Slot::Ready(view) = &lock(&self.mounted).slot
            && seat.tree().is_some()
            && seat.standin().is_none()
        {
            self.drawn.borrow_mut().push((view.ticks, view.frame_rev));
        }
        let body = match (seat.standin(), seat.tree()) {
            (Some(standin), _) => standin.element(self.seat.clone(), cx),
            (None, Some(tree)) => gpui_kit::AnyView::from(tree)
                .cached(gpui_kit::StyleRefinement::default().size_full())
                .into_any_element(),
            (None, None) => div().size_full().into_any_element(),
        };
        div().size_full().child(body)
    }
}

pub(super) fn open(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
) -> (Entity<Seat>, DrawnLog, Arc<Mutex<Mounted>>, Opened) {
    open_in(network, cx, program, Some(WINDOW), None, false)
}

pub(super) fn open_in(
    network: &std::sync::Arc<crate::runtime::Network>,
    cx: &mut TestAppContext,
    program: &'static str,
    body: Option<(f32, f32)>,
    route: Option<&str>,
    card: bool,
) -> (Entity<Seat>, DrawnLog, Arc<Mutex<Mounted>>, Opened) {
    cx.update(gpui_kit::init);
    let drawn: DrawnLog = Default::default();
    let log = drawn.clone();
    let told: Rc<RefCell<Vec<Intent>>> = Default::default();
    let tells = told.clone();
    let window = cx.open_window(size(px(WINDOW.0), px(WINDOW.1)), |window, cx| {
        let placed = Placed {
            card,
            ..Placed::default()
        };
        let seat = cx.new(|cx| Seat::at(network.clone(), program, instance(), placed, cx));
        let key = seat.read(cx);
        let mounted = network.seats.lock().unwrap()[&(key.program(), key.instance())].clone();
        if let Some(route) = route {
            crate::runtime::route_to(network, program, key.instance(), route.to_owned());
        }
        seat.update(cx, |seat, cx| {
            seat.place(window.window_handle(), body, true, cx);
        });
        Root {
            seat: seat.clone(),
            mounted,
            drawn: log,
            _watch: cx.observe(&seat, |_, _, cx| cx.notify()),
            _hears: cx.subscribe(&seat, move |_, _, turn: &crate::runtime::Turn, _| {
                tells.borrow_mut().extend(turn.0.iter().cloned())
            }),
        }
    });
    let root = window.root(cx).unwrap();
    let (seat, mounted) = root.read_with(cx, |root, _| (root.seat.clone(), root.mounted.clone()));
    let handle: gpui_kit::AnyWindowHandle = window.into();
    let native = VisualTestContext::from_window(handle, cx);
    native.run_until_parked();
    let opened = Opened {
        native,
        handle,
        told,
    };
    (seat, drawn, mounted, opened)
}

pub(super) struct Opened {
    pub(super) native: VisualTestContext,
    handle: gpui_kit::AnyWindowHandle,
    told: Rc<RefCell<Vec<Intent>>>,
}

pub(super) fn ticks_of(mounted: &Mutex<Mounted>) -> u64 {
    match &lock(mounted).slot {
        Slot::Ready(view) => view.ticks,
        _ => panic!("not seated"),
    }
}

fn ticked_with(mounted: &Mutex<Mounted>) -> Vec<Vec<wire::Event>> {
    match &lock(mounted).slot {
        Slot::Ready(view) => view.ticked_with.clone(),
        _ => panic!("not seated"),
    }
}

type Facts = (Option<bool>, Option<(f32, f32)>, Option<i32>, Option<bool>);

fn facts(events: &[wire::Event]) -> Facts {
    let mut facts = (None, None, None, None);
    for event in events {
        match event {
            wire::Event::Theme { dark, .. } => facts.0 = Some(*dark),
            wire::Event::Viewport { width, height, .. } => facts.1 = Some((*width, *height)),
            wire::Event::Offset { minutes } => facts.2 = Some(*minutes),
            wire::Event::Pointer { touch } => facts.3 = Some(*touch),
            _ => {}
        }
    }
    facts
}

pub(super) fn frames_in_order(
    network: &std::sync::Arc<crate::runtime::Network>,
    program: &'static str,
    min_width: u32,
    frames: &[wire::Frame],
) {
    let code = crate::runtime::view::prepared_for_test(frames_wat(frames));
    crate::runtime::seat_code_for_test(network, program, min_width, code);
}

fn full(root: wire::Node) -> wire::Frame {
    wire::Frame {
        root: Some(root),
        ..Default::default()
    }
}

fn boxed(key: &str) -> wire::Node {
    wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name(key.into())),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Default::default(),
        children: Vec::new(),
    })
}

#[gpui_kit::test]
fn a_views_first_tick_carries_the_hosts_facts(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-facts-test";
    frames_in_order(&network, PROGRAM, 320, &[full(boxed("card"))]);
    let (seat, drawn, mounted, opened) = open(&network, cx, PROGRAM);
    let Opened {
        mut native, handle, ..
    } = opened;
    native.run_until_parked();
    assert_eq!(*drawn.borrow(), vec![(1, 1)]);
    let ticks = ticked_with(&mounted);
    assert_eq!(ticks.len(), 1);
    assert!(!ticks[0].contains(&wire::Event::InCard));
    let (theme, viewport, offset, touch) = facts(&ticks[0]);
    assert!(theme.is_some(), "the theme: {:?}", ticks[0]);
    assert_eq!(viewport, Some(WINDOW), "the body: {:?}", ticks[0]);
    assert_eq!(offset, Some(crate::runtime::kernel::offset_minutes()));
    assert_eq!(touch, Some(false), "the pointer: {:?}", ticks[0]);

    seat.update(&mut native, |seat, cx| {
        seat.place(handle, Some((420., WINDOW.1)), true, cx)
    });
    native.run_until_parked();
    let ticks = ticked_with(&mounted);
    assert_eq!(ticks.len(), 2, "the resize ticked the view once");
    assert_eq!(
        ticks[1],
        [wire::Event::Viewport {
            width: 420.,
            height: WINDOW.1,
            rem: 16.,
        }],
        "the new body, and nothing that did not move"
    );
}

#[gpui_kit::test]
fn a_card_knows_its_frame_before_it_draws_and_only_once(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-in-card";
    frames_in_order(&network, PROGRAM, 640, &[full(boxed("card"))]);
    let (seat, _, mounted, opened) = open_in(&network, cx, PROGRAM, Some(WINDOW), None, true);
    let Opened {
        mut native, handle, ..
    } = opened;
    seat.update(&mut native, |seat, cx| {
        assert_eq!(seat.framed().layout, wire::methods::FrameLayout::Fit);
        seat.place(handle, Some((420., WINDOW.1)), true, cx);
    });
    native.run_until_parked();
    let ticks = ticked_with(&mounted);
    assert_eq!(facts(&ticks[0]).1, Some(WINDOW));
    assert!(ticks[0].contains(&wire::Event::InCard));
    assert_eq!(facts(&ticks[1]).1, Some((420., WINDOW.1)));
    assert!(!ticks[1].contains(&wire::Event::InCard));
}

#[gpui_kit::test]
fn closing_a_card_opened_by_route_leaves_no_state_for_the_list(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "closed-card-over-list";
    lock(&network.connection).chain = "closed-card-over-list-net".into();
    crate::contract::testing::snapshot_to_disk_for_test(true);
    let home = hearing_routes(full(boxed("list")));
    frames_in_order(&network, PROGRAM, 320, &[home, full(boxed("invite"))]);
    crate::runtime::declare_for_test(&network, PROGRAM, &[wire::methods::Capability::Host]);
    let opened = open_in(&network, cx, PROGRAM, Some(WINDOW), Some("invite"), true);
    let (seat, drawn, _, Opened { mut native, .. }) = opened;
    assert_eq!(*drawn.borrow(), vec![(2, 2)]);
    let on = lock(&network.connection).clone();
    assert!(crate::runtime::left::located(&on, PROGRAM, "", &None).is_some());
    let _ = seat.update(&mut native, |seat, cx| seat.hide(cx));
    native.run_until_parked();
    let opens_on_card = crate::runtime::left::waits(&on, PROGRAM, 999, &None);
    crate::contract::testing::snapshot_to_disk_for_test(false);
    assert!(!opens_on_card, "the list would open on the dismissed card");
}

pub(super) fn hearing_routes(frame: wire::Frame) -> wire::Frame {
    wire::Frame {
        requests: vec![wire::Request {
            id: 1,
            kind: "host.route".into(),
            payload: wire::encode(&()),
        }],
        ..frame
    }
}

pub(super) fn give_wat(network: &Network, program: &'static str, wat: &str) {
    let manifest = crate::runtime::view::manifest_section_for_test(&[("capabilities", "host,")]);
    let wasm = wat::parse_str(wat.replacen("(module", &format!("(module {manifest}"), 1)).unwrap();
    network.give(program, wasm.into());
}

pub(super) fn press_retry(native: &mut VisualTestContext) {
    use gpui_kit::test::TestWindowExt as _;
    native.update(|window, cx| window.click("view-retry", cx));
    native.run_until_parked();
}

fn heard(mounted: &Mutex<Mounted>, subscription: u64, payload: &[u8]) -> bool {
    ticked_with(mounted).iter().flatten().any(|event| {
        matches!(event, wire::Event::Response {id, result: Ok(bytes), ..} if *id == subscription && bytes == payload)
    })
}

#[gpui_kit::test]
fn try_again_reopens_the_place_of_the_stopped_view(cx: &mut TestAppContext) {
    let network = Network::new();
    const PROGRAM: &str = "retry-at-its-place";
    const PLACE: &str = "new-tab";
    let home = asking(hearing_routes(full(boxed("home"))), 9, "host.return");
    let page = saying(full(boxed("at-place")), 10, "host.showing", PLACE);
    let frames = [home, page, full(boxed("at-place"))];
    give_wat(&network, PROGRAM, &frames_wat(&frames));
    let (seat, drawn, mounted, Opened { mut native, .. }) =
        open_in(&network, cx, PROGRAM, Some(WINDOW), Some(PLACE), false);
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    let route = wire::encode(&PLACE.to_owned());
    assert!(heard(&mounted, 1, &route));

    // The route is an act, not a page. Its completed turn did not set showing.
    let act = "call/1".to_owned();
    let acted = wire::encode(&act);
    let place = b"a history entry".to_vec();
    let returned = wire::encode(&place);
    route_to(&network, PROGRAM, instance, act);
    native.run_until_parked();
    assert!(heard(&mounted, 1, &acted));

    for attempt in 0..3 {
        fault_for_test(&network, PROGRAM, instance);
        native.run_until_parked();
        let back = seat.update(&mut native, |seat, cx| seat.back(cx));
        assert_eq!(back, Back::Leave, "a stopped view does not hold Back");
        if attempt == 1 {
            // A history return pressed while the view is stopped supersedes its named route.
            return_to(
                &network,
                PROGRAM,
                instance,
                place.clone(),
                Default::default(),
            );
        }
        native.update(crate::render::refresh_and_draw);
        drawn.borrow_mut().clear();
        press_retry(&mut native);
        assert!(
            !heard(&mounted, 1, &acted),
            "Retry repeated a completed act"
        );
        assert_eq!(heard(&mounted, 1, &route), attempt != 1);
        assert_eq!(heard(&mounted, 9, &returned), attempt == 1);
        assert!(
            drawn.borrow().first().is_some_and(|(ticks, _)| *ticks >= 2),
            "the replacement drew home before it heard where to go"
        );
    }
    seat.update(&mut native, |seat, cx| {
        let _ = seat.hide(cx);
    });
    assert!(crate::runtime::of_place(&network, PROGRAM, instance, |_| ()).is_none());
}

#[gpui_kit::test]
fn try_again_delivers_the_return_whose_turn_trapped(cx: &mut TestAppContext) {
    let network = Network::new();
    const PROGRAM: &str = "retry-trapped-at-return";
    let home = asking(hearing_routes(full(boxed("home"))), 9, "host.return");
    let page = saying(full(boxed("at-place")), 10, "host.showing", "room/1");
    let frames = [home, page, full(boxed("at-place"))];
    let wat = frames_wat(&frames);
    let tick = "global.get $n i32.const 1 i32.add global.set $n";
    assert!(wat.contains(tick));
    let trapping = wat.replace(
        tick,
        &format!("{tick} global.get $n i32.const 2 i32.eq if unreachable end"),
    );
    give_wat(&network, PROGRAM, &trapping);
    let (seat, _, mounted, Opened { mut native, .. }) =
        open_in(&network, cx, PROGRAM, None, None, false);
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    let place = b"a history entry".to_vec();
    let response = wire::encode(&place);
    return_to(&network, PROGRAM, instance, place, Default::default());
    native.update(|window, cx| {
        seat.update(cx, |seat, cx| {
            seat.place(window.window_handle(), Some(WINDOW), true, cx)
        })
    });
    native.run_until_parked();
    assert!(heard(&mounted, 9, &response));
    assert!(matches!(&lock(&mounted).slot, Slot::Ready(view) if view.fault.is_some()));
    give_wat(&network, PROGRAM, &wat);
    native.update(crate::render::refresh_and_draw);
    press_retry(&mut native);
    assert!(
        heard(&mounted, 9, &response),
        "the unacknowledged return was lost"
    );
    assert!(matches!(&lock(&mounted).slot, Slot::Ready(view) if view.fault.is_none()));
}

#[gpui_kit::test]
fn try_again_after_a_roster_rename_reopens_the_same_page(cx: &mut TestAppContext) {
    let network = Network::new();
    const OLD: &str = "retry-renamed";
    const NEW: &str = "owner/retry-renamed";
    const PLACE: &str = "page/5";
    let home = hearing_routes(full(boxed("home")));
    let page = saying(full(boxed("at-place")), 10, "host.showing", PLACE);
    let wat = frames_wat(&[home, page, full(boxed("at-place"))]);
    give_wat(&network, OLD, &wat);
    let (seat, _, mounted, Opened { mut native, .. }) =
        open_in(&network, cx, OLD, Some(WINDOW), Some(PLACE), false);
    let instance = seat.read_with(&native, |seat, _| seat.instance());
    let unopened = self::instance();
    let competing = self::instance();
    route_to(&network, OLD, unopened, "page/6".into());
    route_to(&network, OLD, competing, "page/7".into());
    route_to(&network, NEW, competing, "page/8".into());
    give_wat(&network, NEW, &wat);
    crate::runtime::roster::rename_for_test(&network, OLD, NEW);
    assert_eq!(
        take_route(&network, NEW, unopened).as_deref(),
        Some("page/6")
    );
    assert_eq!(
        take_route(&network, OLD, competing).as_deref(),
        Some("page/8")
    );
    assert!(Arc::ptr_eq(
        &lock(&network.seats)[&(NEW, instance)],
        &mounted
    ));
    fault_for_test(&network, NEW, instance);
    native.run_until_parked();
    native.update(crate::render::refresh_and_draw);
    press_retry(&mut native);
    assert!(heard(&mounted, 1, &wire::encode(&PLACE.to_owned())));
    assert!(matches!(&lock(&mounted).slot, Slot::Ready(view) if view.program == NEW));
    seat.update(&mut native, |seat, cx| {
        let _ = seat.hide(cx);
    });
    let places = lock(&network.places);
    assert!(!places.contains_key(&(OLD, instance)) && !places.contains_key(&(NEW, instance)));
}

#[gpui_kit::test]
fn a_swap_that_cannot_keep_the_old_state_reopens_the_place(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    for (program, stopped, loses) in [
        ("swap-stopped-at-a-place", true, false),
        ("swap-keeps-its-state", false, false),
        ("swap-loses-its-state", false, true),
    ] {
        let home = hearing_routes(full(boxed("home")));
        let there = saying(full(boxed("old")), 10, "host.showing", "somewhere");
        frames_in_order(&network, program, 320, &[home, there, full(boxed("old"))]);
        let host = &[wire::methods::Capability::Host];
        crate::runtime::declare_for_test(&network, program, host);
        let (seat, drawn, mounted, opened) = open_in(
            &network,
            cx,
            program,
            Some(WINDOW),
            Some("somewhere"),
            false,
        );
        let Opened { mut native, .. } = opened;
        if stopped {
            let instance = seat.read_with(&native, |seat, _| seat.instance());
            crate::runtime::fault_for_test(&network, program, instance);
            native.run_until_parked();
        }
        let next = [hearing_routes(full(boxed("new")))];
        let wat = match loses {
            true => refusing_its_state_wat(&next),
            false => forgetful_wat(&next),
        };
        let code = crate::runtime::view::prepared_for_test(wat);
        drawn.borrow_mut().clear();
        replaced_by(&network, &mounted, program, code, host);
        native.run_until_parked();
        native.update(|window, cx| window.simulate_next_frame(cx));
        native.run_until_parked();
        let locked = lock(&mounted);
        let Slot::Ready(view) = &locked.slot else {
            panic!("no replacement")
        };
        assert!(
            view.runs(&code) && view.fault.is_none(),
            "the replacement did not land"
        );
        let place = wire::encode(&"somewhere".to_owned());
        let heard = view.ticked_with.iter().flatten().any(|event| {
            matches!(event, wire::Event::Response { result: Ok(bytes), .. } if *bytes == place)
        });
        assert_eq!(
            heard,
            stopped || loses,
            "a kept snapshot must not be sent to the same place twice"
        );
        // What it draws before it heard where to go is its home: in a new tab, the sidebar.
        if stopped || loses {
            let drawn = drawn.borrow();
            assert!(
                !drawn.is_empty() && drawn.iter().all(|(ticks, _)| *ticks >= 2),
                "{program} drew home before it heard where to go: {drawn:?}"
            );
        }
    }
}

#[gpui_kit::test]
fn a_view_opened_at_a_place_is_first_drawn_there(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-at-a-place-test";
    let home = hearing_routes(full(boxed("home")));
    frames_in_order(&network, PROGRAM, 320, &[home, full(boxed("room"))]);
    crate::runtime::declare_for_test(&network, PROGRAM, &[wire::methods::Capability::Host]);
    let opened = open_in(&network, cx, PROGRAM, Some(WINDOW), Some("room/one"), false);
    let (_seat, drawn, mounted, Opened { native, .. }) = opened;
    native.run_until_parked();
    let place = wire::encode(&"room/one".to_owned());
    let at_the_place = |event: &wire::Event| match event {
        wire::Event::Response { id: 1, result, .. } => result.as_ref().ok() == Some(&place),
        _ => false,
    };
    let heard: Vec<bool> = (ticked_with(&mounted).iter())
        .map(|events| events.iter().any(at_the_place))
        .collect();
    assert_eq!(
        heard,
        [false, true],
        "it hears its place once it has asked for it"
    );
    assert_eq!(
        *drawn.borrow(),
        vec![(2, 2)],
        "its home was never on the screen"
    );
}

fn saying(mut frame: wire::Frame, id: u64, kind: &str, says: &str) -> wire::Frame {
    frame.requests.push(wire::Request {
        id,
        kind: kind.into(),
        payload: wire::encode(&says.to_owned()),
    });
    frame
}

#[gpui_kit::test]
fn a_view_opened_at_a_place_tells_the_shell_nothing_of_its_home(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-says-where-it-is-test";
    let home = hearing_routes(full(boxed("home")));
    let home = saying(home, 2, "host.title", "Rooms");
    let home = saying(home, 3, "host.showing", "home");
    let room = saying(full(boxed("room")), 4, "host.showing", "room/one");
    let at_rest = full(boxed("room"));
    frames_in_order(&network, PROGRAM, 320, &[home, room, at_rest]);
    crate::runtime::declare_for_test(&network, PROGRAM, &[wire::methods::Capability::Host]);
    let (.., opened) = open_in(&network, cx, PROGRAM, Some(WINDOW), Some("room/one"), false);
    opened.native.run_until_parked();
    let mut told = opened.told.borrow().clone();
    told.retain(|intent| matches!(intent, Intent::Title(_) | Intent::Showing(_)));
    assert_eq!(
        told,
        [
            Intent::Title("Rooms".into()),
            Intent::Showing("room/one".into())
        ],
        "the title it kept, and the place it went to alone"
    );
}

#[gpui_kit::test]
fn a_view_sent_to_another_place_shows_nothing_of_the_one_it_left(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-sent-elsewhere-test";
    let mut home = boxed("home");
    if let wire::Node::Container(node) = &mut home {
        node.interactivity = Some(Box::new(wire::Interactivity {
            on_back: Some(3),
            ..Default::default()
        }));
    }
    let home = hearing_routes(full(home));
    frames_in_order(&network, PROGRAM, 320, &[home, full(boxed("room"))]);
    crate::runtime::declare_for_test(&network, PROGRAM, &[wire::methods::Capability::Host]);
    let (seat, drawn, _mounted, opened) = open(&network, cx, PROGRAM);
    let mut native = opened.native;
    native.run_until_parked();
    let hears_back = |cx: &gpui_kit::App| Seat::back_goes_to(&seat, cx).is_some();
    assert!(native.read(hears_back));

    seat.update(&mut native, |seat, cx| {
        let place = "room/one".to_owned();
        crate::runtime::route_to(&network, PROGRAM, seat.instance(), place);
        seat.goes_elsewhere(Until::ItHeardWhere, cx);
        assert!(seat.standin().is_some_and(|standin| standin.loads()));
    });
    assert!(!native.read(hears_back), "the place it left hears no Back");
    native.run_until_parked();
    assert!(seat.read_with(&native, |seat, _| seat.standin().is_none()));
    let mut shown = drawn.borrow().clone();
    shown.dedup();
    assert_eq!(shown, [(1, 1), (2, 2)], "its home, and then the place");
}

#[gpui_kit::test]
fn a_view_that_hears_no_route_is_drawn_though_one_waits(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-hears-no-route-test";
    frames_in_order(&network, PROGRAM, 320, &[full(boxed("home"))]);
    let opened = open_in(&network, cx, PROGRAM, Some(WINDOW), Some("room/one"), false);
    let (_seat, drawn, _mounted, Opened { native, .. }) = opened;
    native.run_until_parked();
    assert_eq!(*drawn.borrow(), vec![(1, 1)]);
}

#[gpui_kit::test]
fn under_touch_a_view_is_laid_out_at_its_body_under_its_minimum(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-touch-minimum-test";
    crate::contract::testing::touch_first_for_test(true);
    frames_in_order(&network, PROGRAM, 640, &[full(boxed("card"))]);
    let (_seat, _drawn, mounted, opened) = open(&network, cx, PROGRAM);
    opened.native.run_until_parked();
    crate::contract::testing::touch_first_for_test(false);
    let (_, viewport, _, touch) = facts(&ticked_with(&mounted)[0]);
    assert_eq!(touch, Some(true));
    assert_eq!(viewport, Some(WINDOW), "the body, not the 640 minimum");
}

#[gpui_kit::test]
fn a_view_is_not_ticked_before_its_pane_has_a_body(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-no-body-test";
    frames_in_order(&network, PROGRAM, 320, &[full(boxed("card"))]);
    let (seat, drawn, mounted, opened) = open_in(&network, cx, PROGRAM, None, None, false);
    let Opened {
        mut native, handle, ..
    } = opened;
    native.run_until_parked();
    assert_eq!(
        ticked_with(&mounted),
        Vec::<Vec<wire::Event>>::new(),
        "no tick before the pane has a body"
    );
    assert!(drawn.borrow().is_empty());

    seat.update(&mut native, |seat, cx| {
        seat.place(handle, Some(WINDOW), true, cx)
    });
    native.run_until_parked();
    let ticks = ticked_with(&mounted);
    assert_eq!(ticks.len(), 1);
    assert_eq!(facts(&ticks[0]).1, Some(WINDOW), "{:?}", ticks[0]);
    assert_eq!(*drawn.borrow(), vec![(1, 1)]);
}

#[gpui_kit::test]
fn a_views_viewport_is_never_narrower_than_its_minimum(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-min-width-test";
    frames_in_order(&network, PROGRAM, 640, &[full(boxed("card"))]);
    let (_seat, _drawn, mounted, opened) = open(&network, cx, PROGRAM);
    opened.native.run_until_parked();
    let ticks = ticked_with(&mounted);
    assert_eq!(facts(&ticks[0]).1, Some((640., WINDOW.1)), "{:?}", ticks[0]);
}

#[gpui_kit::test]
fn a_swaps_first_tree_is_drawn_themed_laid_out_and_in_local_time(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-swap-test";
    let _on = crate::perf::on_for_test();
    frames_in_order(&network, PROGRAM, 320, &[full(boxed("card"))]);
    let (_seat, drawn, mounted, opened) = open(&network, cx, PROGRAM);
    let mut native = opened.native;
    native.run_until_parked();
    assert_eq!(*drawn.borrow(), vec![(1, 1)], "the old view is up");
    let (alive, old_theme) = {
        let locked = lock(&mounted);
        let Slot::Ready(old) = &locked.slot else {
            panic!("not seated");
        };
        (old.alive.clone(), old.theme_sent)
    };
    assert!(old_theme.is_some(), "the drawn view heard the theme");
    let code = crate::runtime::view::prepared_for_test(frames_wat(&[full(boxed("card"))]));
    replaced_by(&network, &mounted, PROGRAM, code, &[]);
    native.run_until_parked();
    {
        let locked = lock(&mounted);
        let Slot::Ready(fresh) = &locked.slot else {
            panic!("not seated");
        };
        assert!(
            !Arc::ptr_eq(&fresh.alive, &alive),
            "the new code took the seat"
        );
        assert_eq!(
            fresh.ticks, 1,
            "first_frame ticked it once; the install turn nothing"
        );
        assert_eq!(fresh.theme_sent, old_theme);
        assert_eq!(fresh.touch_sent, Some(false));
        assert_eq!(fresh.viewport_sent, Some(WINDOW));
        assert!(
            fresh.pending.is_empty(),
            "the turn found nothing to tell it"
        );
        assert_eq!(
            facts(&fresh.ticked_with[0]),
            (
                old_theme.map(|(dark, _)| dark),
                Some(WINDOW),
                Some(crate::runtime::kernel::offset_minutes()),
                Some(false)
            ),
            "the replacement made its first tree knowing the theme, its body, the offset and the pointer"
        );
    }
    assert_eq!(
        *drawn.borrow(),
        vec![(1, 1), (1, 2)],
        "the staged tree, drawn once"
    );
    native.update(|window, cx| window.simulate_next_frame(cx));
    native.run_until_parked();
    assert_eq!(
        *drawn.borrow(),
        vec![(1, 1), (1, 2)],
        "no corrective tick, no second draw"
    );
    assert_eq!(ticks_of(&mounted), 1);
}

/// The view seated in `mounted` is to be replaced by an instance of `code`, as it is where its
/// code changes and where the views start over.
pub(super) fn replaced_by(
    network: &std::sync::Arc<crate::runtime::Network>,
    mounted: &Arc<Mutex<Mounted>>,
    program: &'static str,
    code: [u8; 32],
    declared: &[wire::methods::Capability],
) {
    let generation = lock(mounted).start();
    let load = Load {
        program,
        seat: mounted.clone(),
        generation,
        asked_of: network.connection.lock().unwrap().clone(),
        code: Some((::abi::BlobId::Sha256([7; 32]), false)),
    };
    load.land(|load, _| {
        let mut new = ViewCode::for_test("", "", 320);
        new.hash = code;
        new.listing.capabilities = declared.to_vec();
        Ok(Loaded::Swap {
            code: new,
            shown: load.program.into(),
        })
    });
}

/// [`frames_wat`], handing over a state that says nothing: an instance restored from it draws the
/// first of `frames` again.
pub(super) fn forgetful_wat(frames: &[wire::Frame]) -> String {
    let wat = frames_wat(frames);
    let reads_its_state = "(i32.load8_u (local.get 0))";
    assert!(wat.contains(reads_its_state));
    wat.replace(reads_its_state, "(i32.const 0)")
}

/// [`frames_wat`] that traps as it is handed a state: a view that cannot go on from the one before it.
fn refusing_its_state_wat(frames: &[wire::Frame]) -> String {
    let wat = frames_wat(frames);
    let reads_its_state = "(i32.load8_u (local.get 0))";
    assert!(wat.contains(reads_its_state));
    wat.replace(reads_its_state, "(unreachable)")
}

pub(super) fn asking(mut frame: wire::Frame, id: u64, kind: &str) -> wire::Frame {
    frame.requests.push(wire::Request {
        id,
        kind: kind.into(),
        payload: wire::encode(&()),
    });
    frame
}

/// What the host holds already, a replacement hears before the tree that takes its place is made.
/// Nothing it asked beside that is answered before it is seated: it may still be let go of.
#[gpui_kit::test]
fn a_swaps_first_tree_is_drawn_by_what_the_host_holds(cx: &mut TestAppContext) {
    use wire::methods::{
        FramingGiven, HostMethods, HostSession, HostVisible, Method as _, WatchKey,
    };
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-held-by-the-host-test";
    let declared = [wire::methods::Capability::Host];
    let held = [
        HostSession::KIND,
        WatchKey::KIND,
        HostMethods::KIND,
        FramingGiven::KIND,
    ];
    let mut untold = full(boxed("untold"));
    for (id, kind) in (1..).zip(held).chain([(5, HostVisible::KIND)]) {
        untold = asking(untold, id, kind);
    }
    let wat = forgetful_wat(&[untold, full(boxed("told"))]);
    let code = crate::runtime::view::prepared_for_test(wat);
    crate::runtime::seat_code_for_test(&network, PROGRAM, 320, code);
    crate::runtime::declare_for_test(&network, PROGRAM, &declared);
    let (seat, _drawn, mounted, opened) = open(&network, cx, PROGRAM);
    let mut native = opened.native;
    let reader = crate::runtime::props(true, "dev", "aa", Some(Some(4)), "");
    seat.update(&mut native, |seat, cx| {
        seat.set_key(vec![1], cx);
        seat.set_props(reader, cx);
    });
    native.run_until_parked();

    replaced_by(&network, &mounted, PROGRAM, code, &declared);
    native.run_until_parked();
    let heard = || -> Vec<Vec<u64>> {
        let ids = |events: &Vec<wire::Event>| {
            let answered = events.iter().filter_map(|event| match event {
                wire::Event::Response { id, result, .. } => result.is_ok().then_some(*id),
                _ => None,
            });
            answered.collect::<std::collections::BTreeSet<u64>>()
        };
        let each = ticked_with(&mounted);
        each.iter()
            .map(|it| ids(it).into_iter().collect())
            .collect()
    };
    assert_eq!(
        heard(),
        [vec![], vec![1, 2, 3, 4]],
        "the second tick, whose tree is the first one shown, was told all the host held"
    );
    native.update(|window, cx| window.simulate_next_frame(cx));
    native.run_until_parked();
    assert_eq!(
        heard()[2..],
        [vec![5]],
        "and it is told the rest once it is seated"
    );
}

/// A view that answers its ticks with `frames` in order, and every tick past them with the last one
/// again, requests included.
pub(super) fn frames_wat(frames: &[wire::Frame]) -> String {
    let last = frames.last().expect("a frame to answer with");
    // A real view says where it is and what it is called once. Asked at every tick, an answer
    // always waits, and a seat closed meanwhile turns for ever: the test never ends.
    let says_once =
        |request: &wire::Request| matches!(request.kind.as_str(), "host.showing" | "host.title");
    assert!(
        !last.requests.iter().any(says_once),
        "the last frame is repeated at every tick, so it must ask neither host.showing nor \
         host.title: end in a frame at rest"
    );
    const SLOT: usize = 16384;
    let mut data = String::new();
    let mut arms = String::new();
    for (nth, frame) in frames.iter().enumerate() {
        let (bytes, len) = crate::runtime::wat_frame(frame);
        assert!((len as usize) < SLOT, "test frame {nth} is {len} bytes");
        let at = 65536 + SLOT * nth;
        data += &format!("(data (i32.const {at}) \"{bytes}\")\n");
        let tick = wire::abi::pack(at as u32, len);
        if nth + 1 < frames.len() {
            arms += &format!(
                "global.get $n i32.const {} i32.le_u if (result i64) i64.const {tick} else ",
                nth + 1
            );
        } else {
            arms += &format!("i64.const {tick}{}", " end".repeat(nth));
        }
    }
    let pages = 1 + (SLOT * frames.len()).div_ceil(65536);
    let ok = wire::abi::pack(0, 1);
    let state = wire::abi::pack(32, 2);
    format!(
        r#"(module
        (memory (export "memory") {pages})
        (global $n (mut i32) (i32.const 0))
        {data}
        (func (export "alloc") (param i32) (result i32) i32.const 64)
        (func (export "init"))
        (func (export "tick") (param i32 i32) (result i64)
            global.get $n i32.const 1 i32.add global.set $n
            {arms})
        (func (export "snapshot") (result i64)
            (i32.store8 (i32.const 33) (global.get $n))
            i64.const {state})
        (func (export "restore") (param i32 i32) (result i64)
            (global.set $n (i32.load8_u (local.get 0)))
            i64.const {ok}))"#
    )
}

#[gpui_kit::test]
fn back_goes_to_the_roots_on_back_and_otherwise_leaves(cx: &mut TestAppContext) {
    let network = crate::runtime::Network::new();
    const PROGRAM: &str = "first-frame-back-test";
    let paged = wire::Node::Container(view_wire::ContainerNode {
        id: Some(wire::ElementIdWire::Name("pages".into())),
        style: crate::render::test_style(div().size_full().style().clone()),
        interactivity: Some(Box::new(wire::Interactivity {
            on_back: Some(3),
            ..Default::default()
        })),
        children: Vec::new(),
    });
    frames_in_order(&network, PROGRAM, 320, &[full(paged), full(boxed("root"))]);
    let (seat, _drawn, mounted, opened) = open(&network, cx, PROGRAM);
    let Opened { mut native, .. } = opened;
    native.run_until_parked();
    let back = seat.update(&mut native, |seat, cx| seat.back(cx));
    assert_eq!(back, Back::Heard);
    native.run_until_parked();
    let ticks = ticked_with(&mounted);
    assert_eq!(ticks.len(), 2, "the Back ticked the view");
    assert_eq!(ticks[1], [wire::Event::Back { handler: 3 }]);
    let back = seat.update(&mut native, |seat, cx| seat.back(cx));
    assert_eq!(back, Back::Leave);
    native.run_until_parked();
    assert_eq!(
        ticked_with(&mounted).len(),
        2,
        "a Back it cannot take is not sent"
    );
}
