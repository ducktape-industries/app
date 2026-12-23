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

fn served(cx: &TestAppContext) -> (Asks, Rc<Cell<bool>>) {
    let (asks, calls) = futures::channel::mpsc::unbounded();
    let closed = Rc::new(Cell::new(false));
    let done = closed.clone();
    cx.spawn(async move |mut cx| {
        let door = Door {
            windows: &|_| Vec::new(),
            settle: &|_| None,
            keep: &|_, _| None,
            chords: &Vec::new,
            views: &|_| Vec::new(),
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

#[gpui_kit::test]
fn a_wait_holds_up_no_other_call_and_ends_when_its_caller_leaves(cx: &mut TestAppContext) {
    let (asks, closed) = served(cx);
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
