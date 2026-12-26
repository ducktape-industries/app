//! Ending a network here as one screen draws it: the plan read first, the person's confirm, then
//! whatever step `ducktape_teardown`'s walk answers, until it is over or a step is refused. The order
//! is the walk's alone; this entity only runs what it says and tells who opened it how it ended.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ducktape_locale::{Phrase, phrase};
use ducktape_teardown::{self as teardown, Ended, Ending, Next, OnChain, State, Step, Walk, Why};
use gpui_kit::{Context, Entity, EventEmitter, Subscription, Task};
use noded_client::Signer;

use super::{Account, Chain, Session, spawn_on_runtime};
use crate::backend::NetworkPlace;
use crate::backend::founding::held_founder_key;
use crate::backend::programs::Seat;

/// Where the walk stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Nothing is being ended.
    #[default]
    Closed,
    /// The plan is being read; nothing changes.
    Reading,
    /// The plan is shown and waits for the person's confirm.
    Confirming,
    /// A step the network answers runs; closing leaves it, and the plan is read anew after.
    Asking,
    /// A step on this computer runs to its end.
    Running,
    /// The links wait for their requests to land; the steps after them wait for the links.
    Waiting,
    /// The node left, and runs on until the epoch that counts on it closes.
    HandingOver,
    /// Every step ended, or one was refused and the rest did not run.
    Ended,
}

/// What ending the network in hand here does, as this computer told it before any plan; no
/// answer while it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Here {
    pub chain: teardown::Chain,
    pub answered: Option<Result<Ending, Phrase>>,
}

/// What the teardown screen draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TeardownState {
    /// The network being ended.
    pub ends: Option<teardown::Chain>,
    /// No answer while the plan is read.
    pub walk: Option<Result<Walk, Why>>,
    pub here: Option<Here>,
}

/// How a teardown that was opened came to its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeardownEvent {
    /// Every step ended.
    Over,
    /// The person closed it with steps left.
    Left,
}

impl TeardownState {
    pub fn walk(&self) -> Option<&Walk> {
        self.walk.as_ref()?.as_ref().ok()
    }

    pub fn phase(&self) -> Phase {
        let walk = match (&self.ends, &self.walk) {
            (None, _) => return Phase::Closed,
            (Some(_), None) => return Phase::Reading,
            (Some(_), Some(Err(_))) => return Phase::Confirming,
            (Some(_), Some(Ok(walk))) => walk,
        };
        let running = walk.rows.iter().find(|row| row.state == State::Running);
        match (walk.next(), running.map(|row| &row.step)) {
            (Next::Confirm, _) => Phase::Confirming,
            (Next::Wait, Some(Step::HandOver)) => Phase::HandingOver,
            (Next::Wait, Some(step)) if step.on_the_network() => Phase::Asking,
            (Next::Wait, None) => Phase::Waiting,
            (Next::Run(_) | Next::Wait, _) => Phase::Running,
            (Next::Refused | Next::Over, _) => Phase::Ended,
        }
    }

    pub fn all_gone(&self) -> bool {
        self.walk().is_some_and(|walk| walk.next() == Next::Over)
    }

    pub fn ending(&self) -> Ending {
        match self.walk() {
            Some(walk) => walk.plan.ending(),
            None => self.here.as_ref().map_or(Ending::Node, Here::ending),
        }
    }

    /// What ending `chain` here does. A node kept here for it is always offered, whether or not the
    /// app reaches the network.
    pub fn offered_for(&self, chain: &teardown::Chain, node_here: bool) -> Option<Ending> {
        let place = NetworkPlace::from(chain);
        let here = self.here.as_ref();
        let here = here.filter(|here| NetworkPlace::from(&here.chain).is(&place));
        let answered = here.filter(|here| here.answered.is_some());
        let told = answered.map(Here::ending);
        told.or(node_here.then_some(Ending::Node))
    }

    fn walked(&mut self, edit: impl FnOnce(&mut Walk)) {
        if let Some(Ok(walk)) = &mut self.walk {
            edit(walk);
        }
    }
}

impl Here {
    fn ending(&self) -> Ending {
        match &self.answered {
            Some(Ok(ending)) => *ending,
            Some(Err(_)) | None => Ending::Node,
        }
    }
}

impl From<&teardown::Chain> for NetworkPlace {
    fn from(chain: &teardown::Chain) -> Self {
        NetworkPlace {
            network: chain.name.clone(),
            founded: chain.founded,
            genesis: chain.genesis,
        }
    }
}

/// A founding given up, with what it keeps of its node and its founder's key.
#[derive(Clone)]
pub struct GivenUp {
    pub workspace: Option<PathBuf>,
    pub endpoint: String,
    pub keyring: Option<String>,
    pub signer: Option<Arc<dyn Signer>>,
}

/// Ending a network here: the plan, the confirm and each step, as [`TeardownState`] says.
pub struct Teardown {
    state: TeardownState,
    founding: Option<GivenUp>,
    seat: Result<Arc<Seat>, Phrase>,
    account: Entity<Account>,
    call: Option<Task<()>>,
    offering: Option<Task<()>>,
    _chain: Subscription,
    _session: Subscription,
}

impl EventEmitter<TeardownEvent> for Teardown {}

impl Teardown {
    pub fn new(
        chain: Entity<Chain>,
        account: Entity<Account>,
        session: &Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
        let heights = cx.observe(&chain, |this, _, cx| this.height_moved(cx));
        let in_hand = cx.observe(session, |this, session, cx| {
            this.in_hand_moved(&session, cx)
        });
        Self {
            state: TeardownState::default(),
            founding: None,
            seat: Err(Phrase::default()),
            account,
            call: None,
            offering: None,
            _chain: heights,
            _session: in_hand,
        }
    }

    pub fn get(&self) -> &TeardownState {
        &self.state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn seed(&mut self, ends: teardown::Chain, walk: Walk, cx: &mut Context<Self>) {
        self.edit(
            |state| {
                state.ends = Some(ends);
                state.walk = Some(Ok(walk));
            },
            cx,
        );
    }

    fn in_hand_moved(&mut self, session: &Entity<Session>, cx: &mut Context<Self>) {
        let Some(computer) = crate::contract::os().computer() else {
            return;
        };
        let state = session.read(cx).get();
        let in_hand = (!state.network.is_empty()).then(|| teardown::Chain {
            name: state.network.clone(),
            founded: state.founded,
            genesis: state.genesis,
        });
        let told_for = self.state.here.as_ref().map(|here| &here.chain);
        if told_for == in_hand.as_ref() {
            return;
        }
        self.offering = None;
        let Some(chain) = in_hand else {
            self.edit(|state| state.here = None, cx);
            return;
        };
        let asked = Here {
            chain: chain.clone(),
            answered: None,
        };
        self.edit(|state| state.here = Some(asked), cx);
        let job = async move { teardown::ending_as_this_computer_tells(computer, &chain).await };
        self.offering = Some(spawn_on_runtime(cx, job, |this, answered, cx| {
            this.offering = None;
            this.edit(
                |state| {
                    if let Some(here) = state.here.as_mut() {
                        here.answered = Some(answered);
                    }
                },
                cx,
            );
        }));
    }

    fn edit(&mut self, edit: impl FnOnce(&mut TeardownState), cx: &mut Context<Self>) -> bool {
        super::slice::edit_compared(&mut self.state, edit, cx)
    }

    pub fn open(&mut self, chain: teardown::Chain, cx: &mut Context<Self>) {
        self.founding = None;
        self.read(chain, cx);
    }

    pub fn give_up(&mut self, chain: teardown::Chain, founding: GivenUp, cx: &mut Context<Self>) {
        self.founding = Some(founding);
        self.read(chain, cx);
    }

    fn read(&mut self, chain: teardown::Chain, cx: &mut Context<Self>) {
        let Some(computer) = crate::contract::os().computer() else {
            return;
        };
        let ends = chain.clone();
        self.edit(
            |state| {
                state.ends = Some(ends);
                state.walk = None;
            },
            cx,
        );
        let founding = self.founding.clone();
        let kept = founding.as_ref().and_then(|kept| kept.workspace.clone());
        let account = self.account.read(cx);
        let (client, network) = (account.client(), account.seat().clone());
        let job = async move {
            let seat = match founding {
                Some(founding) => founder_seat(founding, &chain).await,
                None => Seat::new(client, &network),
            };
            let reach = seat.as_ref().map(|seat| (seat.reach(), seat.keys()));
            let asked = match &reach {
                Ok((reach, keys)) => Ok((reach, *keys)),
                Err(why) => Err((*why).clone()),
            };
            let plan = teardown::plan(computer, asked, &chain, kept).await;
            drop(reach);
            (seat.map(Arc::new), plan)
        };
        self.call = Some(spawn_on_runtime(cx, job, |this, (seat, plan), cx| {
            this.call = None;
            this.seat = seat;
            this.edit(|state| state.walk = Some(plan.map(Walk::new)), cx);
        }));
    }

    pub fn again(&mut self, cx: &mut Context<Self>) {
        let only_here = self.state.walk().is_some_and(Walk::only_here);
        match (only_here, self.state.ends.clone()) {
            (true, _) => {
                self.edit(|state| state.walked(Walk::retry), cx);
                self.advance(cx);
            }
            (false, Some(chain)) => self.read(chain, cx),
            (false, None) => {}
        }
    }

    pub fn confirm_undone(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        self.edit(
            |state| state.walked(|walk| walk.confirm_undone(confirmed)),
            cx,
        );
    }

    pub fn take(&mut self, workspace: &Path, taken: bool, cx: &mut Context<Self>) {
        self.edit(|state| state.walked(|walk| walk.take(workspace, taken)), cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.call = None;
        self.founding = None;
        self.seat = Err(Phrase::default());
        let left = self.state.ends.is_some() && !self.state.all_gone();
        self.edit(
            |state| {
                state.ends = None;
                state.walk = None;
            },
            cx,
        );
        if left {
            cx.emit(TeardownEvent::Left);
        }
    }

    pub fn end(&mut self, cx: &mut Context<Self>) {
        if self.state.phase() != Phase::Confirming {
            return;
        }
        self.edit(|state| state.walked(Walk::confirm), cx);
        self.advance(cx);
    }

    fn advance(&mut self, cx: &mut Context<Self>) {
        let Some(computer) = crate::contract::os().computer() else {
            return;
        };
        let mut started = None;
        self.edit(
            |state| {
                state.walked(|walk| {
                    let Next::Run(at) = walk.next() else {
                        return;
                    };
                    let step = walk.started(at);
                    started = step.map(|step| (at, step, walk.clone()));
                });
            },
            cx,
        );
        let Some((at, step, walk)) = started else {
            if self.state.all_gone() {
                cx.emit(TeardownEvent::Over);
            }
            return;
        };
        if matches!(step, Step::Place(_)) {
            self.let_go_of_the_key(cx);
        }
        let seat = self.seat.clone();
        let job = async move {
            let reach = seat.as_ref().map(|seat| seat.reach());
            let reach = reach.as_ref().map_err(|why| (*why).clone());
            teardown::run(&step, &walk, computer, reach).await
        };
        self.call = Some(spawn_on_runtime(cx, job, move |this, ended, cx| {
            this.call = None;
            this.edit(|state| state.walked(|walk| walk.took(at, ended)), cx);
            this.advance(cx);
        }));
    }

    fn let_go_of_the_key(&mut self, cx: &Context<Self>) {
        self.seat = Err(phrase("The key is being deleted.", "키를 지우는 중입니다."));
        let in_hand = self.state.here.as_ref().map(|here| &here.chain);
        let in_hand = in_hand.map(NetworkPlace::from);
        let ends = self.state.ends.as_ref().map(NetworkPlace::from);
        let ends_it = in_hand.is_some_and(|here| ends.is_some_and(|ends| ends.is(&here)));
        if ends_it {
            self.account.read(cx).seat().drop_key();
        }
    }

    pub fn close_without_knowing(&mut self, link: u64, cx: &mut Context<Self>) {
        if self.state.phase() != Phase::Waiting {
            return;
        }
        let (Some(reached), Ok(seat)) = (self.reached(), self.seat.clone()) else {
            return;
        };
        let job = async move { teardown::close_link(&seat.node(), &reached, link).await };
        self.call = Some(spawn_on_runtime(cx, job, move |this, ended, cx| {
            this.call = None;
            this.edit(
                |state| state.walked(|walk| walk.link_ended(link, ended)),
                cx,
            );
            this.advance(cx);
        }));
    }

    pub fn go_on_without_knowing(&mut self, cx: &mut Context<Self>) {
        let walk = self.state.walk();
        let passable = walk.is_some_and(|walk| walk.rows.iter().any(|row| walk.passable(row)));
        if !passable {
            return;
        }
        self.call = None;
        self.edit(|state| state.walked(Walk::pass_unknown), cx);
        self.advance(cx);
    }

    /// Deletes it on this computer now, whatever a step waits for or was refused for.
    pub fn delete_here(&mut self, cx: &mut Context<Self>) {
        if !self.state.walk().is_some_and(Walk::insistable) {
            return;
        }
        self.call = None;
        self.edit(|state| state.walked(Walk::insist), cx);
        self.advance(cx);
    }

    fn height_moved(&mut self, cx: &mut Context<Self>) {
        let waiting = self.state.phase() == Phase::Waiting;
        let idle = self.call.is_none();
        let rereads = waiting && idle;
        if !rereads {
            return;
        }
        let (Some(reached), Ok(seat)) = (self.reached(), self.seat.clone()) else {
            return;
        };
        let links = self.state.walk().map(Walk::asked).unwrap_or_default();
        let job = async move {
            let node = seat.node();
            let mut closed: Vec<(u64, Ended)> = Vec::new();
            for (link, id) in links {
                let landed = teardown::close_when_delivered(&node, &reached, link, &id).await;
                if let Ok(Some(ended)) = landed {
                    closed.push((link, ended));
                }
            }
            closed
        };
        self.call = Some(spawn_on_runtime(cx, job, |this, closed, cx| {
            this.call = None;
            for (link, ended) in closed {
                this.edit(
                    |state| state.walked(|walk| walk.link_ended(link, ended)),
                    cx,
                );
            }
            this.advance(cx);
        }));
    }

    fn reached(&self) -> Option<teardown::Reached> {
        match &self.state.walk()?.plan.chain {
            OnChain::Read(standing) => Some(standing.reached.clone()),
            _ => None,
        }
    }
}

async fn founder_seat(founding: GivenUp, chain: &teardown::Chain) -> Result<Seat, Phrase> {
    let signer = match founding.signer {
        Some(signer) => signer,
        None => {
            let held = held_founder_key(founding.keyring, &chain.name, chain.founded).await?;
            held.1
        }
    };
    let client = crate::backend::rpc_client(&founding.endpoint);
    Ok(Seat::founder(client, &chain.name, signer))
}

#[cfg(test)]
#[path = "teardown_tests.rs"]
mod tests;
