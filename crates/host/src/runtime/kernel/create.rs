//! `slot.creatables`, `slot.create`, `host.create_asks` and `host.created`: the sidebar asks the
//! view of a program to make one thing of a label its manifest names, the shell opens that
//! program's pane and hands it the ask, and the view answers once, or its pane or view going ends it.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::AtomicU64;

type Watch<T> = tokio::sync::watch::Sender<T>;
type Pane = (String, u64);
type Made = (String, String);

struct Hearer {
    token: u64,
    asks: tokio::sync::mpsc::UnboundedSender<methods::CreateAsk>,
}

struct Owed {
    chain: String,
    label: String,
    pane: Option<Pane>,
    answer: tokio::sync::oneshot::Sender<methods::Created>,
}

#[derive(Default)]
struct Creates {
    labels: BTreeMap<Made, Vec<String>>,
    creatables: HashMap<String, Watch<methods::Creatables>>,
    hearers: BTreeMap<Pane, Hearer>,
    owed: BTreeMap<u64, Owed>,
    handed: BTreeMap<Pane, BTreeSet<u64>>,
}

fn creates() -> std::sync::MutexGuard<'static, Creates> {
    static CREATES: OnceLock<Mutex<Creates>> = OnceLock::new();
    CREATES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn next() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed) + 1
}

const UNHEARD: &str = "no view on this network's rail makes that";

pub fn seen(chain: &str, program: &str, labels: Vec<String>) {
    {
        let mut creates = creates();
        let made = (chain.to_owned(), program.to_owned());
        match labels.is_empty() {
            true => creates.labels.remove(&made),
            false => creates.labels.insert(made, labels),
        };
    }
    republish(chain);
}

pub fn republish(chain: &str) {
    let rail = slot::rail(chain);
    let mut creates = creates();
    let rows = makeable(&creates.labels, chain, &rail);
    slot::watch(&mut creates.creatables, chain).send_if_modified(|now| {
        let moved = now.rows != rows;
        now.rows = rows;
        moved
    });
}

fn makeable(
    labels: &BTreeMap<Made, Vec<String>>,
    chain: &str,
    rail: &methods::SlotRail,
) -> Vec<methods::Creatable> {
    (rail.rows.iter())
        .filter_map(|row| {
            let made = (chain.to_owned(), row.program.clone());
            Some((row, labels.get(&made)?))
        })
        .flat_map(|(row, named)| {
            named.iter().map(|label| methods::Creatable {
                program: row.program.clone(),
                label: label.clone(),
            })
        })
        .collect()
}

struct Asking {
    ask: u64,
    answered: tokio::sync::oneshot::Receiver<methods::Created>,
}

impl Drop for Asking {
    fn drop(&mut self) {
        take(&mut creates(), self.ask);
    }
}

fn take(creates: &mut Creates, ask: u64) -> Option<Owed> {
    let owed = creates.owed.remove(&ask)?;
    if let Some(pane) = &owed.pane {
        let emptied = (creates.handed.get_mut(pane)).is_some_and(|asks| {
            asks.remove(&ask);
            asks.is_empty()
        });
        if emptied {
            creates.handed.remove(pane);
        }
    }
    Some(owed)
}

fn open(chain: &str, asked: methods::Creatable) -> Option<Asking> {
    let rail = slot::rail(chain);
    let mut creates = creates();
    let made_here = makeable(&creates.labels, chain, &rail).contains(&asked);
    if !made_here {
        return None;
    }
    let ask = next();
    let (answer, answered) = tokio::sync::oneshot::channel();
    let owed = Owed {
        chain: chain.to_owned(),
        label: asked.label,
        pane: None,
        answer,
    };
    creates.owed.insert(ask, owed);
    Some(Asking { ask, answered })
}

pub fn hand(chain: &str, ask: u64, instance: u64) {
    let pane = (chain.to_owned(), instance);
    let mut creates = creates();
    let Creates {
        hearers,
        owed,
        handed,
        ..
    } = &mut *creates;
    let Some(owed) = owed.get_mut(&ask).filter(|owed| owed.chain == chain) else {
        return;
    };
    let unhanded = owed.pane.is_none();
    if !unhanded {
        return;
    }
    owed.pane = Some(pane.clone());
    handed.entry(pane.clone()).or_default().insert(ask);
    if let Some(hearer) = hearers.get(&pane) {
        let asked = methods::CreateAsk {
            ask,
            label: owed.label.clone(),
        };
        let _ = hearer.asks.send(asked);
    }
}

pub fn end(ask: u64) {
    let owed = take(&mut creates(), ask);
    if let Some(owed) = owed {
        let _ = owed.answer.send(methods::Created::Cancelled);
    }
}

pub fn gone(chain: &str, instance: u64) {
    let pane = (chain.to_owned(), instance);
    let mut creates = creates();
    creates.hearers.remove(&pane);
    cancel_handed(&mut creates, &pane);
}

fn cancel_handed(creates: &mut Creates, pane: &Pane) {
    for ask in creates.handed.remove(pane).unwrap_or_default() {
        if let Some(owed) = creates.owed.remove(&ask) {
            let _ = owed.answer.send(methods::Created::Cancelled);
        }
    }
}

fn settle(pane: &Pane, answer: methods::CreateAnswer) {
    let mut creates = creates();
    let handed_here = (creates.handed.get(pane)).is_some_and(|asks| asks.contains(&answer.ask));
    if !handed_here {
        return;
    }
    let Some(owed) = take(&mut creates, answer.ask) else {
        return;
    };
    let created = match answer.item {
        Some(item) => methods::Created::Made(item),
        None => methods::Created::Cancelled,
    };
    let _ = owed.answer.send(created);
}

struct Heard {
    pane: Pane,
    token: u64,
}

impl Drop for Heard {
    fn drop(&mut self) {
        let mut creates = creates();
        let ours =
            (creates.hearers.get(&self.pane)).is_some_and(|hearer| hearer.token == self.token);
        if ours {
            creates.hearers.remove(&self.pane);
            cancel_handed(&mut creates, &self.pane);
        }
    }
}

fn hear(
    pane: Pane,
) -> (
    Heard,
    tokio::sync::mpsc::UnboundedReceiver<methods::CreateAsk>,
) {
    let (asks, asked) = tokio::sync::mpsc::unbounded_channel();
    let token = next();
    let mut creates = creates();
    let Creates {
        hearers,
        owed,
        handed,
        ..
    } = &mut *creates;
    for ask in handed.get(&pane).into_iter().flatten() {
        if let Some(owed) = owed.get(ask) {
            let asking = methods::CreateAsk {
                ask: *ask,
                label: owed.label.clone(),
            };
            let _ = asks.send(asking);
        }
    }
    hearers.insert(pane.clone(), Hearer { token, asks });
    (Heard { pane, token }, asked)
}

pub(super) fn follow_creatables(view: &mut View, id: u64) {
    republish(&view.connection.chain);
    let mut creatables = slot::watch(&mut creates().creatables, &view.connection.chain).subscribe();
    spawn_host_subscription(view, id, move |mut items| async move {
        loop {
            let now = creatables.borrow_and_update().clone();
            if !items.send(Ok(methods::encode(&now))).await {
                return;
            }
            if creatables.changed().await.is_err() {
                return;
            }
        }
    });
}

pub(super) fn create(view: &mut View, id: u64, payload: &[u8]) {
    let asked = match methods::SlotCreate::decode_request(payload) {
        Ok(asked) => asked,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let program = asked.program.clone();
    let Some(mut asking) = open(&view.connection.chain, asked) else {
        return view.refuse(id, refusal::UNHEARD, UNHEARD);
    };
    view.intents.push(Intent::Create(asking.ask, program));
    spawn_reply(view, id, async move {
        let created = (&mut asking.answered)
            .await
            .unwrap_or(methods::Created::Cancelled);
        Ok(methods::SlotCreate::encode_reply(&created))
    });
}

pub(super) fn follow_asks(view: &mut View, id: u64, payload: &[u8]) {
    if !payload.is_empty() {
        return view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "an asks subscription takes no payload",
        );
    }
    let (heard, mut asked) = hear((view.connection.chain.clone(), view.instance));
    spawn_host_subscription(view, id, move |mut items| async move {
        let _heard = heard;
        while let Some(ask) = asked.recv().await {
            if !items
                .send(Ok(methods::WatchCreateAsks::encode_reply(&ask)))
                .await
            {
                return;
            }
        }
    });
}

pub(super) fn answered(view: &mut View, id: u64, payload: &[u8]) {
    match methods::AnswerCreated::decode_request(payload) {
        Ok(answer) => {
            settle(&(view.connection.chain.clone(), view.instance), answer);
            view.reply(id, Ok(methods::AnswerCreated::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn railed(chain: &str, programs: &[&str]) {
        let rows = (programs.iter())
            .map(|program| methods::SlotRow {
                program: (*program).to_owned(),
                ..Default::default()
            })
            .collect();
        slot::publish_rail(chain, methods::SlotRail { rows });
    }

    fn asked(program: &str, label: &str) -> methods::Creatable {
        methods::Creatable {
            program: program.into(),
            label: label.into(),
        }
    }

    fn answer(ask: u64, item: Option<&str>) -> methods::CreateAnswer {
        methods::CreateAnswer {
            ask,
            item: item.map(str::to_owned),
        }
    }

    fn pending(asking: &mut Asking) -> bool {
        matches!(
            asking.answered.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        )
    }

    #[test]
    fn what_the_rail_lists_and_a_manifest_names_is_creatable_and_nothing_else_is() {
        let chain = "create-listed-net";
        seen(chain, "create-tests-chat", vec!["Chat".into()]);
        seen(chain, "create-tests-pages", vec!["Page".into()]);
        railed(chain, &["create-tests-chat", "create-tests-files"]);
        let listed = || {
            slot::watch(&mut creates().creatables, chain)
                .borrow()
                .rows
                .clone()
        };
        republish(chain);
        assert_eq!(listed(), [asked("create-tests-chat", "Chat")]);
        railed(chain, &["create-tests-chat", "create-tests-pages"]);
        assert_eq!(
            listed(),
            [
                asked("create-tests-chat", "Chat"),
                asked("create-tests-pages", "Page")
            ]
        );
        assert!(open(chain, asked("create-tests-chat", "Page")).is_none());
        assert!(open(chain, asked("create-tests-files", "File")).is_none());
        assert!(open("create-elsewhere-net", asked("create-tests-chat", "Chat")).is_none());
        assert!(open(chain, asked("create-tests-chat", "Chat")).is_some());
        seen(chain, "create-tests-pages", Vec::new());
        assert_eq!(listed(), [asked("create-tests-chat", "Chat")]);
    }

    #[test]
    fn each_network_lists_what_its_own_views_make() {
        let (here, there) = ("create-here-net", "create-there-net");
        railed(here, &["create-tests-both"]);
        railed(there, &["create-tests-both"]);
        seen(here, "create-tests-both", vec!["Chat".into()]);
        seen(there, "create-tests-both", Vec::new());
        let listed = |chain: &str| {
            slot::watch(&mut creates().creatables, chain)
                .borrow()
                .rows
                .clone()
        };
        assert_eq!(listed(here), [asked("create-tests-both", "Chat")]);
        assert!(listed(there).is_empty());
        assert!(open(there, asked("create-tests-both", "Chat")).is_none());
        assert!(open(here, asked("create-tests-both", "Chat")).is_some());
    }

    #[test]
    fn an_ask_handed_before_its_pane_hears_reaches_it_and_is_answered_once() {
        let chain = "create-answer-net";
        seen(chain, "create-tests-answer", vec!["Chat".into()]);
        railed(chain, &["create-tests-answer"]);
        let mut asking = open(chain, asked("create-tests-answer", "Chat")).unwrap();
        let ask = asking.ask;
        hand(chain, ask, 7);
        let pane = (chain.to_owned(), 7);
        let (_heard, mut asks) = hear(pane.clone());
        let handed = methods::CreateAsk {
            ask,
            label: "Chat".into(),
        };
        assert_eq!(asks.try_recv().ok(), Some(handed));
        settle(&(chain.to_owned(), 8), answer(ask, Some("other")));
        assert!(pending(&mut asking), "another pane answers nothing");
        settle(&pane, answer(ask, Some("general")));
        settle(&pane, answer(ask, Some("again")));
        assert_eq!(
            asking.answered.try_recv().ok(),
            Some(methods::Created::Made("general".into()))
        );
        assert!(!creates().handed.contains_key(&pane));
    }

    #[test]
    fn a_pane_that_goes_or_a_view_that_stops_hearing_cancels_what_it_was_handed() {
        let chain = "create-gone-net";
        seen(chain, "create-tests-gone", vec!["Page".into()]);
        railed(chain, &["create-tests-gone"]);
        let mut closed = open(chain, asked("create-tests-gone", "Page")).unwrap();
        hand(chain, closed.ask, 11);
        gone(chain, 11);
        assert_eq!(
            closed.answered.try_recv().ok(),
            Some(methods::Created::Cancelled)
        );
        let mut left = open(chain, asked("create-tests-gone", "Page")).unwrap();
        hand(chain, left.ask, 12);
        let (heard, _asks) = hear((chain.to_owned(), 12));
        let (again, _again) = hear((chain.to_owned(), 12));
        drop(heard);
        assert!(pending(&mut left), "a hearer taken over ends nothing");
        drop(again);
        assert_eq!(
            left.answered.try_recv().ok(),
            Some(methods::Created::Cancelled)
        );
        let mut let_go = open(chain, asked("create-tests-gone", "Page")).unwrap();
        hand(chain, let_go.ask, 13);
        settle(&(chain.to_owned(), 13), answer(let_go.ask, None));
        assert_eq!(
            let_go.answered.try_recv().ok(),
            Some(methods::Created::Cancelled)
        );
    }

    #[test]
    fn an_ask_its_asker_let_go_of_is_never_handed() {
        let chain = "create-dropped-net";
        seen(chain, "create-tests-dropped", vec!["Chat".into()]);
        railed(chain, &["create-tests-dropped"]);
        let asking = open(chain, asked("create-tests-dropped", "Chat")).unwrap();
        let ask = asking.ask;
        drop(asking);
        hand(chain, ask, 21);
        let (_heard, mut asks) = hear((chain.to_owned(), 21));
        assert!(asks.try_recv().is_err());
        assert!(!creates().handed.contains_key(&(chain.to_owned(), 21)));
    }
}
