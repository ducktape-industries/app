//! The connected node's storage observation through the typed Chain method.
use super::*;

pub(in crate::runtime::kernel) fn storage(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::ChainStorage::decode_request(&ask).map_err(malformed)?;
        let page = node
            .client
            .storage(&noded_client::wire::storage::Ask {
                namespace_after: ask.namespace_after,
                namespace_limit: ask.namespace_limit,
            })
            .await
            .map_err(|error| match error {
                noded_client::Error::Failed { status: 404, .. } => wire::Error::new(
                    refusal::UNKNOWN_REQUEST,
                    "This node does not report storage observations.",
                ),
                error => refused(error),
            })?;
        let page = methods::decode::<methods::storage::StoragePage>(&abi::encode(&page))
            .map_err(host_fault)?;
        Ok(methods::ChainStorage::encode_reply(&page))
    })
}
