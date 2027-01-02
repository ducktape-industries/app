use super::asking::Progress;
use super::*;
use futures::channel::oneshot;
use gpui_kit::{AppContext as _, TestAppContext};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use view_runner::trace::Trace;

const APP: &str = "4f1d0c6b2a9e8d7c5b3a190f8e6d4c2b0a917f35";
const COMMIT: &str = "9c2e7a1b4d6f8035e1c9a7b5d3f10e2c4a6b8d70";
const BINARY: &str = "0f3b2c1d4e5f60718293a4b5c6d7e8f9";

#[derive(Clone, Default)]
struct Kept(Arc<Mutex<BTreeMap<String, String>>>);

impl Keeps for Kept {
    fn read(&self, name: &str) -> Option<String> {
        self.0.lock().unwrap().get(name).cloned()
    }

    fn write(&self, name: &str, text: &str) {
        self.0.lock().unwrap().insert(name.into(), text.into());
    }

    fn remove(&self, name: &str) {
        self.0.lock().unwrap().remove(name);
    }
}

fn watched(keeps: &Kept) -> Watched {
    Watched {
        app: APP,
        binary: Some(BINARY.into()),
        keeps: Box::new(keeps.clone()),
        has_panicked: AtomicBool::new(false),
    }
}

struct Arrived {
    report: String,
    answer: Option<oneshot::Sender<Answer>>,
}

/// A road that keeps what was sent and answers each once the test does.
#[derive(Clone, Default)]
struct Address(Rc<RefCell<Vec<Arrived>>>);

impl Address {
    fn stands(cx: &mut TestAppContext) -> Self {
        let address = Self::default();
        let sent = address.0.clone();
        let sends: Sends = Rc::new(move |report| {
            let (answer, answered) = oneshot::channel();
            let answer = Some(answer);
            sent.borrow_mut().push(Arrived { report, answer });
            Box::pin(async move { answered.await.unwrap_or(Answer::NotThrough) })
        });
        cx.update(|cx| cx.set_global(Road { app: APP, sends }));
        address
    }

    fn sent(&self) -> Vec<String> {
        let sent = self.0.borrow();
        sent.iter().map(|arrived| arrived.report.clone()).collect()
    }

    fn answers(&self, answer: Answer, cx: &TestAppContext) {
        let waits = self.0.borrow_mut().last_mut().unwrap().answer.take();
        waits.unwrap().send(answer).unwrap();
        cx.run_until_parked();
    }
}

fn a_screen() -> String {
    let ran = Ran {
        program: "acme/orders",
        commit: COMMIT,
        code: abi::BlobId::Sha256([0x5e; 32]),
    };
    let trace = Trace {
        trap: "panic",
        place: Some("orders-view/src/table.rs:212".into()),
        stack: vec![
            Step {
                function: Some(418),
                offset: Some(96_022),
            },
            Step {
                function: Some(77),
                offset: None,
            },
        ],
    };
    of_a_screen(APP, ran, &ScreenStop::Trace(Some(trace)))
}

fn a_refusal() -> String {
    let ran = Ran {
        program: "acme/orders",
        commit: COMMIT,
        code: abi::BlobId::Sha256([0x5e; 32]),
    };
    let refusal = DrawingRefusal {
        reason: DrawingReason::UndeclaredCapability,
        at: None,
    };
    of_a_screen(APP, ran, &ScreenStop::Refusal(refusal))
}

#[test]
fn a_report_says_where_a_screen_stopped_and_nothing_that_is_not_known() {
    let on = device();
    let code = "5e".repeat(32);
    let report = format!(
        "{{\n  \"app\": \"{APP}\",\n  \"on\": \"{on}\",\n  \"program\": \"acme/orders\",\n  \"commit\": \"{COMMIT}\",\n  \
         \"code\": \"{code}\",\n  \"trap\": \"panic\",\n  \"place\": \"orders-view/src/table.rs:212\",\n  \"stack\": \
         [{{\"function\": 418, \"offset\": 96022}}, {{\"function\": 77}}]\n}}"
    );
    assert_eq!(a_screen(), report);
    assert!(serde_json::from_str::<serde_json::Value>(&report).is_ok());
}

#[test]
fn the_first_panic_is_what_the_next_start_reads_and_reads_once() {
    let keeps = Kept::default();
    let run = watched(&keeps);
    let words = || "it is inside 'ha' of `halo`".to_owned();
    run.panicked(Some("host/src/render.rs:40"), vec![90_114, 4_096], words());
    run.panicked(Some("panicking.rs:229"), Vec::new(), "aborts".into());
    let Some(Left::Panicked(ended)) = left(&keeps) else {
        panic!("the run before panicked");
    };
    assert_eq!(ended.copied, words());
    let on = device();
    let report = format!(
        "{{\n  \"app\": \"{APP}\",\n  \"on\": \"{on}\",\n  \"trap\": \"panic\",\n  \"place\": \"host/src/render.rs:40\",\n  \
         \"binary\": \"{BINARY}\",\n  \"stack\": [{{\"offset\": 90114}}, {{\"offset\": 4096}}]\n}}"
    );
    assert_eq!(ended.report, report);
    assert_eq!(left(&keeps), None);
    assert!(keeps.0.lock().unwrap().is_empty());
}

#[test]
fn the_last_run_that_vanished_is_asked_after_at_every_start_until_its_end_is_found() {
    let keeps = Kept::default();
    let own = |process| Own {
        process,
        app: APP.into(),
        binary: BINARY.into(),
    };
    let quits = |process| {
        write(&keeps, OWN, &own(process));
        forgets(&keeps);
    };
    quits(4020);
    assert_eq!(left(&keeps), None);
    write(&keeps, OWN, &own(4021));
    for next in [4022, 4023] {
        assert_eq!(left(&keeps), Some(Left::Vanished(own(4021))));
        quits(next);
    }
    write(&keeps, OWN, &own(4024));
    assert_eq!(left(&keeps), Some(Left::Vanished(own(4024))));
    keeps.remove(VANISHED);
    assert_eq!(left(&keeps), None);
}

#[test]
fn a_build_of_no_commit_or_of_a_changed_tree_has_no_full_commit() {
    assert!(is_commit(APP));
    for said in ["", "4f1d0c6b2a9", "main", &format!("{}Z", &APP[1..])] {
        assert!(!is_commit(said), "{said}");
    }
}

#[gpui_kit::test]
fn nothing_leaves_but_what_was_shown_by_the_press_under_it(cx: &mut TestAppContext) {
    let address = Address::stands(cx);
    let asking = cx.new(|_| Asking::of_a_screen("acme/orders", "View crash".into()));
    let progress = |cx: &TestAppContext| asking.read_with(cx, |asking, _| asking.progress());
    asking.update(cx, |asking, cx| {
        asking.send(cx);
        asking.may_send(a_refusal(), cx);
        asking.send(cx);
        asking.show(cx);
        asking.cancel(cx);
        asking.send(cx);
        asking.show(cx);
    });
    cx.run_until_parked();
    assert!(address.sent().is_empty(), "nobody pressed Send");

    asking.update(cx, |asking, cx| {
        asking.send(cx);
        asking.send(cx);
    });
    assert_eq!(address.sent(), [a_refusal()]);
    address.answers(Answer::NotThrough, cx);
    assert_eq!(progress(cx), Progress::Answered(Answer::NotThrough));
    asking.update(cx, |asking, cx| asking.send(cx));
    address.answers(Answer::Taken, cx);
    assert_eq!(progress(cx), Progress::Answered(Answer::Taken));
    asking.update(cx, |asking, cx| asking.send(cx));
    assert_eq!(address.sent(), [a_refusal(), a_refusal()]);
}

#[gpui_kit::test]
fn a_run_that_panicked_is_asked_about_until_the_person_closes_it(cx: &mut TestAppContext) {
    let address = Address::stands(cx);
    let last_time = cx.new(|_| LastTime::default());
    let ended = Ended {
        report: a_screen(),
        copied: "App crash".into(),
    };
    last_time.update(cx, |last_time, cx| {
        assert!(last_time.asking().is_none());
        last_time.asks_about(Left::Panicked(ended), cx);
    });
    let asking = last_time.read_with(cx, |last_time, _| last_time.asking().cloned());
    asking.unwrap().update(cx, |asking, cx| asking.close(cx));
    cx.run_until_parked();
    assert!(last_time.read_with(cx, |last_time, _| last_time.asking().is_none()));
    assert!(address.sent().is_empty());
}
