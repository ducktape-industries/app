//! The app's side of founding a network: the setup channel a founding node answers under its setup
//! code, what the app does for each thing the founding waits on, and the model accounts a node holds.

mod account;
#[cfg(test)]
mod fake;
pub mod flow;
mod halo;
mod models;
mod next;
pub mod opening;
mod providers;
mod setup;
pub mod sign_in;

use abi::Refusal;
use noded_client::wire::{Frame, salt};
use noded_client::{Client, Signer};
use serde_json::Value;

pub use account::account;
pub use models::{
    ModelAccount, came_back, founding_account, keyed, listed, model_accounts, models,
    ready_providers, remove_model, said, signed_in,
};
pub use next::{Consent, FOUNDED_ALREADY, Next, Press, moved, next, over, sealing_for, signed};
pub use providers::{PROVIDERS, Provider, Way, provider_named};
pub use setup::{Heard, Said, code, tell, watch};

/// The network a step acts on, the key that signs for it and the app's services it reads through.
pub struct Node<'a> {
    pub client: &'a Client,
    pub network: &'a str,
    pub signer: &'a dyn Signer,
    pub host: &'a dyn Host,
}

/// What the app does for a step: a program asked and sent ops in its own JSON, by the interface
/// its code publishes.
pub trait Host: Send + Sync {
    fn ask<'a>(&'a self, program: &'a str, query: Value) -> rt::Fut<'a, Result<Value, Refusal>>;
    fn encode<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Refusal>>;
    fn send<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Refusal>>;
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

async fn framed(node: &Node<'_>, target: &str, payload: Vec<u8>) -> Result<Frame, String> {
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

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_go_out_as_the_hex_they_come_back_as() {
        assert_eq!(hex(&[0, 15, 16, 255]), "000f10ff");
    }
}
