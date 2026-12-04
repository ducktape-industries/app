//! Ending a network as stateless steps: a plan read without changing anything, then each step
//! the app calls in order, answering how each thing it touched ended.

mod chain;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

pub use chain::{
    Delivery, Reached, ask_peer, close_link, close_when_delivered, delivery, remove_model,
};
pub use ducktape_founding::{Host, Node};

/// A chain told apart from another of its name by the time it was founded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    pub name: String,
    pub founded: u64,
}

/// How one thing a step touched ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It is gone now, by this step.
    Done,
    /// It was not there to begin with.
    Gone,
    /// It is still there, for this reason.
    Refused(String),
}

/// The node workspace this computer keeps, with the chain its descriptor names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub path: PathBuf,
    pub chain: Option<Chain>,
    pub bytes: u64,
}

/// One thing on this computer the plan deletes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// The node's workspace, with its keys and blocks.
    Workspace(PathBuf),
    /// The network's key folder.
    Keys(PathBuf),
    /// One of the app's folders for the network's profile.
    Profile(PathBuf),
    /// The device key the OS keeps for the key folder of this name, in every store it may sit in.
    DeviceKey(String),
}

/// One thing on this computer, whether it is there and how many bytes it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub what: What,
    pub present: bool,
    pub bytes: u64,
}

/// What this computer does for the steps: the node workspace read, the network's places found,
/// the node taken out of the validators and off the service manager, and a place deleted.
pub trait Computer: Send + Sync {
    fn workspace(&self) -> rt::Fut<'static, Result<Option<Workspace>, String>>;
    fn profile(&self) -> Option<String>;
    fn places(
        &self,
        chain: &Chain,
        profile: Option<&str>,
    ) -> rt::Fut<'static, Result<Vec<Place>, String>>;
    fn leave(&self) -> rt::Fut<'static, Result<(), String>>;
    fn stop_node(&self) -> rt::Fut<'static, Result<(), String>>;
    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, String>>;
}

/// A model account, by the provider and name the model program keys it by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Model {
    pub provider: String,
    pub name: String,
}

/// A link of the network to another, as crosspond keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub id: u64,
    pub name: String,
    pub confirmed: bool,
}

/// What the network's chain holds of this computer's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub reached: Reached,
    pub validators: usize,
    pub validating: bool,
    pub links: Vec<Link>,
    pub models: Vec<Model>,
}

impl Standing {
    pub fn ends_network(&self) -> bool {
        let alone = self.validators == 1;
        self.validating && alone
    }

    pub fn leaves(&self) -> bool {
        let others = self.validators > 1;
        self.validating && others
    }
}

/// The chain's part of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnChain {
    /// The workspace holds no network yet: nothing on a chain to undo.
    Unmade,
    /// No node of this computer runs the network: only this computer's files go.
    Elsewhere,
    /// The node did not answer, so what the chain holds is not known.
    Unreadable(String),
    Read(Standing),
}

/// Everything ending a network here touches, read before anything changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub ends: Option<Chain>,
    pub chain: OnChain,
    pub node: Option<Workspace>,
    pub places: Vec<Place>,
}

/// What the person confirmed: the plan, and with it, where the chain could not be read, that its
/// steps stay undone once the keys that could do them are gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Consent {
    Plan,
    PlanWithChainUndone,
}

pub async fn plan(
    computer: &dyn Computer,
    node: Option<&Node<'_>>,
    me: u64,
    chain: Option<Chain>,
    profile: Option<String>,
) -> Result<Plan, String> {
    let workspace = computer.workspace().await?;
    let asked_for = chain.is_some();
    let held = workspace
        .as_ref()
        .and_then(|workspace| workspace.chain.clone());
    let chain = chain.or_else(|| held.clone());
    let node_runs_it = match (&workspace, asked_for) {
        (Some(_), false) => true,
        (Some(_), true) => held == chain,
        (None, _) => false,
    };
    let places = match &chain {
        Some(chain) => computer.places(chain, profile.as_deref()).await?,
        None => Vec::new(),
    };
    let on_chain = match (node_runs_it, &chain, node) {
        (false, _, _) => OnChain::Elsewhere,
        (true, None, _) => OnChain::Unmade,
        (true, Some(_), None) => {
            OnChain::Unreadable("The node on this computer does not answer.".to_owned())
        }
        (true, Some(_), Some(node)) => {
            let read = match chain::reach(node).await {
                Ok(reached) => chain::standing(node, reached, me).await,
                Err(error) => Err(error),
            };
            match read {
                Ok(standing) => OnChain::Read(standing),
                Err(error) => OnChain::Unreadable(error),
            }
        }
    };
    let node = workspace.filter(|_| node_runs_it);
    Ok(Plan {
        ends: chain,
        chain: on_chain,
        node,
        places,
    })
}

pub async fn leave(computer: &dyn Computer, plan: &Plan) -> Ended {
    let leaves = match &plan.chain {
        OnChain::Read(standing) => standing.leaves(),
        _ => false,
    };
    if !leaves {
        return Ended::Gone;
    }
    match computer.leave().await {
        Ok(()) => Ended::Done,
        Err(error) => Ended::Refused(error),
    }
}

pub async fn stop_node(computer: &dyn Computer, plan: &Plan) -> Ended {
    if plan.node.is_none() {
        return Ended::Gone;
    }
    match computer.stop_node().await {
        Ok(()) => Ended::Done,
        Err(error) => Ended::Refused(error),
    }
}

pub fn deleted_in_order(plan: &Plan) -> Vec<What> {
    let workspace = plan
        .node
        .iter()
        .map(|workspace| What::Workspace(workspace.path.clone()));
    let profile_last = |place: &&Place| matches!(place.what, What::Profile(_));
    let firsts = plan.places.iter().filter(|place| !profile_last(place));
    let lasts = plan.places.iter().filter(profile_last);
    let places = firsts.chain(lasts).map(|place| place.what.clone());
    workspace.chain(places).collect()
}

pub async fn remove_local(
    computer: &dyn Computer,
    plan: &Plan,
    consent: Consent,
) -> Result<Vec<(What, Ended)>, String> {
    let unread = matches!(plan.chain, OnChain::Unreadable(_));
    let undone_confirmed = consent == Consent::PlanWithChainUndone;
    let unconfirmed = unread && !undone_confirmed;
    if unconfirmed {
        return Err("The chain was not read: confirm that its steps stay undone first.".to_owned());
    }
    let mut ended = Vec::new();
    for what in deleted_in_order(plan) {
        let outcome = match computer.remove(what.clone()).await {
            Ok(outcome) => outcome,
            Err(error) => Ended::Refused(error),
        };
        ended.push((what, outcome));
    }
    Ok(ended)
}
