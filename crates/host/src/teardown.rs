//! Ending a network on this computer, as the screen that ends it shows it: a plan read without changing anything, then a
//! walk through its steps in the one order that lets the others go on. The network takes the computer out by one frame,
//! whose programs each clear what they kept of it, and core takes the node off the computer, so what is left to say here
//! is their order, what the person is told before they confirm, and the way past a step that waits or was refused.

mod chain;
#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;
mod walk;
#[cfg(test)]
mod walk_tests;

use std::path::{Path, PathBuf};

use ducktape_locale::Phrase;
use futures::channel::mpsc::UnboundedSender;
use noded_client::programs::Unanswered;

pub use chain::{Blocks, Reach, taken_back};
pub use walk::{Next, Risk, Row, State, Step, Walk, run};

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
    /// The computer is one of the network's again, so it has to leave first.
    LeavesFirst,
    /// Every other validator left since the plan was read, so the network would end with this node.
    LastNow,
    /// The halo the app runs here for the network does not run, so the network could not be asked by its key.
    HaloOff,
    /// That halo runs and has no link to the network, so nobody answers what it is asked.
    HaloAway,
    /// This computer does not let the app delete it.
    NotAllowed,
    /// The vote was cast, and the others who run the network have yet to cast theirs.
    OthersApprove,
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
        Why::from(said.english().to_string())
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
    /// It is its person's own folder, whose node the app only took over: the node stops and the folder stays.
    pub stays: bool,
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

/// One of the app's own places on this computer that the plan deletes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// The network's key folder.
    Keys(PathBuf),
    /// The device key the OS keeps for the key folder of this name, in every store it may sit in.
    DeviceKey(String),
    /// The workspace of the halo the app runs here for the network.
    Halo(PathBuf),
}

/// One thing on this computer, whether it is there and how many bytes it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub what: What,
    pub present: bool,
    pub bytes: u64,
}

/// What the network counts this computer as, by its node or by the halo the app runs here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counted {
    /// Nothing: it may go.
    Out,
    /// Its last validator, so the network ends with it.
    Last,
    /// One of its computers, so it is taken out first.
    In,
    /// Out, in an epoch that still counts it until it closes.
    Awaited,
}

/// What taking a node off this computer goes on over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// Nothing: the network has let the computer go.
    Nothing,
    /// The end of the network the node is the last validator of.
    ItsNetwork,
    /// Whatever the network says, and where nobody can ask it.
    Anything,
}

/// What a step tells while it runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// It waits for these, by name, or for the network itself where there are none; told each time it looks again.
    Waits(Vec<String>),
    /// The network let the step's node go, so what is left of the step is this computer's alone.
    LetGo,
}

/// Hears what a step tells while it runs.
pub type Tells = UnboundedSender<Told>;

/// What this computer does for the steps: the node workspace that holds a chain, by what it says alone, that workspace
/// with its size and whether it stays, the app's own places for the network, each found or why not, what the network
/// counts the computer as, and each thing taken out, off or away. `node` is the workspace of the node kept here for the
/// network, where there is one.
pub trait Computer: Send + Sync {
    fn workspace(&self, network: &Chain) -> rt::Fut<'static, Result<Found, Phrase>>;
    fn sized(&self, workspace: PathBuf) -> rt::Fut<'static, Workspace>;
    fn places(&self, network: &Chain) -> rt::Fut<'static, Vec<Result<Place, Phrase>>>;
    fn counted(
        &self,
        network: &Chain,
        node: Option<PathBuf>,
    ) -> rt::Fut<'static, Result<Counted, Why>>;
    /// The computer taken out of the network by its own keys, whichever the network holds.
    fn leave(&self, network: &Chain, node: Option<PathBuf>) -> rt::Fut<'static, Result<(), Why>>;
    /// The node stopped, off the service manager, and its files deleted where they do not stay, once its network goes
    /// on without it, which it tells before any of that.
    fn take_off(
        &self,
        node: PathBuf,
        over: Over,
        tells: Tells,
    ) -> rt::Fut<'static, Result<Ended, Why>>;
    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, Why>>;
}

/// A link of the network to another, as crosspond keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub id: u64,
    pub name: String,
    /// It is closed here, and the other end has not proven that it closed too.
    pub closed: bool,
}

/// What the network holds of this computer's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub counted: Counted,
    /// The links that end with the network; none are read where it goes on.
    pub links: Result<Vec<Link>, Why>,
    pub hears: Result<Option<Hears>, Why>,
}

/// Whom a network that ends tells of it, beside who ends it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hears {
    /// The first few of its people by name, none where they did not read, and how many more there are.
    People { named: Vec<String>, more: u64 },
    /// Nobody else is in it, and whoever ends it is on it from other devices too.
    OwnDevices,
}

/// The network's part of a plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnChain {
    /// Neither a node nor a halo kept here is of the network: only this computer's keys go. A node that names no
    /// network may still be its own, and is in [`Untold`].
    Elsewhere,
    /// The node kept here for it holds no chain yet, so nothing waits on it.
    Unstarted,
    /// What the network counts the computer as did not read.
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
    /// A node of this computer runs it: the node stops and goes, and the last validator ends it.
    Node,
    /// This computer is one of the network's: it goes, and the rest go on.
    Member,
    /// Nothing here is of it but keys: only this computer's key folder and device key go.
    Keys,
}

/// Everything ending a network here touches, read before anything changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub network: Chain,
    pub chain: OnChain,
    pub account: AccountKeys,
    pub node: Option<Workspace>,
    pub places: Vec<Place>,
    pub untold: Untold,
}

impl Plan {
    pub fn ending(&self) -> Ending {
        let has_a_node = self.node.is_some();
        match &self.chain {
            OnChain::Elsewhere => Ending::Keys,
            OnChain::Unstarted => Ending::Node,
            OnChain::Unreadable(_) if has_a_node => Ending::Node,
            OnChain::Unreadable(_) => Ending::Member,
            OnChain::Read(standing) => match standing.counted {
                Counted::Last => Ending::Node,
                Counted::Out | Counted::In | Counted::Awaited => Ending::Member,
            },
        }
    }

    /// Whether a part of the network did not read, so a step on it stays undone.
    pub fn unread(&self) -> bool {
        match &self.chain {
            OnChain::Unreadable(_) => true,
            OnChain::Read(standing) => standing.links.is_err(),
            OnChain::Elsewhere | OnChain::Unstarted => false,
        }
    }

    pub fn hears(&self) -> Option<&Hears> {
        match &self.chain {
            OnChain::Read(standing) => standing.hears.as_ref().ok()?.as_ref(),
            OnChain::Elsewhere | OnChain::Unstarted | OnChain::Unreadable(_) => None,
        }
    }

    pub fn leaves_all_untold(&self) -> bool {
        match &self.chain {
            OnChain::Read(standing) => standing.hears.is_err(),
            OnChain::Elsewhere | OnChain::Unstarted | OnChain::Unreadable(_) => false,
        }
    }

    /// The links that end with the network.
    pub fn links(&self) -> &[Link] {
        match &self.chain {
            OnChain::Read(standing) => standing.links.as_deref().unwrap_or_default(),
            OnChain::Elsewhere | OnChain::Unstarted | OnChain::Unreadable(_) => &[],
        }
    }

    /// What taking the node in `workspace` off goes on over, so far as the plan read it. A node that names no network
    /// goes over anything, since nobody can be asked of it.
    fn over(&self, workspace: &Path) -> Over {
        let is_its_node = self
            .node
            .as_ref()
            .is_some_and(|node| node.path == workspace);
        match &self.chain {
            OnChain::Read(standing) if is_its_node => match standing.counted {
                Counted::Last => Over::ItsNetwork,
                Counted::Out | Counted::In | Counted::Awaited => Over::Nothing,
            },
            _ => Over::Anything,
        }
    }
}

/// The network as the plan reads it: the node the app reaches it by and the keys this computer keeps for it, in hex, or
/// why none can be asked.
pub type Asked<'a> = Result<(&'a Reach<'a>, &'a [String]), Phrase>;

/// The plan of ending `network` here. `kept` is the workspace a founding keeps for it, which says it holds no network
/// before its genesis.
pub async fn plan(
    computer: &dyn Computer,
    asked: Asked<'_>,
    network: &Chain,
    kept: Option<PathBuf>,
) -> Result<Plan, Why> {
    let mut untold = Untold::default();
    let (path, unasked) = match (computer.workspace(network).await?, kept) {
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
    for place in computer.places(network).await {
        match place {
            Ok(place) => places.push(place),
            Err(why) => untold.places.push(why.into()),
        }
    }
    let is_of_it = node.is_some() || has_a_halo(&places);
    let on_chain = match unasked {
        Some(unasked) => unasked,
        None if is_of_it => {
            let node = node.as_ref().map(|node| node.path.clone());
            match computer.counted(network, node).await {
                Ok(counted) => OnChain::Read(standing(&asked, network, counted).await),
                Err(why) => OnChain::Unreadable(why),
            }
        }
        None => OnChain::Elsewhere,
    };
    let is_a_key = |place: &Place| matches!(place.what, What::Keys(_) | What::DeviceKey(_));
    let loses_keys = places.iter().any(is_a_key);
    let goes_on = match &on_chain {
        OnChain::Unstarted => false,
        OnChain::Read(standing) => standing.counted != Counted::Last,
        OnChain::Elsewhere | OnChain::Unreadable(_) => true,
    };
    let account = match loses_keys && goes_on {
        true => account(asked, network).await,
        false => AccountKeys::Unneeded,
    };
    Ok(Plan {
        network: network.clone(),
        chain: on_chain,
        account,
        node,
        places,
        untold,
    })
}

async fn standing(asked: &Asked<'_>, network: &Chain, counted: Counted) -> Standing {
    if counted != Counted::Last {
        return Standing {
            counted,
            links: Ok(Vec::new()),
            hears: Ok(None),
        };
    }
    let reached = async {
        let (reach, kept) = asked.as_ref().map_err(Clone::clone)?;
        let reached = chain::reached(&reach.node, network).await?;
        Ok::<_, Why>((&reach.node, reached, kept))
    };
    let (links, hears) = match reached.await {
        Ok((node, reached, kept)) => (
            chain::links_of(node, &reached).await,
            Ok(chain::hears_of(node, &reached, kept).await),
        ),
        Err(why) => (Err(why.clone()), Err(why)),
    };
    Standing {
        counted,
        links,
        hears,
    }
}

async fn account(asked: Asked<'_>, network: &Chain) -> AccountKeys {
    let read = async {
        let (reach, kept) = asked?;
        let reached = chain::reached(&reach.node, network).await?;
        chain::account_keys(&reach.node, &reached, kept).await
    };
    read.await.unwrap_or_else(AccountKeys::Unread)
}

fn has_a_halo(places: &[Place]) -> bool {
    places
        .iter()
        .any(|place| matches!(place.what, What::Halo(_)))
}

/// What ending `network` here does, as this computer tells it before any plan.
pub async fn ending_as_this_computer_tells(
    computer: &dyn Computer,
    network: &Chain,
) -> Result<Ending, Phrase> {
    if let Found::Here(_) = computer.workspace(network).await? {
        return Ok(Ending::Node);
    }
    let places = computer.places(network).await;
    let places: Vec<Place> = places.into_iter().flatten().collect();
    Ok(match has_a_halo(&places) {
        true => Ending::Member,
        false => Ending::Keys,
    })
}
