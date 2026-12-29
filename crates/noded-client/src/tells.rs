//! What the connected node tells by a name (core's `node_wire::tells`), carried for whoever asks: the
//! ask and its answer are bytes this client reads neither of, so a node that learns to tell something
//! more needs nothing here. [`elder`] asks a node from before the names.
mod elder;

use crate::wire::tells;
use crate::{Client, Error, Result, accepted, capabilities, carrying};

impl Client {
    pub async fn told(&self, name: &str, asked: Vec<u8>) -> Result<Vec<u8>> {
        let route = tells::route(name).ok_or_else(|| untold(name))?;
        let tells_by_name = (self.known_capabilities().await?).serves(capabilities::TELLS);
        match tells_by_name {
            true => self.told_at(&route, asked).await,
            false => elder::told(self, name, asked).await,
        }
    }

    async fn told_at(&self, route: &str, asked: Vec<u8>) -> Result<Vec<u8>> {
        self.read(route, |url, pass| {
            let asked = asked.clone();
            async move {
                let answer = self.http().read_with(&url, &carrying(pass), asked).await?;
                Ok(accepted(answer).await?.bytes().await?.to_vec())
            }
        })
        .await
    }
}

/// A name nothing is told by, as a node says it of a route it does not have.
fn untold(name: &str) -> Error {
    Error::Failed {
        status: 404,
        sentence: format!("nothing is told as `{name}`"),
    }
}
