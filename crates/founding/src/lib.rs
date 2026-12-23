//! The app's side of founding a network: the setup channel a founding node answers under its setup
//! code, and what the app does for each thing the founding waits on.

mod account;
pub mod flow;
mod next;
pub mod opening;
mod setup;

use abi::Refusal;
use noded_client::{Client, Signer};
use serde_json::Value;

pub use account::account;
pub use next::{Consent, FOUNDED_ALREADY, Next, Press, moved, named, next, over, signed};
pub use setup::{Heard, Said, code, tell, watch};

/// The network a step acts on, the key that signs for it and the app's services it reads through.
pub struct Node<'a> {
    pub client: &'a Client,
    pub network: &'a str,
    pub signer: &'a dyn Signer,
    pub host: &'a dyn Host,
}

/// The reason a send is refused with once its op may have run and nothing tells whether it did.
pub const IN_DOUBT: &str = "in_doubt";

/// What the app does for a step: a program asked and sent ops in its own JSON, by the interface its
/// code publishes. Each answer is what a block holds, never what the node asked predicts.
pub trait Host: Send + Sync {
    fn ask<'a>(&'a self, program: &'a str, query: Value) -> rt::Fut<'a, Result<Value, Refusal>>;
    fn encode<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Refusal>>;
    fn send<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Refusal>>;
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
