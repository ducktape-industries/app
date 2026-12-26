//! `host.acts`, `host.act_runs` and `host.act_ran`: what the view of each pane offers to run on its
//! screen now, kept under that pane until the view goes or its connection moves; each run is owed
//! through `Handed` to the subscription the pane holds when it is asked, never handed again.
use super::handed::{self, Handed, Pane};
use super::*;
use ducktape_locale::{Both, Phrase, phrase};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offered {
    pub chain: String,
    pub instance: u64,
    pub program: &'static str,
    pub offer: methods::ActOffer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ran {
    Done(String),
    Refused(Phrase),
    Cancelled,
    Unconfirmed,
}

impl From<methods::ActOutcome> for Ran {
    fn from(outcome: methods::ActOutcome) -> Self {
        match outcome {
            methods::ActOutcome::Done(said) => Self::Done(said),
            methods::ActOutcome::Refused(reason) => Self::Refused(Phrase::as_is(reason)),
            methods::ActOutcome::Cancelled => Self::Cancelled,
        }
    }
}

struct Offers {
    rev: u64,
    program: &'static str,
    rows: Vec<methods::ActOffer>,
}

struct Run {
    key: u64,
    values: Vec<String>,
}

fn asked(run: u64, body: &Run) -> methods::ActRun {
    methods::ActRun {
        run,
        key: body.key,
        values: body.values.clone(),
    }
}

fn unconfirmed() -> Ran {
    Ran::Unconfirmed
}

struct Acts {
    offers: BTreeMap<Pane, Offers>,
    runs: Handed<Run, methods::ActRun, Ran>,
}

fn acts() -> std::sync::MutexGuard<'static, Acts> {
    static ACTS: OnceLock<Mutex<Acts>> = OnceLock::new();
    let made = || {
        Mutex::new(Acts {
            offers: BTreeMap::new(),
            runs: Handed::new(asked, unconfirmed),
        })
    };
    ACTS.get_or_init(made)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const NOT_OFFERED: Both<&str> = Both::new(
    "this act is no longer offered",
    "더는 할 수 없는 동작입니다",
);
const NOT_TAKING: Both<&str> = Both::new(
    "the screen that offered this act is not taking runs now",
    "이 동작을 내놓은 화면이 지금은 요청을 받지 않습니다",
);
const NO_PANE: &str = "only the view of a pane on a screen offers and runs acts";

fn pane(chain: &str, instance: u64) -> Option<Pane> {
    let notifier = instance == crate::runtime::notifier::INSTANCE;
    (!notifier).then(|| (chain.to_owned(), instance))
}

fn offer_of<'a>(acts: &'a Acts, pane: &Pane, key: u64) -> Option<&'a methods::ActOffer> {
    let offers = acts.offers.get(pane)?;
    offers.rows.iter().find(|offer| offer.key == key)
}

pub(crate) fn offered(chain: &str) -> Vec<Offered> {
    let acts = acts();
    let here = (chain.to_owned(), 0)..=(chain.to_owned(), u64::MAX);
    (acts.offers.range(here))
        .flat_map(|((chain, instance), offers)| {
            offers.rows.iter().map(move |offer| Offered {
                chain: chain.clone(),
                instance: *instance,
                program: offers.program,
                offer: offer.clone(),
            })
        })
        .collect()
}

pub fn boot() -> u64 {
    static BOOT: OnceLock<u64> = OnceLock::new();
    *BOOT.get_or_init(|| {
        use std::hash::BuildHasher;
        std::collections::hash_map::RandomState::new().hash_one(rt::process::id())
    })
}

pub fn inputs(chain: &str, instance: u64, key: u64) -> Option<Vec<methods::ActInput>> {
    let acts = acts();
    let offer = offer_of(&acts, &(chain.to_owned(), instance), key)?;
    Some(offer.inputs.clone())
}

pub fn run(
    chain: &str,
    instance: u64,
    key: u64,
    values: Vec<String>,
) -> Result<tokio::sync::oneshot::Receiver<Ran>, Ran> {
    let pane = (chain.to_owned(), instance);
    let mut acts = acts();
    let Some(offer) = offer_of(&acts, &pane, key) else {
        return Err(Ran::Refused(NOT_OFFERED.into()));
    };
    let wants = offer.inputs.len();
    if values.len() != wants {
        return Err(Ran::Refused(phrase(
            format!("this act takes {wants} values, in order"),
            format!("값 {wants}개를 순서대로 받는 동작입니다"),
        )));
    }
    if !acts.runs.hears(&pane) {
        return Err(Ran::Refused(NOT_TAKING.into()));
    }
    let run = handed::next();
    let answered = acts.runs.owe(run, chain, Run { key, values });
    acts.runs.hand(chain, run, instance);
    Ok(answered)
}

pub fn gone(chain: &str, instance: u64) {
    let pane = (chain.to_owned(), instance);
    let withdrawn = {
        let mut acts = acts();
        acts.runs.gone(&pane);
        acts.offers.remove(&pane)
    };
    if withdrawn.is_some() {
        slot::offers_moved(chain);
    }
}

pub(in crate::runtime) fn reconnected(chain: &str, instance: u64) {
    let pane = (chain.to_owned(), instance);
    let withdrawn = {
        let mut acts = acts();
        acts.runs.cancel_handed(&pane);
        acts.offers.remove(&pane)
    };
    if withdrawn.is_some() {
        slot::offers_moved(chain);
    }
}

struct Offerer {
    pane: Pane,
    rev: u64,
    program: &'static str,
}

fn offer(from: Offerer, offered: methods::ActsOffered) {
    let chain = from.pane.0.clone();
    let moved = put(&mut acts().offers, from, offered);
    if moved {
        slot::offers_moved(&chain);
    }
}

/// Whether what the pane offers is another thing now.
fn put(offers: &mut BTreeMap<Pane, Offers>, from: Offerer, offered: methods::ActsOffered) -> bool {
    if offered.whole {
        let whole = Offers {
            rev: from.rev,
            program: from.program,
            rows: offered.put,
        };
        let now = whole.rows.clone();
        let was = offers.insert(from.pane, whole).map(|was| was.rows);
        return was.unwrap_or_default() != now;
    }
    let current = (offers.get_mut(&from.pane)).filter(|offers| offers.rev == from.rev);
    let Some(offers) = current else {
        return false;
    };
    let was = offers.rows.clone();
    offers
        .rows
        .retain(|offer| !offered.gone.contains(&offer.key));
    for offer in offered.put {
        match offers.rows.iter_mut().find(|kept| kept.key == offer.key) {
            Some(kept) => *kept = offer,
            None => offers.rows.push(offer),
        }
    }
    was != offers.rows
}

/// A pane's view offers these acts, and none beside them.
#[cfg(any(test, feature = "test-support"))]
pub fn offer_for_test(
    chain: &str,
    instance: u64,
    program: &'static str,
    put: Vec<methods::ActOffer>,
) {
    let from = Offerer {
        pane: (chain.to_owned(), instance),
        rev: 0,
        program,
    };
    let whole = methods::ActsOffered {
        whole: true,
        put,
        gone: Vec::new(),
    };
    offer(from, whole);
}

fn settle(pane: &Pane, ran: methods::ActRan) {
    acts().runs.settle(pane, ran.run, ran.outcome.into());
}

struct Heard {
    pane: Pane,
    token: u64,
}

impl Drop for Heard {
    fn drop(&mut self) {
        acts().runs.unheard(&self.pane, self.token);
    }
}

fn hear(pane: Pane) -> (Heard, tokio::sync::mpsc::UnboundedReceiver<methods::ActRun>) {
    let token = handed::next();
    let mut acts = acts();
    acts.runs.cancel_handed(&pane);
    let runs = acts.runs.hear(pane.clone(), token);
    (Heard { pane, token }, runs)
}

pub(super) fn offer_acts(view: &mut View, id: u64, payload: &[u8]) {
    let Some(pane) = pane(&view.connection.chain, view.instance) else {
        return view.refuse(id, refusal::UNKNOWN_REQUEST, NO_PANE);
    };
    match methods::OfferActs::decode_request(payload) {
        Ok(offered) => {
            let from = Offerer {
                pane,
                rev: view.connection.rev,
                program: view.program,
            };
            offer(from, offered);
            view.reply(id, Ok(methods::OfferActs::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

pub(super) fn follow_runs(view: &mut View, id: u64, payload: &[u8]) {
    let Some(pane) = pane(&view.connection.chain, view.instance) else {
        return view.refuse(id, refusal::UNKNOWN_REQUEST, NO_PANE);
    };
    if wire::decode_asked::<()>(payload).is_err() {
        return view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "a runs subscription takes no payload",
        );
    }
    let (heard, mut runs) = hear(pane);
    spawn_host_subscription(view, id, move |mut items| async move {
        let _heard = heard;
        while let Some(run) = runs.recv().await {
            if !items
                .send(Ok(methods::WatchActRuns::encode_reply(&run)))
                .await
            {
                return;
            }
        }
    });
}

pub(super) fn answered(view: &mut View, id: u64, payload: &[u8]) {
    let Some(pane) = pane(&view.connection.chain, view.instance) else {
        return view.refuse(id, refusal::UNKNOWN_REQUEST, NO_PANE);
    };
    match methods::AnswerActRun::decode_request(payload) {
        Ok(ran) => {
            settle(&pane, ran);
            view.reply(id, Ok(methods::AnswerActRun::encode_reply(&())));
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(key: u64, name: &str, inputs: usize) -> methods::ActOffer {
        methods::ActOffer {
            key,
            target: "QA".into(),
            name: name.into(),
            place: "Desk".into(),
            inputs: (0..inputs)
                .map(|at| methods::ActInput {
                    name: format!("input {at}"),
                    about: String::new(),
                })
                .collect(),
        }
    }

    fn at(chain: &str, instance: u64) -> Pane {
        (chain.to_owned(), instance)
    }

    fn from(instance: u64, chain: &str, rev: u64) -> Offerer {
        Offerer {
            pane: at(chain, instance),
            rev,
            program: "acts-tests-sidebar",
        }
    }

    fn whole(put: Vec<methods::ActOffer>) -> methods::ActsOffered {
        methods::ActsOffered {
            whole: true,
            put,
            gone: Vec::new(),
        }
    }

    fn names(chain: &str) -> Vec<(u64, String)> {
        (offered(chain).into_iter())
            .map(|offered| (offered.instance, offered.offer.name))
            .collect()
    }

    fn pending(answered: &mut tokio::sync::oneshot::Receiver<Ran>) -> bool {
        matches!(
            answered.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        )
    }

    #[test]
    fn a_whole_list_then_its_changes_are_offered_under_the_views_pane_until_it_moves() {
        let chain = "acts-offered-net";
        offer(
            from(101, chain, 1),
            whole(vec![act(1, "Star", 0), act(2, "Remove", 0)]),
        );
        offer(
            from(101, "acts-elsewhere-net", 1),
            whole(vec![act(1, "Star", 0)]),
        );
        assert_eq!(names(chain), [(101, "Star".into()), (101, "Remove".into())]);
        let changed = methods::ActsOffered {
            whole: false,
            put: vec![act(3, "Unstar", 0)],
            gone: vec![1],
        };
        offer(from(101, chain, 1), changed);
        assert_eq!(
            names(chain),
            [(101, "Remove".into()), (101, "Unstar".into())]
        );
        let stale = methods::ActsOffered {
            whole: false,
            put: vec![act(4, "Star", 0)],
            gone: Vec::new(),
        };
        offer(from(101, chain, 2), stale);
        assert_eq!(
            names(chain),
            [(101, "Remove".into()), (101, "Unstar".into())],
            "a change from a connection the list was not offered on is dropped"
        );
        reconnected(chain, 101);
        assert!(names(chain).is_empty(), "a moved connection drops the list");
        assert_eq!(
            names("acts-elsewhere-net"),
            [(101, "Star".into())],
            "the same instance number on another network is another pane"
        );
        offer(from(101, chain, 2), whole(vec![act(5, "Star", 0)]));
        assert_eq!(names(chain), [(101, "Star".into())]);
        gone(chain, 101);
        assert!(names(chain).is_empty());
    }

    #[test]
    fn a_notifier_holds_no_pane_so_it_offers_and_runs_nothing() {
        assert_eq!(pane("acts-pane-net", 7), Some(at("acts-pane-net", 7)));
        let notifier = crate::runtime::notifier::INSTANCE;
        assert_eq!(pane("acts-pane-net", notifier), None);
    }

    #[test]
    fn a_run_reaches_the_offering_panes_subscription_once_and_is_answered_once() {
        let chain = "acts-run-net";
        offer(from(201, chain, 1), whole(vec![act(1, "Note", 1)]));
        let (_heard, mut runs) = hear(at(chain, 201));
        let mut answered = run(chain, 201, 1, vec!["ship it".into()]).unwrap();
        let handed = runs.try_recv().unwrap();
        assert_eq!((handed.key, handed.values), (1, vec!["ship it".to_owned()]));
        let done = |run| methods::ActRan {
            run,
            outcome: methods::ActOutcome::Done("noted".into()),
        };
        settle(&at(chain, 202), done(handed.run));
        settle(&at("acts-other-net", 201), done(handed.run));
        assert!(pending(&mut answered), "another pane answers nothing");
        settle(&at(chain, 201), done(handed.run));
        settle(
            &at(chain, 201),
            methods::ActRan {
                run: handed.run,
                outcome: methods::ActOutcome::Refused("late".into()),
            },
        );
        assert_eq!(answered.try_recv().ok(), Some(Ran::Done("noted".into())));
        assert!(runs.try_recv().is_err(), "handed once");
    }

    #[test]
    fn a_run_that_cannot_be_handed_or_names_no_offered_act_is_refused_at_once() {
        let chain = "acts-refused-net";
        offer(from(301, chain, 1), whole(vec![act(1, "Star", 0)]));
        let korean = |why: &Phrase| why.of(ducktape_locale::Tongue::Korean).contains("니다");
        let refused =
            |answer: Result<_, Ran>| matches!(answer, Err(Ran::Refused(why)) if korean(&why));
        assert!(
            refused(run(chain, 301, 1, Vec::new())),
            "no subscription takes it"
        );
        let (_heard, _runs) = hear(at(chain, 301));
        assert!(refused(run(chain, 301, 9, Vec::new())), "no such key");
        assert!(
            refused(run(chain, 301, 1, vec!["x".into()])),
            "a value it does not ask for"
        );
        assert!(refused(run(chain, 302, 1, Vec::new())), "another view");
        assert!(
            refused(run("acts-other-net", 301, 1, Vec::new())),
            "another network"
        );
        assert_eq!(inputs(chain, 301, 1), Some(Vec::new()));
        assert_eq!(inputs(chain, 301, 9), None);
    }

    #[test]
    fn a_run_whose_subscription_view_or_connection_ends_first_is_unconfirmed_and_never_handed_again()
     {
        let chain = "acts-ended-net";
        offer(from(401, chain, 1), whole(vec![act(1, "Star", 0)]));
        let (heard, _runs) = hear(at(chain, 401));
        let mut dropped = run(chain, 401, 1, Vec::new()).unwrap();
        drop(heard);
        assert_eq!(dropped.try_recv().ok(), Some(Ran::Unconfirmed));
        let (_first, _) = hear(at(chain, 401));
        let mut replaced = run(chain, 401, 1, Vec::new()).unwrap();
        let (_heard, mut later) = hear(at(chain, 401));
        assert_eq!(replaced.try_recv().ok(), Some(Ran::Unconfirmed));
        assert!(
            later.try_recv().is_err(),
            "a later subscription is not handed it"
        );
        let mut moved = run(chain, 401, 1, Vec::new()).unwrap();
        reconnected(chain, 401);
        assert_eq!(moved.try_recv().ok(), Some(Ran::Unconfirmed));
        offer(from(401, chain, 2), whole(vec![act(2, "Unstar", 0)]));
        let mut ended = run(chain, 401, 2, Vec::new()).unwrap();
        gone(chain, 401);
        assert_eq!(ended.try_recv().ok(), Some(Ran::Unconfirmed));
        assert!(offered(chain).is_empty());
    }
}
