//! The sidebar slot's asks of program notifiers: flat lists (`slot.list`), levels (`slot.folder_list`),
//! row titles (`slot.titles`), ended rows (`slot.endings`) and each address's item (`slot.items_of`).
//! A notifier here that follows `notify.lists`, `.folder_lists`, `.titles`, `.endings` or `.items_of` answers it.
use super::*;
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::sync::atomic::AtomicU64;

type Key = (String, String);

pub(super) trait Kind: Sized + 'static {
    const HELD: bool;
    type Ask: Send + 'static;
    type Asked: Send + 'static;
    type Listing: Send + 'static;
    fn lists() -> std::sync::MutexGuard<'static, Lists<Self>>;
    fn decode_ask(payload: &[u8]) -> Result<Self::Ask, String>;
    fn decode_answer(payload: &[u8]) -> Result<(u64, Self::Listing), String>;
    fn encode_answered() -> Vec<u8>;
    fn program(ask: &Self::Ask) -> &str;
    fn opened(ask: u64, asked: &Self::Ask) -> Self::Asked;
    fn closed(ask: u64) -> Self::Asked;
    fn encode_asked(asked: &Self::Asked) -> Vec<u8>;
    fn encode_listing(listing: &Self::Listing) -> Vec<u8>;
    fn unlisted() -> Option<Self::Listing>;
    fn gone() -> Option<Self::Listing>;
}

pub(super) struct Flat;
pub(super) struct Levels;
pub(super) struct Titled;
pub(super) struct Ending;
pub(super) struct Itemed;

fn guarded<K: Kind>(
    lists: &'static OnceLock<Mutex<Lists<K>>>,
) -> std::sync::MutexGuard<'static, Lists<K>> {
    lists
        .get_or_init(|| Mutex::new(Lists::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Kind for Flat {
    const HELD: bool = false;
    type Ask = methods::ListAsk;
    type Asked = methods::ListAsked;
    type Listing = methods::Listing;
    fn lists() -> std::sync::MutexGuard<'static, Lists<Self>> {
        static LISTS: OnceLock<Mutex<Lists<Flat>>> = OnceLock::new();
        guarded(&LISTS)
    }
    fn decode_ask(payload: &[u8]) -> Result<Self::Ask, String> {
        methods::SlotList::decode_request(payload)
    }
    fn decode_answer(payload: &[u8]) -> Result<(u64, Self::Listing), String> {
        methods::AnswerList::decode_request(payload).map(|answer| (answer.ask, answer.listing))
    }
    fn encode_answered() -> Vec<u8> {
        methods::AnswerList::encode_reply(&())
    }
    fn program(ask: &Self::Ask) -> &str {
        &ask.program
    }
    fn opened(ask: u64, asked: &Self::Ask) -> Self::Asked {
        methods::ListAsked::Open {
            ask,
            limit: asked.limit,
        }
    }
    fn closed(ask: u64) -> Self::Asked {
        methods::ListAsked::Closed { ask }
    }
    fn encode_asked(asked: &Self::Asked) -> Vec<u8> {
        methods::encode(asked)
    }
    fn encode_listing(listing: &Self::Listing) -> Vec<u8> {
        methods::encode(listing)
    }
    fn unlisted() -> Option<Self::Listing> {
        Some(methods::Listing::Unlisted)
    }
    fn gone() -> Option<Self::Listing> {
        Some(methods::Listing::Gone)
    }
}

impl Kind for Levels {
    const HELD: bool = false;
    type Ask = methods::FolderAsk;
    type Asked = methods::FolderAsked;
    type Listing = methods::FolderListing;
    fn lists() -> std::sync::MutexGuard<'static, Lists<Self>> {
        static LISTS: OnceLock<Mutex<Lists<Levels>>> = OnceLock::new();
        guarded(&LISTS)
    }
    fn decode_ask(payload: &[u8]) -> Result<Self::Ask, String> {
        methods::SlotFolderList::decode_request(payload)
    }
    fn decode_answer(payload: &[u8]) -> Result<(u64, Self::Listing), String> {
        (methods::AnswerFolderList::decode_request(payload))
            .map(|answer| (answer.ask, answer.listing))
    }
    fn encode_answered() -> Vec<u8> {
        methods::AnswerFolderList::encode_reply(&())
    }
    fn program(ask: &Self::Ask) -> &str {
        &ask.program
    }
    fn opened(ask: u64, asked: &Self::Ask) -> Self::Asked {
        methods::FolderAsked::Open {
            ask,
            folder: asked.folder.clone(),
            limit: asked.limit,
        }
    }
    fn closed(ask: u64) -> Self::Asked {
        methods::FolderAsked::Closed { ask }
    }
    fn encode_asked(asked: &Self::Asked) -> Vec<u8> {
        methods::encode(asked)
    }
    fn encode_listing(listing: &Self::Listing) -> Vec<u8> {
        methods::encode(listing)
    }
    fn unlisted() -> Option<Self::Listing> {
        Some(methods::FolderListing::Unlisted)
    }
    fn gone() -> Option<Self::Listing> {
        Some(methods::FolderListing::Gone)
    }
}

impl Kind for Titled {
    const HELD: bool = true;
    type Ask = methods::TitleAsk;
    type Asked = methods::TitleAsked;
    type Listing = methods::Titles;
    fn lists() -> std::sync::MutexGuard<'static, Lists<Self>> {
        static LISTS: OnceLock<Mutex<Lists<Titled>>> = OnceLock::new();
        guarded(&LISTS)
    }
    fn decode_ask(payload: &[u8]) -> Result<Self::Ask, String> {
        methods::SlotTitles::decode_request(payload)
    }
    fn decode_answer(payload: &[u8]) -> Result<(u64, Self::Listing), String> {
        (methods::AnswerTitles::decode_request(payload))
            .map(|answer| (answer.ask, methods::Titles { rows: answer.rows }))
    }
    fn encode_answered() -> Vec<u8> {
        methods::AnswerTitles::encode_reply(&())
    }
    fn program(ask: &Self::Ask) -> &str {
        &ask.program
    }
    fn opened(ask: u64, asked: &Self::Ask) -> Self::Asked {
        methods::TitleAsked::Open {
            ask,
            items: asked.items.clone(),
        }
    }
    fn closed(ask: u64) -> Self::Asked {
        methods::TitleAsked::Closed { ask }
    }
    fn encode_asked(asked: &Self::Asked) -> Vec<u8> {
        methods::encode(asked)
    }
    fn encode_listing(listing: &Self::Listing) -> Vec<u8> {
        methods::encode(listing)
    }
    fn unlisted() -> Option<Self::Listing> {
        None
    }
    fn gone() -> Option<Self::Listing> {
        None
    }
}

impl Kind for Ending {
    const HELD: bool = true;
    type Ask = methods::TitleAsk;
    type Asked = methods::TitleAsked;
    type Listing = methods::Endings;
    fn lists() -> std::sync::MutexGuard<'static, Lists<Self>> {
        static LISTS: OnceLock<Mutex<Lists<Ending>>> = OnceLock::new();
        guarded(&LISTS)
    }
    fn decode_ask(payload: &[u8]) -> Result<Self::Ask, String> {
        methods::SlotEndings::decode_request(payload)
    }
    fn decode_answer(payload: &[u8]) -> Result<(u64, Self::Listing), String> {
        (methods::AnswerEnded::decode_request(payload)).map(|answer| {
            (
                answer.ask,
                methods::Endings {
                    items: answer.items,
                },
            )
        })
    }
    fn encode_answered() -> Vec<u8> {
        methods::AnswerEnded::encode_reply(&())
    }
    fn program(ask: &Self::Ask) -> &str {
        &ask.program
    }
    fn opened(ask: u64, asked: &Self::Ask) -> Self::Asked {
        methods::TitleAsked::Open {
            ask,
            items: asked.items.clone(),
        }
    }
    fn closed(ask: u64) -> Self::Asked {
        methods::TitleAsked::Closed { ask }
    }
    fn encode_asked(asked: &Self::Asked) -> Vec<u8> {
        methods::encode(asked)
    }
    fn encode_listing(listing: &Self::Listing) -> Vec<u8> {
        methods::encode(listing)
    }
    fn unlisted() -> Option<Self::Listing> {
        None
    }
    fn gone() -> Option<Self::Listing> {
        None
    }
}

impl Kind for Itemed {
    const HELD: bool = true;
    type Ask = methods::TitleAsk;
    type Asked = methods::TitleAsked;
    type Listing = methods::ItemsOf;
    fn lists() -> std::sync::MutexGuard<'static, Lists<Self>> {
        static LISTS: OnceLock<Mutex<Lists<Itemed>>> = OnceLock::new();
        guarded(&LISTS)
    }
    fn decode_ask(payload: &[u8]) -> Result<Self::Ask, String> {
        methods::SlotItemsOf::decode_request(payload)
    }
    fn decode_answer(payload: &[u8]) -> Result<(u64, Self::Listing), String> {
        (methods::AnswerItemsOf::decode_request(payload))
            .map(|answer| (answer.ask, methods::ItemsOf { rows: answer.rows }))
    }
    fn encode_answered() -> Vec<u8> {
        methods::AnswerItemsOf::encode_reply(&())
    }
    fn program(ask: &Self::Ask) -> &str {
        &ask.program
    }
    fn opened(ask: u64, asked: &Self::Ask) -> Self::Asked {
        methods::TitleAsked::Open {
            ask,
            items: asked.items.clone(),
        }
    }
    fn closed(ask: u64) -> Self::Asked {
        methods::TitleAsked::Closed { ask }
    }
    fn encode_asked(asked: &Self::Asked) -> Vec<u8> {
        methods::encode(asked)
    }
    fn encode_listing(listing: &Self::Listing) -> Vec<u8> {
        methods::encode(listing)
    }
    fn unlisted() -> Option<Self::Listing> {
        None
    }
    fn gone() -> Option<Self::Listing> {
        None
    }
}

struct Lister<K: Kind> {
    token: u64,
    asks: tokio::sync::mpsc::UnboundedSender<K::Asked>,
}

struct Owed<K: Kind> {
    token: u64,
    key: Key,
    asked: K::Ask,
    answers: tokio::sync::mpsc::UnboundedSender<K::Listing>,
}

pub(super) struct Lists<K: Kind> {
    listers: BTreeMap<Key, Lister<K>>,
    owed: BTreeMap<u64, Owed<K>>,
    listed: HashMap<String, tokio::sync::watch::Sender<methods::SlotListed>>,
}

impl<K: Kind> Default for Lists<K> {
    fn default() -> Self {
        Self {
            listers: BTreeMap::new(),
            owed: BTreeMap::new(),
            listed: HashMap::new(),
        }
    }
}

impl<K: Kind> Lists<K> {
    fn publish(&mut self, chain: &str) {
        let programs: Vec<String> = (self.listers.keys())
            .filter(|(on, _)| on == chain)
            .map(|(_, program)| program.clone())
            .collect();
        slot::watch(&mut self.listed, chain).send_if_modified(|now| {
            let moved = now.programs != programs;
            now.programs = programs;
            moved
        });
    }
}

fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

fn seat_lister<K: Kind>(key: &Key, asks: tokio::sync::mpsc::UnboundedSender<K::Asked>) -> u64 {
    let token = next();
    let mut lists = K::lists();
    let Lists { listers, owed, .. } = &mut *lists;
    for (ask, owed) in owed.iter_mut().filter(|(_, owed)| owed.key == *key) {
        owed.token = token;
        let _ = asks.send(K::opened(*ask, &owed.asked));
    }
    listers.insert(key.clone(), Lister { token, asks });
    lists.publish(&key.0);
    token
}

struct Seated<K: Kind> {
    key: Key,
    token: u64,
    kind: PhantomData<fn() -> K>,
}

impl<K: Kind> Drop for Seated<K> {
    fn drop(&mut self) {
        let mut lists = K::lists();
        let ours = (lists.listers.get(&self.key)).is_some_and(|lister| lister.token == self.token);
        if ours {
            lists.listers.remove(&self.key);
            lists.publish(&self.key.0);
        }
        if !K::HELD {
            let token = self.token;
            lists.owed.retain(|_, owed| owed.token != token);
        }
    }
}

struct Asking<K: Kind> {
    ask: u64,
    answers: tokio::sync::mpsc::UnboundedReceiver<K::Listing>,
}

impl<K: Kind> Drop for Asking<K> {
    fn drop(&mut self) {
        let mut lists = K::lists();
        let Some(owed) = lists.owed.remove(&self.ask) else {
            return;
        };
        let lister = (lists.listers.get(&owed.key)).filter(|lister| lister.token == owed.token);
        if let Some(lister) = lister {
            let _ = lister.asks.send(K::closed(self.ask));
        }
    }
}

pub(super) fn follow_asks<K: Kind>(view: &mut View, id: u64, payload: &[u8]) {
    let here = view.instance == crate::runtime::notifier::INSTANCE && view.recipient.is_none();
    if !here {
        view.refuse(
            id,
            refusal::UNKNOWN_REQUEST,
            "only a notifier running for the person here answers the slot's asks",
        );
        return;
    }
    if !payload.is_empty() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "an asks subscription takes no payload",
        );
        return;
    }
    let (asks, mut asked) = tokio::sync::mpsc::unbounded_channel();
    let key = (view.connection.chain.clone(), view.program.to_owned());
    let token = seat_lister::<K>(&key, asks);
    let seated = Seated::<K> {
        key,
        token,
        kind: PhantomData,
    };
    spawn_host_subscription(view, id, move |mut items| async move {
        let _seated = seated;
        while let Some(ask) = asked.recv().await {
            if !items.send(Ok(K::encode_asked(&ask))).await {
                return;
            }
        }
    });
}

pub(super) fn answered<K: Kind>(view: &mut View, id: u64, payload: &[u8]) {
    match K::decode_answer(payload) {
        Ok((ask, listing)) => {
            let key = (view.connection.chain.clone(), view.program.to_owned());
            {
                let lists = K::lists();
                let owed = (lists.owed.get(&ask)).filter(|owed| owed.key == key);
                if let Some(owed) = owed {
                    let _ = owed.answers.send(listing);
                }
            }
            view.reply(id, Ok(K::encode_answered()));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn ask<K: Kind>(chain: &str, asked: K::Ask) -> Option<Asking<K>> {
    let mut lists = K::lists();
    let key = (chain.to_owned(), K::program(&asked).to_owned());
    let lister = (lists.listers.get(&key)).map(|lister| (lister.token, lister.asks.clone()));
    if lister.is_none() && !K::HELD {
        return None;
    }
    let (sender, answers) = tokio::sync::mpsc::unbounded_channel();
    let ask = next();
    let token = lister.as_ref().map_or(0, |(token, _)| *token);
    let sent = lister.is_some_and(|(_, asks)| asks.send(K::opened(ask, &asked)).is_ok());
    if sent || K::HELD {
        let owed = Owed {
            token,
            key,
            asked,
            answers: sender,
        };
        lists.owed.insert(ask, owed);
    }
    Some(Asking { ask, answers })
}

pub(super) fn list<K: Kind>(view: &mut View, id: u64, payload: &[u8]) {
    let asked = match K::decode_ask(payload) {
        Ok(asked) => asked,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let asking = ask::<K>(&view.connection.chain, asked);
    spawn_host_subscription(view, id, move |mut items| async move {
        let Some(mut asking) = asking else {
            if let Some(unlisted) = K::unlisted() {
                let _ = items.send(Ok(K::encode_listing(&unlisted))).await;
            }
            return;
        };
        while let Some(listing) = asking.answers.recv().await {
            if !items.send(Ok(K::encode_listing(&listing))).await {
                return;
            }
        }
        if let Some(gone) = K::gone() {
            let _ = items.send(Ok(K::encode_listing(&gone))).await;
        }
    });
}

pub(super) fn follow_listed<K: Kind>(view: &mut View, id: u64) {
    let mut listed = slot::watch(&mut K::lists().listed, &view.connection.chain).subscribe();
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

    fn listed<K: Kind>(chain: &str) -> Vec<String> {
        slot::watch(&mut K::lists().listed, chain)
            .borrow()
            .programs
            .clone()
    }

    fn lister<K: Kind>(key: &Key) -> tokio::sync::mpsc::UnboundedReceiver<K::Asked> {
        let (asks, asked) = tokio::sync::mpsc::unbounded_channel();
        seat_lister::<K>(key, asks);
        asked
    }

    fn unseat<K: Kind>(key: &Key, token: u64) {
        drop(Seated::<K> {
            key: key.clone(),
            token,
            kind: PhantomData,
        });
    }

    #[test]
    fn a_lister_that_takes_another_ones_place_takes_its_open_asks() {
        let key = ("lists-again-net".to_owned(), "lists-tests-again".to_owned());
        let mut first = lister::<Flat>(&key);
        let old = Flat::lists().listers[&key].token;
        let mut asking = ask::<Flat>(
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
        let mut second = lister::<Flat>(&key);
        assert_eq!(second.try_recv().ok(), Some(open));
        unseat::<Flat>(&key, old);
        assert_eq!(listed::<Flat>("lists-again-net"), ["lists-tests-again"]);
        assert!(matches!(
            asking.answers.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        drop(asking);
        assert_eq!(
            second.try_recv().ok(),
            Some(methods::ListAsked::Closed { ask })
        );
        Flat::lists().listers.remove(&key);
    }

    #[test]
    fn a_view_that_is_no_notifier_lists_nothing() {
        let mut view = crate::runtime::kernel::tests::view();
        view.program = "lists-tests-pane";
        view.connection.chain = "lists-pane-net".into();
        follow_asks::<Flat>(&mut view, 3, &[]);
        follow_asks::<Titled>(&mut view, 4, &[]);
        assert!(listed::<Flat>("lists-pane-net").is_empty());
        assert!(listed::<Titled>("lists-pane-net").is_empty());
        assert!(
            ask::<Flat>(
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
        let key = ("lists-net".to_owned(), view.program.to_owned());
        let mut asked = lister::<Flat>(&key);
        let mut asking = ask::<Flat>(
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
        answered::<Flat>(&mut other, 9, &answer(page(false)));
        assert!(
            asking.answers.try_recv().is_err(),
            "another program's answer moved nothing"
        );
        answered::<Flat>(&mut view, 9, &answer(page(false)));
        answered::<Flat>(&mut view, 9, &answer(page(true)));
        assert_eq!(asking.answers.try_recv().ok(), Some(page(false)));
        assert_eq!(asking.answers.try_recv().ok(), Some(page(true)));
        drop(asking);
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::ListAsked::Closed { ask })
        );
        assert!(!Flat::lists().owed.contains_key(&ask));
        Flat::lists().listers.remove(&key);
    }

    #[test]
    fn a_lister_that_goes_ends_its_asks_and_leaves_the_listed() {
        let key = ("lists-gone-net".to_owned(), "lists-tests-gone".to_owned());
        let _asked = lister::<Flat>(&key);
        let token = Flat::lists().listers[&key].token;
        assert_eq!(listed::<Flat>("lists-gone-net"), ["lists-tests-gone"]);
        let mut asking = ask::<Flat>(
            "lists-gone-net",
            methods::ListAsk {
                program: "lists-tests-gone".into(),
                ..Default::default()
            },
        )
        .expect("the program lists");
        unseat::<Flat>(&key, token);
        assert!(listed::<Flat>("lists-gone-net").is_empty());
        assert!(matches!(
            asking.answers.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
        ));
    }

    #[test]
    fn a_level_ask_opens_on_its_folder_and_takes_only_its_levels_answers() {
        let key = ("levels-net".to_owned(), "lists-tests-levels".to_owned());
        let mut asked = lister::<Levels>(&key);
        assert_eq!(listed::<Levels>("levels-net"), ["lists-tests-levels"]);
        assert!(listed::<Flat>("levels-net").is_empty());
        let flat = methods::ListAsk {
            program: "lists-tests-levels".into(),
            limit: 1,
        };
        assert!(ask::<Flat>("levels-net", flat).is_none());
        let mut asking = ask::<Levels>(
            "levels-net",
            methods::FolderAsk {
                program: "lists-tests-levels".into(),
                folder: Some("jobs".into()),
                limit: 4,
            },
        )
        .expect("the program lists levels");
        let ask = asking.ask;
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::FolderAsked::Open {
                ask,
                folder: Some("jobs".into()),
                limit: 4,
            })
        );
        let mut view = notifier("lists-tests-levels", "levels-net");
        let listing = methods::FolderListing::Page(methods::FolderPage {
            rows: vec![methods::FolderRow::Folder {
                path: "jobs/a".into(),
                title: "a".into(),
                own: None,
            }],
            more: false,
        });
        let answer = methods::AnswerFolderList::encode_request(&methods::FolderAnswer {
            ask,
            listing: listing.clone(),
        });
        answered::<Flat>(&mut view, 9, &answer);
        assert!(
            asking.answers.try_recv().is_err(),
            "a level's answer read as a flat one moved nothing"
        );
        answered::<Levels>(&mut view, 9, &answer);
        assert_eq!(asking.answers.try_recv().ok(), Some(listing));
        drop(asking);
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::FolderAsked::Closed { ask })
        );
        Levels::lists().listers.remove(&key);
    }

    fn titled(ask: u64, item: &str, title: &str) -> (Vec<u8>, methods::Titles) {
        let rows = vec![methods::ListRow {
            item: item.into(),
            title: title.into(),
        }];
        let answer = methods::AnswerTitles::encode_request(&methods::TitleAnswer {
            ask,
            rows: rows.clone(),
        });
        (answer, methods::Titles { rows })
    }

    #[test]
    fn a_title_ask_outlives_its_lister_and_is_told_afresh_by_the_next() {
        let key = ("titles-net".to_owned(), "lists-tests-titles".to_owned());
        let mut first = lister::<Titled>(&key);
        let old = Titled::lists().listers[&key].token;
        assert_eq!(listed::<Titled>("titles-net"), ["lists-tests-titles"]);
        assert!(listed::<Flat>("titles-net").is_empty());
        let items = vec!["a".to_owned(), "b".to_owned()];
        let mut asking = ask::<Titled>(
            "titles-net",
            methods::TitleAsk {
                program: "lists-tests-titles".into(),
                items: items.clone(),
            },
        )
        .expect("a title ask is held");
        let ask = asking.ask;
        let open = methods::TitleAsked::Open { ask, items };
        assert_eq!(first.try_recv().ok(), Some(open.clone()));
        unseat::<Titled>(&key, old);
        assert!(listed::<Titled>("titles-net").is_empty());
        assert!(matches!(
            asking.answers.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        let mut second = lister::<Titled>(&key);
        assert_eq!(second.try_recv().ok(), Some(open));
        let mut view = notifier("lists-tests-titles", "titles-net");
        let (answer, told) = titled(ask, "a", "A");
        answered::<Titled>(&mut view, 9, &answer);
        assert_eq!(asking.answers.try_recv().ok(), Some(told));
        drop(asking);
        assert_eq!(
            second.try_recv().ok(),
            Some(methods::TitleAsked::Closed { ask })
        );
        assert!(!Titled::lists().owed.contains_key(&ask));
        Titled::lists().listers.remove(&key);
    }

    #[test]
    fn a_title_ask_made_with_no_lister_is_held_for_the_first_one() {
        let key = (
            "titles-early-net".to_owned(),
            "lists-tests-early".to_owned(),
        );
        let items = vec!["a".to_owned()];
        let mut asking = ask::<Titled>(
            "titles-early-net",
            methods::TitleAsk {
                program: "lists-tests-early".into(),
                items: items.clone(),
            },
        )
        .expect("a title ask is held");
        let ask = asking.ask;
        assert!(matches!(
            asking.answers.try_recv(),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty)
        ));
        let mut asked = lister::<Titled>(&key);
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::TitleAsked::Open { ask, items })
        );
        let mut view = notifier("lists-tests-early", "titles-early-net");
        let (answer, told) = titled(ask, "a", "A");
        answered::<Titled>(&mut view, 9, &answer);
        assert_eq!(asking.answers.try_recv().ok(), Some(told));
        drop(asking);
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::TitleAsked::Closed { ask })
        );
        Titled::lists().listers.remove(&key);
    }

    #[test]
    fn an_ending_ask_reaches_its_programs_notifier_and_takes_its_ended_items_alone() {
        let key = ("endings-net".to_owned(), "lists-tests-endings".to_owned());
        let items = vec!["jobs".to_owned(), "lobby".to_owned()];
        let mut asking = ask::<Ending>(
            "endings-net",
            methods::TitleAsk {
                program: "lists-tests-endings".into(),
                items: items.clone(),
            },
        )
        .expect("an ending ask is held");
        let ask = asking.ask;
        let mut asked = lister::<Ending>(&key);
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::TitleAsked::Open { ask, items })
        );
        assert!(
            listed::<Titled>("endings-net").is_empty(),
            "an ending lister is no title lister"
        );
        let mut view = notifier("lists-tests-endings", "endings-net");
        let answer = methods::AnswerEnded::encode_request(&methods::EndedAnswer {
            ask,
            items: vec!["jobs".into()],
        });
        answered::<Ending>(&mut view, 9, &answer);
        assert_eq!(
            asking.answers.try_recv().ok(),
            Some(methods::Endings {
                items: vec!["jobs".into()],
            })
        );
        drop(asking);
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::TitleAsked::Closed { ask })
        );
        Ending::lists().listers.remove(&key);
    }

    #[test]
    fn an_items_of_ask_is_held_for_its_programs_notifier_and_takes_its_rows_alone() {
        let key = ("items-of-net".to_owned(), "lists-tests-items-of".to_owned());
        let items = vec!["7".to_owned(), "7/1".to_owned()];
        let mut asking = ask::<Itemed>(
            "items-of-net",
            methods::TitleAsk {
                program: "lists-tests-items-of".into(),
                items: items.clone(),
            },
        )
        .expect("an items-of ask is held");
        let ask = asking.ask;
        assert!(listed::<Itemed>("items-of-net").is_empty());
        let mut asked = lister::<Itemed>(&key);
        assert_eq!(listed::<Itemed>("items-of-net"), ["lists-tests-items-of"]);
        assert!(
            listed::<Titled>("items-of-net").is_empty(),
            "an items-of lister is no title lister"
        );
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::TitleAsked::Open { ask, items })
        );
        let belongs = |address: &str, item: &str| methods::ItemOf {
            address: address.into(),
            item: item.into(),
        };
        let rows = vec![belongs("7", "7"), belongs("7/1", "7")];
        let answer = methods::AnswerItemsOf::encode_request(&methods::ItemsOfAnswer {
            ask,
            rows: rows.clone(),
        });
        let mut other = notifier("lists-tests-items-other", "items-of-net");
        answered::<Itemed>(&mut other, 9, &answer);
        assert!(
            asking.answers.try_recv().is_err(),
            "another program's answer moved nothing"
        );
        let mut view = notifier("lists-tests-items-of", "items-of-net");
        answered::<Itemed>(&mut view, 9, &answer);
        let told = methods::ItemsOf { rows };
        assert_eq!(asking.answers.try_recv().ok(), Some(told));
        drop(asking);
        assert_eq!(
            asked.try_recv().ok(),
            Some(methods::TitleAsked::Closed { ask })
        );
        Itemed::lists().listers.remove(&key);
    }
}
