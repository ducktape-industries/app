//! Ending a network here as one screen walks it: the plan read first, the person's confirm, then
//! each step in order, the links waiting on the chain's new heights until their request lands.

use ducktape_teardown::{
    self as teardown, Consent, Ended, Ending, Link, Model, OnChain, Plan, What,
};
use gpui_kit::{Context, Entity, Subscription, Task};

use super::{Account, Chain, Session, spawn_on_runtime};
use crate::backend::founding::Seat;

/// One step the screen shows, and how it ended once it ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub step: Step,
    pub ended: Option<Ended>,
}

/// What one row does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A link closed once its holder took the request, posted under this message id.
    Link(Link, Option<String>),
    /// A model account this account added on this node removed.
    Model(Model),
    /// This node taken out of the validators that keep the network running.
    Leave,
    /// This node stopped and taken off the service manager.
    Stop,
    /// One place on this computer deleted.
    Place(What),
}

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
    /// A step runs.
    Running,
    /// The links wait for their requests to land; the steps after them wait for the links.
    Waiting,
    /// Every step ran; a refused one says why.
    Ended,
}

/// What ending the network in hand here does, as this computer told it before any plan; no
/// answer while it is read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Here {
    pub chain: teardown::Chain,
    pub answered: Option<Result<Ending, String>>,
}

/// What the teardown screen draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TeardownState {
    pub phase: Phase,
    pub plan: Option<Result<Plan, String>>,
    pub rows: Vec<Row>,
    pub undone_confirmed: bool,
    pub here: Option<Here>,
}

/// How the steps after the links ended, each `None` where it did not run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct After {
    pub models: Vec<(Model, Ended)>,
    pub leave: Option<Ended>,
    pub stop: Option<Ended>,
    pub places: Vec<(What, Ended)>,
}

impl TeardownState {
    pub fn planned(&mut self, plan: Result<Plan, String>) {
        self.rows = plan.as_ref().map(rows_of).unwrap_or_default();
        self.plan = Some(plan);
        self.phase = Phase::Confirming;
    }

    pub fn asked(&mut self, asked: Vec<(u64, Result<String, String>)>) {
        for (link, posted) in asked {
            let Some(row) = self.link_row(link) else {
                continue;
            };
            match posted {
                Ok(id) => {
                    if let Step::Link(_, message) = &mut row.step {
                        *message = Some(id);
                    }
                }
                Err(why) => row.ended = Some(Ended::Refused(why)),
            }
        }
        self.phase = Phase::Waiting;
    }

    pub fn link_ended(&mut self, link: u64, ended: Ended) {
        if let Some(row) = self.link_row(link) {
            row.ended = Some(ended);
        }
    }

    pub fn waiting(&self) -> Vec<(u64, String)> {
        let open = self.rows.iter().filter(|row| row.ended.is_none());
        let links = open.filter_map(|row| match &row.step {
            Step::Link(link, Some(id)) => Some((link.id, id.clone())),
            _ => None,
        });
        links.collect()
    }

    pub fn links_settled(&self) -> bool {
        let link = |row: &&Row| matches!(row.step, Step::Link(..));
        self.rows.iter().filter(link).all(|row| row.ended.is_some())
    }

    pub fn stops_at_a_link(&mut self) -> bool {
        let refused = |row: &Row| {
            let link = matches!(row.step, Step::Link(..));
            let refused = matches!(row.ended, Some(Ended::Refused(_)));
            link && refused
        };
        let stops = self.rows.iter().any(refused);
        if stops {
            self.phase = Phase::Ended;
        }
        stops
    }

    pub fn took(&mut self, after: After) {
        for row in &mut self.rows {
            row.ended = match &row.step {
                Step::Link(..) => row.ended.take(),
                Step::Model(model) => ended_of(&after.models, model),
                Step::Leave => after.leave.clone(),
                Step::Stop => after.stop.clone(),
                Step::Place(what) => ended_of(&after.places, what),
            };
        }
        self.phase = Phase::Ended;
    }

    pub fn all_gone(&self) -> bool {
        let ended = self.phase == Phase::Ended;
        let gone = |row: &Row| matches!(row.ended, Some(Ended::Done | Ended::Gone));
        ended && self.rows.iter().all(gone)
    }

    pub fn needs_undone_confirmed(&self) -> bool {
        let unread =
            matches!(&self.plan, Some(Ok(plan)) if matches!(plan.chain, OnChain::Unreadable(_)));
        unread && !self.undone_confirmed
    }

    pub fn ending(&self) -> Ending {
        match &self.plan {
            Some(Ok(plan)) => plan.ending(),
            _ => self.here.as_ref().map_or(Ending::Node, Here::ending),
        }
    }

    pub fn offered_for(&self, chain: &teardown::Chain) -> Option<Ending> {
        let here = self.here.as_ref().filter(|here| here.chain == *chain)?;
        let answered = here.answered.is_some();
        answered.then(|| here.ending())
    }

    fn restarted(&mut self, phase: Phase) {
        let here = self.here.take();
        *self = TeardownState {
            phase,
            here,
            ..TeardownState::default()
        };
    }

    fn link_row(&mut self, link: u64) -> Option<&mut Row> {
        let is_link = |row: &&mut Row| matches!(&row.step, Step::Link(at, _) if at.id == link);
        self.rows.iter_mut().find(is_link)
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

fn ended_of<T: PartialEq>(ended: &[(T, Ended)], wanted: &T) -> Option<Ended> {
    let found = ended.iter().find(|(what, _)| what == wanted);
    found.map(|(_, ended)| ended.clone())
}

pub fn rows_of(plan: &Plan) -> Vec<Row> {
    let mut steps = Vec::new();
    if let OnChain::Read(standing) = &plan.chain {
        if standing.ends_network() {
            let links = standing.links.iter().cloned();
            steps.extend(links.map(|link| Step::Link(link, None)));
        }
        steps.extend(standing.models.iter().cloned().map(Step::Model));
        if standing.leaves() {
            steps.push(Step::Leave);
        }
    }
    if plan.node.is_some() {
        steps.push(Step::Stop);
    }
    steps.extend(
        teardown::deleted_in_order(plan)
            .into_iter()
            .map(Step::Place),
    );
    let rows = steps.into_iter().map(|step| Row { step, ended: None });
    rows.collect()
}

/// Ending a network here: the plan, the confirm and each step, as [`TeardownState`] says.
pub struct Teardown {
    state: TeardownState,
    asked: Option<teardown::Chain>,
    account: Entity<Account>,
    call: Option<Task<()>>,
    offering: Option<Task<()>>,
    _chain: Subscription,
    _session: Subscription,
}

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
            asked: None,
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
        let Some(computer) = crate::contract::os().computer() else {
            return;
        };
        self.asked = Some(chain.clone());
        self.edit(|state| state.restarted(Phase::Reading), cx);
        let (client, network, me) = self.reached(cx);
        let job = async move {
            let seat = me.and_then(|_| Seat::new(client, &network).ok());
            let node = seat.as_ref().map(Seat::node);
            teardown::plan(computer, node.as_ref(), me.unwrap_or_default(), chain).await
        };
        self.call = Some(spawn_on_runtime(cx, job, |this, plan, cx| {
            this.call = None;
            this.edit(|state| state.planned(plan), cx);
        }));
    }

    pub fn again(&mut self, cx: &mut Context<Self>) {
        let Some(chain) = self.asked.clone() else {
            return;
        };
        self.open(chain, cx);
    }

    pub fn confirm_undone(&mut self, confirmed: bool, cx: &mut Context<Self>) {
        self.edit(|state| state.undone_confirmed = confirmed, cx);
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.call = None;
        self.edit(|state| state.restarted(Phase::Closed), cx);
    }

    pub fn end(&mut self, cx: &mut Context<Self>) {
        let confirming = self.state.phase == Phase::Confirming;
        let unconfirmed = self.state.needs_undone_confirmed();
        let held_back = !confirming || unconfirmed;
        if held_back {
            return;
        }
        self.edit(|state| state.phase = Phase::Running, cx);
        let links: Vec<Link> = (self.state.rows.iter())
            .filter_map(|row| match &row.step {
                Step::Link(link, _) => Some(link.clone()),
                _ => None,
            })
            .collect();
        if links.is_empty() {
            return self.after_links(cx);
        }
        let (client, network, me) = self.reached(cx);
        let me = me.unwrap_or_default();
        let job = async move {
            let seat = Seat::new(client, &network)?;
            let node = seat.node();
            let mut asked = Vec::new();
            for link in links {
                let posted = teardown::ask_peer(&node, me, &link).await;
                asked.push((link.id, posted));
            }
            Ok::<_, String>(asked)
        };
        self.call = Some(spawn_on_runtime(cx, job, |this, asked, cx| {
            this.call = None;
            match asked {
                Ok(asked) => this.edit(|state| state.asked(asked), cx),
                Err(why) => {
                    let refused = this.state.waiting_links().into_iter();
                    let all = refused.map(|link| (link, Err(why.clone()))).collect();
                    this.edit(|state| state.asked(all), cx)
                }
            };
            this.settle(cx);
        }));
    }

    pub fn close_without_knowing(&mut self, link: u64, cx: &mut Context<Self>) {
        let waiting = self.state.phase == Phase::Waiting;
        if !waiting {
            return;
        }
        let Some(reached) = self.reached_programs() else {
            return;
        };
        let (client, network, me) = self.reached(cx);
        let me = me.unwrap_or_default();
        let job = async move {
            let seat = Seat::new(client, &network)?;
            Ok::<_, String>(teardown::close_link(&seat.node(), &reached, me, link).await)
        };
        self.call = Some(spawn_on_runtime(cx, job, move |this, closed, cx| {
            this.call = None;
            let ended = closed.unwrap_or_else(Ended::Refused);
            this.edit(|state| state.link_ended(link, ended), cx);
            this.settle(cx);
        }));
    }

    fn height_moved(&mut self, cx: &mut Context<Self>) {
        let waiting = self.state.phase == Phase::Waiting;
        let idle = self.call.is_none();
        let rereads = waiting && idle;
        if !rereads {
            return;
        }
        let Some(reached) = self.reached_programs() else {
            return;
        };
        let links = self.state.waiting();
        let (client, network, me) = self.reached(cx);
        let me = me.unwrap_or_default();
        let job = async move {
            let seat = Seat::new(client, &network)?;
            let node = seat.node();
            let mut closed = Vec::new();
            for (link, id) in links {
                let landed = teardown::close_when_delivered(&node, &reached, me, link, &id).await;
                if let Ok(Some(ended)) = landed {
                    closed.push((link, ended));
                }
            }
            Ok::<_, String>(closed)
        };
        self.call = Some(spawn_on_runtime(cx, job, |this, closed, cx| {
            this.call = None;
            for (link, ended) in closed.unwrap_or_default() {
                this.edit(|state| state.link_ended(link, ended), cx);
            }
            this.settle(cx);
        }));
    }

    fn settle(&mut self, cx: &mut Context<Self>) {
        let waiting = self.state.phase == Phase::Waiting;
        let settled = self.state.links_settled();
        let goes_on = waiting && settled;
        if !goes_on {
            return;
        }
        let mut stopped = false;
        self.edit(|state| stopped = state.stops_at_a_link(), cx);
        if !stopped {
            self.after_links(cx);
        }
    }

    fn after_links(&mut self, cx: &mut Context<Self>) {
        let Some(computer) = crate::contract::os().computer() else {
            return;
        };
        let Some(Ok(plan)) = self.state.plan.clone() else {
            return;
        };
        let consent = match self.state.undone_confirmed {
            true => Consent::PlanWithChainUndone,
            false => Consent::Plan,
        };
        self.edit(|state| state.phase = Phase::Running, cx);
        let (client, network, _) = self.reached(cx);
        let job = async move { after(computer, client, network, plan, consent).await };
        self.call = Some(spawn_on_runtime(cx, job, |this, after, cx| {
            this.call = None;
            this.edit(|state| state.took(after), cx);
        }));
    }

    fn reached(
        &self,
        cx: &Context<Self>,
    ) -> (
        noded_client::Client,
        crate::backend::NetworkSeat,
        Option<u64>,
    ) {
        let account = self.account.read(cx);
        let me = match account.get().account {
            Some(Some((number, _))) => Some(number),
            _ => None,
        };
        (account.client(), account.seat().clone(), me)
    }

    fn reached_programs(&self) -> Option<teardown::Reached> {
        match &self.state.plan {
            Some(Ok(Plan {
                chain: OnChain::Read(standing),
                ..
            })) => Some(standing.reached.clone()),
            _ => None,
        }
    }
}

impl TeardownState {
    fn waiting_links(&self) -> Vec<u64> {
        let links = self.rows.iter().filter_map(|row| match &row.step {
            Step::Link(link, None) => Some(link.id),
            _ => None,
        });
        links.collect()
    }
}

async fn after(
    computer: &'static dyn teardown::Computer,
    client: noded_client::Client,
    network: crate::backend::NetworkSeat,
    plan: Plan,
    consent: Consent,
) -> After {
    let mut after = After::default();
    let models = match &plan.chain {
        OnChain::Read(standing) => standing.models.clone(),
        _ => Vec::new(),
    };
    if !models.is_empty() {
        let seat = Seat::new(client, &network);
        for model in models {
            let ended = match &seat {
                Ok(seat) => teardown::remove_model(&seat.node(), &model).await,
                Err(why) => Ended::Refused(why.clone()),
            };
            after.models.push((model, ended));
        }
    }
    let left = teardown::leave(computer, &plan).await;
    let refused = matches!(left, Ended::Refused(_));
    after.leave = Some(left);
    if refused {
        return after;
    }
    network.drop_key();
    after.stop = Some(teardown::stop_node(computer, &plan).await);
    match teardown::remove_local(computer, &plan, consent).await {
        Ok(places) => after.places = places,
        Err(why) => {
            let unremoved = teardown::deleted_in_order(&plan).into_iter();
            after.places = unremoved
                .map(|what| (what, Ended::Refused(why.clone())))
                .collect();
        }
    }
    after
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ducktape_teardown::{
        Ended, Ending, Link, Model, OnChain, Plan, Reached, Standing, What, Workspace,
    };

    use super::{After, Here, Phase, Step, TeardownState, rows_of};

    fn ending(validators: usize) -> Plan {
        let standing = Standing {
            reached: Reached {
                valset: "valset".to_owned(),
                crosspond: Some("crosspond".to_owned()),
                node_key: vec![1],
            },
            validators,
            validating: true,
            links: vec![Link {
                id: 4,
                name: "pond-house".to_owned(),
                confirmed: true,
            }],
            models: vec![Model {
                provider: "anthropic".to_owned(),
                name: "claude-1".to_owned(),
            }],
        };
        Plan {
            ends: ducktape_teardown::Chain {
                name: "ending".to_owned(),
                founded: 1,
                genesis: None,
            },
            chain: OnChain::Read(standing),
            node: Some(Workspace {
                path: PathBuf::from("/home/p/.ducktape/nodes/1a2b3c4d"),
                bytes: 1,
            }),
            places: Vec::new(),
        }
    }

    #[test]
    fn the_one_validator_closes_its_links_and_one_beside_others_leaves_instead() {
        let alone: Vec<Step> = rows_of(&ending(1))
            .into_iter()
            .map(|row| row.step)
            .collect();
        assert!(matches!(alone[0], Step::Link(_, None)));
        assert!(!alone.contains(&Step::Leave));
        let beside: Vec<Step> = rows_of(&ending(3))
            .into_iter()
            .map(|row| row.step)
            .collect();
        assert!(!beside.iter().any(|step| matches!(step, Step::Link(..))));
        let leave = beside.iter().position(|step| *step == Step::Leave);
        let stop = beside.iter().position(|step| *step == Step::Stop);
        assert!(leave < stop, "{beside:?}");
    }

    #[test]
    fn the_steps_after_a_link_wait_until_its_request_lands_or_it_is_closed() {
        let mut state = TeardownState::default();
        state.planned(Ok(ending(1)));
        assert_eq!(state.phase, Phase::Confirming);
        state.asked(vec![(4, Ok("teardown-5-4".to_owned()))]);
        assert_eq!(state.phase, Phase::Waiting);
        assert_eq!(state.waiting(), vec![(4, "teardown-5-4".to_owned())]);
        assert!(!state.links_settled());
        state.link_ended(4, Ended::Done);
        assert!(state.links_settled());
        assert!(state.waiting().is_empty());
    }

    #[test]
    fn a_refused_leave_stops_the_walk_and_nothing_after_it_ran() {
        let mut state = TeardownState::default();
        state.planned(Ok(ending(3)));
        let model = Model {
            provider: "anthropic".to_owned(),
            name: "claude-1".to_owned(),
        };
        state.took(After {
            models: vec![(model, Ended::Done)],
            leave: Some(Ended::Refused("the last validator cannot leave".to_owned())),
            stop: None,
            places: Vec::new(),
        });
        assert_eq!(state.phase, Phase::Ended);
        let stop = state.rows.iter().find(|row| row.step == Step::Stop);
        assert_eq!(stop.and_then(|row| row.ended.clone()), None);
        let workspace = What::Workspace(PathBuf::from("/home/p/.ducktape/local"));
        let place = state
            .rows
            .iter()
            .find(|row| row.step == Step::Place(workspace.clone()));
        assert_eq!(place.and_then(|row| row.ended.clone()), None);
        assert!(!state.all_gone());
    }

    #[test]
    fn a_refused_link_stops_the_walk_before_anything_after_it() {
        let mut state = TeardownState::default();
        state.planned(Ok(ending(1)));
        state.asked(vec![(4, Err("the pond room is gone".to_owned()))]);
        assert!(state.links_settled());
        assert!(state.stops_at_a_link());
        assert_eq!(state.phase, Phase::Ended);
        let after_the_link = state.rows.iter().skip(1);
        assert!(after_the_link.into_iter().all(|row| row.ended.is_none()));
        assert!(!state.all_gone());
    }

    #[test]
    fn the_sheet_names_the_plans_ending_and_before_it_what_this_computer_told() {
        let chain = ducktape_teardown::Chain {
            name: "ending".to_owned(),
            founded: 1,
            genesis: None,
        };
        let mut state = TeardownState {
            here: Some(Here {
                chain: chain.clone(),
                answered: None,
            }),
            ..TeardownState::default()
        };
        assert_eq!(
            state.offered_for(&chain),
            None,
            "offered before it was read"
        );
        state.here = Some(Here {
            chain: chain.clone(),
            answered: Some(Ok(Ending::Keys)),
        });
        assert_eq!(state.offered_for(&chain), Some(Ending::Keys));
        let other = ducktape_teardown::Chain {
            name: "ending".to_owned(),
            founded: 2,
            genesis: None,
        };
        assert_eq!(state.offered_for(&other), None, "offered on another chain");
        assert_eq!(state.ending(), Ending::Keys);
        state.planned(Ok(ending(3)));
        assert_eq!(state.ending(), Ending::Validator, "the plan tells it apart");
        state.restarted(Phase::Closed);
        assert!(state.plan.is_none());
        assert_eq!(state.offered_for(&chain), Some(Ending::Keys));
    }

    #[test]
    fn an_unread_chain_waits_for_its_steps_to_be_confirmed_undone() {
        let mut state = TeardownState::default();
        let mut plan = ending(1);
        plan.chain = OnChain::Unreadable("no answer".to_owned());
        state.planned(Ok(plan));
        assert!(state.needs_undone_confirmed());
        state.undone_confirmed = true;
        assert!(!state.needs_undone_confirmed());
    }
}
