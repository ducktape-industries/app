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
