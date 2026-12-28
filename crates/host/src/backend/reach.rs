//! This device's reach to each node it holds access info for (`ducktape_reach`): one for the app,
//! its halo key under the app's data, each node reached by its URL with this device's proof while its
//! access info is held, and how far each has come. A test's nodes are its own thread's, as its
//! records are.

use ducktape_locale::{Phrase, Tongue, Words, phrase};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};

pub use ducktape_reach::Reaching;
use ducktape_reach::{Node, Reach, Unmet};
use node_seal::reach::{Pass, Proof, VOUCHED};
use noded_client::words::because;
use tokio::sync::watch;

use super::HeldAccess;

struct Tended {
    pass: Pass,
    proof: Option<Vec<u8>>,
    reaching: watch::Receiver<Reaching>,
}

impl Tended {
    fn linked(&self) -> bool {
        *self.reaching.borrow() == Reaching::Linked
    }

    /// Its link is open, and to the very node `pass` names.
    fn linked_to(&self, pass: &Pass) -> bool {
        let (was, now) = (&self.pass.signed.access, &pass.signed.access);
        self.linked() && was.node == now.node && was.chain == now.chain
    }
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

/// Reaches each node `held` names as it is held now, and lets go of every other. One linked now
/// keeps its link: an invite used up or a proof made is for the next one.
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
        if let Some(was) = tended.get_mut(&node.url) {
            let unchanged = was.pass == node.pass && was.proof == node.proof;
            if unchanged {
                continue;
            }
            if was.linked_to(&node.pass) {
                reach.learn(known(reach, &node.url, &node.pass, node.proof.as_deref()));
                was.pass = node.pass.clone();
                was.proof = node.proof.clone();
                continue;
            }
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
    reach.reach(known(reach, url, pass, proof))
}

/// The account's proof is said before the invite's: an invite pasted twice, or one used up, never
/// stands before a device whose account is there.
fn known(reach: &Reach, url: &str, pass: &Pass, proof: Option<&[u8]>) -> Node {
    let invited = pass.invited(&reach.key()).map(|proof| proof.write());
    Node {
        base: url.to_owned(),
        access: pass.signed.access.clone(),
        proofs: proof.map(Vec::from).into_iter().chain(invited).collect(),
    }
}

/// Reaches the node at `url` from the start, as each attempt does, unless its link is open: what the
/// last attempt learned may be of another network, or of a permission not given yet.
pub fn renew(url: &str) {
    let mut tended = tended();
    let Some(was) = tended.get_mut(url) else {
        return;
    };
    if was.linked() {
        return;
    }
    if let Some(reach) = reach() {
        was.reaching = sought(reach, url, &was.pass, was.proof.as_deref());
    }
}

/// The app is back from the background: each node whose link no longer carries is reached anew
/// ([`Reach::again`]).
pub fn again() {
    let nothing_to_tend = tended().is_empty();
    if nothing_to_tend {
        return;
    }
    if let Some(reach) = reach() {
        reach.again();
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
    vouched_for(signer, node, &halo).await.ok()
}

pub async fn vouched_for(
    signer: &dyn noded_client::Signer,
    node: &[u8; 32],
    halo: &[u8; 32],
) -> Result<Vec<u8>, noded_client::SignError> {
    let vouched = Proof::vouched(node, halo);
    let signature = signer.sign(VOUCHED, &vouched).await?;
    let proof = Proof::Account {
        scheme: signer.scheme(),
        key: signer.public_key(),
        signature,
    };
    Ok(proof.write())
}

/// What a person reads of `reaching`: the node's own refusal alone where one came, whichever
/// coordinator brought it; else each coordinator's step that failed, and only what that coordinator
/// said (spec page 1795990001); nothing while the node is sought or linked.
pub fn unreached(reaching: &Reaching) -> Phrase {
    match reaching {
        Reaching::Seeking | Reaching::Linked => Phrase::default(),
        Reaching::Unstarted(why) => because(
            "This device could not start reaching nodes from anywhere",
            "이 기기가 어디서나 노드에 연결하는 기능을 시작하지 못했습니다",
            why,
        ),
        Reaching::Unmet(steps) if steps.is_empty() => phrase(
            "This network names no server that leads a device to its computers, so no invite brings \
             one in yet. Someone who is in it has to have one named, and then make a new invite.",
            "이 네트워크에는 기기를 데려올 서버가 아직 정해져 있지 않아 초대로 들어올 수 없습니다. \
             이미 들어와 있는 사람이 서버를 정하고 초대를 새로 만들어야 합니다.",
        ),
        Reaching::Unmet(steps) => Phrase::each(|tongue| {
            let declined = steps.iter().find(|(_, unmet)| *unmet == Unmet::Declined);
            let telling = declined.map_or(steps.as_slice(), std::slice::from_ref);
            let said = telling.iter().map(|(at, unmet)| match unmet {
                Unmet::Unreached => tongue.says(
                    format!("Could not reach {at}."),
                    format!("{at}에 연결하지 못했습니다."),
                ),
                Unmet::Unlinked => tongue.says(
                    format!("{at} answered, but this node's key is not linked to it now."),
                    format!("{at}이(가) 응답했지만 지금 이 노드의 키가 연결돼 있지 않습니다."),
                ),
                Unmet::Declined => tongue.says(
                    "The node turned this device down. An invite that was already used or withdrawn \
                     no longer opens it: make a new one on a device that is signed in there.",
                    "노드가 이 기기를 받지 않았습니다. 이미 쓰였거나 철회된 초대로는 연결할 수 없습니다. \
                     그곳에 로그인된 기기에서 새 초대를 만들어 주세요.",
                ),
                Unmet::Undialed { inside } => {
                    let why = shut(*inside, tongue);
                    tongue.says(
                        format!("{at} introduced this device, but no direct link opened. {why}"),
                        format!(
                            "{at}이(가) 이 기기를 소개했지만 직접 연결이 열리지 않았습니다. {why}"
                        ),
                    )
                }
            });
            Words::joined(said, " ")
        }),
    }
}

/// What may keep a direct link shut: this app's own permission where an address `inside` this
/// device's network was dialed and the system asks for one, else either end's network.
fn shut(inside: bool, tongue: Tongue) -> Words {
    let facts = crate::contract::os().facts();
    let device = facts.device_noun.of(tongue);
    let asked = facts.local_network_page.filter(|_| inside);
    match asked.as_ref().map(|page| page.of(tongue)) {
        Some(page) => tongue.says(
            format!("If Local Network is off for Ducktape, turn it on in {page}."),
            format!("Ducktape의 로컬 네트워크 접근이 꺼져 있다면 {page}에서 켜 주세요."),
        ),
        None => tongue.says(
            format!("This {device}'s network or the node's may not allow one."),
            format!(
                "이 {device}의 네트워크나 노드의 네트워크가 직접 연결을 막고 있을 수 있습니다."
            ),
        ),
    }
}
