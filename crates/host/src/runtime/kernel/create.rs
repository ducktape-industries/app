//! `slot.creatables`, `slot.create`, `host.create_asks` and `host.created`: the sidebar asks a program's view to make
//! one thing of a label its manifest names (its own label, whatever language it is read in), the shell opens that
//! program's pane and hands it the ask, and the view answers once, or its pane or view going ends it.
use super::handed::{self, Handed, Pane};
use super::*;
use ducktape_locale::Phrase;
use std::collections::BTreeMap;

type Watch<T> = tokio::sync::watch::Sender<T>;
type Made = (String, String);

struct Creates {
    labels: BTreeMap<Made, Vec<Phrase>>,
    creatables: HashMap<String, Watch<methods::Creatables>>,
    asks: Handed<String, methods::CreateAsk, methods::Created>,
}

impl Default for Creates {
    fn default() -> Self {
        Self {
            labels: BTreeMap::new(),
            creatables: HashMap::new(),
            asks: Handed::new(
                |ask, label: &String| methods::CreateAsk {
                    ask,
                    label: label.clone(),
                },
                || methods::Created::Cancelled,
            ),
        }
    }
}

fn creates() -> std::sync::MutexGuard<'static, Creates> {
    static CREATES: OnceLock<Mutex<Creates>> = OnceLock::new();
    CREATES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const UNHEARD: &str = "no view on this network's rail makes that";

pub fn seen(chain: &str, program: &str, labels: Vec<Phrase>) {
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
    let (rail, reader) = (slot::rail(chain), slot::reader(chain));
    let mut creates = creates();
    let rows = makeable(&creates.labels, chain, &rail, reader);
    slot::watch(&mut creates.creatables, chain).send_if_modified(|now| {
        let moved = now.rows != rows;
        now.rows = rows;
        moved
    });
}

fn makeable(
    labels: &BTreeMap<Made, Vec<Phrase>>,
    chain: &str,
    rail: &methods::SlotRail,
    reader: Tongue,
) -> Vec<methods::Creatable> {
    (rail.rows.iter())
        .filter_map(|row| {
            let made = (chain.to_owned(), row.program.clone());
            Some((row, labels.get(&made)?))
        })
        .flat_map(|(row, named)| {
            named.iter().map(|label| methods::Creatable {
                program: row.program.clone(),
                label: label.english().to_string(),
                said: label.translated(reader).map(String::from),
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
        let _ = creates().asks.let_go(self.ask);
    }
}

fn open(chain: &str, asked: methods::Creatable) -> Option<Asking> {
    let rail = slot::rail(chain);
    let mut creates = creates();
    let listed = makeable(&creates.labels, chain, &rail, Tongue::ENGLISH);
    let made_here = |made: &methods::Creatable| {
        (made.program.as_str(), made.label.as_str())
            == (asked.program.as_str(), asked.label.as_str())
    };
    if !listed.iter().any(made_here) {
        return None;
    }
    let ask = handed::next();
    let answered = creates.asks.owe(ask, chain, asked.label);
    Some(Asking { ask, answered })
}

pub fn hand(chain: &str, ask: u64, instance: u64) {
    creates().asks.hand(chain, ask, instance);
}

pub fn end(ask: u64) {
    creates().asks.end(ask);
}

pub fn gone(chain: &str, instance: u64) {
    creates().asks.gone(&(chain.to_owned(), instance));
}

fn settle(pane: &Pane, answer: methods::CreateAnswer) {
    let created = match answer.item {
        Some(item) => methods::Created::Made(item),
        None => methods::Created::Cancelled,
    };
    creates().asks.settle(pane, answer.ask, created);
}

struct Heard {
    pane: Pane,
    token: u64,
}

impl Drop for Heard {
    fn drop(&mut self) {
        creates().asks.unheard(&self.pane, self.token);
    }
}

fn hear(
    pane: Pane,
) -> (
    Heard,
    tokio::sync::mpsc::UnboundedReceiver<methods::CreateAsk>,
) {
    let token = handed::next();
    let asked = creates().asks.hear(pane.clone(), token);
    (Heard { pane, token }, asked)
}

pub(super) fn follow_creatables(view: &mut View, id: u64) {
    republish(&view.connection.chain);
    let mut creatables = slot::watch(&mut creates().creatables, &view.connection.chain).subscribe();
    spawn_host_subscription(view, id, move |mut items| async move {
        loop {
            let now = creatables.borrow_and_update().clone();
            if !items.send(Ok(wire::encode(&now))).await {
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
    if wire::decode_asked::<()>(payload).is_err() {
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
        slot::publish_rail(chain, methods::SlotRail { rows }, slot::reader(chain));
    }

    fn makes(chain: &str, program: &str, label: &'static str) {
        seen(chain, program, vec![Phrase::as_is(label)]);
    }

    fn asked(program: &str, label: &str) -> methods::Creatable {
        methods::Creatable {
            program: program.into(),
            label: label.into(),
            said: None,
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
        makes(chain, "create-tests-chat", "Chat");
        makes(chain, "create-tests-pages", "Page");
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
    fn a_label_is_told_in_the_readers_language_and_made_by_the_one_its_manifest_names() {
        let (chain, program) = ("create-said-net", "create-tests-said");
        let rail = || methods::SlotRail {
            rows: vec![methods::SlotRow {
                program: program.to_owned(),
                ..Default::default()
            }],
        };
        let labels = vec![
            crate::runtime::shown_for_test("Chat", "채팅"),
            Phrase::as_is("Forge"),
        ];
        seen(chain, program, labels);
        let listed = || {
            slot::watch(&mut creates().creatables, chain)
                .borrow()
                .rows
                .clone()
        };
        slot::publish_rail(chain, rail(), Tongue::brought("ko"));
        let in_korean = methods::Creatable {
            said: Some("채팅".into()),
            ..asked(program, "Chat")
        };
        assert_eq!(listed(), [in_korean.clone(), asked(program, "Forge")]);
        let asking = open(chain, in_korean).expect("the label its manifest names");
        hand(chain, asking.ask, 31);
        let (_heard, mut asks) = hear((chain.to_owned(), 31));
        let label = asks.try_recv().ok().map(|ask| ask.label);
        assert_eq!(label.as_deref(), Some("Chat"));
        assert!(open(chain, asked(program, "채팅")).is_none());
        slot::publish_rail(chain, rail(), Tongue::ENGLISH);
        assert_eq!(listed(), [asked(program, "Chat"), asked(program, "Forge")]);
    }

    #[test]
    fn each_network_lists_what_its_own_views_make() {
        let (here, there) = ("create-here-net", "create-there-net");
        railed(here, &["create-tests-both"]);
        railed(there, &["create-tests-both"]);
        makes(here, "create-tests-both", "Chat");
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
        makes(chain, "create-tests-answer", "Chat");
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
        assert!(!creates().asks.holds(&pane));
    }

    #[test]
    fn a_pane_that_goes_or_a_view_that_stops_hearing_cancels_what_it_was_handed() {
        let chain = "create-gone-net";
        makes(chain, "create-tests-gone", "Page");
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
        makes(chain, "create-tests-dropped", "Chat");
        railed(chain, &["create-tests-dropped"]);
        let asking = open(chain, asked("create-tests-dropped", "Chat")).unwrap();
        let ask = asking.ask;
        drop(asking);
        hand(chain, ask, 21);
        let (_heard, mut asks) = hear((chain.to_owned(), 21));
        assert!(asks.try_recv().is_err());
        assert!(!creates().asks.holds(&(chain.to_owned(), 21)));
    }
}
