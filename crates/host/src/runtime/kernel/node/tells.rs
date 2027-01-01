//! What the connected node tells by a name (`chain.ask`), carried for a view: the host reads neither the
//! ask nor the answer, so a view shows what a node learnt to tell after this app was built. Which names
//! there are is the node's to say, and `noded_client` lets none lead to anything else of it.
use super::catalog::untold;
use super::*;

pub(in crate::runtime::kernel) fn told(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let methods::Call { target, body } = wire::decode_asked(&ask).map_err(malformed)?;
        let told = node.client.told(&target, body).await;
        told.map_err(|error| {
            let older = format!(
                "This computer does not tell `{target}`. Update Ducktape on that computer."
            );
            untold(&older, error)
        })
    })
}
