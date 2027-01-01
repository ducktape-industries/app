//! An empty tab on a network whose sidebar names a page for one: whose seat it is, and what becomes of
//! it as something is picked there.
use super::{Entities, desk_of, turn};
use crate::runtime::{
    Roster, WindowKey, seat_for_test, seat_started_for_test, seat_started_on_for_test, slot,
    take_route,
};
use crate::shell::entities::Screen;
use crate::shell::layers::tests::{Seed, open_console};
use crate::ui::layout::{Content, Seat};
use ducktape_host::contract::ViewRunner;
use ducktape_host::runner::deferred::{DeferredRunner, Pump};
use gpui_kit::{Styled as _, TestAppContext, VisualTestContext};
use std::sync::Arc;
use view_wire as wire;
use wire::methods::{HostRoute, HostWidget, Method};

const ROOMS: &str = "new-tab-rooms";
const PAGE: &str = "start";
const NAMES_THE_PAGE: &str = "new_tab start,";

const LINE: &str = "line";

/// The line that the page gives the keys to, below a button that Tab would come to first.
fn page_with_a_line() -> [wire::Frame; 3] {
    fn asking<M: Method<Request = R>, R>(id: u64, request: &R) -> Vec<wire::Request> {
        vec![wire::Request {
            id,
            kind: M::KIND.into(),
            payload: M::encode_request(request),
        }]
    }
    let named = |name: &str| wire::ElementIdWire::Name(name.to_owned().into());
    let line = wire::Node::Field {
        id: named(LINE),
        options: Box::new(wire::InputOptions {
            label: "Find".into(),
            ..Default::default()
        }),
        multiline: false,
        cursor: wire::TextRange::caret(0),
        generation: 1,
        revision: 0,
        tokens: Default::default(),
        claims: Default::default(),
        marks: Default::default(),
        edge_claims: Default::default(),
        conceal: Default::default(),
        placeholder: String::new(),
        value: "".into(),
        on_change: Some(1),
        on_key: None,
        on_submit: None,
        secure: false,
        style: ducktape_host::render::test_style(
            gpui_kit::div()
                .w_full()
                .h(gpui_kit::px(24.))
                .style()
                .clone(),
        ),
        language: None,
        drawn_tokens: Default::default(),
        children: Vec::new(),
    };
    let mut button = wire::Interactivity {
        role: Some(gpui_kit::Role::Button),
        focusable: true,
        tab_stop: Some(true),
        on_click: Some(2),
        ..Default::default()
    };
    button.aria.label = Some("Another".into());
    let boxed = |name: &str, button: Option<wire::Interactivity>, children| {
        wire::Node::Container(wire::ContainerNode {
            id: Some(named(name)),
            style: ducktape_host::render::test_style(
                gpui_kit::div()
                    .w_full()
                    .min_h(gpui_kit::px(24.))
                    .style()
                    .clone(),
            ),
            interactivity: button.map(Box::new),
            children,
        })
    };
    let button = boxed("another", Some(button), Vec::new());
    let page = boxed("page", None, vec![button, line]);
    let moves_the_keys = wire::WidgetCommand::Focus {
        target: vec![named("page"), named(LINE)],
    };
    [
        wire::Frame {
            root: Some(wire::Node::empty()),
            requests: asking::<HostRoute, _>(1, &()),
            ..Default::default()
        },
        wire::Frame {
            root: Some(page),
            requests: asking::<HostWidget, _>(2, &moves_the_keys),
            ..Default::default()
        },
        wire::Frame {
            unchanged: true,
            ..Default::default()
        },
    ]
}

/// A console whose one pane shows "room/1" of `ROOMS`.
struct Console {
    app: Entities,
    key: WindowKey,
    native: VisualTestContext,
    sidebar: &'static str,
}

impl Console {
    /// The sidebar is called `sidebar`, another in each test, and its manifest says `lines`.
    fn beside(sidebar: &'static str, lines: &[(&str, &str)], cx: &mut TestAppContext) -> Self {
        let seats = |network: &_| seat_started_for_test(network, sidebar, lines);
        Self::seating(sidebar, seats, cx)
    }

    /// The sidebar's view begins as the real one does in an empty tab: its first tick asks where it was
    /// opened, and its second draws the line of the page and moves the keys there. `Pump` lands both.
    fn whose_page_has_a_line(sidebar: &'static str, cx: &mut TestAppContext) -> (Self, Pump) {
        let runner = DeferredRunner::default();
        let pump = runner.pump.clone();
        let runner: Arc<dyn ViewRunner> = Arc::new(runner);
        let lines = [("capabilities", "host,"), ("spots", NAMES_THE_PAGE)];
        let seats = |network: &_| {
            seat_started_on_for_test(&runner, network, sidebar, &lines, &page_with_a_line())
        };
        (Self::seating(sidebar, seats, cx), pump)
    }

    fn seating(
        sidebar: &'static str,
        seats: impl FnOnce(&crate::runtime::Network),
        cx: &mut TestAppContext,
    ) -> Self {
        let mut seed = Seed::boot();
        seed.roster = Default::default();
        seed.center = Default::default();
        seed.screen = Screen::Desk;
        seed.session.chain = format!("{sidebar}#0a1b2c3d");
        let (app, key, _, mut native) = open_console(seed, cx);
        let network = &app.net.network;
        let roles = abi::Roles::from_iter([(slot::ROLE, sidebar)]);
        network.roster().bind(Some(roles));
        seat_for_test(network, ROOMS, 400);
        seats(network);
        let listed = Roster::listing(&[ROOMS, sidebar]);
        (app.rail).update(&mut native, |rail, cx| rail.read_off(listed, cx));
        turn(&app, &mut native);
        desk_of(&app, key, &native).update(&mut native, |desk, cx| {
            desk.open(ROOMS, Seat::Any, cx);
            let room = desk.get().panes[0].instance;
            desk.set_item(room, "room/1".into(), cx);
        });
        let mut console = Self {
            app,
            key,
            native,
            sidebar,
        };
        console.turns();
        console
    }

    fn naming_a_page(sidebar: &'static str, cx: &mut TestAppContext) -> Self {
        Self::beside(
            sidebar,
            &[("name", "Sidebar"), ("spots", NAMES_THE_PAGE)],
            cx,
        )
    }

    fn turns(&mut self) {
        turn(&self.app, &mut self.native);
    }

    fn new_tab(&mut self) -> u64 {
        let tab = self.new_tab_at_once();
        self.turns();
        tab
    }

    /// The tab as it is before its window was drawn with it.
    fn new_tab_at_once(&mut self) -> u64 {
        let desk = desk_of(&self.app, self.key, &self.native);
        desk.update(&mut self.native, |desk, cx| {
            desk.another(Content::Empty, cx);
            desk.get().front_pane().expect("the tab").instance
        })
    }

    /// What the line of the page in `tab` reads, and whether it has the keys.
    fn line(&mut self, tab: u64) -> (String, bool) {
        let seats = self.app.seats.clone();
        self.native.update(|window, cx| {
            let seat = seats.read(cx).seat(tab).expect("its seat").read(cx);
            let page = seat.tree().expect("its page").read(cx);
            let line = page.line_for_test(LINE).expect("its line").read(cx);
            let keys = gpui_kit::Focusable::focus_handle(line, cx);
            (line.value().to_string(), keys.is_focused(window))
        })
    }

    /// Whose view `instance` is the seat of, if any.
    fn seated(&self, instance: u64) -> Option<&'static str> {
        self.app.seats.read_with(&self.native, |seats, cx| {
            Some(seats.seat(instance)?.read(cx).program())
        })
    }

    fn route_told(&self, tab: u64) -> Option<String> {
        take_route(&self.app.net.network, self.sidebar, tab)
    }

    fn picks(&mut self, tab: u64, route: &str) {
        let link = format!("duck://{ROOMS}/{route}");
        let from = Some((self.sidebar, tab));
        self.app.windows.update(&mut self.native, |windows, cx| {
            windows.open_link(&windows.home().clone(), &link, from, cx)
        });
        self.turns();
    }

    /// What its panes show, each with its instance, and which has the keys.
    fn stands(&self) -> (Vec<(&'static str, u64)>, usize) {
        let desk = desk_of(&self.app, self.key, &self.native);
        desk.read_with(&self.native, |desk, _| {
            let panes = desk.get().panes.iter();
            let panes = panes.map(|pane| (pane.content.word(), pane.instance));
            (panes.collect(), desk.get().focused())
        })
    }
}

#[gpui_kit::test]
fn an_empty_tab_is_the_sidebars_page_for_one_and_stays_empty_to_its_desk(cx: &mut TestAppContext) {
    let mut console = Console::naming_a_page("new-tab-named", cx);
    let tab = console.new_tab();
    assert_eq!(console.seated(tab), Some("new-tab-named"));
    assert_eq!(console.route_told(tab).as_deref(), Some(PAGE));
    let (panes, focused) = console.stands();
    assert_eq!(panes[1], (Content::Empty.word(), tab));
    assert_eq!(focused, 1);

    let hears = slot::windows_for_test("new-tab-named#0a1b2c3d", "new-tab-named", tab);
    assert_eq!(hears.here, 0, "it is in no window's slot");
    let here = &hears.windows[0];
    assert_eq!(here.panes.len(), 1, "an empty tab is none of its panes");
    assert_eq!(here.front_pane, 1, "and none of them is in front");

    let desk = desk_of(&console.app, console.key, &console.native);
    desk.update(&mut console.native, |desk, cx| {
        desk.resize((900., 700.), cx)
    });
    console.turns();
    assert_eq!(console.route_told(tab), None, "told once");
}

#[gpui_kit::test]
fn what_is_picked_in_an_empty_tab_opens_in_it(cx: &mut TestAppContext) {
    let mut console = Console::naming_a_page("new-tab-picked", cx);
    let tab = console.new_tab();
    console.picks(tab, "room/2");
    let (panes, focused) = console.stands();
    assert_eq!(
        panes.iter().map(|(shows, _)| *shows).collect::<Vec<_>>(),
        [ROOMS, ROOMS]
    );
    assert_eq!(focused, 1);
    assert_eq!(console.seated(tab), None);
    let seats = slot::seated_instances();
    assert!(!seats.contains(&("new-tab-picked", tab)));
}

#[gpui_kit::test]
fn what_is_open_already_comes_forward_and_the_empty_tab_goes(cx: &mut TestAppContext) {
    let mut console = Console::naming_a_page("new-tab-open", cx);
    let (before, _) = console.stands();
    let tab = console.new_tab();
    console.picks(tab, "room/1");
    assert_eq!(console.stands(), (before, 0));
}

#[gpui_kit::test]
fn beside_a_sidebar_from_before_the_line_the_app_lists_the_programs_itself(
    cx: &mut TestAppContext,
) {
    let mut console = Console::beside("new-tab-older", &[("name", "Sidebar")], cx);
    let tab = console.new_tab();
    assert_eq!(console.seated(tab), None);
}

/// However fast its view is: it may answer as it is asked, or any number of its answers may land before
/// the window is drawn with the tab.
#[gpui_kit::test]
fn what_is_typed_into_a_tab_just_opened_goes_to_the_line_of_its_page(cx: &mut TestAppContext) {
    let sidebars = [
        "new-tab-at-once",
        "new-tab-0",
        "new-tab-1",
        "new-tab-2",
        "new-tab-3",
    ];
    for (nth, sidebar) in sidebars.into_iter().enumerate() {
        let (mut console, pump) = Console::whose_page_has_a_line(sidebar, cx);
        let landed_before_the_draw = nth.saturating_sub(1);
        if nth > 0 {
            pump.hold();
        }
        let tab = console.new_tab_at_once();
        console.native.simulate_input("c");
        for _ in 0..landed_before_the_draw {
            pump.release_next();
            console.native.run_until_parked();
        }
        console.native.simulate_input("h");
        console.turns();
        console.native.simulate_input("a");
        while pump.release_next() {
            console.turns();
        }
        pump.at_once();
        console.turns();
        assert_eq!(console.line(tab), ("cha".to_owned(), true), "{sidebar}");
    }
}
