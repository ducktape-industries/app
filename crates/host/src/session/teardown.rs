//! Ending a network here as one screen draws it: the plan read first, the person's confirm, then
//! whatever step `crate::teardown`'s walk answers, until it is over or a step is refused. The order
//! is the walk's alone; this entity only runs what it says and tells who opened it how it ended.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ducktape_locale::Phrase;
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::{Context, Entity, EventEmitter, Subscription, Task};
use noded_client::Signer;

use super::{Account, Halo, KnownNetwork, Session, on_runtime, spawn_on_runtime};
use crate::backend::NetworkPlace;
use crate::backend::founding::held_founder_key;
use crate::backend::programs::Seat;
use crate::teardown::{self, Computer, Ending, Next, State, Step, Walk, Why};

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
    /// A step waits for others, whom the person may go on without; closing leaves it as asking does.
    Waiting,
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
    pub taking_back: Option<TakingBack>,
}

/// The end of a network taken back by whoever still runs it here. The network says itself that it goes on, so nothing
/// stands once that came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakingBack {
    pub of: teardown::Chain,
    pub still_over: Option<Why>,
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

    pub fn waits_on_a_yes(&self) -> bool {
        matches!(self.phase(), Phase::Confirming | Phase::Waiting)
    }

    pub fn phase(&self) -> Phase {
        let walk = match (&self.ends, &self.walk) {
            (None, _) => return Phase::Closed,
            (Some(_), None) => return Phase::Reading,
            (Some(_), Some(Err(_))) => return Phase::Confirming,
            (Some(_), Some(Ok(walk))) => walk,
        };
        match (walk.next(), walk.under_way()) {
            (Next::Confirm, _) => Phase::Confirming,
            (Next::Wait, Some(row)) if matches!(row.state, State::Waits(_)) => Phase::Waiting,
            (Next::Wait, Some(row)) if row.step.on_the_network() => Phase::Asking,
            (Next::Run(_) | Next::Wait, _) => Phase::Running,
            (Next::Refused | Next::Over, _) => Phase::Ended,
        }
    }

    pub fn all_gone(&self) -> bool {
        self.walk().is_some_and(|walk| walk.next() == Next::Over)
    }

    /// Whether this ending has begun to take `network` off this computer. `Endings` answers for every one.
    pub(super) fn takes_off(&self, network: &NetworkPlace) -> bool {
        let ends = self.ends.as_ref().map(NetworkPlace::from);
        let ends_it = ends.is_some_and(|ends| ends.is(network));
        ends_it & self.walk().is_some_and(Walk::is_taking_off)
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

impl From<&KnownNetwork> for teardown::Chain {
    fn from(network: &KnownNetwork) -> Self {
        teardown::Chain {
            name: network.name.clone(),
            founded: network.founded,
            genesis: network.genesis,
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
    takes_back: Option<Task<()>>,
    /// The key of the halo that runs here, as `here` was last told.
    halo_key: Option<String>,
    _session: Subscription,
    _halo: Option<Subscription>,
}

impl EventEmitter<TeardownEvent> for Teardown {}

impl Teardown {
    pub fn new(
        account: Entity<Account>,
        session: &Entity<Session>,
        cx: &mut Context<Self>,
    ) -> Self {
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
            takes_back: None,
            halo_key: None,
            _session: in_hand,
            _halo: None,
        }
    }

    /// Reads what ending the network does here again whenever the halo here has another key: its folder is on this
    /// computer from its first run on.
    pub fn follow(&mut self, halo: &Entity<Halo>, cx: &mut Context<Self>) {
        self.halo_key = halo.read(cx).get().key.clone();
        self._halo = Some(cx.observe(halo, |this, halo, cx| {
            let key = halo.read(cx).get().key.clone();
            if this.halo_key == key {
                return;
            }
            this.halo_key = key;
            if let Some(computer) = crate::contract::os().computer() {
                this.read_here(computer, cx);
            }
        }));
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
        let here = in_hand.map(|chain| Here {
            chain,
            answered: None,
        });
        self.edit(|state| state.here = here, cx);
        self.read_here(computer, cx);
    }

    /// Reads what ending the network in hand does here, over what was told before.
    fn read_here(&mut self, computer: &'static dyn Computer, cx: &mut Context<Self>) {
        let Some(here) = &self.state.here else {
            return;
        };
        let chain = here.chain.clone();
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

    pub fn take_back(&mut self, chain: teardown::Chain, cx: &mut Context<Self>) {
        let account = self.account.read(cx);
        let (client, network) = (account.client(), account.seat().clone());
        let asked = TakingBack {
            of: chain.clone(),
            still_over: None,
        };
        self.edit(|state| state.taking_back = Some(asked), cx);
        let job = async move {
            let seat = Seat::new(client, &network)?;
            teardown::taken_back(&seat.reach(), &chain).await
        };
        self.takes_back = Some(spawn_on_runtime(cx, job, |this, taken, cx| {
            this.takes_back = None;
            this.edit(
                |state| {
                    let asked = state.taking_back.take();
                    state.taking_back = asked.zip(taken.err()).map(|(asked, why)| TakingBack {
                        still_over: Some(why),
                        ..asked
                    });
                },
                cx,
            );
        }));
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
        let (tells, mut heard) = mpsc::unbounded();
        let runs = on_runtime(async move {
            let reach = seat.as_ref().map(|seat| seat.reach());
            let reach = reach.as_ref().map_err(|why| (*why).clone());
            teardown::run(&step, &walk, computer, reach, tells).await
        });
        self.call = Some(cx.spawn(async move |this, cx| {
            let hears = async {
                while let Some(told) = heard.next().await {
                    let tells = |walk: &mut Walk| walk.told(at, told);
                    let _ = this.update(cx, |this, cx| this.edit(|state| state.walked(tells), cx));
                }
            };
            let (ended, ()) = futures::join!(runs, hears);
            let _ = this.update(cx, |this, cx| {
                this.call = None;
                this.edit(|state| state.walked(|walk| walk.took(at, ended)), cx);
                this.advance(cx);
            });
        }));
    }

    fn let_go_of_the_key(&mut self, cx: &Context<Self>) {
        self.seat = Err(phrase!(key_is_being_deleted));
        let in_hand = self.state.here.as_ref().map(|here| &here.chain);
        let in_hand = in_hand.map(NetworkPlace::from);
        let ends = self.state.ends.as_ref().map(NetworkPlace::from);
        let ends_it = in_hand.is_some_and(|here| ends.is_some_and(|ends| ends.is(&here)));
        if ends_it {
            self.account.read(cx).seat().drop_key();
        }
    }

    /// Goes on without whom the step under way waits for.
    pub fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.state.phase() != Phase::Waiting {
            return;
        }
        self.call = None;
        self.edit(|state| state.walked(Walk::go_on), cx);
        self.advance(cx);
    }

    /// Goes on to deleting it on this computer without the step that holds it, whether that runs or was refused.
    pub fn delete_here(&mut self, cx: &mut Context<Self>) {
        let held = self.state.walk().and_then(Walk::insistable);
        if held.is_none() {
            return;
        }
        self.call = None;
        self.edit(|state| state.walked(Walk::insist), cx);
        self.advance(cx);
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
