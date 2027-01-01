//! How a press finds the tab of an item while its view is free, busy, or still on its way.
use super::{Entities, desk_of, floating_console, popped, turn, window_count};
use crate::runtime::{
    WindowKey, follow_items_for_test, item_asks_for_test, seat_drawing_for_test,
    seat_ticking_on_for_test, take_route,
};
use ducktape_host::contract::ViewRunner;
use ducktape_host::runner::deferred::{DeferredRunner, Pump};
use ducktape_host::session::SeatsEvent;
use gpui_kit::{TestAppContext, VisualTestContext};
use std::sync::Arc;

/// A console whose one pane of `chat` shows "room/1", its view free until `pump` holds what it does.
struct Console {
    app: Entities,
    key: WindowKey,
    native: VisualTestContext,
    chat: &'static str,
    shows_room_1: u64,
    pump: Pump,
}

impl Console {
    fn with(chat: &'static str, cx: &mut TestAppContext) -> Self {
        let (app, key, _, mut native, shows_room_1) = floating_console(chat, cx);
        let roster = crate::runtime::Roster::listing(&[chat]);
        app.rail
            .update(&mut native, |rail, cx| rail.read_off(roster, cx));
        let runner = DeferredRunner::default();
        let pump = runner.pump.clone();
        let runner: Arc<dyn ViewRunner> = Arc::new(runner);
        let drawn = view_wire::Frame {
            root: Some(view_wire::Node::empty()),
            ..Default::default()
        };
        seat_ticking_on_for_test(&runner, &app.net.network, chat, 560, &[drawn]);
        turn(&app, &mut native);
        follow_items_for_test(&app.net.network, chat, shows_room_1);
        desk_of(&app, key, &native).update(&mut native, |desk, cx| {
            desk.set_item(shows_room_1, "room/1".into(), cx)
        });
        Self {
            app,
            key,
            native,
            chat,
            shows_room_1,
            pump,
        }
    }

    fn whose_view_is_busy(chat: &'static str, cx: &mut TestAppContext) -> Self {
        let mut console = Self::with(chat, cx);
        console.pump.hold();
        let seats = console.app.seats.clone();
        let view = console.shows_room_1;
        console.native.update(|_, cx| {
            let seat = seats.read(cx).seat(view).expect("its seat");
            seat.update(cx, |seat, cx| {
                _ = seat.ask_item("something else".into(), cx)
            });
        });
        turn(&console.app, &mut console.native);
        let is_busy = console.native.update(|_, cx| {
            let seat = seats.read(cx).seat(view).expect("its seat");
            seat.read(cx).in_flight()
        });
        assert!(is_busy);
        console
    }

    fn press(&mut self, row: &str) {
        let windows = self.app.windows.clone();
        let key = self.key;
        let slotted = self.native.update(|_, cx| {
            let own = windows.read(cx).own(key).expect("the console");
            let sidebar = own.sidebar.clone();
            sidebar.update(cx, |slot, cx| slot.seat(Some("sidebar"), cx));
            let slotted = sidebar.read(cx).hosted().expect("a seated sidebar");
            slotted.instance
        });
        self.press_in(("sidebar", slotted), row);
    }

    fn press_in(&mut self, view: (&'static str, u64), route: &str) {
        let link = format!("duck://{}/{route}", self.chat);
        self.app.windows.update(&mut self.native, |windows, cx| {
            windows.open_link(&windows.home().clone(), &link, Some(view), cx)
        });
        self.turns();
    }

    fn beside(&mut self, route: &str) {
        let link = format!("duck://{}/{route}", self.chat);
        let from = Some((self.chat, self.shows_room_1));
        self.app.windows.update(&mut self.native, |windows, cx| {
            windows.open_link_pane(&windows.home().clone(), &link, from, cx)
        });
        self.turns();
    }

    fn pop_out(&mut self, pane: u64) {
        let desk = desk_of(&self.app, self.key, &self.native);
        let index = desk.read_with(&self.native, |desk, _| {
            let mut panes = desk.get().panes.iter();
            panes.position(|it| it.instance == pane)
        });
        let (key, index) = (self.key, index.expect("it is on the desk"));
        self.app.windows.update(&mut self.native, |windows, cx| {
            windows.pop_out(key, index, None, None, cx)
        });
        self.turns();
    }

    fn window_in_front(&self) -> Option<WindowKey> {
        let windows = &self.app.windows;
        windows.read_with(&self.native, |windows, _| windows.front())
    }

    fn panes(&self) -> (Vec<u64>, Option<u64>) {
        desk_of(&self.app, self.key, &self.native).read_with(&self.native, |desk, _| {
            let layout = desk.get();
            let of_chat = |pane: &&crate::ui::layout::Pane| pane.program() == Some(self.chat);
            let panes = layout.panes.iter().filter(of_chat);
            let has_the_keys = layout.panes.get(layout.focused());
            (
                panes.map(|pane| pane.instance).collect(),
                has_the_keys.map(|pane| pane.instance),
            )
        })
    }

    fn in_front(&self) -> u64 {
        self.panes().1.expect("a pane in front")
    }

    fn count(&self) -> usize {
        self.panes().0.len()
    }

    fn sent_to(&self, pane: u64) -> Option<String> {
        take_route(&self.app.net.network, self.chat, pane)
    }

    fn ask_about(&self, row: &str) -> Option<u64> {
        let asks = item_asks_for_test(&self.app.net.network, self.chat, self.shows_room_1);
        let about_it = asks.into_iter().find(|(_, asked)| asked == row);
        about_it.map(|(ask, _)| ask)
    }

    fn view_says_the_item_of(&mut self, row: &str, item: &str) {
        let ask = self.ask_about(row).expect("it was asked");
        let said = SeatsEvent::Item(self.shows_room_1, ask, item.to_owned());
        self.app
            .seats
            .update(&mut self.native, |_, cx| cx.emit(said));
        self.turns();
    }

    /// An answer held back here never comes, so its call is one that goes on past its slice.
    fn turns(&mut self) {
        turn(&self.app, &mut self.native);
        self.pump.past(1);
    }
}

#[gpui_kit::test]
fn a_row_opens_at_once_and_is_known_by_its_item_once_that_is_said(cx: &mut TestAppContext) {
    let mut console = Console::whose_view_is_busy("busy-opens", cx);
    console.press("room/2/5");
    let opened = console.in_front();
    assert_eq!(console.count(), 2, "the press waits for the busy view");
    assert_ne!(opened, console.shows_room_1);
    assert_eq!(console.sent_to(opened).as_deref(), Some("room/2/5"));

    console.view_says_the_item_of("room/2/5", "room/2");
    assert_eq!((console.count(), console.in_front()), (2, opened));
    console.press("room/1");
    console.press("room/2");
    assert_eq!((console.count(), console.in_front()), (2, opened));
}

#[gpui_kit::test]
fn a_row_whose_own_item_a_pane_shows_brings_it_up_and_asks_no_view(cx: &mut TestAppContext) {
    let mut console = Console::whose_view_is_busy("busy-exact", cx);
    console.press("room/2");
    assert_ne!(console.in_front(), console.shows_room_1);
    console.press("room/1");
    assert_eq!(console.in_front(), console.shows_room_1);
    assert_eq!(console.count(), 2);
    assert_eq!(console.ask_about("room/1"), None);
}

#[gpui_kit::test]
fn a_pane_opened_ahead_gives_way_to_the_one_that_shows_its_item(cx: &mut TestAppContext) {
    let mut console = Console::whose_view_is_busy("busy-gives-way", cx);
    let shows_room_1 = console.shows_room_1;
    console.press("room/1/9");
    assert_ne!(console.in_front(), shows_room_1);
    console.view_says_the_item_of("room/1/9", "room/1");
    assert_eq!(console.panes(), (vec![shows_room_1], Some(shows_room_1)));
    assert_eq!(console.sent_to(shows_room_1).as_deref(), Some("room/1/9"));

    console.press("room/1/7");
    console.press("room/3");
    let pressed_last = console.in_front();
    console.view_says_the_item_of("room/1/7", "room/1");
    let (panes, in_front) = console.panes();
    assert_eq!(panes.len(), 2, "{panes:?}");
    assert_eq!(
        in_front,
        Some(pressed_last),
        "it came over what was pressed last"
    );
    assert_eq!(console.sent_to(shows_room_1).as_deref(), Some("room/1/7"));
}

#[gpui_kit::test]
fn a_pane_opened_ahead_stays_once_it_has_come(cx: &mut TestAppContext) {
    let mut console = Console::whose_view_is_busy("busy-has-come", cx);
    console.press("room/1/9");
    let opened = console.in_front();
    let ask = console.ask_about("room/1/9").expect("it was asked");
    let network = console.app.net.network.clone();
    seat_drawing_for_test(&network, console.chat, 560, view_wire::Node::empty());
    turn(&console.app, &mut console.native);
    let seats = console.app.seats.clone();
    let has_come = console.native.update(|_, cx| {
        let seat = seats.read(cx).seat(opened).expect("its seat");
        seat.read(cx).has_come()
    });
    assert!(has_come);
    let said = SeatsEvent::Item(console.shows_room_1, ask, "room/1".into());
    seats.update(&mut console.native, |_, cx| cx.emit(said));
    turn(&console.app, &mut console.native);
    assert_eq!((console.count(), console.in_front()), (2, opened));
}

#[gpui_kit::test]
fn the_row_pressed_last_is_in_front_and_no_press_is_lost(cx: &mut TestAppContext) {
    let mut console = Console::with("busy-in-turn", cx);
    console.press("room/2/5");
    assert_eq!(console.count(), 1, "a view with nothing else to do answers");
    console.press("room/3/1");
    assert_eq!(
        console.count(),
        2,
        "the row pressed first opens by the next press"
    );
    let pressed_first = console.in_front();
    assert_eq!(console.sent_to(pressed_first).as_deref(), Some("room/2/5"));
    console.view_says_the_item_of("room/3/1", "room/3");
    let pressed_last = console.in_front();
    assert_eq!(console.count(), 3);
    assert_eq!(console.sent_to(pressed_last).as_deref(), Some("room/3/1"));
    console.view_says_the_item_of("room/2/5", "room/2");
    assert_eq!((console.count(), console.in_front()), (3, pressed_last));
}

#[gpui_kit::test]
fn a_pane_opened_ahead_and_sent_on_stays_where_it_was_sent(cx: &mut TestAppContext) {
    let mut console = Console::whose_view_is_busy("busy-sent-on", cx);
    let shows_room_1 = console.shows_room_1;
    console.press("room/1/9");
    let opened = console.in_front();
    console.press_in((console.chat, opened), "room/2/5");
    console.press("room/3");
    let pressed_last = console.in_front();
    assert_eq!(console.sent_to(opened).as_deref(), Some("room/2/5"));
    console.view_says_the_item_of("room/1/9", "room/1");
    let (panes, in_front) = console.panes();
    assert!(panes.contains(&opened), "its own link went with it");
    assert_eq!(in_front, Some(pressed_last));
    assert_eq!(console.sent_to(shows_room_1), None);
}

#[gpui_kit::test]
fn a_view_that_answers_late_brings_no_window_over_what_the_person_went_on_to(
    cx: &mut TestAppContext,
) {
    let mut console = Console::whose_view_is_busy("busy-elsewhere", cx);
    let shows_room_1 = console.shows_room_1;
    console.pop_out(shows_room_1);
    let its_window = popped(&console.app, console.key, &console.native);
    console.press("room/1/9");
    assert_eq!(console.window_in_front(), Some(console.key));
    console.view_says_the_item_of("room/1/9", "room/1");
    assert_eq!(console.window_in_front(), Some(its_window));
    assert_eq!(console.count(), 0);
    assert_eq!(console.sent_to(shows_room_1).as_deref(), Some("room/1/9"));

    console.press("room/1/7");
    console.native.deactivate_window();
    assert_eq!(console.window_in_front(), None);
    console.view_says_the_item_of("room/1/7", "room/1");
    assert_eq!(console.window_in_front(), None);
    assert_eq!(console.count(), 0);
    assert_eq!(console.sent_to(shows_room_1).as_deref(), Some("room/1/7"));
}

#[gpui_kit::test]
fn a_pane_opened_ahead_in_a_window_of_its_own_takes_that_window_along(cx: &mut TestAppContext) {
    let mut console = Console::whose_view_is_busy("busy-popped-out", cx);
    let shows_room_1 = console.shows_room_1;
    console.press("room/1/9");
    let opened = console.in_front();
    console.pop_out(opened);
    assert_eq!(window_count(&console.app, &console.native), 2);
    console.view_says_the_item_of("room/1/9", "room/1");
    assert_eq!(window_count(&console.app, &console.native), 1);
    assert_eq!(console.panes(), (vec![shows_room_1], Some(shows_room_1)));
}

#[gpui_kit::test]
fn a_link_from_elsewhere_leaves_the_open_item_and_reuses_the_tab_of_its_own(
    cx: &mut TestAppContext,
) {
    let mut console = Console::with("other-program-link", cx);
    let first = console.shows_room_1;
    let from = ("other", 999);
    console.press_in(from, "room/2/5");
    console.view_says_the_item_of("room/2/5", "room/2");
    let second = console.in_front();
    assert_ne!(first, second);
    assert_eq!(console.sent_to(first), None);
    assert_eq!(console.sent_to(second).as_deref(), Some("room/2/5"));
    console.press_in(from, "room/1");
    assert_eq!(console.in_front(), first);
    console.press_in(from, "room/2");
    assert_eq!((console.count(), console.in_front()), (2, second));
    console.press_in(from, "room/1/9");
    console.view_says_the_item_of("room/1/9", "room/1");
    assert_eq!((console.count(), console.in_front()), (2, first));
    assert_eq!(console.sent_to(first).as_deref(), Some("room/1/9"));
}

#[gpui_kit::test]
fn a_link_with_no_item_can_still_use_the_programs_pane(cx: &mut TestAppContext) {
    let mut console = Console::with("no-link-item", cx);
    console.press_in(("other", 999), "pick");
    console.view_says_the_item_of("pick", "");
    assert_eq!(console.count(), 1);
    assert_eq!(
        console.sent_to(console.shows_room_1).as_deref(),
        Some("pick")
    );
}

#[gpui_kit::test]
fn beside_raises_the_tab_even_for_another_route_in_the_asking_tab(cx: &mut TestAppContext) {
    let mut console = Console::with("beside-an-item", cx);
    console.beside("room/2/5");
    console.view_says_the_item_of("room/2/5", "room/2");
    let second = console.in_front();
    assert_ne!(second, console.shows_room_1);
    console.press_in(("other", 999), "room/1");
    console.beside("room/2/9");
    console.view_says_the_item_of("room/2/9", "room/2");
    assert_eq!((console.count(), console.in_front()), (2, second));
    assert_eq!(console.sent_to(second).as_deref(), Some("room/2/9"));
    console.beside("room/1/3");
    console.view_says_the_item_of("room/1/3", "room/1");
    assert_eq!(
        (console.count(), console.in_front()),
        (2, console.shows_room_1)
    );
    assert_eq!(
        console.sent_to(console.shows_room_1).as_deref(),
        Some("room/1/3")
    );
}

#[gpui_kit::test]
fn a_second_press_keeps_the_earlier_item_without_giving_it_the_keys_back(cx: &mut TestAppContext) {
    let mut console = Console::with("two-linked-items", cx);
    let from = ("other", 999);
    console.press_in(from, "room/2/5");
    console.press_in(from, "room/3/2");
    let second = console.in_front();
    assert_ne!(second, console.shows_room_1);
    console.view_says_the_item_of("room/3/2", "room/3");
    let third = console.in_front();
    console.view_says_the_item_of("room/2/5", "room/2");
    assert_eq!((console.count(), console.in_front()), (3, third));
    console.press_in(from, "room/2");
    assert_eq!(console.in_front(), second);
}

#[gpui_kit::test]
fn beside_waits_for_the_busy_view_to_identify_its_own_item(cx: &mut TestAppContext) {
    let mut console = Console::whose_view_is_busy("busy-beside", cx);
    console.beside("room/1/3");
    assert_eq!(console.count(), 1);
    console.view_says_the_item_of("room/1/3", "room/1");
    assert_eq!(
        (console.count(), console.in_front()),
        (1, console.shows_room_1)
    );
    assert_eq!(
        console.sent_to(console.shows_room_1).as_deref(),
        Some("room/1/3")
    );
}

#[gpui_kit::test]
fn a_late_item_name_does_not_close_a_root_that_was_already_open(cx: &mut TestAppContext) {
    let mut console = Console::with("waiting-with-a-root", cx);
    let desk = desk_of(&console.app, console.key, &console.native);
    desk.update(&mut console.native, |desk, cx| {
        desk.another(console.chat, cx)
    });
    let root = console.in_front();
    console.press_in(("other", 999), "room/1/5");
    console.press_in(("other", 999), "room/1");
    assert_eq!(console.sent_to(root), None);
    assert_eq!(console.count(), 3);
    console.view_says_the_item_of("room/1/5", "room/1");
    assert_eq!(
        console.panes(),
        (vec![console.shows_room_1, root], Some(console.shows_room_1))
    );
    assert_eq!(
        console.sent_to(console.shows_room_1).as_deref(),
        Some("room/1/5")
    );
}
