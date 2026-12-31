//! What the person asks in the app of a network, which the notifier of the program in its `sidebar` role
//! carries: a question to someone that notifier says can be asked (`slot.askable`). It stands open under
//! its key until `slot.done` answers it, whoever waits for it lets go, or the notifier that heard it ends.
//! While it stands, that notifier sends the ops it takes (`slot.send`), each as if the person pressed for it
//! then: they still wait for what they pressed.
use super::super::super::view::Press;
use super::super::*;
use methods::{SlotAskable, SlotAskee, SlotEnd, SlotQuestion, SlotQuestions};
use std::collections::BTreeMap;

const NOTHING_OPEN: &str = "nothing the person sent is open under this key";

/// One network's errands, and what its notifier says of them.
#[derive(Default)]
pub(super) struct Board {
    questions: super::Watch<SlotQuestions>,
    waits: BTreeMap<String, Waits>,
    answers_questions: Option<u64>,
    askable: SlotAskable,
    is_askable_told: bool,
}

/// Who waits for how a question ended.
type Waits = tokio::sync::oneshot::Sender<SlotEnd>;

impl Board {
    fn let_go(&mut self, key: &str) -> Option<Waits> {
        let waits = self.waits.remove(key)?;
        (self.questions).send_modify(|now| now.open.retain(|question| question.key != key));
        Some(waits)
    }

    fn nobody_listens(&mut self) {
        self.answers_questions = None;
        self.is_askable_told = false;
        self.waits.clear();
        self.questions.send_modify(|now| now.open.clear());
    }
}

/// Held while a notifier listens for questions on `chain`.
struct Listens {
    chain: String,
    listening: u64,
}

impl Listens {
    fn new(slot: &mut super::Slot, chain: &str) -> Self {
        slot.listened += 1;
        let listening = slot.listened;
        let board = slot.boards.entry(chain.to_owned()).or_default();
        board.answers_questions = Some(listening);
        super::watch(&mut slot.offers, chain).send_replace(());
        Self {
            chain: chain.to_owned(),
            listening,
        }
    }
}

impl Drop for Listens {
    fn drop(&mut self) {
        let mut slot = super::slot();
        let board = slot.boards.entry(self.chain.clone()).or_default();
        if board.answers_questions == Some(self.listening) {
            board.nobody_listens();
            super::watch(&mut slot.offers, &self.chain).send_replace(());
        }
    }
}

/// A question the person sent, opened as they press; dropped, nobody waits for it and it is taken back.
#[must_use]
pub struct Errand {
    chain: String,
    key: String,
    ended: tokio::sync::oneshot::Receiver<SlotEnd>,
}

impl Errand {
    /// How it ended: in doubt where the notifier went before it said.
    pub async fn ended(mut self) -> SlotEnd {
        (&mut self.ended).await.unwrap_or(SlotEnd::InDoubt)
    }
}

impl Drop for Errand {
    fn drop(&mut self) {
        let mut slot = super::slot();
        if let Some(board) = slot.boards.get_mut(&self.chain) {
            let is_ours = |waits: &Waits| waits.is_closed();
            self.ended.close();
            if board.waits.get(&self.key).is_some_and(is_ours) {
                board.let_go(&self.key);
            }
        }
    }
}

pub fn ask(chain: &str, question: SlotQuestion) -> Errand {
    let (end, ended) = tokio::sync::oneshot::channel();
    let key = question.key.clone();
    let mut slot = super::slot();
    let board = slot.boards.entry(chain.to_owned()).or_default();
    if board.answers_questions.is_some() {
        board.waits.insert(key.clone(), end);
        (board.questions).send_modify(|now| now.open.push(question));
    }
    Errand {
        chain: chain.to_owned(),
        key,
        ended,
    }
}

/// Whether the network of `chain` takes questions, as its notifier said last.
pub(crate) fn takes_questions(chain: &str) -> bool {
    let slot = super::slot();
    let board = slot.boards.get(chain);
    board.is_some_and(|board| board.askable != SlotAskable::Nobody)
}

/// Whom the person can ask there, or why that could not be read; none until the notifier that listens
/// there says.
pub(crate) fn askees(chain: &str) -> Option<Result<Vec<SlotAskee>, String>> {
    let slot = super::slot();
    let board = slot
        .boards
        .get(chain)
        .filter(|board| board.is_askable_told)?;
    match &board.askable {
        SlotAskable::Nobody => None,
        SlotAskable::These(askees) => Some(Ok(askees.clone())),
        SlotAskable::Unread(why) => Some(Err(why.clone())),
    }
}

pub(in crate::runtime::kernel) fn follow_questions(view: &mut View, id: u64) {
    let (listens, told) = {
        let mut slot = super::slot();
        let chain = &view.connection.chain;
        let listens = Listens::new(&mut slot, chain);
        (listens, slot.boards[chain].questions.subscribe())
    };
    super::follow_while(view, id, told, listens);
}

pub(in crate::runtime::kernel) fn set_askable(view: &mut View, id: u64, payload: &[u8]) {
    match methods::SetSlotAskable::decode_request(payload) {
        Ok(askable) => {
            say_askable(&view.connection.chain, askable);
            view.reply(id, Ok(methods::SetSlotAskable::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn say_askable(chain: &str, askable: SlotAskable) {
    let mut slot = super::slot();
    let board = slot.boards.entry(chain.to_owned()).or_default();
    let is_told = board.answers_questions.is_some();
    if (board.askable != askable) | (board.is_askable_told != is_told) {
        (board.askable, board.is_askable_told) = (askable, is_told);
        super::watch(&mut slot.offers, chain).send_replace(());
    }
}

pub(in crate::runtime::kernel) fn send(
    view: &mut View,
    id: u64,
    payload: &[u8],
    account: Option<u64>,
) {
    let op = match methods::SlotSend::decode_request(payload) {
        Ok(op) => op,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(call) = node::enclosed(view, id, op.call) else {
        return;
    };
    let stands_open = {
        let slot = super::slot();
        let board = slot.boards.get(&view.connection.chain);
        board.is_some_and(|board| board.waits.contains_key(&op.key))
    };
    if !stands_open {
        return view.refuse(id, refusal::NEEDS_GESTURE, NOTHING_OPEN);
    }
    // however long the notifier read first, the person still waits for what they pressed
    let press = Press::at(rt::time::Instant::now());
    node::spawn_submit_on(view, id, call, account, press);
}

pub(in crate::runtime::kernel) fn done(view: &mut View, id: u64, payload: &[u8]) {
    match methods::EndSlotErrand::decode_request(payload) {
        Ok(done) => {
            end(&view.connection.chain, done);
            view.reply(id, Ok(methods::EndSlotErrand::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn end(chain: &str, done: methods::SlotDone) {
    let mut slot = super::slot();
    let board = slot.boards.get_mut(chain);
    if let Some(waits) = board.and_then(|board| board.let_go(&done.key)) {
        let _ = waits.send(done.end);
    }
}

/// `chain`'s notifier, for a test of what draws beside it: it listens for questions and says whom to
/// ask, until dropped.
#[cfg(any(test, feature = "test-support"))]
pub struct Notifier {
    chain: String,
    _listens: Listens,
}

#[cfg(any(test, feature = "test-support"))]
impl Notifier {
    pub fn listening(chain: &str, askable: SlotAskable) -> Self {
        let listens = Listens::new(&mut super::slot(), chain);
        say_askable(chain, askable);
        Self {
            chain: chain.to_owned(),
            _listens: listens,
        }
    }

    pub fn says(&self, askable: SlotAskable) {
        say_askable(&self.chain, askable);
    }

    pub fn questions(&self) -> Vec<SlotQuestion> {
        let slot = super::slot();
        slot.boards[&self.chain].questions.borrow().open.clone()
    }

    pub fn ends(&self, key: &str, how: SlotEnd) {
        let key = key.to_owned();
        end(&self.chain, methods::SlotDone { key, end: how });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::kernel::tests;
    use futures::FutureExt as _;

    fn question(key: &str) -> SlotQuestion {
        SlotQuestion {
            key: key.into(),
            account: 21,
            text: "why is it slow?".into(),
        }
    }

    #[test]
    fn a_question_stands_open_until_it_is_answered() {
        let chain = "errands-answered";
        let notifier = Notifier::listening(chain, SlotAskable::Nobody);
        let asked = ask(chain, question("a"));
        assert_eq!(notifier.questions(), [question("a")]);
        let done = SlotEnd::Done {
            link: "duck://a/b".into(),
            place: String::new(),
        };
        notifier.ends("another", SlotEnd::InDoubt);
        notifier.ends("a", done.clone());
        assert_eq!(notifier.questions(), []);
        assert_eq!(asked.ended().now_or_never(), Some(done));
    }

    #[test]
    fn one_nobody_waits_for_is_taken_back_and_sends_nothing_more() {
        let chain = "errands-let-go";
        let notifier = Notifier::listening(chain, SlotAskable::Nobody);
        drop(ask(chain, question("a")));
        assert_eq!(notifier.questions(), []);
        let kept = ask(chain, question("a"));
        let again = ask(chain, question("b"));
        drop(kept);
        assert_eq!(notifier.questions(), [question("b")]);
        drop(again);
    }

    #[test]
    fn one_whose_notifier_goes_is_in_doubt() {
        let chain = "errands-left";
        let notifier = Notifier::listening(chain, SlotAskable::Nobody);
        let asked = ask(chain, question("a"));
        drop(notifier);
        assert_eq!(asked.ended().now_or_never(), Some(SlotEnd::InDoubt));
        let unheard = ask(chain, question("b"));
        assert_eq!(unheard.ended().now_or_never(), Some(SlotEnd::InDoubt));
    }

    #[test]
    fn a_later_listening_keeps_what_stands_as_the_one_before_it_ends() {
        let chain = "errands-relayed";
        let before = Notifier::listening(chain, SlotAskable::Nobody);
        let asked = ask(chain, question("a"));
        let after = Notifier::listening(chain, SlotAskable::Nobody);
        drop(before);
        assert_eq!(after.questions(), [question("a")]);
        assert_eq!(asked.ended().now_or_never(), None);
    }

    #[test]
    fn questions_are_offered_while_the_notifier_comes_back_and_nobody_is_named_meanwhile() {
        let chain = "errands-askable";
        let these = || {
            SlotAskable::These(vec![SlotAskee {
                account: 21,
                name: "tech".into(),
            }])
        };
        assert!(!takes_questions(chain));
        let notifier = Notifier::listening(chain, these());
        assert!(takes_questions(chain));
        assert_eq!(askees(chain).unwrap().unwrap()[0].name, "tech");
        drop(notifier);
        assert!(takes_questions(chain), "its network still takes them");
        assert_eq!(askees(chain), None);
        let notifier = Notifier::listening(chain, SlotAskable::Unread("lost".into()));
        assert_eq!(askees(chain), Some(Err("lost".into())));
        notifier.says(SlotAskable::Nobody);
        assert!(!takes_questions(chain));
    }

    #[test]
    fn ops_are_sent_for_what_stands_open_and_never_for_anything_else() {
        let chain = "errands-send";
        let notifier = Notifier::listening(chain, SlotAskable::Nobody);
        let mut view = tests::view();
        view.connection.chain = chain.into();
        view.instance = crate::runtime::notifier::INSTANCE;
        let op = |key: &str| {
            methods::SlotSend::encode_request(&methods::SlotOp {
                key: key.into(),
                call: methods::Call {
                    target: "somebody/quickchat".into(),
                    body: vec![1],
                },
            })
        };
        let mut sends = |key: &str| {
            send(&mut view, 1, &op(key), None);
            assert!(view.activation.is_none(), "a press is for one op alone");
            tests::refusal_code(&mut view)
        };
        assert_eq!(sends("a").as_deref(), Some(refusal::NEEDS_GESTURE));
        let _asked = ask(chain, question("a"));
        let reached_the_node = Some(refusal::NOT_CONNECTED);
        assert_eq!(sends("a").as_deref(), reached_the_node);
        assert_eq!(sends("a").as_deref(), reached_the_node);
        assert_eq!(sends("b").as_deref(), Some(refusal::NEEDS_GESTURE));
        notifier.ends("a", SlotEnd::InDoubt);
        assert_eq!(sends("a").as_deref(), Some(refusal::NEEDS_GESTURE));
    }
}
