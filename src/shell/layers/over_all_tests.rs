//! The view over every screen of a console: whose the presses and the keys are, what ⌘E calls, and
//! where a link to a place of its program opens.
use super::super::tests::{Seed, open_console, open_now, pane, select_view};
use super::OverAllLayer;
use crate::render::view_id;
use crate::runtime::{Roster, Seat, listen_for_routes_for_test, routes_for_test, slot};
use crate::shell::PaneMessage;
use crate::shell::entities::{Entities, Overlay, Screen, SpotlightMode};
use crate::shell::layers::WindowRoot;
use crate::shell::panes_tests::{key, settle};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    Div, Entity, FocusHandle, Modifiers, Styled as _, TestAppContext, VisualTestContext, div, px,
};
use view_wire as wire;
use wire::methods::{Capability, Method as _, OverAll, SlotAskable, WatchOverAll};

const CIRCLE: &str = "over-all-tests/circle";
const PAGE: &str = "over-all-tests/page";
const SIDEBAR: &str = "over-all-tests/sidebar";

/// A view that draws one button, `name`, where `at` puts it, and nothing beside it.
fn one_button(name: &'static str, at: impl FnOnce(Div) -> Div) -> wire::Node {
    let named = |name: &'static str| Some(wire::ElementIdWire::Name(name.into()));
    let styled = |mut drawn: Div| crate::render::test_style(drawn.style().clone());
    let mut button = wire::Interactivity {
        role: Some(gpui_kit::Role::Button),
        occlude: true,
        focusable: true,
        tab_stop: Some(true),
        on_click: Some(1),
        ..Default::default()
    };
    button.aria.label = Some(name.into());
    wire::Node::Container(wire::ContainerNode {
        id: named("view"),
        style: styled(div().size_full().relative()),
        interactivity: None,
        children: vec![wire::Node::Container(wire::ContainerNode {
            id: named(name),
            style: styled(at(div().absolute().size(px(48.)))),
            interactivity: Some(Box::new(button)),
            children: Vec::new(),
        })],
    })
}

/// A view that draws one thing to drag, `name`, in its corner.
fn one_to_drag(name: &'static str) -> wire::Node {
    let named = |name: &'static str| Some(wire::ElementIdWire::Name(name.into()));
    let styled = |mut drawn: Div| crate::render::test_style(drawn.style().clone());
    let sized = || div().size(px(48.));
    let face = wire::Node::Container(wire::ContainerNode {
        id: named("face"),
        style: styled(sized()),
        interactivity: None,
        children: Vec::new(),
    });
    let dragged = wire::Node::ResizeHandle {
        id: wire::ElementIdWire::Name(name.into()),
        style: styled(sized().absolute().right(px(16.)).bottom(px(16.))),
        interactivity: Default::default(),
        on_press: None,
        on_release: Some(2),
        on_drag: Some(3),
        cursor: None,
        content: Box::new(face),
        hold: None,
    };
    wire::Node::Container(wire::ContainerNode {
        id: named("view"),
        style: styled(div().size_full().relative()),
        interactivity: None,
        children: vec![dragged],
    })
}

struct Desk {
    app: Entities,
    view: Entity<WindowRoot>,
    native: VisualTestContext,
}

impl Desk {
    fn open(name: &str, cx: &mut TestAppContext) -> Self {
        let in_the_corner = one_button("circle", |button| button.right(px(16.)).bottom(px(16.)));
        Self::with(name, in_the_corner, cx)
    }

    /// A console that shows `PAGE`, on a network that keeps `CIRCLE`, which draws `drawn`, over every
    /// screen. The network is called `name`, another in each test: what is asked of a network is held
    /// for the whole process.
    fn with(name: &str, drawn: wire::Node, cx: &mut TestAppContext) -> Self {
        let chain = ducklink::ChainId::of(name, &[0; 32]).expect("a name and a genesis");
        let mut seed = Seed::boot();
        seed.roster = Roster::listing(&[SIDEBAR, CIRCLE, PAGE]);
        let roles = abi::Roles::from_iter([(slot::ROLE, SIDEBAR)]);
        seed.roster.bind(Some(roles));
        seed.center = Default::default();
        seed.screen = Screen::Desk;
        seed.session.connected = true;
        seed.session.chain = chain.to_string();
        let roster = seed.roster.clone();
        let (app, _, view, mut native) = open_console(seed, cx);
        native.update(|window, _| window.activate_window());
        let network = &app.net.network;
        let lines = [("name", "Sidebar"), ("over_all", "@over-all-tests/circle")];
        crate::runtime::seat_started_for_test(network, SIDEBAR, &lines);
        crate::runtime::seat_drawing_for_test(network, CIRCLE, 320, drawn);
        let on_the_page = one_button("write", |button| button.left(px(16.)).top(px(16.)));
        crate::runtime::seat_drawing_for_test(network, PAGE, 400, on_the_page);
        (app.rail).update(&mut native, |rail, cx| rail.read_off(roster, cx));
        select_view(&app, PAGE, &mut native);
        let mut desk = Self { app, view, native };
        desk.settles();
        desk
    }

    fn settles(&mut self) {
        for _ in 0..3 {
            settle(&mut self.native);
        }
    }

    fn layer(&mut self) -> Entity<OverAllLayer> {
        let layer = self
            .view
            .read_with(&self.native, |view, _| view.over_all.clone());
        layer.expect("the console has the layer")
    }

    fn seat(&mut self) -> Entity<Seat> {
        let layer = self.layer();
        layer.read_with(&self.native, |layer, _| {
            let (_, seat) = layer.seat.as_ref().expect("a view over every screen");
            seat.entity().clone()
        })
    }

    fn told(&mut self) -> OverAll {
        let seat = self.seat();
        seat.read_with(&self.native, |seat, _| seat.placed().over_all)
    }

    fn keys_are_free(&mut self) -> bool {
        let seat = self.seat();
        seat.read_with(&self.native, |seat, _| seat.keys_free())
    }

    fn may_take_the_keys(&mut self) -> bool {
        let layer = self.layer();
        let home = layer.read_with(&self.native, |layer, _| layer.keys.home.clone());
        (self.native).update(|window, cx| home.may_move_the_keys(window, cx))
    }

    fn focused(&mut self) -> Option<FocusHandle> {
        self.native.update(|window, cx| window.focused(cx))
    }

    fn press(&mut self, name: &'static str) {
        let at = self.native.update(|window, _| {
            let button = window.find(view_id(name));
            button.bounds().center()
        });
        self.native.simulate_click(at, Modifiers::none());
        self.settles();
    }

    /// Nothing the view draws has the keys any more.
    fn lets_go(&mut self) {
        let layer = self.layer();
        let way = layer.read_with(&self.native, |layer, _| layer.keys.home.way().clone());
        self.native.update(|window, cx| way.focus(window, cx));
        self.settles();
    }

    /// The network takes questions until what this answers is dropped, as ⌘E asks for.
    fn takes_questions(&mut self) -> slot::errands::Notifier {
        let chain = (self.app.session).read_with(&self.native, |it, _| it.get().chain.clone());
        let nobody_yet = SlotAskable::These(Vec::new());
        let notifier = slot::errands::Notifier::listening(&chain, nobody_yet);
        self.settles();
        notifier
    }

    /// The view follows `host.over_all`, as one that is to hear ⌘E does.
    fn hears_calls(&mut self) {
        let seat = self.seat();
        let instance = seat.read_with(&self.native, |seat, _| seat.instance());
        let network = &self.app.net.network;
        crate::runtime::declare_for_test(network, CIRCLE, &[Capability::Host]);
        let request = wire::Request {
            id: 9001,
            kind: WatchOverAll::KIND.to_owned(),
            payload: WatchOverAll::encode_request(&()),
        };
        crate::runtime::answer_for_test(network, CIRCLE, instance, request);
        assert!(seat.read_with(&self.native, |seat, _| seat.hears_calls()));
    }

    fn opens(&mut self, route: &[&str]) {
        let chain = (self.app.session).read_with(&self.native, |it, _| it.get().chain.clone());
        let link = ducklink::mint(&chain, CIRCLE, route).expect("a link");
        self.app.windows.update(&mut self.native, |windows, cx| {
            windows.open_link(&windows.home().clone(), &link, None, cx)
        });
        self.settles();
    }

    fn panes_of(&mut self, program: &'static str) -> Vec<u64> {
        self.view.read_with(&self.native, |view, cx| {
            let layout = view.layout(cx);
            let its_own = (layout.panes.iter()).filter(|pane| pane.program() == Some(program));
            its_own.map(|pane| pane.instance).collect()
        })
    }
}

#[gpui_kit::test]
fn a_press_on_it_gives_it_the_keys_and_one_beside_it_is_of_the_pane_beneath(
    cx: &mut TestAppContext,
) {
    let mut desk = Desk::open("over-all-pressed", cx);
    assert_eq!(desk.told(), OverAll::Here { calls: 0 });
    assert!(!desk.keys_are_free(), "nobody pressed in it");
    desk.press("circle");
    assert!(desk.keys_are_free());
    desk.press("write");
    assert!(!desk.keys_are_free(), "it kept them from the pane");
    let written = desk.focused();
    assert!(written.is_some(), "the pane never had the press");
    desk.press("circle");
    assert_ne!(desk.focused(), written);
    desk.lets_go();
    assert_eq!(desk.focused(), written, "what had the keys has them again");
}

#[gpui_kit::test]
fn a_press_over_another_panel_leaves_the_last_pressed_panel_in_front(cx: &mut TestAppContext) {
    let mut desk = Desk::open("over-all-panels", cx);
    crate::shell::panes_tests::side_by_side(&desk.view, &mut desk.native);
    let front = |desk: &Desk| {
        desk.view
            .read_with(&desk.native, |view, cx| view.layout(cx).focused())
    };
    desk.press("write");
    assert_eq!(front(&desk), 0);
    desk.press("circle");
    assert!(desk.keys_are_free());
    assert_eq!(front(&desk), 0, "the press reached the panel underneath");
}

#[gpui_kit::test]
fn a_new_page_picked_in_search_opens_on_the_right_after_a_press_there(cx: &mut TestAppContext) {
    use super::super::tests::{DESK_AT, run_spot};
    use crate::shell::entities::Spot;
    use crate::ui::layout::{Content, Side};
    use ducktape_host::session::SeatsEvent;

    let mut desk = Desk::open("over-all-search", cx);
    let left = desk.panes_of(PAGE)[0];
    let network = desk.app.net.network.clone();
    crate::runtime::follow_items_for_test(&network, PAGE, left);
    pane(
        &desk.view,
        PaneMessage::Another(Content::Help),
        &mut desk.native,
    );
    pane(
        &desk.view,
        PaneMessage::Carry(Side::Right),
        &mut desk.native,
    );
    desk.settles();
    desk.press("write");
    let layout = |desk: &Desk| {
        desk.view
            .read_with(&desk.native, |view, cx| view.layout(cx))
    };
    let both = layout(&desk);
    assert_eq!(both.front_pane().unwrap().instance, left);
    let right = both.frame(1).expect("Help on the right");
    let title = gpui_kit::point(px(DESK_AT.0 + right.x + 100.), px(DESK_AT.1 + 14.));
    desk.native.simulate_click(title, Modifiers::none());
    desk.settles();
    assert_eq!(layout(&desk).focused(), 1);

    let chain = desk
        .app
        .session
        .read_with(&desk.native, |it, _| it.get().chain.clone());
    let link = ducklink::mint(&chain, PAGE, &["second"]).unwrap();
    key(&mut desk.native, "secondary-k");
    desk.settles();
    assert_eq!(
        open_now(&desk.view, &mut desk.native),
        Some(Overlay::Spotlight)
    );
    run_spot(&desk.view, Spot::Link(link), &mut desk.native);
    let asks = crate::runtime::item_asks_for_test(&network, PAGE, left);
    let [(ask, route)] = asks.as_slice() else {
        panic!("expected one question about the picked page, got {asks:?}");
    };
    assert_eq!(route, "second");
    desk.app.seats.update(&mut desk.native, |_, cx| {
        cx.emit(SeatsEvent::Item(left, *ask, "second".into()))
    });
    desk.settles();
    let opened = layout(&desk);
    assert_eq!(opened.shown(), [0, 2]);
    assert_eq!(opened.panes[0].instance, left);
    assert_eq!(opened.front_tabs(), [1, 2]);
    assert!(opened.front_pane().unwrap().holds(PAGE, "second"));
}

#[gpui_kit::test]
fn a_call_the_view_answers_before_a_frame_is_drawn_gives_the_keys_back_as_well(
    cx: &mut TestAppContext,
) {
    let mut desk = Desk::open("over-all-called", cx);
    desk.press("circle");
    let button = desk.focused().expect("the button has the keys");
    desk.press("write");
    let written = desk.focused();
    let layer = desk.layer();
    desk.native.update(|window, cx| {
        let slot = layer.read(cx).slot.clone();
        slot.update(cx, |slot, cx| slot.called(cx));
        window.defer(cx, move |window, cx| button.focus(window, cx));
    });
    desk.settles();
    assert!(desk.keys_are_free(), "the call brought them into the view");
    desk.lets_go();
    assert_eq!(desk.focused(), written, "what had the keys has them again");
}

#[gpui_kit::test]
fn a_press_on_what_is_dragged_in_it_takes_no_keys_and_lets_it_take_them(cx: &mut TestAppContext) {
    let mut desk = Desk::with("over-all-dragged", one_to_drag("circle"), cx);
    desk.press("write");
    let written = desk.focused();
    assert!(written.is_some());
    assert!(!desk.may_take_the_keys());
    desk.press("circle");
    assert_eq!(desk.focused(), written, "a drag took them from the page");
    assert!(desk.may_take_the_keys());
    desk.press("write");
    assert!(!desk.may_take_the_keys(), "the press in it was over");
}

#[gpui_kit::test]
fn the_ask_key_calls_a_view_that_hears_it_and_opens_spotlight_where_none_does(
    cx: &mut TestAppContext,
) {
    let mut desk = Desk::open("over-all-asked", cx);
    let _notifier = desk.takes_questions();
    desk.press("write");
    key(&mut desk.native, "secondary-e");
    desk.settles();
    let shown = open_now(&desk.view, &mut desk.native);
    assert_eq!(
        shown,
        Some(Overlay::Spotlight),
        "a view that hears no call was called"
    );
    assert_eq!(desk.told(), OverAll::Here { calls: 0 });
    key(&mut desk.native, "escape");
    desk.settles();
    assert_eq!(open_now(&desk.view, &mut desk.native), None);

    desk.hears_calls();
    key(&mut desk.native, "secondary-e");
    desk.settles();
    assert_eq!(open_now(&desk.view, &mut desk.native), None);
    assert_eq!(desk.told(), OverAll::Here { calls: 1 });
    assert!(
        desk.keys_are_free(),
        "it may take the keys it was called for"
    );

    key(&mut desk.native, "secondary-k");
    desk.settles();
    key(&mut desk.native, "secondary-e");
    desk.settles();
    let mode = (desk.app.windows).read_with(&desk.native, |windows, cx| {
        windows.spotlight().read(cx).get().mode
    });
    assert_eq!(
        mode,
        SpotlightMode::Ask,
        "what was typed in Spotlight was left"
    );
    assert_eq!(desk.told(), OverAll::Here { calls: 1 });
}

#[gpui_kit::test]
fn a_link_to_a_place_of_its_program_opens_in_it_unless_a_pane_shows_that_place(
    cx: &mut TestAppContext,
) {
    let mut desk = Desk::open("over-all-linked", cx);
    let seat = desk.seat();
    let instance = seat.read_with(&desk.native, |seat, _| seat.instance());
    let network = desk.app.net.network.clone();
    listen_for_routes_for_test(&network, CIRCLE, instance);
    desk.opens(&["7"]);
    assert_eq!(routes_for_test(&network, CIRCLE, instance), ["7"]);
    assert!(desk.panes_of(CIRCLE).is_empty(), "a pane opened for it too");

    desk.opens(&[]);
    let panes = desk.panes_of(CIRCLE);
    assert_eq!(panes.len(), 1, "the program's own page did not open");
    let told = (desk.app.seats).read_with(&desk.native, |seats, cx| {
        let pane = seats.seat(panes[0]).expect("the pane's seat");
        pane.read(cx).placed().over_all
    });
    assert_eq!(told, OverAll::Elsewhere);
}

#[gpui_kit::test]
fn a_dialog_over_the_desk_has_the_keys_before_it(cx: &mut TestAppContext) {
    let mut desk = Desk::open("over-all-covered", cx);
    desk.press("circle");
    pane(&desk.view, PaneMessage::Select(PAGE), &mut desk.native);
    super::super::tests::show(&desk.view, Some(Overlay::Spotlight), &mut desk.native);
    desk.settles();
    assert!(!desk.keys_are_free());
}
