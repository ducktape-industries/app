//! The sidebar slot's program lists: a notifier running for the person here that follows
//! `notify.lists` is its program's lister on its network (`slot.listed` names them); the slot's
//! view follows a list with `slot.list`, an open ask its lister answers with `notify.list` until it closes.
use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::AtomicU64;

type Key = (String, &'static str);

struct Lister {
    token: u64,
    asks: tokio::sync::mpsc::UnboundedSender<methods::ListAsked>,
}

struct Owed {
    token: u64,
    key: Key,
    limit: u32,
    answers: tokio::sync::mpsc::UnboundedSender<methods::Listing>,
}

#[derive(Default)]
struct Lists {
    listers: BTreeMap<Key, Lister>,
    owed: BTreeMap<u64, Owed>,
    listed: HashMap<String, tokio::sync::watch::Sender<methods::SlotListed>>,
}

impl Lists {
    fn publish(&mut self, chain: &str) {
        let programs: Vec<String> = (self.listers.keys())
            .filter(|(on, _)| on == chain)
            .map(|(_, program)| (*program).to_owned())
            .collect();
        slot::watch(&mut self.listed, chain).send_if_modified(|now| {
            let moved = now.programs != programs;
            now.programs = programs;
            moved
        });
    }
}

fn lists() -> std::sync::MutexGuard<'static, Lists> {
    static LISTS: OnceLock<Mutex<Lists>> = OnceLock::new();
    LISTS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

fn seat_lister(key: &Key, asks: tokio::sync::mpsc::UnboundedSender<methods::ListAsked>) -> u64 {
    let token = next();
    let mut lists = lists();
    let Lists { listers, owed, .. } = &mut *lists;
    for (ask, owed) in owed.iter_mut().filter(|(_, owed)| owed.key == *key) {
        owed.token = token;
        let limit = owed.limit;
        let _ = asks.send(methods::ListAsked::Open { ask: *ask, limit });
    }
    listers.insert(key.clone(), Lister { token, asks });
    lists.publish(&key.0);
    token
}

struct Seated {
    key: Key,
    token: u64,
}

impl Drop for Seated {
    fn drop(&mut self) {
        let mut lists = lists();
        let ours = (lists.listers.get(&self.key)).is_some_and(|lister| lister.token == self.token);
        if ours {
            lists.listers.remove(&self.key);
            lists.publish(&self.key.0);
        }
        let token = self.token;
        lists.owed.retain(|_, owed| owed.token != token);
    }
}

struct Asking {
    ask: u64,
    answers: tokio::sync::mpsc::UnboundedReceiver<methods::Listing>,
}

impl Drop for Asking {
    fn drop(&mut self) {
        let mut lists = lists();
        let Some(owed) = lists.owed.remove(&self.ask) else {
            return;
        };
        let lister = (lists.listers.get(&owed.key)).filter(|lister| lister.token == owed.token);
        if let Some(lister) = lister {
            let _ = lister
                .asks
                .send(methods::ListAsked::Closed { ask: self.ask });
        }
    }
}

pub(super) fn follow_asks(view: &mut View, id: u64, payload: &[u8]) {
    let here = view.instance == crate::runtime::notifier::INSTANCE && view.recipient.is_none();
    if !here {
        view.refuse(
            id,
            refusal::UNKNOWN_REQUEST,
            "only a notifier running for the person here answers lists",
        );
        return;
    }
    if !payload.is_empty() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "list asks subscription takes no payload",
        );
        return;
    }
    let (asks, mut asked) = tokio::sync::mpsc::unbounded_channel();
    let key = (view.connection.chain.clone(), view.program);
    let token = seat_lister(&key, asks);
    let seated = Seated { key, token };
    spawn_host_subscription(view, id, move |mut items| async move {
        let _seated = seated;
        while let Some(ask) = asked.recv().await {
            if !items.send(Ok(methods::encode(&ask))).await {
                return;
            }
        }
    });
}

pub(super) fn answered(view: &mut View, id: u64, payload: &[u8]) {
    match methods::AnswerList::decode_request(payload) {
        Ok(answer) => {
            let key = (view.connection.chain.clone(), view.program);
            {
                let lists = lists();
                let owed = (lists.owed.get(&answer.ask)).filter(|owed| owed.key == key);
                if let Some(owed) = owed {
                    let _ = owed.answers.send(answer.listing);
                }
            }
            view.reply(id, Ok(methods::AnswerList::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn ask(chain: &str, asked: methods::ListAsk) -> Option<Asking> {
    let mut lists = lists();
    let (key, lister) = (lists.listers.iter())
        .find(|((on, program), _)| on == chain && *program == asked.program)?;
    let (key, token) = (key.clone(), lister.token);
    let (sender, answers) = tokio::sync::mpsc::unbounded_channel();
    let ask = next();
    let opening = methods::ListAsked::Open {
        ask,
        limit: asked.limit,
    };
    if lister.asks.send(opening).is_ok() {
        let owed = Owed {
            token,
            key,
            limit: asked.limit,
            answers: sender,
        };
        lists.owed.insert(ask, owed);
    }
    Some(Asking { ask, answers })
}

pub(super) fn list(view: &mut View, id: u64, payload: &[u8]) {
    let asked = match methods::SlotList::decode_request(payload) {
        Ok(asked) => asked,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let asking = ask(&view.connection.chain, asked);
    spawn_host_subscription(view, id, move |mut items| async move {
        let Some(mut asking) = asking else {
            let _ = (items.send(Ok(methods::encode(&methods::Listing::Unlisted)))).await;
            return;
        };
        while let Some(listing) = asking.answers.recv().await {
            if !items.send(Ok(methods::encode(&listing))).await {
                return;
            }
        }
        let _ = (items.send(Ok(methods::encode(&methods::Listing::Gone)))).await;
    });
}

pub(super) fn follow_listed(view: &mut View, id: u64) {
    let mut listed = slot::watch(&mut lists().listed, &view.connection.chain).subscribe();
    spawn_host_subscription(view, id, move |mut items| async move {
        loop {
            let now = listed.borrow_and_update().clone();
            if !items.send(Ok(methods::encode(&now))).await {
                return;
            }
            if listed.changed().await.is_err() {
                return;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notifier(program: &'static str, chain: &str) -> View {
        let mut view = crate::runtime::kernel::tests::view();
        view.program = program;
        view.instance = crate::runtime::notifier::INSTANCE;
        view.connection.chain = chain.into();
        view
    }

    fn listed(chain: &str) -> Vec<String> {
        slot::watch(&mut lists().listed, chain)
            .borrow()
            .programs
            .clone()
    }

    fn lister(key: &Key) -> tokio::sync::mpsc::UnboundedReceiver<methods::ListAsked> {
        let (asks, asked) = tokio::sync::mpsc::unbounded_channel();
        seat_lister(key, asks);
        asked
    }

    #[test]
    fn a_lister_that_takes_another_ones_place_takes_its_open_asks() {
        let key = ("lists-again-net".to_owned(), "lists-tests-again");
        let mut first = lister(&key);
        let old = lists().listers[&key].token;
        let mut asking = ask(
            "lists-again-net",
            methods::ListAsk {
                program: "lists-tests-again".into(),
                limit: 3,
            },
        )
        .expect("the program lists");
        let ask = asking.ask;
        let open = methods::ListAsked::Open { ask, limit: 3 };
        assert_eq!(first.try_recv().ok(), Some(open.clone()));
        let mut second = lister(&key);
        assert_eq!(second.try_recv().ok(), Some(open));
        drop(Seated {
            key: key.clone(),
            token: old,
        });
        assert_eq!(listed("lists-again-net"), ["lists-tests-again"]);
        assert!(matches!(
            asking.answers.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        drop(asking);
        assert_eq!(
            second.try_recv().ok(),
            Some(methods::ListAsked::Closed { ask })
        );
        lists().listers.remove(&key);
    }

    #[test]
    fn a_view_that_is_no_notifier_lists_nothing() {
        let mut view = crate::runtime::kernel::tests::view();
        view.program = "lists-tests-pane";
        view.connection.chain = "lists-pane-net".into();
        follow_asks(&mut view, 3, &[]);
        assert!(listed("lists-pane-net").is_empty());
        assert!(
            ask(
                "lists-pane-net",
                methods::ListAsk {
                    program: "lists-tests-pane".into(),
                    ..Default::default()
                }
            )
            .is_none()
        );
    }

    #[test]
    fn an_open_ask_takes_every_answer_of_its_lister_alone_and_closes_when_dropped() {
        let mut view = notifier("lists-tests-chat", "lists-net");
        let mut other = notifier("lists-tests-other", "lists-net");
        let key = ("lists-net".to_owned(), view.program);
        let mut asked = lister(&key);
        let mut asking = ask(
            "lists-net",
            methods::ListAsk {
                program: "lists-tests-chat".into(),
                limit: 2,
            },
        )
        .expect("the program lists");
        let ask = asking.ask;
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::ListAsked::Open { ask, limit: 2 })
        );
        let page = |more| {
            methods::Listing::Page(methods::ListPage {
                rows: Vec::new(),
                more,
            })
        };
        let answer = |listing: methods::Listing| {
            methods::AnswerList::encode_request(&methods::ListAnswer { ask, listing })
        };
        answered(&mut other, 9, &answer(page(false)));
        assert!(
            asking.answers.try_recv().is_err(),
            "another program's answer moved nothing"
        );
        answered(&mut view, 9, &answer(page(false)));
        answered(&mut view, 9, &answer(page(true)));
        assert_eq!(asking.answers.try_recv().ok(), Some(page(false)));
        assert_eq!(asking.answers.try_recv().ok(), Some(page(true)));
        drop(asking);
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::ListAsked::Closed { ask })
        );
        assert!(!lists().owed.contains_key(&ask));
        lists().listers.remove(&key);
    }

    #[test]
    fn a_lister_that_goes_ends_its_asks_and_leaves_the_listed() {
        let key = ("lists-gone-net".to_owned(), "lists-tests-gone");
        let _asked = lister(&key);
        let token = lists().listers[&key].token;
        assert_eq!(listed("lists-gone-net"), ["lists-tests-gone"]);
        let mut asking = ask(
            "lists-gone-net",
            methods::ListAsk {
                program: "lists-tests-gone".into(),
                ..Default::default()
            },
        )
        .expect("the program lists");
        drop(Seated { key, token });
        assert!(listed("lists-gone-net").is_empty());
        assert!(matches!(
            asking.answers.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
        ));
    }
}
