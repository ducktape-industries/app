//! What the program an op goes to says of it before it is sent (the `confirming` trait), for the card that asks the
//! person: asked of the program itself, since what tells a right request from a wrong one is what stands on its network
//! now.
use confirming_trait::{Op, Query, Reply, Said, Sending};
use program::within::Sealed;

use super::node::Node;
use crate::backend;

/// The words `target` has for `op` in each language it speaks, sent by `by`. None where it does not speak the trait, has
/// no words for the op, or could not be asked: the card then tells the op by its description.
pub(super) async fn words(node: &Node, target: &str, op: Vec<u8>, by: Option<u64>) -> Vec<Said> {
    let sending = Sending {
        op,
        by,
        once_approved: false,
        block_time: None,
    };
    let signer = node.signer();
    let asked = backend::signed_query(
        &node.client,
        backend::Layer::Confirmed,
        &*signer,
        &node.network,
        target,
        Sealed::of::<Op>(&Query::Words(sending)).bytes(),
    );
    match asked
        .await
        .ok()
        .and_then(|answer| abi::decode(&answer).ok())
    {
        Some(Reply::Words(said)) => said,
        Some(Reply::Sheet(_)) | None => Vec::new(),
    }
}
