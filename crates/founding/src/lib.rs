//! Founding a network as stateless steps: each takes what it acts on and answers once its step
//! is done, or the reason it is not, and the app's founding screens call them in order.

mod account;
#[cfg(test)]
mod fake;
mod halo;
mod models;
mod onboarding;
mod setup;
pub mod sign_in;
mod team;

use abi::Refusal;
use noded_client::wire::{Frame, salt};
use noded_client::{Client, Signer};
use serde_json::Value;

pub use account::account;
pub use halo::{place, vote};
pub use models::{
    ModelAccount, came_back, keyed, listed, model_accounts, models, remove_model, route,
    route_connected, routes, said, signed_in,
};
pub use onboarding::Onboarding;
pub use setup::{Facts, Founded, catalog, code, facts, found, onboarding};
pub use team::{Member, Where, configure_team, greet, start_team, team_accounts, team_files};

/// The network a step acts on, the key that signs for it and the app's services it reads through.
pub struct Node<'a> {
    pub client: &'a Client,
    pub network: &'a str,
    pub signer: &'a dyn Signer,
    pub host: &'a dyn Host,
}

/// What the app does for a step: a program asked and sent ops in its own JSON, by the interface
/// its code publishes, and blobs held or put on the network.
pub trait Host: Send + Sync {
    fn ask<'a>(&'a self, program: &'a str, query: Value) -> rt::Fut<'a, Result<Value, Refusal>>;
    fn encode<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Refusal>>;
    fn send<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Refusal>>;
    fn hold<'a>(&'a self, codes: Vec<blob::contract::Entry>) -> rt::Fut<'a, Result<(), String>>;
    fn put<'a>(
        &'a self,
        blobs: Vec<(String, Vec<u8>)>,
    ) -> rt::Fut<'a, Result<Vec<[u8; 32]>, String>>;
}

pub async fn submit(node: &Node<'_>, target: &str, payload: Vec<u8>) -> Result<Vec<u8>, Refusal> {
    let unsent = |sentence: String| Refusal::new(abi::reason::INVALID_INPUT, sentence);
    let frame = framed(node, target, payload).await.map_err(unsent)?;
    let receipt = node
        .client
        .preconfirm(frame.encode())
        .await
        .map_err(|error| unsent(error.to_string()))?;
    match receipt.outcome {
        abi::Outcome::Applied { output } => Ok(output),
        abi::Outcome::Rejected(refusal) => Err(refusal),
    }
}

pub(crate) async fn framed(
    node: &Node<'_>,
    target: &str,
    payload: Vec<u8>,
) -> Result<Frame, String> {
    let status = node
        .client
        .status()
        .await
        .map_err(|error| error.to_string())?;
    let network = node.network.as_bytes();
    Frame::sign(
        node.signer,
        network,
        status.anchor(),
        Some(salt()),
        target,
        payload,
    )
    .await
    .map_err(|refused| refused.to_string())
}

pub(crate) async fn ask(node: &Node<'_>, program: &str, query: Value) -> Result<Value, String> {
    node.host
        .ask(program, query)
        .await
        .map_err(|refusal| refusal.sentence)
}

pub(crate) async fn sent(node: &Node<'_>, program: &str, op: Value) -> Result<(), String> {
    node.host
        .send(program, op)
        .await
        .map(drop)
        .map_err(|refusal| refusal.sentence)
}

pub(crate) async fn bound(node: &Node<'_>, role: &str) -> Result<String, String> {
    node.client
        .bound(role)
        .await
        .map_err(|error| error.to_string())
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    let pairs = (0..text.len()).step_by(2);
    pairs
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_go_out_as_the_hex_they_come_back_as() {
        let bytes = vec![0, 15, 16, 255];
        assert_eq!(hex(&bytes), "000f10ff");
        assert_eq!(unhex("000f10ff"), Some(bytes));
        assert_eq!(unhex("0g"), None);
        assert_eq!(unhex("abc"), None);
    }
}
