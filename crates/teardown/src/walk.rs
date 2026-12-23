//! The walk through a plan: which step may run next, and one step run. What the network must hear goes
//! first, then the node leaves, the network goes on without it, it stops, and its places go. Once the
//! person deletes it here anyway, the network is asked nothing more and only this computer can refuse.

use std::path::{Path, PathBuf};

use ducktape_locale::{Phrase, phrase};

use crate::chain::{self, Epochs};
use crate::{Computer, Ended, Link, Model, Node, OnChain, Plan, What, Why, Workspace};

/// The network a step asks: the node, and the epochs it tells.
pub struct Reach<'a> {
    pub node: Node<'a>,
    pub epochs: &'a dyn Epochs,
}

/// One step of a walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// A link closed once its holder took the request.
    Link(Link),
    /// A model account this account added on this node removed.
    Model(Model),
    /// This node taken out of the network's members, which go on without it.
    Leave,
    /// The epoch this node still sits in closed, so the network no longer waits for its votes.
    HandOver,
    /// The node of this workspace stopped and taken off the service manager.
    Stop(PathBuf),
    /// One place on this computer deleted.
    Place(What),
}

impl Step {
    /// Whether the network answers it, so it may take long and is left without harm; a step on this
    /// computer runs to its end.
    pub fn on_the_network(&self) -> bool {
        match self {
            Step::Link(_) | Step::Model(_) | Step::Leave | Step::HandOver => true,
            Step::Stop(_) | Step::Place(_) => false,
        }
    }
}

/// Why a link waits before it closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Held {
    /// Its holder was asked under this message id and has not taken the request yet.
    Asked(String),
    /// Its holder could not be asked, for this reason.
    Unasked(Why),
}

/// Where one step stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Due,
    Running,
    Held(Held),
    Ended(Ended),
}

/// One step and where it stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub step: Step,
    pub state: State,
}

/// What a walk does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// The person's confirm.
    Confirm,
    /// The step at this place.
    Run(usize),
    /// A step that runs, or a link that is held.
    Wait,
    /// Nothing: a step was refused, and whatever may go without it is gone.
    Refused,
    /// Nothing: every step ended.
    Over,
}

/// A plan being walked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    pub plan: Plan,
    pub rows: Vec<Row>,
    taken: Vec<PathBuf>,
    confirmed: bool,
    undone_confirmed: bool,
    insisted: bool,
}

impl Walk {
    pub fn new(plan: Plan) -> Walk {
        Walk {
            rows: rows(&plan, &[]),
            plan,
            taken: Vec::new(),
            confirmed: false,
            undone_confirmed: false,
            insisted: false,
        }
    }

    pub fn confirm_undone(&mut self, confirmed: bool) {
        self.undone_confirmed = confirmed;
    }

    pub fn undone_confirmed(&self) -> bool {
        self.undone_confirmed
    }

    /// Whether the plan still waits for the person to say that its unread steps stay undone.
    pub fn needs_undone_confirmed(&self) -> bool {
        let unread = self.plan.unread();
        unread && !self.undone_confirmed
    }

    /// The person's word on a workspace that does not say which network it holds: it goes too, or
    /// stays.
    pub fn take(&mut self, workspace: &Path, taken: bool) {
        if self.confirmed {
            return;
        }
        self.taken.retain(|path| path != workspace);
        if taken {
            self.taken.push(workspace.to_path_buf());
        }
        self.rows = rows(&self.plan, &self.taken);
    }

    pub fn takes(&self, workspace: &Path) -> bool {
        self.taken.iter().any(|path| path == workspace)
    }

    /// Whether a node goes that does not say its network, so this network may be counting on it.
    pub fn takes_untold(&self) -> bool {
        !self.taken.is_empty()
    }

    pub fn confirm(&mut self) {
        self.confirmed = !self.needs_undone_confirmed();
    }

    pub fn next(&self) -> Next {
        if !self.confirmed {
            return Next::Confirm;
        }
        if self.blocked() {
            return Next::Refused;
        }
        if self.rows.iter().any(|row| row.state == State::Running) {
            return Next::Wait;
        }
        let held = self
            .rows
            .iter()
            .any(|row| matches!(row.state, State::Held(_)));
        let Some(due) = self.rows.iter().position(|row| row.state == State::Due) else {
            return match (held, self.rows.iter().any(refused)) {
                (true, _) => Next::Wait,
                (false, true) => Next::Refused,
                (false, false) => Next::Over,
            };
        };
        let another_link = matches!(self.rows[due].step, Step::Link(_));
        match held && !another_link {
            true => Next::Wait,
            false => Next::Run(due),
        }
    }

    /// Whether a refused step holds back every step after it. A place that was not deleted holds back
    /// none: the node stopped before it.
    pub fn blocked(&self) -> bool {
        self.blocked_by().is_some()
    }

    /// Why the step that holds back every step after it was refused.
    pub fn blocked_by(&self) -> Option<&Why> {
        self.rows
            .iter()
            .find_map(|row| match (&row.step, &row.state) {
                (Step::Place(_), _) => None,
                (_, State::Ended(Ended::Refused(why))) => Some(why),
                _ => None,
            })
    }

    /// The step `next` answered, marked as running.
    pub fn started(&mut self, at: usize) -> Option<Step> {
        let ready = self.next() == Next::Run(at);
        let row = self.rows.get_mut(at).filter(|_| ready)?;
        row.state = State::Running;
        Some(row.step.clone())
    }

    pub fn took(&mut self, at: usize, state: State) {
        let running = |row: &&mut Row| row.state == State::Running;
        if let Some(row) = self.rows.get_mut(at).filter(running) {
            row.state = state;
        }
    }

    /// The held links whose holder was asked, by the id each was asked under.
    pub fn asked(&self) -> Vec<(u64, String)> {
        let asked = self.rows.iter().filter_map(|row| match row {
            Row {
                step: Step::Link(link),
                state: State::Held(Held::Asked(id)),
            } => Some((link.id, id.clone())),
            _ => None,
        });
        asked.collect()
    }

    pub fn link_ended(&mut self, link: u64, ended: Ended) {
        let held = self.rows.iter_mut().find(|row| {
            let named = matches!(&row.step, Step::Link(at) if at.id == link);
            let held = matches!(row.state, State::Held(_));
            named && held
        });
        if let Some(row) = held {
            row.state = State::Ended(ended);
        }
    }

    /// Whether the person may go on past a running step without knowing how it ended: only a block
    /// tells, and this node may hear none again.
    pub fn passable(&self, row: &Row) -> bool {
        let untold = match (&row.step, &self.plan.chain) {
            (Step::HandOver, _) => true,
            (Step::Model(_), OnChain::Read(standing)) => standing.cut_off(),
            _ => false,
        };
        let running = row.state == State::Running;
        untold && running
    }

    pub fn pass_unknown(&mut self) {
        let Some(at) = self.rows.iter().position(|row| self.passable(row)) else {
            return;
        };
        match self.rows[at].step {
            Step::HandOver => self.insist(),
            _ => self.rows[at].state = State::Ended(Ended::Unknown),
        }
    }

    /// Whether the person may delete it on this computer now, whatever holds the walk: a step that
    /// waits, or one that was refused. A place being deleted is this computer's own to end.
    pub fn insistable(&self) -> bool {
        let running = self.rows.iter().find(|row| row.state == State::Running);
        match (self.next(), running.map(|row| &row.step)) {
            (_, Some(Step::Place(_))) => false,
            (Next::Refused, _) => self.blocked(),
            (Next::Wait, _) => true,
            (Next::Confirm | Next::Run(_) | Next::Over, _) => false,
        }
    }

    /// The person deletes it on this computer anyway. The network is asked nothing more, and a node
    /// that would not stop is passed, so no answer and no check stands before the places.
    pub fn insist(&mut self) {
        if !self.insistable() {
            return;
        }
        self.insisted = true;
        for row in &mut self.rows {
            let passed = match (&row.step, &row.state) {
                (Step::Place(_), _) | (Step::Stop(_), State::Due) => None,
                (_, State::Running) => Some(Ended::Unknown),
                (_, State::Due | State::Held(_) | State::Ended(Ended::Refused(_))) => {
                    Some(Ended::Skipped)
                }
                (_, State::Ended(_)) => None,
            };
            if let Some(ended) = passed {
                row.state = State::Ended(ended);
            }
        }
    }

    /// Whether nothing is left that the network could still wait for: it let the node go, no node that
    /// may be its own goes, or the person went on without it.
    pub fn let_go(&self) -> bool {
        let unasked = matches!(self.plan.chain, OnChain::Elsewhere | OnChain::Unstarted);
        let unasked = unasked && !self.takes_untold();
        let handed_over = self.rows.iter().any(|row| {
            let done = row.state == State::Ended(Ended::Done);
            row.step == Step::HandOver && done
        });
        self.insisted || unasked || handed_over
    }

    /// Whether the node stopped, after which the chain cannot be read again through it.
    pub fn stopped(&self) -> bool {
        let behind = |row: &Row| matches!(row.state, State::Ended(_)) && !refused(row);
        let mut stops = self
            .rows
            .iter()
            .filter(|row| matches!(row.step, Step::Stop(_)));
        stops.next().is_some_and(behind) && stops.all(behind)
    }

    /// Whether only this computer's part is left, so trying again asks the network nothing.
    pub fn only_here(&self) -> bool {
        self.insisted || self.stopped()
    }

    /// Every refused step made due again.
    pub fn retry(&mut self) {
        for row in &mut self.rows {
            if refused(row) {
                row.state = State::Due;
            }
        }
    }

    /// Whether the network is asked once more before the node stops: not where its seat never read, nor
    /// after the person went on without it.
    fn asks_before_stopping(&self) -> bool {
        let read = matches!(self.plan.chain, OnChain::Read(_));
        read && !self.insisted
    }
}

fn refused(row: &Row) -> bool {
    matches!(row.state, State::Ended(Ended::Refused(_)))
}

fn rows(plan: &Plan, taken: &[PathBuf]) -> Vec<Row> {
    let rows = steps(plan, taken).into_iter().map(|step| Row {
        step,
        state: State::Due,
    });
    rows.collect()
}

fn steps(plan: &Plan, taken: &[PathBuf]) -> Vec<Step> {
    let mut steps = Vec::new();
    if let OnChain::Read(standing) = &plan.chain {
        let links = standing.links.iter().flatten().cloned();
        steps.extend(links.map(Step::Link));
        let models = standing.models.iter().flatten().cloned();
        steps.extend(models.map(Step::Model));
        if standing.leaves() {
            steps.push(Step::Leave);
        }
        if standing.hands_over() {
            steps.push(Step::HandOver);
        }
    }
    let unsaid = plan.untold.workspaces.iter();
    let unsaid = unsaid
        .map(|unsaid| &unsaid.workspace)
        .filter(|workspace| taken.contains(&workspace.path));
    for Workspace { path, .. } in plan.node.iter().chain(unsaid) {
        steps.push(Step::Stop(path.clone()));
        steps.push(Step::Place(What::Workspace(path.clone())));
    }
    let places = plan.places.iter().map(|place| place.what.clone());
    steps.extend(places.map(Step::Place));
    steps
}

/// One step of `walk` run to where it ends, or to where a link waits.
pub async fn run(
    step: &Step,
    walk: &Walk,
    computer: &dyn Computer,
    reach: Result<&Reach<'_>, Phrase>,
) -> State {
    match step {
        Step::Link(link) => match on_chain(&walk.plan, reach) {
            Ok((standing, reach)) => {
                chain::ask_or_close(&reach.node, &standing.reached, link).await
            }
            Err(why) => State::Ended(Ended::Refused(why)),
        },
        _ => State::Ended(match done(step, walk, computer, reach).await {
            Ok(ended) => ended,
            Err(why) => Ended::Refused(why),
        }),
    }
}

async fn done(
    step: &Step,
    walk: &Walk,
    computer: &dyn Computer,
    reach: Result<&Reach<'_>, Phrase>,
) -> Result<Ended, Why> {
    let plan = &walk.plan;
    match (step, &plan.node) {
        (Step::Leave, Some(workspace)) => {
            computer.leave(workspace.path.clone()).await?;
        }
        (Step::HandOver, _) => {
            let (standing, reach) = on_chain(plan, reach)?;
            chain::handed_over(reach, standing).await?;
        }
        (Step::Model(model), _) => {
            let (_, reach) = on_chain(plan, reach)?;
            return Ok(chain::remove_model(&reach.node, model).await);
        }
        (Step::Stop(workspace), _) => {
            if walk.asks_before_stopping() {
                let (standing, reach) = on_chain(plan, reach)?;
                chain::lets_go(reach, standing).await?;
            }
            computer.stop_node(workspace.clone()).await?;
        }
        (Step::Place(what), _) => return computer.remove(what.clone()).await,
        (Step::Link(_) | Step::Leave, _) => return Ok(Ended::Gone),
    }
    Ok(Ended::Done)
}

fn on_chain<'a, 'b>(
    plan: &'a Plan,
    reach: Result<&'a Reach<'b>, Phrase>,
) -> Result<(&'a crate::Standing, &'a Reach<'b>), Why> {
    let reach = reach?;
    match &plan.chain {
        OnChain::Read(standing) => Ok((standing, reach)),
        _ => Err("What the network holds was not read.".into()),
    }
}

/// Gives up the node in `workspace`, which no founder key was made for. No network counts on it, so it
/// goes even where it would not stop.
pub async fn unfounded(computer: &dyn Computer, workspace: Option<PathBuf>) -> Result<(), Why> {
    let mut walk = Walk::new(Plan::unfounded(workspace));
    walk.confirm();
    let unasked = || {
        Err(phrase(
            "This node holds no chain.",
            "이 노드에는 체인이 없습니다.",
        ))
    };
    while let Next::Run(at) = walk.next() {
        let Some(step) = walk.started(at) else {
            break;
        };
        let state = run(&step, &walk, computer, unasked()).await;
        walk.took(at, state);
        walk.insist();
    }
    let kept = walk.rows.into_iter().find_map(|row| match row.state {
        State::Ended(Ended::Refused(why)) => Some(why),
        _ => None,
    });
    kept.map_or(Ok(()), Err)
}
