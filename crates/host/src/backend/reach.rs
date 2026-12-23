//! This device's reach to each node it holds access info for (`ducktape_reach`): one for the app,
//! its halo key under the app's data, each node reached by its URL with this device's proof while its
//! access info is held, and how far each has come. A test's nodes are its own thread's, as its
//! records are.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

pub use ducktape_reach::Reaching;
use ducktape_reach::{Node, Reach, Unmet};
use node_seal::reach::{Pass, Proof, VOUCHED};
use tokio::sync::watch;

use super::HeldAccess;

struct Tended {
    pass: Pass,
    proof: Option<Vec<u8>>,
    reaching: watch::Receiver<Reaching>,
}

fn reach() -> Option<&'static Reach> {
    static REACH: OnceLock<Option<Reach>> = OnceLock::new();
    let started = REACH.get_or_init(|| {
        let dirs = super::dirs();
        Reach::start(&dirs.data.join("reach"))
            .inspect_err(|error| tracing::warn!(%error, "this device's reach did not start"))
            .ok()
    });
    started.as_ref()
}

type Table = Mutex<HashMap<String, Tended>>;

#[cfg(not(any(test, feature = "test-support")))]
fn table() -> &'static Table {
    static TENDED: OnceLock<Table> = OnceLock::new();
    TENDED.get_or_init(Table::default)
}

#[cfg(any(test, feature = "test-support"))]
fn table() -> &'static Table {
    thread_local! {
        static TENDED: &'static Table = Box::leak(Box::<Table>::default());
    }
    TENDED.with(|tended| *tended)
}

fn tended() -> MutexGuard<'static, HashMap<String, Tended>> {
    table()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Reaches each node `held` names as it is held now, and lets go of every other.
pub fn tend(held: &[HeldAccess]) {
    let mut tended = tended();
    let nothing_to_tend = held.is_empty() && tended.is_empty();
    if nothing_to_tend {
        return;
    }
    let Some(reach) = reach() else {
        return;
    };
    tended.retain(|url, _| {
        let still_held = held.iter().any(|node| node.url == *url);
        if !still_held {
            reach.release(url);
        }
        still_held
    });
    for node in held {
        let unchanged = tended
            .get(&node.url)
            .is_some_and(|was| was.pass == node.pass && was.proof == node.proof);
        if unchanged {
            continue;
        }
        let now = Tended {
            pass: node.pass.clone(),
            proof: node.proof.clone(),
            reaching: sought(reach, &node.url, &node.pass, node.proof.as_deref()),
        };
        tended.insert(node.url.clone(), now);
    }
}

fn sought(
    reach: &Reach,
    url: &str,
    pass: &Pass,
    proof: Option<&[u8]>,
) -> watch::Receiver<Reaching> {
    let invited = || pass.invited(&reach.key()).map(|proof| proof.write());
    reach.reach(Node {
        base: url.to_owned(),
        access: pass.signed.access.clone(),
        proof: invited().or_else(|| proof.map(Vec::from)),
    })
}

/// Reaches the node at `url` from the start, as each attempt does, unless its link is open: what the
/// last attempt learned may be of another network, or of a permission not given yet.
pub fn renew(url: &str) {
    let mut tended = tended();
    let Some(was) = tended.get_mut(url) else {
        return;
    };
    let linked = *was.reaching.borrow() == Reaching::Linked;
    if linked {
        return;
    }
    if let Some(reach) = reach() {
        was.reaching = sought(reach, url, &was.pass, was.proof.as_deref());
    }
}

/// How far this device has come reaching the node at `url`; none while it holds no access info.
pub fn reaching(url: &str) -> Option<watch::Receiver<Reaching>> {
    tended().get(url).map(|tended| tended.reaching.clone())
}

/// This device's proof for `node`'s halo: `signer`, the account key seated on its network, vouching
/// for this device's halo key.
pub async fn vouched(signer: &dyn noded_client::Signer, node: &[u8; 32]) -> Option<Vec<u8>> {
    let halo = reach()?.key();
    let vouched = Proof::vouched(node, &halo);
    let signature = signer.sign(VOUCHED, &vouched).await.ok()?;
    let proof = Proof::Account {
        scheme: signer.scheme(),
        key: signer.public_key(),
        signature,
    };
    Some(proof.write())
}

/// What a person reads of `reaching`: each coordinator's step that failed, and only what that
/// coordinator said (spec page 1795990001); nothing while the node is sought or linked.
pub fn unreached(reaching: &Reaching) -> String {
    match reaching {
        Reaching::Seeking | Reaching::Linked => String::new(),
        Reaching::Unstarted(why) => {
            format!("This device could not start reaching nodes from anywhere: {why}.")
        }
        Reaching::Unmet(steps) => {
            let said = steps.iter().map(|(at, unmet)| match unmet {
                Unmet::Unreached => format!("Could not reach {at}."),
                Unmet::Unlinked => {
                    format!("{at} answered, but this node's key is not linked to it now.")
                }
                Unmet::Undialed { inside } => {
                    let why = shut(*inside);
                    format!("{at} introduced this device, but no direct link opened. {why}")
                }
            });
            said.collect::<Vec<_>>().join(" ")
        }
    }
}

/// What may keep a direct link shut: this app's own permission where an address `inside` this
/// device's network was dialed and the system asks for one, else either end's network.
fn shut(inside: bool) -> String {
    let facts = crate::contract::os().facts();
    match facts.local_network_page.filter(|_| inside) {
        Some(page) => format!("If Local Network is off for Ducktape, turn it on in {page}."),
        None => format!(
            "This {}'s network or the node's may not allow one.",
            facts.device_noun
        ),
    }
}
