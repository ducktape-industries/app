//! `slot.actables`, `slot.act`, `host.act_asks` and `host.acted`: the sidebar asks the view of a
//! program to act on one of its items by an action its manifest names, the shell opens the item's
//! link and hands that pane's view the ask, and the view answers once, or its pane or view going ends it.
use super::handed::{self, Handed, Pane};
use super::*;
use std::collections::BTreeMap;

type Watch<T> = tokio::sync::watch::Sender<T>;
type Taken = (String, String);

#[derive(Clone)]
struct Act {
    item: String,
    action: String,
}

struct Acts {
    actions: BTreeMap<Taken, Vec<String>>,
    actables: HashMap<String, Watch<methods::Actables>>,
    asks: Handed<Act, methods::ActAsk, methods::Acted>,
}

impl Default for Acts {
    fn default() -> Self {
        Self {
            actions: BTreeMap::new(),
            actables: HashMap::new(),
            asks: Handed::new(
                |ask, act: &Act| methods::ActAsk {
                    ask,
                    item: act.item.clone(),
                    action: act.action.clone(),
                },
                || methods::Acted::Cancelled,
            ),
        }
    }
}

fn acts() -> std::sync::MutexGuard<'static, Acts> {
    static ACTS: OnceLock<Mutex<Acts>> = OnceLock::new();
    ACTS.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const UNHEARD: &str = "no view on this network's rail takes that action";

pub fn seen(chain: &str, program: &str, actions: Vec<String>) {
    {
        let mut acts = acts();
        let taken = (chain.to_owned(), program.to_owned());
        match actions.is_empty() {
            true => acts.actions.remove(&taken),
            false => acts.actions.insert(taken, actions),
        };
    }
    republish(chain);
}

pub fn republish(chain: &str) {
    let rail = slot::rail(chain);
    let mut acts = acts();
    let rows = actable(&acts.actions, chain, &rail);
    slot::watch(&mut acts.actables, chain).send_if_modified(|now| {
        let moved = now.rows != rows;
        now.rows = rows;
        moved
    });
}

fn actable(
    actions: &BTreeMap<Taken, Vec<String>>,
    chain: &str,
    rail: &methods::SlotRail,
) -> Vec<methods::Actable> {
    (rail.rows.iter())
        .filter_map(|row| {
            let taken = (chain.to_owned(), row.program.clone());
            Some((row, actions.get(&taken)?))
        })
        .flat_map(|(row, named)| {
            named.iter().map(|action| methods::Actable {
                program: row.program.clone(),
                action: action.clone(),
            })
        })
        .collect()
}

struct Asking {
    ask: u64,
    answered: tokio::sync::oneshot::Receiver<methods::Acted>,
}

impl Drop for Asking {
    fn drop(&mut self) {
        let _ = acts().asks.let_go(self.ask);
    }
}

fn open(chain: &str, asked: &methods::ActOn) -> Option<Asking> {
    let rail = slot::rail(chain);
    let mut acts = acts();
    let row = methods::Actable {
        program: asked.program.clone(),
        action: asked.action.clone(),
    };
    let taken_here = actable(&acts.actions, chain, &rail).contains(&row);
    if !taken_here {
        return None;
    }
    let ask = handed::next();
    let act = Act {
        item: asked.item.clone(),
        action: asked.action.clone(),
    };
    let answered = acts.asks.owe(ask, chain, act);
    Some(Asking { ask, answered })
}

pub fn hand(chain: &str, ask: u64, instance: u64) {
    acts().asks.hand(chain, ask, instance);
}

pub fn end(ask: u64) {
    acts().asks.end(ask);
}

pub fn gone(chain: &str, instance: u64) {
    acts().asks.gone(&(chain.to_owned(), instance));
}

fn settle(pane: &Pane, answer: methods::ActAnswer) {
    acts().asks.settle(pane, answer.ask, answer.outcome);
}

struct Heard {
    pane: Pane,
    token: u64,
}

impl Drop for Heard {
    fn drop(&mut self) {
        acts().asks.unheard(&self.pane, self.token);
    }
}

fn hear(pane: Pane) -> (Heard, tokio::sync::mpsc::UnboundedReceiver<methods::ActAsk>) {
    let token = handed::next();
    let asked = acts().asks.hear(pane.clone(), token);
    (Heard { pane, token }, asked)
}

pub(super) fn follow_actables(view: &mut View, id: u64) {
    republish(&view.connection.chain);
    let mut actables = slot::watch(&mut acts().actables, &view.connection.chain).subscribe();
    spawn_host_subscription(view, id, move |mut items| async move {
        loop {
            let now = actables.borrow_and_update().clone();
            if !items.send(Ok(methods::encode(&now))).await {
                return;
            }
            if actables.changed().await.is_err() {
                return;
            }
        }
    });
}

pub(super) fn act(view: &mut View, id: u64, payload: &[u8]) {
    let asked = match methods::SlotAct::decode_request(payload) {
        Ok(asked) => asked,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(mut asking) = open(&view.connection.chain, &asked) else {
        return view.refuse(id, refusal::UNHEARD, UNHEARD);
    };
    let intent = Intent::Act(asking.ask, asked.program, asked.item, asked.link);
    view.intents.push(intent);
    spawn_reply(view, id, async move {
        let acted = (&mut asking.answered)
            .await
            .unwrap_or(methods::Acted::Cancelled);
        Ok(methods::SlotAct::encode_reply(&acted))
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
                .send(Ok(methods::WatchActAsks::encode_reply(&ask)))
                .await
            {
                return;
            }
        }
    });
}

pub(super) fn answered(view: &mut View, id: u64, payload: &[u8]) {
    match methods::AnswerActed::decode_request(payload) {
        Ok(answer) => {
            settle(&(view.connection.chain.clone(), view.instance), answer);
            view.reply(id, Ok(methods::AnswerActed::encode_reply(&())));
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

    fn row(program: &str, action: &str) -> methods::Actable {
        methods::Actable {
            program: program.into(),
            action: action.into(),
        }
    }

    fn on(program: &str, item: &str, action: &str) -> methods::ActOn {
        methods::ActOn {
            program: program.into(),
            item: item.into(),
            link: format!("duck://net/{program}/{item}"),
            action: action.into(),
        }
    }

    fn pending(asking: &mut Asking) -> bool {
        matches!(
            asking.answered.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        )
    }

    #[test]
    fn what_the_rail_lists_and_a_manifest_names_is_actable_and_nothing_else_is() {
        let chain = "act-listed-net";
        seen(
            chain,
            "act-tests-chat",
            vec!["rename".into(), "delete".into()],
        );
        seen(chain, "act-tests-task", vec!["rename".into()]);
        railed(chain, &["act-tests-chat"]);
        let listed = || {
            slot::watch(&mut acts().actables, chain)
                .borrow()
                .rows
                .clone()
        };
        assert_eq!(
            listed(),
            [
                row("act-tests-chat", "rename"),
                row("act-tests-chat", "delete")
            ]
        );
        assert!(open(chain, &on("act-tests-task", "7", "rename")).is_none());
        assert!(open(chain, &on("act-tests-chat", "general", "archive")).is_none());
        assert!(
            open(
                "act-elsewhere-net",
                &on("act-tests-chat", "general", "rename")
            )
            .is_none()
        );
        assert!(open(chain, &on("act-tests-chat", "general", "rename")).is_some());
        railed(chain, &["act-tests-chat", "act-tests-task"]);
        assert!(listed().contains(&row("act-tests-task", "rename")));
        seen(chain, "act-tests-chat", Vec::new());
        assert_eq!(listed(), [row("act-tests-task", "rename")]);
    }

    #[test]
    fn the_pane_the_item_opened_in_hears_the_ask_and_answers_it_once() {
        let chain = "act-answer-net";
        seen(chain, "act-tests-answer", vec!["delete".into()]);
        railed(chain, &["act-tests-answer"]);
        let mut asking = open(chain, &on("act-tests-answer", "general", "delete")).unwrap();
        let ask = asking.ask;
        hand(chain, ask, 7);
        let pane = (chain.to_owned(), 7);
        let (_heard, mut asks) = hear(pane.clone());
        let handed = methods::ActAsk {
            ask,
            item: "general".into(),
            action: "delete".into(),
        };
        assert_eq!(asks.try_recv().ok(), Some(handed));
        let refused = methods::Acted::Refused("only its owner".into());
        let other = methods::ActAnswer {
            ask,
            outcome: methods::Acted::Done,
        };
        settle(&(chain.to_owned(), 8), other);
        assert!(pending(&mut asking), "another pane answers nothing");
        let first = methods::ActAnswer {
            ask,
            outcome: refused.clone(),
        };
        settle(&pane, first);
        let again = methods::ActAnswer {
            ask,
            outcome: methods::Acted::Done,
        };
        settle(&pane, again);
        assert_eq!(asking.answered.try_recv().ok(), Some(refused));
        assert!(!acts().asks.holds(&pane));
    }

    #[test]
    fn a_pane_that_goes_or_an_asker_that_lets_go_ends_the_ask() {
        let chain = "act-gone-net";
        seen(chain, "act-tests-gone", vec!["rename".into()]);
        railed(chain, &["act-tests-gone"]);
        let mut closed = open(chain, &on("act-tests-gone", "a", "rename")).unwrap();
        hand(chain, closed.ask, 11);
        gone(chain, 11);
        assert_eq!(
            closed.answered.try_recv().ok(),
            Some(methods::Acted::Cancelled)
        );
        let mut unopened = open(chain, &on("act-tests-gone", "b", "rename")).unwrap();
        end(unopened.ask);
        assert_eq!(
            unopened.answered.try_recv().ok(),
            Some(methods::Acted::Cancelled)
        );
        let asking = open(chain, &on("act-tests-gone", "c", "rename")).unwrap();
        let ask = asking.ask;
        drop(asking);
        hand(chain, ask, 21);
        let (_heard, mut asks) = hear((chain.to_owned(), 21));
        assert!(asks.try_recv().is_err());
        assert!(!acts().asks.holds(&(chain.to_owned(), 21)));
    }
}
