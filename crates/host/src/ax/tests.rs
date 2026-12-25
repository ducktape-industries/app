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
    let (asks, calls) = futures::channel::mpsc::unbounded();
    let closed = Rc::new(Cell::new(false));
    let done = closed.clone();
    cx.spawn(async move |mut cx| {
        let door = Door {
            windows: &|_| {
                let named = |(window, ..): &inspect::Seated| {
                    let key = crate::runtime::WindowKey(window.window_id().as_u64());
                    (format!("window-{}", key.0), key, *window)
                };
                seats.iter().map(named).collect()
            },
            settle: &|_| None,
            keep: &|_, _| None,
            chords: &Vec::new,
            views: &|_| seats.clone(),
            reach: &|_| None,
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

#[gpui_kit::test]
fn a_wait_holds_up_no_other_call_and_ends_when_its_caller_leaves(cx: &mut TestAppContext) {
    let (asks, closed) = served(Vec::new(), cx);
    let never = Wait {
        role: None,
        name: Some("never".into()),
        state: None,
        scope: None,
        gone: false,
        deadline_ms: 3_600_000,
    };
    let mut waiting = ask(&asks, Request::Wait(never));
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
