use super::sendings::{SENT, Stands, fault};
use super::*;
use futures::channel::oneshot;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{TestAppContext, VisualTestContext, px, size};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Mutex;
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
        keeps: Arc::new(keeps.clone()),
        has_panicked: AtomicBool::new(false),
    }
}

pub(crate) struct Arrived {
    report: String,
    answer: Option<oneshot::Sender<Answer>>,
}

/// A road that keeps what was sent and answers each once the test does.
#[derive(Clone, Default)]
pub(crate) struct Address(Rc<RefCell<Vec<Arrived>>>);

impl Address {
    pub(crate) fn stands(cx: &mut TestAppContext) -> Self {
        Self::of_a_run(APP, None, cx)
    }

    fn of_a_run(app: &'static str, keeps: Option<Arc<dyn Keeps>>, cx: &mut TestAppContext) -> Self {
        let address = Self::default();
        let sent = address.0.clone();
        let sends: Sends = Rc::new(move |report| {
            let (answer, answered) = oneshot::channel();
            let answer = Some(answer);
            sent.borrow_mut().push(Arrived { report, answer });
            Box::pin(async move { answered.await.unwrap_or(Answer::Unheard) })
        });
        cx.update(|cx| {
            let sendings = cx.new(|_| Sendings::new(app, sends, keeps));
            cx.set_global(Road { app, sendings });
        });
        address
    }

    pub(crate) fn sent(&self) -> Vec<String> {
        let sent = self.0.borrow();
        sent.iter().map(|arrived| arrived.report.clone()).collect()
    }

    pub(crate) fn answers(&self, answer: Answer, cx: &TestAppContext) {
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

fn refused(app: &str, commit: &str, reason: DrawingReason, row: u32) -> String {
    let ran = Ran {
        program: "acme/orders",
        commit,
        code: abi::BlobId::Sha256([0x5e; 32]),
    };
    let refusal = DrawingRefusal {
        reason,
        at: Some(vec![1, 1, 0, row, 0]),
    };
    of_a_screen(app, ran, &ScreenStop::Refusal(refusal))
}

pub(crate) fn a_refusal() -> String {
    refused(APP, COMMIT, DrawingReason::DuplicateId, 9)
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

/// A window that asks about a screen that stopped as `report` says.
fn asked(report: String, cx: &mut TestAppContext) -> (Entity<Asking>, VisualTestContext) {
    let window = cx.open_window(size(px(600.), px(500.)), |_, cx| {
        let road = cx.global::<Road>().clone();
        let mut asking = Asking::of_a_screen("acme/orders", "View crash".into());
        asking.may_send(report, road.sendings, cx);
        asking
    });
    let asking = window.root(cx).unwrap();
    (asking, VisualTestContext::from_window(window.into(), cx))
}

fn presses_send(native: &mut VisualTestContext) {
    native.update(|window, cx| window.click("view-report-send", cx));
}

/// The button that sends and what is said of the report, as the window draws them.
fn reads(native: &mut VisualTestContext) -> [Option<String>; 2] {
    native.run_until_parked();
    native.update(|window, cx| {
        crate::render::refresh_and_draw(window, cx);
        let said = |part: &'static str| window.try_find(part)?.label().map(str::to_owned);
        let outcome = said("view-report-sent").or_else(|| said("view-report-error"));
        [said("view-report-send"), outcome]
    })
}

fn shows(send: Option<&str>, outcome: Option<&str>) -> [Option<String>; 2] {
    [send, outcome].map(|said| said.map(str::to_owned))
}

const SENT_NOW: &str = "Report sent. Thank you.";
const SENT_BEFORE: &str = "You already sent this report.";
const DID_NOT_GO: &str = "The report didn't go. It's still here.";

#[gpui_kit::test]
fn nothing_leaves_but_what_was_shown_by_the_press_over_it(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let address = Address::stands(cx);
    let (asking, mut native) = asked(a_refusal(), cx);
    let shown = |native: &VisualTestContext| {
        let shown = asking.read_with(native, |asking, cx| asking.shown(cx));
        shown.expect("the report stands there")
    };
    assert_eq!(reads(&mut native), shows(Some("Send report"), None));
    assert!(address.sent().is_empty(), "nobody pressed");

    let first = shown(&native);
    presses_send(&mut native);
    presses_send(&mut native);
    assert_eq!(reads(&mut native), shows(Some("Sending…"), None));
    assert_eq!(shown(&native), first, "it stays to be read");
    assert_eq!(address.sent(), [a_refusal()]);

    address.answers(Answer::NotTaken, &native);
    let can_go_again = shows(Some("Send again"), Some(DID_NOT_GO));
    assert_eq!(reads(&mut native), can_go_again);
    assert_eq!(shown(&native), first, "it cannot have arrived");

    presses_send(&mut native);
    address.answers(Answer::Unheard, &native);
    assert_eq!(reads(&mut native), can_go_again);
    let again = shown(&native);
    let fields: serde_json::Value = serde_json::from_str(&again).unwrap();
    assert_eq!(fields["again"], true, "it may have arrived: {again}");

    presses_send(&mut native);
    address.answers(Answer::Taken, &native);
    assert_eq!(reads(&mut native), shows(None, Some(SENT_NOW)));
    assert_eq!(address.sent(), [first.clone(), first, again]);
}

#[gpui_kit::test]
fn a_crash_that_was_sent_is_asked_about_no_more_until_the_build_is_another(
    cx: &mut TestAppContext,
) {
    cx.update(gpui_kit::init);
    let keeps = Kept::default();
    let kept = || Some(Arc::new(keeps.clone()) as Arc<dyn Keeps>);
    let of_another_tab = Address::of_a_run(APP, kept(), cx);
    let (_, mut another_tab) = asked(a_refusal(), cx);

    let address = Address::of_a_run(APP, kept(), cx);
    let (_, mut native) = asked(a_refusal(), cx);
    let (_, mut another_pane) = asked(a_refusal(), cx);
    presses_send(&mut native);
    address.answers(Answer::Taken, &native);
    assert_eq!(reads(&mut native), shows(None, Some(SENT_NOW)));
    assert_eq!(reads(&mut another_pane), shows(None, Some(SENT_NOW)));
    let in_another_list = refused(APP, COMMIT, DrawingReason::DuplicateId, 4);
    for stopped_again in [a_refusal(), in_another_list] {
        let (_, mut native) = asked(stopped_again, cx);
        assert_eq!(reads(&mut native), shows(None, Some(SENT_BEFORE)));
    }

    presses_send(&mut another_tab);
    assert_eq!(reads(&mut another_tab), shows(None, Some(SENT_NOW)));
    assert!(of_another_tab.sent().is_empty(), "it went by the first tab");

    Address::of_a_run(APP, kept(), cx);
    let (_, mut next_run) = asked(a_refusal(), cx);
    assert_eq!(reads(&mut next_run), shows(None, Some(SENT_BEFORE)));
    let invalid = refused(APP, COMMIT, DrawingReason::InvalidDrawing, 9);
    let built_anew = refused(APP, APP, DrawingReason::DuplicateId, 9);
    for other in [invalid, built_anew, a_screen()] {
        let (_, mut native) = asked(other, cx);
        assert_eq!(reads(&mut native), shows(Some("Send report"), None));
    }

    Address::of_a_run(COMMIT, kept(), cx);
    let (_, mut next_build) = asked(refused(COMMIT, COMMIT, DrawingReason::DuplicateId, 9), cx);
    assert_eq!(reads(&mut next_build), shows(Some("Send report"), None));
}

#[gpui_kit::test]
fn what_one_tab_sends_is_known_in_another_that_drew_the_report_before(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let keeps = Kept::default();
    let opens = |cx: &mut TestAppContext| {
        let address = Address::of_a_run(APP, Some(Arc::new(keeps.clone())), cx);
        let (asking, native) = asked(a_refusal(), cx);
        (address, asking, native)
    };
    let (to_one, _, mut one) = opens(cx);
    let (to_other, asking, mut other) = opens(cx);
    let can_go_again = shows(Some("Send again"), Some(DID_NOT_GO));
    let goes_again = again(&a_refusal());
    let shown =
        |native: &VisualTestContext| asking.read_with(native, |asking, cx| asking.shown(cx));

    presses_send(&mut one);
    presses_send(&mut other);
    assert!(to_other.sent().is_empty(), "nobody has read what goes now");
    assert_eq!(reads(&mut other), can_go_again);
    assert_eq!(shown(&other), Some(goes_again.clone()));
    presses_send(&mut other);
    assert_eq!(to_other.sent(), std::slice::from_ref(&goes_again));

    to_other.answers(Answer::NotTaken, &other);
    assert_eq!(
        shown(&other),
        Some(goes_again),
        "the first may have arrived"
    );
    presses_send(&mut other);
    to_one.answers(Answer::Taken, &one);
    to_other.answers(Answer::NotTaken, &other);
    for tab in [&mut one, &mut other] {
        assert_eq!(reads(tab), shows(None, Some(SENT_NOW)));
    }
}

#[gpui_kit::test]
fn a_report_nobody_answered_goes_as_sent_again_after_the_app_ended(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let keeps = Kept::default();
    let starts = |cx: &mut TestAppContext| {
        Address::of_a_run(APP, Some(Arc::new(keeps.clone())), cx);
        asked(a_refusal(), cx)
    };
    let shown = |asking: &Entity<Asking>, native: &VisualTestContext| {
        asking.read_with(native, |asking, cx| asking.shown(cx))
    };
    let (_, mut native) = starts(cx);
    presses_send(&mut native);
    let (asking, mut native) = starts(cx);
    assert_eq!(reads(&mut native), shows(Some("Send report"), None));
    assert_eq!(shown(&asking, &native), Some(again(&a_refusal())));

    keeps.remove(SENT);
    let address = Address::of_a_run(APP, Some(Arc::new(keeps.clone())), cx);
    let (_, mut native) = asked(a_refusal(), cx);
    presses_send(&mut native);
    address.answers(Answer::NotTaken, &native);
    let (asking, native) = starts(cx);
    let sent_never = Some(a_refusal());
    assert_eq!(shown(&asking, &native), sent_never, "it never arrived");
}

#[test]
fn a_crash_is_the_same_where_the_same_build_stopped_at_the_same_place() {
    let moved = a_screen().replace("\"function\": 418", "\"function\": 9");
    assert_eq!(fault(&moved), fault(&a_screen()), "its place says where");
    let nowhere = |report: &str| {
        let place = "  \"place\": \"orders-view/src/table.rs:212\",\n";
        fault(&report.replace(place, ""))
    };
    assert_ne!(nowhere(&moved), nowhere(&a_screen()), "its stack does");
    let others = [
        refused(APP, COMMIT, DrawingReason::InvalidDrawing, 9),
        refused(APP, APP, DrawingReason::DuplicateId, 9),
        refused(COMMIT, COMMIT, DrawingReason::DuplicateId, 9),
        a_screen(),
    ];
    for other in others {
        assert_ne!(fault(&other), fault(&a_refusal()));
    }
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
    let asking = asking.unwrap();
    let stands = asking.read_with(cx, |asking, cx| asking.stands(cx));
    assert_eq!(stands, Some(Stands::Unsent));
    asking.update(cx, |asking, cx| asking.close(cx));
    cx.run_until_parked();
    assert!(last_time.read_with(cx, |last_time, _| last_time.asking().is_none()));
    assert!(address.sent().is_empty());
}
