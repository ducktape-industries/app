//! The computers this device knows a network by, as its shell holds them under each base that leads to one. What is
//! signed names a block those computers finalized, so a node that only goes by the network's name gets nothing from this
//! device that counts on the network itself.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use abi::prove::{Changes, Header, NETWORK, Prove, ProveChanges, Proved};
pub use light::Trust;
use light::{Refused, Walk};

use crate::wire::{ANCHOR_WINDOW, MOST_LISTED, Tip, route};
use crate::{Client, Error, Result};

/// How many blocks a frame's anchor may trail the newest one: the rest of the window is left for the frame to land in.
const TRAILS: u64 = ANCHOR_WINDOW / 2;

/// Told the computers a network runs on now, once they are others than before.
pub type Moved = Box<dyn Fn(&Trust) + Send + Sync>;

pub struct KnownBy {
    seated: Mutex<Trust>,
    anchor: tokio::sync::Mutex<Option<Tip>>,
    moved: Moved,
}

impl KnownBy {
    pub fn new(seated: Trust, moved: Moved) -> KnownBy {
        KnownBy {
            seated: Mutex::new(seated),
            anchor: Default::default(),
            moved,
        }
    }

    pub fn seated(&self) -> Trust {
        let seated = self.seated.lock();
        seated.expect("a trust lock is never poisoned").clone()
    }

    /// The block to sign over at a node whose newest is `newest`, or, where none was heard, what was heard of it by the
    /// time whoever proves one has it.
    pub(crate) async fn anchor(&self, client: &Client, newest: Option<Tip>) -> Result<Tip> {
        let mut anchor = self.anchor.lock().await;
        let newest = newest.or_else(|| client.session.known().newest);
        let near = anchor
            .filter(|held| newest.is_some_and(|newest| newest.height <= held.height + TRAILS));
        if let Some(held) = near {
            return Ok(held);
        }
        let proven = self.proven(client).await?;
        *anchor = Some(proven);
        Ok(proven)
    }

    /// The node turned `refused` down: another is proven before anything else is signed.
    pub(crate) async fn lapses(&self, refused: Tip) {
        let mut anchor = self.anchor.lock().await;
        anchor.take_if(|held| *held == refused);
    }

    /// Boxed, since whoever signs a question holds this walk in its own future.
    fn proven<'a>(&'a self, client: &'a Client) -> rt::Fut<'a, Result<Tip>> {
        Box::pin(async move {
            let newest = newest(client).await?;
            let tip = light::tip(&newest).map_err(another)?;
            let mut walk = Walk::begun(self.seated(), newest).map_err(another)?;
            let followed = loop {
                walk = match walk {
                    Walk::There(followed) => break followed,
                    Walk::Between(walking) => {
                        let page = changes(client, walking.after()).await?;
                        walking.heard(&page).map_err(another)?
                    }
                };
            };
            if followed.close.is_none() {
                return Err(Error::Another(phrase!(this_node_hasnt_caught_up)));
            }
            self.follows(followed.trust);
            client.heard(tip);
            Ok(tip)
        })
    }

    fn follows(&self, trust: Trust) {
        let before = {
            let mut seated = self.seated.lock().expect("a trust lock is never poisoned");
            std::mem::replace(&mut *seated, trust.clone())
        };
        if before.validators != trust.validators {
            (self.moved)(&trust);
        }
    }
}

fn another(why: Refused) -> Error {
    tracing::warn!(target: "ducktape::app", %why, "a node proved no block of the network it goes by");
    Error::Another(phrase!(this_isnt_network_this_device))
}

/// Asked by nobody in particular: a pass would need the very anchor this proves.
async fn newest(client: &Client) -> Result<Header> {
    let asked = Prove {
        program: NETWORK.into(),
        rows: Vec::new(),
    };
    let proved: Proved = client.post(route::PROVE, &asked).await?;
    Ok(proved.header)
}

async fn changes(client: &Client, after: u64) -> Result<Changes> {
    let asked = ProveChanges {
        program: NETWORK.into(),
        after: Some(after),
        limit: MOST_LISTED,
    };
    client.post(route::PROVE_CHANGES, &asked).await
}

type Known = Mutex<HashMap<String, Arc<KnownBy>>>;

#[cfg(not(any(test, feature = "test-support")))]
fn known() -> &'static Known {
    static KNOWN: std::sync::OnceLock<Known> = std::sync::OnceLock::new();
    KNOWN.get_or_init(Mutex::default)
}

#[cfg(any(test, feature = "test-support"))]
fn known() -> &'static Known {
    thread_local! {
        static KNOWN: &'static Known = Box::leak(Box::default());
    }
    KNOWN.with(|known| *known)
}

pub fn hold(base: &str, by: Arc<KnownBy>) {
    known()
        .lock()
        .expect("the known networks' lock is never poisoned")
        .insert(base.trim_end_matches('/').to_owned(), by);
}

pub fn let_go(base: &str) {
    known()
        .lock()
        .expect("the known networks' lock is never poisoned")
        .remove(base.trim_end_matches('/'));
}

pub fn of(base: &str) -> Option<Arc<KnownBy>> {
    known()
        .lock()
        .expect("the known networks' lock is never poisoned")
        .get(base.trim_end_matches('/'))
        .cloned()
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
