//! The door answers each call on its own, whatever another waits for.

use super::*;
use gpui_kit::TestAppContext;
use std::cell::Cell;

type Asks = futures::channel::mpsc::UnboundedSender<Call>;

fn ask(asks: &Asks, request: Request) -> oneshot::Receiver<Reply> {
    let (reply, owed) = oneshot::channel();
    asks.unbounded_send((request, reply))
        .expect("the door is open");
    owed
}

fn served(seats: Vec<inspect::Seated>, cx: &TestAppContext) -> (Asks, Rc<Cell<bool>>) {
    let named = |(window, ..): &inspect::Seated| *window;
    let windows = seats.iter().map(named).collect();
    served_over(windows, seats, None, cx)
}

fn served_over(
    windows: Vec<AnyWindowHandle>,
    seats: Vec<inspect::Seated>,
    a11y: Option<Rc<WindowA11y>>,
    cx: &TestAppContext,
) -> (Asks, Rc<Cell<bool>>) {
    let (asks, calls) = futures::channel::mpsc::unbounded();
    let closed = Rc::new(Cell::new(false));
    let done = closed.clone();
    cx.spawn(async move |mut cx| {
        let door = Door {
            windows: &|_| {
                let named = |window: &AnyWindowHandle| {
                    let key = crate::runtime::WindowKey(window.window_id().as_u64());
                    (format!("window-{}", key.0), key, *window)
                };
                windows.iter().map(named).collect()
            },
            settle: &|_| None,
            keep: &|_, _| None,
            chords: &|_| Vec::new(),
            views: &|_| seats.clone(),
            reach: &|_| a11y.clone(),
            stopped: &|_| Vec::new(),
            working: &|_| Vec::new(),
        };
        serve(calls, door, &mut cx).await;
        done.set(true);
    })
    .detach();
    (asks, closed)
}

/// The status and the words the door answers `ask` with, `seat` being all it serves.
pub(crate) fn asked(
    ask: inspect::Ask,
    seat: inspect::Seated,
    cx: &TestAppContext,
) -> (u16, String) {
    let (asks, _closed) = served(vec![seat], cx);
    let mut owed = self::ask(&asks, Request::Inspect(ask));
    cx.run_until_parked();
    let answered = owed.try_recv().expect("answered").expect("answered");
    (answered.status, answered.body)
}

/// A wait for what never comes.
fn never() -> Request {
    Request::Wait(Wait {
        role: None,
        name: Some("never".into()),
        state: None,
        scope: None,
        gone: false,
        deadline_ms: 3_600_000,
    })
}

#[gpui_kit::test]
fn a_wait_holds_up_no_other_call_and_ends_when_its_caller_leaves(cx: &mut TestAppContext) {
    let (asks, closed) = served(Vec::new(), cx);
    let mut waiting = ask(&asks, never());
    cx.run_until_parked();
    let mut read = ask(&asks, Request::Actions(Filter::default()));
    cx.run_until_parked();
    let answered = read.try_recv().expect("answered").expect("answered");
    assert_eq!((answered.status, answered.body.as_str()), (200, "[]"));
    assert!(matches!(waiting.try_recv(), Ok(None)), "the wait ended");
    drop(asks);
    cx.run_until_parked();
    assert!(
        !closed.get(),
        "the wait was given up while its caller waits"
    );
    drop(waiting);
    cx.run_until_parked();
    assert!(closed.get(), "the wait outlived its caller");
}

#[gpui_kit::test]
fn a_windows_tree_is_read_while_a_call_goes_on_and_no_longer(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let window = cx.add_window(|_, _| Panes(1)).into();
    let a11y = Rc::new(WindowA11y::default());
    let (asks, _closed) = served_over(vec![window], Vec::new(), Some(a11y.clone()), cx);
    let answered = |request| {
        let mut owed = ask(&asks, request);
        cx.run_until_parked();
        assert!(matches!(owed.try_recv(), Ok(Some(_))), "answered");
    };
    answered(Request::Actions(Filter::default()));
    assert!(!a11y.is_read(), "the call was answered");
    let waiting = ask(&asks, never());
    cx.run_until_parked();
    assert!(a11y.is_read());
    answered(Request::Actions(Filter::default()));
    assert!(a11y.is_read(), "the wait goes on");
    drop(waiting);
    cx.run_until_parked();
    assert!(!a11y.is_read(), "the caller left");
}

#[test]
fn the_rules_are_the_ones_docs_ax_lists() {
    let listed: Vec<(&str, &str)> = include_str!("../../../../docs/ax.md")
        .lines()
        .skip_while(|line| !line.starts_with("### 1.2"))
        .take_while(|line| !line.starts_with("### 1.3"))
        .filter(|line| line.starts_with("| AX-"))
        .map(|line| {
            let mut cells = line.trim_matches('|').rsplit('|').map(str::trim);
            let severity = cells.nth(1).expect("a severity");
            (cells.next_back().expect("an id"), severity)
        })
        .collect();
    let held: Vec<(&str, &str)> = audit::RULES
        .iter()
        .map(|rule| match rule.severity {
            audit::Severity::Error => (rule.id, "error"),
            audit::Severity::Warn => (rule.id, "warn"),
        })
        .collect();
    assert_eq!(listed, held);
}

#[derive(Clone, Copy, PartialEq)]
enum Says {
    Nothing,
    AsDrawn,
    InFull,
    WithAStepToCome,
    AsItGoes,
}

struct Spoken {
    says: Says,
}

impl gpui_kit::Render for Spoken {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, IntoElement as _, ParentElement as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, div};
        let label = |said| div().id("words").role(Role::Label).aria_label(said);
        div().child(match self.says {
            Says::Nothing => div().child("5m").into_any_element(),
            Says::AsDrawn => label("5m").child("5m").into_any_element(),
            Says::InFull => label("5 minutes ago")
                .child(crate::a11y::said_otherwise(div()).child("5m"))
                .into_any_element(),
            Says::WithAStepToCome => label("Delay for 5m").child("5m…").into_any_element(),
            Says::AsItGoes => crate::a11y::leaving(div().id("goes"))
                .child("5m")
                .into_any_element(),
        })
    }
}

/// The rules broken by a window that draws a few words and `says` them so.
fn broken_by_words(says: Says, cx: &mut TestAppContext) -> Vec<&'static str> {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Spoken { says });
    cx.update(|window, _| window.simulate_a11y());
    cx.run_until_parked();
    cx.update(|window, _| {
        let tree = window.sent_a11y_tree();
        let reading = audit::Reading {
            snapshots: vec![snapshot("app", tree.as_ref(), window, true)],
            painted: words::painted(tree.as_ref(), window),
            ..Default::default()
        };
        let report = audit::audit(&reading, false);
        report.errors().map(|broken| broken.rule).collect()
    })
}

#[gpui_kit::test]
fn words_painted_that_no_node_says_break_a_rule(cx: &mut TestAppContext) {
    assert_eq!(broken_by_words(Says::Nothing, cx), ["AX-125"]);
}

#[gpui_kit::test]
fn words_painted_that_a_node_says_break_none(cx: &mut TestAppContext) {
    assert_eq!(broken_by_words(Says::AsDrawn, cx), Vec::<&str>::new());
}

#[gpui_kit::test]
fn words_of_what_is_leaving_break_none(cx: &mut TestAppContext) {
    assert_eq!(broken_by_words(Says::AsItGoes, cx), Vec::<&str>::new());
}

#[gpui_kit::test]
fn words_drawn_short_and_said_in_full_break_none(cx: &mut TestAppContext) {
    assert_eq!(broken_by_words(Says::InFull, cx), Vec::<&str>::new());
}

#[gpui_kit::test]
fn the_dots_of_a_step_to_come_are_not_asked_of_a_name(cx: &mut TestAppContext) {
    let broken = broken_by_words(Says::WithAStepToCome, cx);
    assert_eq!(broken, Vec::<&str>::new());
}

struct PlanLinked {
    says_where: bool,
}

impl gpui_kit::Render for PlanLinked {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, Styled as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, accesskit, div, px, size};
        let says_where = self.says_where;
        (div().id("text").size_full().role(Role::Group))
            .aria_label("Read the plan")
            .a11y_synthetic_children(move |tree| {
                let mut link = accesskit::Node::new(Role::Link);
                link.set_label("the plan");
                link.add_action(accesskit::Action::Click);
                let id = tree.synthetic_node_id("the plan");
                let its_line = gpui_kit::Bounds::new(Default::default(), size(px(60.), px(20.)));
                match says_where {
                    true => tree.push_child_at(id, link, its_line),
                    false => tree.push_child(id, link),
                };
            })
    }
}

#[gpui_kit::test]
fn a_pressable_node_that_stands_nowhere_breaks_a_rule(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for (says_where, broken) in [(false, true), (true, false)] {
        let (_, cx) = cx.add_window_view(|_, _| PlanLinked { says_where });
        cx.update(|window, _| window.simulate_a11y());
        cx.run_until_parked();
        let report = cx.update(|window, _| {
            let tree = window.sent_a11y_tree();
            let reading = audit::Reading {
                snapshots: vec![snapshot("app", tree.as_ref(), window, true)],
                ..Default::default()
            };
            audit::audit(&reading, false)
        });
        let breaks = |rule| report.violations.iter().any(|broken| broken.rule == rule);
        assert_eq!(breaks("AX-139"), broken);
        assert!(
            !breaks("AX-017"),
            "a link among words is as high as its line"
        );
    }
}

struct Panes(usize);

impl gpui_kit::Render for Panes {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, div, px};
        let pane = |nth: usize| {
            let shown = div()
                .id("shown")
                .size(px(24.))
                .role(Role::Label)
                .aria_label("Shown")
                .accessibility_id(crate::render::in_view("files", "shown".to_owned()));
            div()
                .id(("pane", nth))
                .role(Role::Group)
                .aria_label(format!("Pane {nth}"))
                .accessibility_id(format!("pane/{nth}"))
                .child(shown)
        };
        div().children((0..self.0).map(pane))
    }
}

/// The ids the door gives what `panes` windows of one program show.
fn ids_shown(panes: usize, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Panes(panes));
    cx.update(|window, _| window.simulate_a11y());
    cx.run_until_parked();
    cx.update(|window, _| {
        let tree = window.sent_a11y_tree();
        let nodes = snapshot("app", tree.as_ref(), window, true);
        let shown = nodes.into_iter().filter(|node| node.name == "Shown");
        shown.map(|node| node.id).collect()
    })
}

#[gpui_kit::test]
fn a_program_in_one_window_is_named_by_itself(cx: &mut TestAppContext) {
    assert_eq!(ids_shown(1, cx), ["app:files/shown"]);
}

#[gpui_kit::test]
fn two_windows_of_one_program_are_named_by_where_each_stands(cx: &mut TestAppContext) {
    let ids = ids_shown(2, cx);
    let [first, second] = ids.as_slice() else {
        panic!("{ids:?}");
    };
    assert!(first.ends_with("pane/0.shown"), "{ids:?}");
    assert!(second.ends_with("pane/1.shown"), "{ids:?}");
}

struct Groups([&'static str; 2]);

impl gpui_kit::Render for Groups {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, div, px};
        let group = |nth: usize, name: &'static str| {
            let row = div()
                .id("row")
                .role(Role::RadioButton)
                .aria_label("System")
                .aria_toggled(true.into())
                .size(px(24.))
                .on_click(|_, _, _| {});
            div()
                .id(("group", nth))
                .role(Role::RadioGroup)
                .aria_label(name)
                .child(row)
        };
        div().children(
            self.0
                .iter()
                .enumerate()
                .map(|(nth, name)| group(nth, name)),
        )
    }
}

fn rows_said_alike(names: [&'static str; 2], cx: &mut TestAppContext) -> usize {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| Groups(names));
    cx.update(|window, _| window.simulate_a11y());
    cx.run_until_parked();
    cx.update(|window, _| {
        let tree = window.sent_a11y_tree();
        let reading = audit::Reading {
            snapshots: vec![snapshot("app", tree.as_ref(), window, true)],
            ..Default::default()
        };
        let report = audit::audit(&reading, false);
        let alike = report
            .violations
            .iter()
            .filter(|broken| broken.rule == "AX-016");
        alike.count()
    })
}

#[gpui_kit::test]
fn the_same_answer_to_two_questions_is_no_twin(cx: &mut TestAppContext) {
    assert_eq!(rows_said_alike(["Language", "Theme"], cx), 0);
}

#[gpui_kit::test]
fn the_same_answer_to_one_question_twice_is(cx: &mut TestAppContext) {
    assert_eq!(rows_said_alike(["Theme", "Theme"], cx), 2);
}

/// The third of what a list in a message holds, and how many that list says it holds.
struct Third(Option<usize>);

impl gpui_kit::Render for Third {
    #[cfg_attr(
        not(target_arch = "wasm32"),
        expect(
            clippy::disallowed_methods,
            reason = "each place is handed over as from_zero has it"
        )
    )]
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::prelude::*;
        use gpui_kit::{Role, div, px};
        let [first, third] = [1, 3].map(|place| crate::a11y::from_zero(place).unwrap());
        let option = div()
            .id("option")
            .role(Role::ListBoxOption)
            .aria_label("Design")
            .aria_position_in_set(third)
            .size(px(24.));
        let found = div()
            .id("found")
            .role(Role::ListBox)
            .aria_label("Found")
            .when_some(self.0, |list, of| list.aria_size_of_set(of))
            .child(option);
        let message = div()
            .id("message")
            .role(Role::Row)
            .aria_label("Which one?")
            .aria_position_in_set(first)
            .child(found);
        let messages = div()
            .id("messages")
            .role(Role::Grid)
            .aria_label("Messages")
            .aria_size_of_set(2)
            .child(message);
        div().child(messages)
    }
}

#[gpui_kit::test]
fn a_row_is_one_of_as_many_as_the_list_it_stands_in_says(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    for (of, broken) in [(None, 0), (Some(3), 0), (Some(2), 1)] {
        let (_, cx) = cx.add_window_view(|_, _| Third(of));
        cx.update(|window, _| window.simulate_a11y());
        cx.run_until_parked();
        let found = cx.update(|window, _| {
            let tree = window.sent_a11y_tree();
            let reading = audit::Reading {
                snapshots: vec![snapshot("app/chat", tree.as_ref(), window, true)],
                ..Default::default()
            };
            let report = audit::audit(&reading, false);
            let broken = report.violations.iter();
            broken.filter(|broken| broken.rule == "AX-112").count()
        });
        assert_eq!(found, broken, "of {of:?}");
    }
}

struct ScrolledPast {
    names: usize,
}

impl gpui_kit::Render for ScrolledPast {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, div, px};
        let names = (0..self.names).map(|nth| {
            let name = div()
                .id(("name", nth))
                .role(Role::Heading)
                .aria_label("Add this phone")
                .absolute()
                .top(px(-200.))
                .size(px(40.));
            crate::a11y::at_level(name, 1)
        });
        div().size_full().children(names)
    }
}

fn a_screen_scrolled_past_its_names_breaks(
    names: usize,
    cx: &mut TestAppContext,
) -> Vec<&'static str> {
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|_, _| ScrolledPast { names });
    cx.update(|window, _| window.simulate_a11y());
    cx.run_until_parked();
    cx.update(|window, _| {
        let tree = window.sent_a11y_tree();
        let reading = audit::Reading {
            snapshots: vec![snapshot("app", tree.as_ref(), window, true)],
            names: screen_names(tree.as_ref()),
            ..Default::default()
        };
        let report = audit::audit(&reading, true);
        report.errors().map(|broken| broken.rule).collect()
    })
}

#[gpui_kit::test]
fn a_screen_scrolled_past_its_name_still_has_it(cx: &mut TestAppContext) {
    let broken = a_screen_scrolled_past_its_names_breaks(1, cx);
    assert_eq!(broken, Vec::<&str>::new());
}

#[gpui_kit::test]
fn a_screen_with_no_name_or_two_breaks_a_rule(cx: &mut TestAppContext) {
    for names in [0, 2] {
        let broken = a_screen_scrolled_past_its_names_breaks(names, cx);
        assert_eq!(broken, ["AX-018"], "{names}");
    }
}

/// A window whose Tab goes to the next stop, as the shells' own does.
struct Tabbed<V> {
    view: gpui_kit::Entity<V>,
    keys: gpui_kit::FocusHandle,
}

impl<V: gpui_kit::Render> gpui_kit::Render for Tabbed<V> {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _};
        gpui_kit::div()
            .track_focus(&self.keys)
            .on_key_down(|event, window, cx| {
                if event.keystroke.key == "tab" {
                    window.focus_next(cx);
                }
            })
            .child(self.view.clone())
    }
}

/// What a reader of the tree finds of `view`, and what a Tab walk through it reads.
fn walked<V: gpui_kit::Render>(
    view: impl FnOnce(&mut gpui_kit::Context<V>) -> V,
    cx: &mut TestAppContext,
) -> (Vec<AxNode>, audit::Reading) {
    use gpui_kit::AppContext as _;
    cx.update(gpui_kit::init);
    let (_, cx) = cx.add_window_view(|window, cx| {
        let keys = cx.focus_handle();
        keys.focus(window, cx);
        Tabbed {
            view: cx.new(view),
            keys,
        }
    });
    cx.update(|window, _| window.simulate_a11y());
    cx.run_until_parked();
    let read = |window: &mut gpui_kit::Window, _: &mut gpui_kit::App| {
        let tree = window.sent_a11y_tree();
        snapshot("app", tree.as_ref(), window, true)
    };
    let mut observer = cx
        .update(|window, cx| audit::Observer::open(window, cx, true, false, |_: &str| true, read));
    while cx.update(|window, cx| observer.press(window, cx)) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            crate::render::draw_frame(window, cx);
            observer.read(window, cx)
        });
    }
    let nodes = cx.update(read);
    let reading = cx.update(|window, cx| observer.finish(window, cx));
    (nodes, reading)
}

fn broken_by(reading: &audit::Reading, rule: &str) -> Vec<String> {
    let report = audit::audit(reading, false);
    let broken = report.errors().filter(|broken| broken.rule == rule);
    broken.map(|broken| broken.message.clone()).collect()
}

struct TurnsToItsFirstScreen {
    tabs: gpui_kit::FocusHandle,
    page: usize,
    is_further_in: bool,
}

impl gpui_kit::Render for TurnsToItsFirstScreen {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, div, px};
        let ink = crate::a11y::ink(cx);
        let pressed = |id: &'static str, role: Role| {
            let element = div().id(id).role(role).aria_label(id).size(px(24.));
            element.on_click(|_, _, _| {})
        };
        let tab = |nth: usize| {
            let stop = (nth == self.page).then_some(&self.tabs);
            crate::a11y::roving_item(pressed(["One", "Two"][nth], Role::Tab), stop, ink)
        };
        let moved = cx.weak_entity();
        let tabs = crate::a11y::roving(
            div().id("tabs").role(Role::TabList).aria_label("Pages"),
            &self.tabs,
            gpui_kit::accesskit::Orientation::Horizontal,
            [self.page, 2],
            move |to, _, cx| {
                let _ = moved.update(cx, |this: &mut Self, cx| {
                    (this.page, this.is_further_in) = (to, false);
                    cx.notify();
                });
            },
        );
        let back = || crate::a11y::keyboard(pressed("Back", Role::Button), ink);
        div()
            .child(tabs.children([0, 1].map(tab)))
            .children(self.is_further_in.then(back))
    }
}

#[gpui_kit::test]
fn a_tab_lists_arrows_are_tried_once_the_walk_has_reached_what_they_take_away(
    cx: &mut TestAppContext,
) {
    let view = |cx: &mut gpui_kit::Context<TurnsToItsFirstScreen>| TurnsToItsFirstScreen {
        tabs: cx.focus_handle().tab_stop(true),
        page: 0,
        is_further_in: true,
    };
    let (_, reading) = walked(view, cx);
    assert_eq!(broken_by(&reading, "AX-021"), Vec::<String>::new());
    assert_eq!(reading.arrows.len(), 1, "the tab list was not tried");
    assert_eq!(broken_by(&reading, "AX-107"), Vec::<String>::new());
}

struct PickTakesItAway {
    stop: gpui_kit::FocusHandle,
    is_gone: bool,
}

impl gpui_kit::Render for PickTakesItAway {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, div, px};
        let ink = crate::a11y::ink(cx);
        let row = |nth: usize| {
            let id = ["Together", "Apart"][nth];
            let element = div().id(id).role(Role::RadioButton).aria_label(id);
            let element = element.aria_toggled((nth == 0).into()).size(px(24.));
            let stop = (nth == 0).then_some(&self.stop);
            crate::a11y::roving_item(element.on_click(|_, _, _| {}), stop, ink)
        };
        let moved = cx.weak_entity();
        let group = || {
            crate::a11y::roving(
                div()
                    .id("windows")
                    .role(Role::RadioGroup)
                    .aria_label("Windows"),
                &self.stop,
                gpui_kit::accesskit::Orientation::Horizontal,
                [0, 2],
                move |_, _, cx| {
                    let _ = moved.update(cx, |this: &mut Self, cx| {
                        this.is_gone = true;
                        cx.notify();
                    });
                },
            )
            .children([0, 1].map(row))
        };
        div().children((!self.is_gone).then(group))
    }
}

#[gpui_kit::test]
fn a_radio_group_its_own_pick_takes_from_the_window_is_not_judged(cx: &mut TestAppContext) {
    let view = |cx: &mut gpui_kit::Context<PickTakesItAway>| PickTakesItAway {
        stop: cx.focus_handle().tab_stop(true),
        is_gone: false,
    };
    let (nodes, reading) = walked(view, cx);
    let left = nodes.iter().any(|node| node.name == "Windows");
    assert!(!left, "no arrow picked in it");
    assert_eq!(broken_by(&reading, "AX-107"), Vec::<String>::new());
}

struct ReachesBackIn;

impl gpui_kit::Render for ReachesBackIn {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, div, px};
        let button = div()
            .id("blue")
            .role(Role::RadioButton)
            .aria_label("Blue")
            .aria_toggled(true.into())
            .flex_shrink_0()
            .size(px(32.))
            .on_click(|_, _, _| {});
        let group = div()
            .id("accent")
            .role(Role::RadioGroup)
            .aria_label("Accent")
            .absolute()
            .top(px(-30.))
            .h(px(28.));
        div().size_full().relative().child(group.child(button))
    }
}

#[gpui_kit::test]
fn a_radio_group_scrolled_out_of_the_window_takes_its_buttons_with_it(cx: &mut TestAppContext) {
    let (nodes, _) = walked(|_| ReachesBackIn, cx);
    let names: Vec<&str> = nodes.iter().map(|node| node.name.as_str()).collect();
    assert!(!names.contains(&"Blue"), "{names:?}");
}

struct FieldBesideItsList {
    field: gpui_kit::FocusHandle,
}

impl gpui_kit::Render for FieldBesideItsList {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        _: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{InteractiveElement as _, ParentElement as _, Styled as _};
        use gpui_kit::{Role, StatefulInteractiveElement as _, div, px};
        let named = |id: &'static str, role: Role| div().id(id).role(role).aria_label(id);
        let row = named("ada", Role::ListBoxOption).size(px(24.));
        let field = named("Find", Role::TextInput).size(px(24.));
        div()
            .child(field.track_focus(&self.field))
            .child(named("Found", Role::ListBox).child(row.aria_active_descendant_of(&self.field)))
    }
}

#[gpui_kit::test]
fn a_field_says_which_row_of_the_list_beside_it_the_keys_are_on(cx: &mut TestAppContext) {
    let view = |cx: &mut gpui_kit::Context<FieldBesideItsList>| FieldBesideItsList {
        field: cx.focus_handle().tab_stop(true),
    };
    let (nodes, reading) = walked(view, cx);
    let named = |name: &str| nodes.iter().find(|node| node.name == name).unwrap();
    let row = Some(named("ada").id.clone());
    assert_eq!(named("Find").more.active_descendant, row);
    assert_eq!(broken_by(&reading, "AX-021"), Vec::<String>::new());
}
