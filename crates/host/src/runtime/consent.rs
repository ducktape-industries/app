//! The person's native yes before a view gets what only they may give: the device key's signature on
//! an op, the local validator’s signature on one network invite, or access to a device.
//!
//! An op is asked for in two cases. One is an op its own program says takes something away (`describe::WARNING_SECTION`, a pure module
//! beside its describe module): the card says it in the program's words, whoever asks. The app keeps
//! no list of such ops. Where that module is there and cannot be read, or says nothing for the op,
//! the card says so and asks as well, as it does before each op of an identity that ships none. The
//! other is every op to a program that fills an office (programs, the validators, identity) from a view
//! whose own program fills none: an account with a grant may change that view's code (no vote reviews it).
//! Which roles are offices the programs role says (`Query::Filled`, `backend::views::roles`): a role that
//! programs only ask each other at, as `files` and `messaging`, is not among them, so an ordinary save or
//! message there asks nothing. Two kinds of op ask neither for a role nor
//! for an identity that ships no such module: identity's
//! ops on a program's device entries, device group, shared secret and recovery seals that name the
//! requesting view's own program (any other program's are carded), and `op.put`: the host builds
//! that blobs-role `Put` itself (`kernel::node::put`) from the bytes the view hands it, and its outbox
//! the `Taken` that ends that upload's custody. A third kind asks for no role, and is still asked of an identity
//! that ships no such module: identity's `Block` that blocks someone (`Signing::role`). The one that hears them
//! again is carded, or a view the blocked person wrote could undo the block unseen.
//!
//! The camera and microphone are asked for by `runtime::devices`, which keeps the yes; its card signs
//! nothing, and its no is "Don't allow".
//!
//! [`words`] is what a card says, in each language the app brings; [`card`] draws it, the same on every device.
//! The ask waits here, as a notice waits in `notify::center`: the
//! request's `op.submit` task queues an [`Ask`] once its words are whole
//! (the target's description read), parks on its answer, and wakes the
//! shell ([`changes_channel`]). A shell of one screen shows the front of the queue; one of several
//! windows shows each ask where its view stands ([`askers`]), a window's oldest first, in its
//! dialog (`shell/layers/overlays/consent.rs`; under touch, a sheet), answering
//! [`answer`] with the person's Confirm or Cancel. Cancel, or the dialog
//! closed any other way, refuses the view `consent_refused`; nothing is signed. One op's ask waits
//! per view at a time: a second while one waits is refused as it would be queued ([`queue_in`]). That
//! one, and one with no window to ask in ([`let_go`]), is refused `not_asked`, so a view never takes
//! it for the person's no. A device's ask waits its turn behind any other ([`queue_device_in`]).
use crate::locale::InEach;
use std::collections::VecDeque;
use std::sync::{Mutex, OnceLock};

mod another_way;
mod apps;
#[cfg(feature = "ui")]
mod card;
mod words;
pub(super) use another_way::{Goes, another_way};
pub use apps::{Itself, called};
#[cfg(feature = "ui")]
pub use card::{Hand, Question, card};
#[cfg(feature = "ui")]
pub(crate) use words::passcode;
pub use words::{
    Card, Fact, Held, Names, Read, RoleAsk, Signing, Spoken, Step, Takes, Way, allowing, bulk,
    devices, filled_field, for_document, for_site, identity_of, inviting, names_of, opening,
    outside_grant, sharing,
};

/// The request's end of its ask: what its task waits on for the person's
/// yes. An ask lives only as long as its request: this dropped unanswered
/// (the request refused after it was queued, its task aborted with its
/// view torn down), the ask is withdrawn, and the shell told to sync the
/// card (`changes_channel`), so no card stays up whose Confirm goes
/// nowhere.
pub struct Told(tokio::sync::oneshot::Receiver<Answer>);

/// What a person answers an ask with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    No,
    Yes,
    /// One of [`Card::ways`], by its place.
    Way(usize),
}

impl From<bool> for Answer {
    fn from(yes: bool) -> Self {
        match yes {
            true => Self::Yes,
            false => Self::No,
        }
    }
}

impl Told {
    /// Whether the person said yes; `None` when nobody can answer any more.
    pub async fn answer(&mut self) -> Option<bool> {
        Some(self.chosen().await? == Answer::Yes)
    }

    /// As [`Told::answer`], of a card that has ways.
    pub async fn chosen(&mut self) -> Option<Answer> {
        (&mut self.0).await.ok()
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        moved();
    }
}

/// The shell's wake: one message each time a request queued its ask or
/// let go of it, from whichever thread did. Installing it replaces the one before; the
/// app installs one (`launch`); a test syncs by hand.
pub fn changes_channel() -> futures::channel::mpsc::UnboundedReceiver<()> {
    let (send, receive) = futures::channel::mpsc::unbounded();
    *changes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(send);
    receive
}

fn changes() -> &'static Mutex<Option<futures::channel::mpsc::UnboundedSender<()>>> {
    static CHANGES: OnceLock<Mutex<Option<futures::channel::mpsc::UnboundedSender<()>>>> =
        OnceLock::new();
    CHANGES.get_or_init(Mutex::default)
}

pub(super) fn moved() {
    if let Some(send) = &*changes()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
    {
        let _ = send.unbounded_send(());
    }
}

/// One confirmation a view waits on.
pub struct Ask {
    pub id: u64,
    pub program: &'static str,
    /// The view that asks; none for a request from outside the app, or a notifier's.
    pub view: Option<u64>,
    pub words: InEach<Card>,
    signs: bool,
    tell: tokio::sync::oneshot::Sender<Answer>,
}

#[derive(Default)]
pub struct Queue {
    asks: Mutex<VecDeque<Ask>>,
    #[cfg(any(test, feature = "test-support"))]
    queued: std::sync::Condvar,
}

impl Queue {
    /// The word [`queued_front`] waits for.
    fn grew(&self) {
        #[cfg(any(test, feature = "test-support"))]
        self.queued.notify_all();
    }
}

/// The asks waiting for the person, oldest first.
/// One queue for the process, as there is one person. On the test services
/// (`contract::testing`), one per test thread: the tests share the process,
/// and a card one test asks for would open in another test's window as its
/// dialog closed.
pub fn waiting() -> &'static Queue {
    #[cfg(any(test, feature = "test-support"))]
    {
        crate::contract::os();
        if crate::contract::testing::active() {
            thread_local! {
                static WAITING: &'static Queue = Box::leak(Box::default());
            }
            return WAITING.with(|waiting| *waiting);
        }
    }
    static WAITING: OnceLock<Queue> = OnceLock::new();
    WAITING.get_or_init(Queue::default)
}

fn lock() -> std::sync::MutexGuard<'static, VecDeque<Ask>> {
    lock_in(waiting())
}

fn lock_in(waiting: &'static Queue) -> std::sync::MutexGuard<'static, VecDeque<Ask>> {
    let mut asks = waiting
        .asks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    asks.retain(|ask| !ask.tell.is_closed());
    asks
}

#[cfg(any(test, feature = "test-support"))]
pub fn queued_front() -> (u64, InEach<Card>) {
    let queue = waiting();
    let mut asks = lock_in(queue);
    loop {
        if let Some(ask) = asks.front() {
            return (ask.id, ask.words.clone());
        }
        asks = queue
            .queued
            .wait(asks)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        asks.retain(|ask| !ask.tell.is_closed());
    }
}

/// The front ask, as the dialog draws it: its id and its words. `None`
/// while nothing waits.
pub fn front() -> Option<(u64, InEach<Card>)> {
    lock().front().map(|ask| (ask.id, ask.words.clone()))
}

/// An ask that waits, and the view it waits for ([`Ask::view`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Asker {
    pub ask: u64,
    pub view: Option<u64>,
}

/// Every ask that waits, oldest first.
pub fn askers() -> Vec<Asker> {
    let asker = |ask: &Ask| Asker {
        ask: ask.id,
        view: ask.view,
    };
    lock().iter().map(asker).collect()
}

/// What ask `id` says, while it waits.
pub fn words_of(id: u64) -> Option<InEach<Card>> {
    (lock().iter())
        .find(|ask| ask.id == id)
        .map(|ask| ask.words.clone())
}

/// The person's answer to ask `id`: Confirm lets the op's task go
/// on to sign, a way of the card's has it go on by that, and a no refuses it. An id nothing waits under is
/// one already answered, and nothing happens. Answers whether another
/// ask waits.
pub fn answer(id: u64, answer: impl Into<Answer>) -> bool {
    let mut waiting = lock();
    let at = waiting.iter().position(|ask| ask.id == id);
    if let Some(ask) = at.and_then(|at| waiting.remove(at)) {
        let _ = ask.tell.send(answer.into());
    }
    !waiting.is_empty()
}

/// Every ask let go with no answer: there is nowhere to put it to the person (no console).
pub fn let_go() {
    lock().clear();
}

/// Whether `program` fills one of the network's offices (`Roster::offices`).
pub(super) fn is_in_office(program: &str, offices: Option<&abi::Roles>) -> bool {
    offices.is_some_and(|offices| offices.iter().any(|(_, filled_by)| filled_by == program))
}

/// The programs in an office that the person let one view write while it is open (`op.allow`).
#[derive(Clone, Debug, Default)]
pub struct Allowed(std::sync::Arc<Mutex<std::collections::BTreeSet<String>>>);

impl Allowed {
    pub fn holds(&self, target: &str) -> bool {
        self.0.lock().is_ok_and(|allowed| allowed.contains(target))
    }

    pub fn give(&self, target: String) {
        if let Ok(mut allowed) = self.0.lock() {
            allowed.insert(target);
        }
    }
}

/// The card of an op, behind every ask that waits; none while the op before it of the same `view`, or
/// of the same program's notifier, does.
pub(super) fn queue_in(
    waiting: &'static Queue,
    program: &'static str,
    view: Option<u64>,
    words: InEach<Card>,
) -> Option<Told> {
    let asks = lock_in(waiting);
    let one_waits =
        (asks.iter()).any(|ask| ask.signs && ask.program == program && ask.view == view);
    if one_waits {
        return None;
    }
    Some(last_in(waiting, asks, true, program, view, words))
}

/// The card that goes on with what the person said yes to on the one before it, ahead of every ask that waits.
pub(super) fn queue_next_in(
    waiting: &'static Queue,
    program: &'static str,
    view: Option<u64>,
    words: InEach<Card>,
) -> Told {
    let (ask, told) = ask(true, program, view, words);
    lock_in(waiting).push_front(ask);
    waiting.grew();
    told
}

pub(super) fn queue_device_in(
    waiting: &'static Queue,
    program: &'static str,
    instance: u64,
    words: InEach<Card>,
) -> Told {
    let view = Some(instance);
    last_in(waiting, lock_in(waiting), false, program, view, words)
}

fn last_in(
    waiting: &'static Queue,
    mut asks: std::sync::MutexGuard<'static, VecDeque<Ask>>,
    signs: bool,
    program: &'static str,
    view: Option<u64>,
    words: InEach<Card>,
) -> Told {
    let (ask, told) = ask(signs, program, view, words);
    asks.push_back(ask);
    waiting.grew();
    told
}

fn ask(signs: bool, program: &'static str, view: Option<u64>, words: InEach<Card>) -> (Ask, Told) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let (tell, told) = tokio::sync::oneshot::channel();
    let ask = Ask {
        id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        program,
        view,
        words,
        signs,
        tell,
    };
    (ask, Told(told))
}

/// The card of a request from outside the app, behind every ask that waits.
pub fn queue_outside(words: InEach<Card>) -> Told {
    let waiting = waiting();
    let told = last_in(waiting, lock_in(waiting), true, "gateway", None, words);
    moved();
    told
}

/// [`queue_in`] this thread's queue.
#[cfg(any(test, feature = "test-support"))]
pub fn queue(program: &'static str, instance: u64, words: InEach<Card>) -> Option<Told> {
    queue_in(waiting(), program, Some(instance), words)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ask_lives_only_as_long_as_its_request() {
        let mut woken = changes_channel();
        let words = InEach::default();
        let told = queue("t", 1, words.clone()).expect("queued");
        let (id, _) = front().expect("waits");
        assert!(queue("t", 1, words.clone()).is_none(), "one per view");
        drop(told);
        assert_eq!(front(), None, "withdrawn with its request");
        assert!(woken.try_recv().is_ok(), "the shell is told");
        assert!(!answer(id, true), "nothing to answer");
        let told = queue("t", 1, words).expect("the view may ask again");
        let (next, _) = front().unwrap();
        assert_ne!(id, next);
        assert!(!answer(next, false));
        drop(told);
    }
}
