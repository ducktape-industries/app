//! This device's reach to each node it holds access info for (`ducktape_reach`): one for the app,
//! its halo key under the app's data and its sockets in the private runtime folder, each node reached
//! by its URL with this device's proof while its access info is held, and how far each has come.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use ducktape_reach::{Node, Reach, Reaching, Unmet};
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
        let keys = dirs.data.join("reach");
        let sockets = dirs.runtime.join("reach");
        Reach::start(&keys, &sockets)
            .inspect_err(|error| tracing::warn!(%error, "this device's reach did not start"))
            .ok()
    });
    started.as_ref()
}

fn tended() -> std::sync::MutexGuard<'static, HashMap<String, Tended>> {
    static TENDED: OnceLock<Mutex<HashMap<String, Tended>>> = OnceLock::new();
    let tended = TENDED.get_or_init(Mutex::default);
    tended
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
        let invited = || node.pass.invited(&reach.key()).map(|proof| proof.write());
        let reaching = reach.reach(Node {
            base: node.url.clone(),
            access: node.pass.signed.access.clone(),
            proof: invited().or_else(|| node.proof.clone()),
        });
        let now = Tended {
            pass: node.pass.clone(),
            proof: node.proof.clone(),
            reaching,
        };
        tended.insert(node.url.clone(), now);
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
                Unmet::Undialed => {
                    format!("{at} introduced this device, but no direct link opened.")
                }
            });
            said.collect::<Vec<_>>().join(" ")
        }
    }
}
