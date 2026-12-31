//! The walk through a plan: which step may run next, and one step run. What the network must hear goes first, then the
//! node goes, then the app's own places. The person may go on without any answer of the network's, which passes the links
//! alone first, then the telling of its people alone, and then whatever the network says of the node: from there on only
//! this computer can refuse.

use std::path::{Path, PathBuf};

use ducktape_locale::Phrase;

use super::chain::{self, Reach};
use super::{Computer, Counted, Ended, OnChain, Over, Plan, Tells, Told, What, Why};

/// One step of a walk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    /// Every link of a network that ends closed, and heard closed by the others.
    Links,
    /// Everybody in a network that ends told that it did. It comes after the links, where the person may still stop.
    Tell,
    /// This computer taken out of the network, which goes on without it.
    Leave,
    /// The node of this workspace off this computer, once the network no longer waits for its votes.
    Node(PathBuf),
    /// One of the app's places on this computer deleted.
    Place(What),
}

impl Step {
    /// Whether the network answers it, so it may take long and is left without harm; a step on this
    /// computer runs to its end.
    pub fn on_the_network(&self) -> bool {
        match self {
            Step::Links | Step::Tell | Step::Leave => true,
            Step::Node(_) | Step::Place(_) => false,
        }
    }
}

/// Where one step stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Due,
    Running,
    /// It runs and waits for these, by name, or for the network itself where there are none. The person may go on
    /// without them.
    Waits(Vec<String>),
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
    /// A step that runs.
    Wait,
    /// Nothing: a step was refused, and whatever may go without it is gone.
    Refused,
    /// Nothing: every step ended.
    Over,
}

/// What going on without the step that holds a walk leaves behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    /// The other networks may go on showing their link to one that is no more.
    LinksStay,
    /// Somebody in it may never hear that it ended.
    SomebodyUntold,
    /// The network may still count on the node, and stop without it.
    NetworkStops,
    /// The network goes on listing this computer.
    StaysListed,
    /// The node stays on this computer: it would not go, whatever the network says.
    NodeStays,
}

/// A plan being walked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Walk {
    pub plan: Plan,
    pub rows: Vec<Row>,
    taken: Vec<PathBuf>,
    let_go: Vec<PathBuf>,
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
            let_go: Vec::new(),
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
        if self.under_way().is_some() {
            return Next::Wait;
        }
        let due = self.rows.iter().position(|row| row.state == State::Due);
        match (due, self.rows.iter().any(refused)) {
            (Some(due), _) => Next::Run(due),
            (None, true) => Next::Refused,
            (None, false) => Next::Over,
        }
    }

    /// The step that runs, waiting or not.
    pub fn under_way(&self) -> Option<&Row> {
        self.rows
            .iter()
            .find(|row| matches!(row.state, State::Running | State::Waits(_)))
    }

    fn stopped_by(&self) -> Option<(&Step, &Why)> {
        self.rows
            .iter()
            .find_map(|row| match (&row.step, &row.state) {
                (Step::Place(_), _) => None,
                (step, State::Ended(Ended::Refused(why))) => Some((step, why)),
                _ => None,
            })
    }

    /// Whether a refused step holds back every step after it. A place that was not deleted holds back
    /// none: the node went before it.
    pub fn blocked(&self) -> bool {
        self.stopped_by().is_some()
    }

    /// Why the step that holds back every step after it was refused.
    pub fn blocked_by(&self) -> Option<&Why> {
        self.stopped_by().map(|(_, why)| why)
    }

    /// Whether it has come to the steps on this computer: what the network had to hear is over, and nothing of it starts
    /// here again.
    pub fn is_taking_off(&self) -> bool {
        let mut here = self.rows.iter().filter(|row| !row.step.on_the_network());
        here.any(|row| row.state != State::Due)
    }

    /// The step `next` answered, marked as running.
    pub fn started(&mut self, at: usize) -> Option<Step> {
        let ready = self.next() == Next::Run(at);
        let row = self.rows.get_mut(at).filter(|_| ready)?;
        row.state = State::Running;
        Some(row.step.clone())
    }

    /// What the step at `at` told while it runs.
    pub fn told(&mut self, at: usize, told: Told) {
        let Some(row) = self.running(at) else {
            return;
        };
        match told {
            Told::Waits(names) => row.state = State::Waits(names),
            Told::LetGo => {
                row.state = State::Running;
                if let Step::Node(workspace) = &row.step {
                    let workspace = workspace.clone();
                    self.let_go.push(workspace);
                }
            }
        }
    }

    pub fn took(&mut self, at: usize, ended: Ended) {
        if let Some(row) = self.running(at) {
            row.state = State::Ended(ended);
        }
    }

    fn running(&mut self, at: usize) -> Option<&mut Row> {
        let row = self.rows.get_mut(at)?;
        matches!(row.state, State::Running | State::Waits(_)).then_some(row)
    }

    /// The person goes on without whom a step waits for: a network that ends without everybody having heard it, or a
    /// node that goes though the network still counts on it.
    pub fn go_on(&mut self) {
        let waits = |row: &Row| matches!(row.state, State::Waits(_));
        if self.rows.iter().any(waits) {
            self.insist();
        }
    }

    /// What the person would leave behind by deleting it on this computer now, whatever holds the walk: a step that
    /// runs, or one that was refused. None where nothing holds it but this computer itself.
    pub fn insistable(&self) -> Option<Risk> {
        let holds = match self.next() {
            Next::Refused => self.stopped_by().map(|(step, _)| step)?,
            Next::Wait => &self.under_way()?.step,
            Next::Confirm | Next::Run(_) | Next::Over => return None,
        };
        let has_a_node = self.plan.node.is_some();
        match holds {
            Step::Links => Some(Risk::LinksStay),
            Step::Tell => Some(Risk::SomebodyUntold),
            Step::Leave if has_a_node => Some(Risk::NetworkStops),
            Step::Leave => Some(Risk::StaysListed),
            Step::Node(workspace) if self.over(workspace) != Over::Anything => {
                Some(Risk::NetworkStops)
            }
            Step::Node(_) => self.blocked().then_some(Risk::NodeStays),
            Step::Place(_) => None,
        }
    }

    /// The person goes on to deleting it here without the step that holds it, for what [`Walk::insistable`] says that
    /// leaves behind and no more: past the links and the telling the node still goes only over the end of its network.
    pub fn insist(&mut self) {
        match self.insistable() {
            None => {}
            Some(Risk::LinksStay) => self.pass(&Step::Links),
            Some(Risk::SomebodyUntold) => self.pass(&Step::Tell),
            Some(Risk::NetworkStops | Risk::StaysListed | Risk::NodeStays) => {
                self.pass_the_network()
            }
        }
    }

    fn pass(&mut self, step: &Step) {
        for row in self.rows.iter_mut().filter(|row| row.step == *step) {
            row.state = State::Ended(passed(&row.state));
        }
    }

    /// The network is asked nothing more, a node its network held goes now, and one that would not go even so is passed.
    fn pass_the_network(&mut self) {
        let nodes_went_over_all: Vec<PathBuf> = (self.rows.iter())
            .filter_map(|row| match &row.step {
                Step::Node(workspace) => Some(workspace),
                Step::Links | Step::Tell | Step::Leave | Step::Place(_) => None,
            })
            .filter(|workspace| self.over(workspace) == Over::Anything)
            .cloned()
            .collect();
        self.insisted = true;
        for row in &mut self.rows {
            let goes_again = match &row.step {
                Step::Links | Step::Tell | Step::Leave => false,
                Step::Node(workspace) => !nodes_went_over_all.contains(workspace),
                Step::Place(_) => continue,
            };
            row.state = match (&row.state, goes_again) {
                (State::Ended(ended), _) if !matches!(ended, Ended::Refused(_)) => continue,
                (State::Due, _) if matches!(row.step, Step::Node(_)) => continue,
                (_, true) => State::Due,
                (stood, false) => State::Ended(passed(stood)),
            };
        }
    }

    /// What taking the node in `workspace` off goes on over now. One its network let go needs no word of it again.
    pub fn over(&self, workspace: &Path) -> Over {
        let is_let_go = self.let_go.iter().any(|node| node == workspace);
        match self.insisted || is_let_go {
            true => Over::Anything,
            false => self.plan.over(workspace),
        }
    }

    /// Whether only this computer's part is left, so trying again asks the network nothing: the person went on without
    /// it, or it let the node go, which is the last thing asked of it and may have ended who could be asked.
    pub fn only_here(&self) -> bool {
        self.insisted || !self.let_go.is_empty()
    }

    /// Every refused step made due again.
    pub fn retry(&mut self) {
        for row in &mut self.rows {
            if refused(row) {
                row.state = State::Due;
            }
        }
    }
}

/// How a step ends that the person goes on without: one that ran may still have done it.
fn passed(stood: &State) -> Ended {
    match stood {
        State::Running | State::Waits(_) => Ended::Unknown,
        State::Due | State::Ended(_) => Ended::Skipped,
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
    if !plan.links().is_empty() {
        steps.push(Step::Links);
    }
    if plan.hears().is_some() {
        steps.push(Step::Tell);
    }
    if let OnChain::Read(standing) = &plan.chain
        && standing.counted == Counted::In
    {
        steps.push(Step::Leave);
    }
    let unsaid = plan.untold.workspaces.iter();
    let unsaid = unsaid
        .map(|unsaid| &unsaid.workspace)
        .filter(|workspace| taken.contains(&workspace.path));
    let nodes = plan.node.iter().chain(unsaid);
    steps.extend(nodes.map(|workspace| Step::Node(workspace.path.clone())));
    let places = plan.places.iter().map(|place| place.what.clone());
    steps.extend(places.map(Step::Place));
    steps
}

/// One step of `walk` run to where it ends. `tells` hears what [`Walk::told`] takes.
pub async fn run(
    step: &Step,
    walk: &Walk,
    computer: &dyn Computer,
    reach: Result<&Reach<'_>, Phrase>,
    tells: Tells,
) -> Ended {
    let done = done(step, walk, computer, reach, tells).await;
    done.unwrap_or_else(Ended::Refused)
}

async fn done(
    step: &Step,
    walk: &Walk,
    computer: &dyn Computer,
    reach: Result<&Reach<'_>, Phrase>,
    tells: Tells,
) -> Result<Ended, Why> {
    let plan = &walk.plan;
    match step {
        Step::Links => {
            let reach = reach?;
            let reached = chain::reached(&reach.node, &plan.network).await?;
            chain::closed(reach, &reached, &tells).await
        }
        Step::Tell => {
            let reach = reach?;
            let reached = chain::reached(&reach.node, &plan.network).await?;
            chain::told(reach, &reached, &tells).await
        }
        Step::Leave => {
            let node = plan.node.as_ref().map(|node| node.path.clone());
            computer.leave(&plan.network, node).await?;
            Ok(Ended::Done)
        }
        Step::Node(workspace) => {
            let over = walk.over(workspace);
            computer.take_off(workspace.clone(), over, tells).await
        }
        Step::Place(what) => computer.remove(what.clone()).await,
    }
}
