//! Ending a network on this computer: a plan read without changing anything, then a walk through its
//! steps in the one order that lets the others go on. Nothing is stopped or deleted until the network
//! let this computer's node go, unless the person deletes it here anyway, which no answer can refuse.

mod chain;
#[cfg(test)]
mod ending_tests;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;
mod walk;
#[cfg(test)]
mod walk_tests;

use std::path::PathBuf;

use ducktape_locale::{Phrase, Tongue};

pub use chain::{Delivery, Epochs, Reached, close_link, close_when_delivered};
pub use noded_client::programs::{Host, Node, Unanswered};
pub use walk::{Held, Next, Reach, Row, State, Step, Walk, run, unfounded};

/// A chain told apart from another of its name by its genesis block, which a founding that stopped
/// before one has none of, and otherwise by the time it was founded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chain {
    pub name: String,
    pub founded: u64,
    pub genesis: Option<[u8; 32]>,
}

/// How one thing a step touched ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It is gone now, by this step.
    Done,
    /// It was not there to begin with.
    Gone,
    /// The person went on without knowing whether it ended.
    Unknown,
    /// The person went on without it, so it was not done.
    Skipped,
    /// It is still there, for this reason.
    Refused(Why),
}

/// Why a reading failed or a step was refused, as far as the person can act on it. What the node, the
/// network or the OS said of it is the log's: only this reaches a screen, and it holds none of that.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The app is connected to this other network, so this one was not asked.
    ConnectedTo(String),
    /// The node is a member beside others now, so it has to leave first.
    LeavesFirst,
    /// The epoch the node sits in is still open.
    StillCounted,
    /// The vote to close the link is counted, and waits for the other validators.
    OthersDecide,
    /// This computer does not let the app delete it.
    NotAllowed,
    /// The op was sent, and nothing tells whether it ran: trying again reads what the network holds.
    InDoubt,
    /// None of these; the log has what was said.
    Logged,
}

impl From<String> for Why {
    fn from(said: String) -> Why {
        tracing::warn!(target: "ducktape::teardown", "{said}");
        Why::Logged
    }
}

impl From<Unanswered> for Why {
    fn from(unanswered: Unanswered) -> Why {
        let in_doubt = unanswered == Unanswered::InDoubt;
        let logged = Why::from(unanswered.logged());
        match in_doubt {
            true => Why::InDoubt,
            false => logged,
        }
    }
}

impl From<Phrase> for Why {
    fn from(said: Phrase) -> Why {
        Why::from(said.of(Tongue::English).to_string())
    }
}

impl From<&str> for Why {
    fn from(said: &str) -> Why {
        Why::from(said.to_owned())
    }
}

/// The node workspace this computer keeps for one chain, the one that holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub path: PathBuf,
    /// What deleting it frees.
    pub bytes: u64,
    /// It is its person's own folder, whose node the app only took over: the node is let go and the folder stays.
    pub stays: bool,
}

impl Workspace {
    /// What takes it off this computer.
    pub fn what(&self) -> What {
        let path = self.path.clone();
        match self.stays {
            true => What::LetGo(path),
            false => What::Workspace(path),
        }
    }
}

/// Which node workspace this computer keeps for a chain, as each workspace says what it holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Found {
    /// None.
    #[default]
    Nowhere,
    /// The one that holds it.
    Here(PathBuf),
    /// None that says what it holds has it, and these cannot say, each for its reason.
    Unsaid(Vec<(PathBuf, Phrase)>),
}

impl Found {
    pub fn here(&self) -> Option<PathBuf> {
        match self {
            Found::Here(path) => Some(path.clone()),
            Found::Nowhere | Found::Unsaid(_) => None,
        }
    }
}

/// A node workspace that cannot say what it holds, so it may be this network or another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsaid {
    pub workspace: Workspace,
    pub why: Why,
}

/// What this computer could not tell while the plan was read; none of it keeps the rest from going.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Untold {
    /// The workspaces that may be this network's, each going only where the person says so.
    pub workspaces: Vec<Unsaid>,
    /// Why each place that could not be looked up stays.
    pub places: Vec<Why>,
}

/// One thing on this computer the plan deletes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// The node's workspace, with its keys and blocks.
    Workspace(PathBuf),
    /// That the app runs the node in this folder, which stays with all it holds.
    LetGo(PathBuf),
    /// The network's key folder.
    Keys(PathBuf),
    /// The device key the OS keeps for the key folder of this name, in every store it may sit in.
    DeviceKey(String),
    Halo(PathBuf),
}

/// One thing on this computer, whether it is there and how many bytes it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub what: What,
    pub present: bool,
    pub bytes: u64,
}

/// What this computer does for the steps: the node workspace that holds a chain, by what it says
/// alone, that workspace with its size and whether it stays, the key its node signs with, the network's places,
/// each found or why not, the node in a workspace taken out of the network and off the service
/// manager, and a place deleted.
pub trait Computer: Send + Sync {
    fn workspace(&self, chain: &Chain) -> rt::Fut<'static, Result<Found, Phrase>>;
    fn sized(&self, workspace: PathBuf) -> rt::Fut<'static, Workspace>;
    fn node_key(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Vec<u8>, Phrase>>;
    fn places(&self, chain: &Chain) -> rt::Fut<'static, Vec<Result<Place, Phrase>>>;
    fn leave(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>>;
    fn stop_node(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>>;
    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, Why>>;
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

/// What the network counts this computer's node as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seat {
    /// Nothing: it is no member, and the epoch holds none of it.
    None,
    /// Its one validator, so the network ends with it.
    Alone,
    /// A member beside others, a validator or a resident, so it leaves before it stops.
    Member,
    /// No member any more, in an epoch that still counts it until it closes.
    Leaving,
}

/// What the network's chain holds of this computer's. The links and the models are each read alone,
/// so one that does not read hides neither the other nor the seat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub reached: Reached,
    pub node_key: Vec<u8>,
    pub seat: Seat,
    /// The links ending the network closes; none are read where the network goes on.
    pub links: Result<Vec<Link>, Why>,
    pub models: Result<Vec<Model>, Why>,
}

impl Standing {
    pub fn ends_network(&self) -> bool {
        self.seat == Seat::Alone
    }

    pub fn leaves(&self) -> bool {
        self.seat == Seat::Member
    }

    fn hands_over(&self) -> bool {
        matches!(self.seat, Seat::Member | Seat::Leaving)
    }

    /// Whether the network may no longer hear this node, or tell it another block.
    fn cut_off(&self) -> bool {
        matches!(self.seat, Seat::None | Seat::Leaving)
    }

    fn unread(&self) -> bool {
        self.links.is_err() || self.models.is_err()
    }
}

/// The chain's part of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnChain {
    /// No node kept here names the network: only this computer's files go. One that names none may
    /// still be its own, and is in [`Untold`].
    Elsewhere,
    /// The node kept here for it holds no chain yet, so nothing waits on it.
    Unstarted,
    /// The node's seat did not read, so whether the network waits on it is not known.
    Unreadable(Why),
    Read(Standing),
}

/// What losing the keys this computer keeps does to the account they act as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountKeys {
    /// No account goes on needing them: they act as none, or the network ends with them.
    Unneeded,
    /// The account has another key.
    Others,
    /// The account has no other key, so nobody can use it again.
    Only,
    /// The account did not read, for this reason.
    Unread(Why),
}

/// What ending a network here does, which names the action that does it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// A node of this computer runs it: the node stops and goes, and a sole validator ends it.
    Node,
    /// A node of this computer is a member beside others: it leaves, and the rest go on.
    Member,
    /// No node kept here names it: this computer's key folder, device key and halo there go.
    Keys,
}

/// Everything ending a network here touches, read before anything changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub chain: OnChain,
    pub account: AccountKeys,
    pub node: Option<Workspace>,
    pub places: Vec<Place>,
    pub untold: Untold,
}

impl Plan {
    fn unfounded(workspace: Option<PathBuf>) -> Plan {
        Plan {
            chain: OnChain::Unstarted,
            account: AccountKeys::Unneeded,
            node: workspace.map(|path| Workspace {
                path,
                bytes: 0,
                stays: false,
            }),
            places: Vec::new(),
            untold: Untold::default(),
        }
    }

    pub fn ending(&self) -> Ending {
        match &self.chain {
            OnChain::Elsewhere => Ending::Keys,
            OnChain::Read(standing) if standing.hands_over() => Ending::Member,
            OnChain::Read(_) | OnChain::Unreadable(_) | OnChain::Unstarted => Ending::Node,
        }
    }

    /// Whether a part of the chain did not read, so a step on it stays undone.
    pub fn unread(&self) -> bool {
        match &self.chain {
            OnChain::Unreadable(_) => true,
            OnChain::Read(standing) => standing.unread(),
            OnChain::Elsewhere | OnChain::Unstarted => false,
        }
    }
}

/// The network as the plan reads it: the node asked and the keys this computer keeps for it, in hex,
/// or why none can be asked.
pub type Asked<'a> = Result<(&'a Reach<'a>, &'a [String]), Phrase>;

/// The plan of ending `chain` here. `kept` is the workspace a founding keeps for it, which
/// says it holds no network before its genesis.
pub async fn plan(
    computer: &dyn Computer,
    asked: Asked<'_>,
    chain: &Chain,
    kept: Option<PathBuf>,
) -> Result<Plan, Why> {
    let mut untold = Untold::default();
    let (path, unasked) = match (computer.workspace(chain).await?, kept) {
        (Found::Here(path), _) => (Some(path), None),
        (Found::Nowhere, None) => (None, None),
        (Found::Nowhere, Some(kept)) => (Some(kept), Some(OnChain::Unstarted)),
        (Found::Unsaid(unsaid), Some(kept)) => {
            let damaged = unsaid.into_iter().find(|(path, _)| *path == kept);
            let unread = damaged.map(|(_, why)| OnChain::Unreadable(why.into()));
            (Some(kept), Some(unread.unwrap_or(OnChain::Unstarted)))
        }
        (Found::Unsaid(unsaid), None) => {
            for (path, why) in unsaid {
                let workspace = computer.sized(path).await;
                let why = why.into();
                untold.workspaces.push(Unsaid { workspace, why });
            }
            (None, None)
        }
    };
    let node = match path {
        Some(path) => Some(computer.sized(path).await),
        None => None,
    };
    let mut places = Vec::new();
    for place in computer.places(chain).await {
        match place {
            Ok(place) => places.push(place),
            Err(why) => untold.places.push(why.into()),
        }
    }
    let on_chain = match (&node, unasked) {
        (_, Some(unasked)) => unasked,
        (None, None) => OnChain::Elsewhere,
        (Some(workspace), None) => match read(computer, &asked, chain, workspace).await {
            Ok(standing) => OnChain::Read(standing),
            Err(why) => OnChain::Unreadable(why),
        },
    };
    let keys = |place: &Place| matches!(place.what, What::Keys(_) | What::DeviceKey(_));
    let loses_keys = places.iter().any(keys);
    let goes_on = match &on_chain {
        OnChain::Unstarted => false,
        OnChain::Read(standing) => !standing.ends_network(),
        OnChain::Elsewhere | OnChain::Unreadable(_) => true,
    };
    let account = match loses_keys && goes_on {
        true => account(asked, chain).await,
        false => AccountKeys::Unneeded,
    };
    Ok(Plan {
        chain: on_chain,
        account,
        node,
        places,
        untold,
    })
}

async fn read(
    computer: &dyn Computer,
    asked: &Asked<'_>,
    chain: &Chain,
    workspace: &Workspace,
) -> Result<Standing, Why> {
    let (reach, _) = asked.as_ref().map_err(Clone::clone)?;
    let node_key = computer.node_key(workspace.path.clone()).await?;
    let reached = chain::reach(&reach.node, chain).await?;
    chain::standing(reach, reached, node_key).await
}

async fn account(asked: Asked<'_>, chain: &Chain) -> AccountKeys {
    let read = async {
        let (reach, kept) = asked?;
        let reached = chain::reach(&reach.node, chain).await?;
        chain::account_keys(&reach.node, &reached, kept).await
    };
    read.await.unwrap_or_else(AccountKeys::Unread)
}

pub async fn ending_as_this_computer_tells(
    computer: &dyn Computer,
    chain: &Chain,
) -> Result<Ending, Phrase> {
    let ending = match computer.workspace(chain).await? {
        Found::Here(_) => Ending::Node,
        Found::Nowhere | Found::Unsaid(_) => Ending::Keys,
    };
    Ok(ending)
}
