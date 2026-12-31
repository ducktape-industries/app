//! The per-view answer queue between the kernel's tasks and the redraw:
//! written off-thread, drained into the view's pending events at its next
//! redraw. A subscription hands over one item and waits for the redraw
//! that takes it before it reads its source again.
use super::*;

pub(in crate::runtime) struct Replies {
    said: Mutex<Said>,
    trace: Option<Mutex<crate::send_trace::Requests>>,
    in_flight: AtomicUsize,
    changed: tokio::sync::watch::Sender<()>,
    drained: tokio::sync::watch::Sender<()>,
}

#[derive(Default)]
struct Said {
    events: Vec<wire::Event>,
    /// The requests among them whose first word came, or whose last: what the view waits for. The rest is its news.
    answered: std::collections::BTreeSet<u64>,
}

impl Said {
    fn heard(&mut self, hold: &mut Hold, (id, result, done): (u64, Answer, bool)) {
        let is_the_first = !std::mem::replace(&mut hold.has_said, true);
        hold.taken = done;
        if is_the_first || done {
            self.answered.insert(id);
        }
        self.events.push(wire::Event::Response { id, result, done });
    }
}

impl Default for Replies {
    fn default() -> Self {
        Self {
            said: Mutex::default(),
            trace: crate::send_trace::enabled().then(Mutex::default),
            in_flight: AtomicUsize::new(0),
            changed: tokio::sync::watch::channel(()).0,
            drained: tokio::sync::watch::channel(()).0,
        }
    }
}

impl Replies {
    pub(in crate::runtime) fn trace_request(
        &self,
        key: crate::perf::Key,
        revision: u64,
        id: u64,
        kind: &str,
        payload: &[u8],
    ) {
        if let Some(mut trace) = self.trace() {
            trace.request(key, revision, id, kind, payload);
        }
    }

    pub(in crate::runtime) fn trace_cancel(&self, id: u64) {
        if let Some(mut trace) = self.trace() {
            trace.cancel(id);
        }
    }

    pub(in crate::runtime) fn trace_reply(&self, id: u64, result: &Answer, done: bool) {
        if let Some(mut trace) = self.trace() {
            trace.reply(id, result, done);
        }
    }

    fn trace(&self) -> Option<std::sync::MutexGuard<'_, crate::send_trace::Requests>> {
        let trace = self.trace.as_ref()?;
        Some(
            trace
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    #[cfg(feature = "call")]
    pub(super) fn wakes_the_seat(&self) {
        self.changed.send_replace(());
    }

    pub(in crate::runtime) fn changes(&self) -> tokio::sync::watch::Receiver<()> {
        self.changed.subscribe()
    }

    pub(in crate::runtime) fn drain_into(&self, pending: &mut Vec<wire::Event>) -> usize {
        let mut said = self.said.lock().expect("kernel replies");
        let backlog = said.events.len();
        pending.append(&mut said.events);
        said.answered.clear();
        self.drained.send_replace(());
        backlog
    }

    /// The answers alone, each behind what its request said before it. The news stays, and its sources wait for the redraw
    /// that takes it ([`Self::drain_into`]).
    pub(in crate::runtime) fn drain_answers_into(&self, pending: &mut Vec<wire::Event>) -> usize {
        let mut said = self.said.lock().expect("kernel replies");
        let answered = std::mem::take(&mut said.answered);
        let is_answered = |event: &mut wire::Event| match event {
            wire::Event::Response { id, .. } => answered.contains(id),
            _ => true,
        };
        let before = pending.len();
        pending.extend(said.events.extract_if(.., is_answered));
        pending.len() - before
    }

    pub(super) fn drains(&self) -> tokio::sync::watch::Receiver<()> {
        self.drained.subscribe()
    }

    pub(super) async fn subscription_item(
        &self,
        drained: &mut tokio::sync::watch::Receiver<()>,
        claim: &Claim,
        id: u64,
        result: Answer,
    ) -> bool {
        drained.borrow_and_update();
        if !self.answer(claim, id, result, false) {
            return false;
        }
        drained.changed().await.is_ok()
    }

    pub(super) fn answer(&self, claim: &Claim, id: u64, result: Answer, done: bool) -> bool {
        let mut said = self.said.lock().expect("kernel replies");
        let mut hold = claim.0.lock().expect("a request's claim");
        if hold.taken {
            return false;
        }
        self.trace_reply(id, &result, done);
        said.heard(&mut hold, (id, result, done));
        self.changed.send_replace(());
        true
    }

    pub(super) fn items<'a>(
        &self,
        items: impl IntoIterator<Item = (&'a Claim, u64, Answer, bool)>,
    ) -> Vec<bool> {
        let mut said = self.said.lock().expect("kernel replies");
        let told: Vec<bool> = items
            .into_iter()
            .map(|(claim, id, result, done)| {
                let mut hold = claim.0.lock().expect("a request's claim");
                if hold.taken {
                    return false;
                }
                self.trace_reply(id, &result, done);
                said.heard(&mut hold, (id, result, done));
                true
            })
            .collect();
        if told.contains(&true) {
            self.changed.send_replace(());
        }
        told
    }

    pub(super) fn take(&self, claim: &Claim) -> bool {
        let _said = self.said.lock().expect("kernel replies");
        let mut hold = claim.0.lock().expect("a request's claim");
        let taken_before = std::mem::replace(&mut hold.taken, true);
        !taken_before
    }

    pub(super) fn admit(self: &std::sync::Arc<Self>) -> InFlight {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        InFlight(self.clone())
    }

    pub(in crate::runtime) fn answer_owed(&self) -> bool {
        let said = self.said.lock().expect("kernel replies");
        !said.events.is_empty() || self.in_flight.load(Ordering::SeqCst) > 0
    }

    pub(in crate::runtime) fn holds_an_answer(&self) -> bool {
        let said = self.said.lock().expect("kernel replies");
        !said.answered.is_empty()
    }

    pub(super) fn item(&self, id: u64, result: Answer, done: bool) {
        let mut said = self.said.lock().expect("kernel replies");
        if done {
            said.answered.insert(id);
        }
        self.trace_reply(id, &result, done);
        said.events.push(wire::Event::Response { id, result, done });
        self.changed.send_replace(());
    }

    #[cfg(feature = "ui")]
    pub(super) fn event(&self, event: wire::Event) {
        let mut said = self.said.lock().expect("kernel replies");
        said.events.push(event);
        self.changed.send_replace(());
    }

    fn settled(&self) {
        let _said = self.said.lock().expect("kernel replies");
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        self.changed.send_replace(());
    }
}

pub(in crate::runtime) fn is_an_answer(event: &wire::Event) -> bool {
    matches!(event, wire::Event::Response { done: true, .. })
}

#[derive(Clone, Default)]
pub(in crate::runtime) struct Claim(std::sync::Arc<Mutex<Hold>>);

#[derive(Default)]
struct Hold {
    taken: bool,
    has_said: bool,
}

impl Claim {
    pub(super) fn goes_on(&self) -> Self {
        let has_said = self.has_said();
        Self(std::sync::Arc::new(Mutex::new(Hold {
            taken: false,
            has_said,
        })))
    }

    pub(super) fn is_answered(&self) -> bool {
        self.0.lock().expect("a request's claim").taken
    }

    pub(super) fn has_said(&self) -> bool {
        self.0.lock().expect("a request's claim").has_said
    }
}

pub(super) struct InFlight(std::sync::Arc<Replies>);

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.settled();
    }
}

#[cfg(test)]
#[test]
fn reply_notifications_wake_each_presenter_and_keep_the_answer() {
    let replies = Replies::default();
    let mut first = replies.changes();
    let mut second = replies.changes();
    replies.item(7, Ok(vec![1, 2]), true);
    futures::executor::block_on(async {
        first.changed().await.expect("first presenter notified");
        second.changed().await.expect("second presenter notified");
    });
    let mut pending = Vec::new();
    replies.drain_into(&mut pending);
    assert!(
        matches!(pending.as_slice(), [wire::Event::Response { id: 7, result: Ok(bytes), done: true }] if bytes == &[1, 2])
    );
    assert!(!replies.answer_owed());
}

#[cfg(test)]
#[test]
fn a_dropped_request_gives_its_slot_back() {
    let replies = std::sync::Arc::new(Replies::default());
    let admitted: Vec<_> = (0..3).map(|_| replies.admit()).collect();
    assert!(replies.answer_owed());
    drop(admitted);
    assert!(!replies.answer_owed());
}

#[cfg(test)]
#[test]
fn a_subscription_item_waits_for_the_redraw_that_takes_it() {
    use std::future::Future as _;
    let replies = std::sync::Arc::new(Replies::default());
    let mut drained = replies.drains();
    let claim = Claim::default();
    let mut item = Box::pin(replies.subscription_item(&mut drained, &claim, 7, Ok(vec![1])));
    let waker = futures::task::noop_waker();
    let mut poll = std::task::Context::from_waker(&waker);
    assert!(
        item.as_mut().poll(&mut poll).is_pending(),
        "parked until a redraw"
    );
    let mut pending = Vec::new();
    assert_eq!(replies.drain_into(&mut pending), 1);
    assert_eq!(item.as_mut().poll(&mut poll), std::task::Poll::Ready(true));
}

#[cfg(test)]
#[test]
fn an_unseen_views_redraw_takes_the_answers_and_leaves_the_news() {
    let replies = Replies::default();
    let [follow, ends, read] = [(); 3].map(|()| Claim::default());
    let ids = |events: &[wire::Event]| -> Vec<(u64, bool)> {
        (events.iter())
            .map(|event| match event {
                wire::Event::Response { id, done, .. } => (*id, *done),
                other => panic!("no answer: {other:?}"),
            })
            .collect()
    };
    let mut told = Vec::new();
    replies.answer(&follow, 1, Ok(vec![1]), false);
    replies.answer(&ends, 2, Ok(vec![1]), false);
    replies.drain_answers_into(&mut told);
    assert_eq!(ids(&told), [(1, false), (2, false)], "what each stands at");
    assert!(!replies.holds_an_answer());
    told.clear();
    replies.answer(&follow, 1, Ok(vec![2]), false);
    replies.answer(&ends, 2, Ok(vec![2]), false);
    assert!(!replies.holds_an_answer(), "news is no answer");
    replies.answer(&read, 3, Ok(Vec::new()), true);
    replies.answer(&ends, 2, Ok(Vec::new()), true);
    replies.drain_answers_into(&mut told);
    let answers = [(2, false), (3, true), (2, true)];
    assert_eq!(ids(&told), answers, "an end behind what came before it");
    told.clear();
    replies.drain_into(&mut told);
    assert_eq!(ids(&told), [(1, false)], "the news waited");
}

#[cfg(test)]
#[path = "replies/tests/send_trace.rs"]
mod send_trace_tests;
