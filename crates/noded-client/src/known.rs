//! What a node last said of itself, held once for every client of its address ([`crate::session`]): the newest block, the
//! network, which program fills each role and what it serves. Whoever needs what nobody asked yet asks, and everyone who
//! needs it meanwhile waits for that one answer.
use rt::task::{Joint, Lost, WeakJoint, joint};

use crate::capabilities::Capabilities;
use crate::wire::{Status, Tip};
use crate::{Client, Error, Result};

#[derive(Default)]
pub(crate) struct Known {
    pub(crate) newest: Option<Tip>,
    pub(crate) network: Option<String>,
    pub(crate) roles: Option<abi::Roles>,
    pub(crate) capabilities: Option<Capabilities>,
    status: Together<Status>,
    serves: Together<Capabilities>,
}

/// The ask under way for everyone who needs its answer, given up with the last of them.
struct Together<T>(Option<WeakJoint<Result<T>>>);

impl<T> Default for Together<T> {
    fn default() -> Self {
        Together(None)
    }
}

impl<T: Clone> Together<T> {
    /// The ask under way, or `asks`: one that has told its end is not joined.
    fn joined(&mut self, asks: impl FnOnce() -> Joint<Result<T>>) -> Joint<Result<T>> {
        let under_way = self.0.as_ref().and_then(WeakJoint::upgrade);
        let under_way = under_way.filter(|asked| asked.peek().is_none());
        under_way.unwrap_or_else(|| self.begun(asks()))
    }

    /// `asked`, which whoever joins from now on waits for.
    fn begun(&mut self, asked: Joint<Result<T>>) -> Joint<Result<T>> {
        self.0 = asked.downgrade();
        asked
    }
}

impl Client {
    /// What the node says of itself now.
    pub async fn status(&self) -> Result<Status> {
        self.asked_together(|known| known.status.begun(self.asks_status()))
            .await
    }

    /// What it says to whoever asked last, where that has not come yet, else what it says now.
    pub(crate) async fn a_status(&self) -> Result<Status> {
        self.asked_together(|known| known.status.joined(|| self.asks_status()))
            .await
    }

    fn asks_status(&self) -> Joint<Result<Status>> {
        let client = self.clone();
        joint(async move { client.asked_status().await })
    }

    pub async fn capabilities(&self) -> Result<Capabilities> {
        self.asked_together(|known| known.serves.begun(self.asks_what_it_serves()))
            .await
    }

    pub async fn known_capabilities(&self) -> Result<Capabilities> {
        let known = self.session.known().capabilities.clone();
        if let Some(capabilities) = known {
            return Ok(capabilities);
        }
        self.asked_together(|known| known.serves.joined(|| self.asks_what_it_serves()))
            .await
    }

    fn asks_what_it_serves(&self) -> Joint<Result<Capabilities>> {
        let client = self.clone();
        joint(async move { client.asked_capabilities().await })
    }

    /// What the ask of `asks` comes to, for everyone who waits for it. A client of no address has no node to ask, and
    /// says so at once.
    async fn asked_together<T: Clone>(
        &self,
        asks: impl FnOnce(&mut Known) -> Joint<Result<T>>,
    ) -> Result<T> {
        if self.base.is_empty() {
            return Err(Error::Transport(phrase!(no_node_is_connected)));
        }
        let asked = asks(&mut self.session.known());
        let lost = |Lost| Err(Error::Transport(crate::sentences::no_status_was_asked));
        asked.await.unwrap_or_else(lost)
    }
}
