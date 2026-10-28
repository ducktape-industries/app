//! The connected node's cumulative traffic observations through the typed Chain method.
use super::*;

pub(in crate::runtime::kernel) fn traffic(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::ChainTraffic::decode_request(&ask).map_err(malformed)?;
        let page = node
            .client
            .traffic(&noded_client::wire::traffic::Ask {
                halo_after: ask
                    .halo_after
                    .map(|key| noded_client::wire::traffic::HaloKey {
                        lane: key.lane,
                        peer: key.peer,
                    }),
                halo_limit: ask.halo_limit,
                peer_after: ask.peer_after,
                peer_limit: ask.peer_limit,
                egress_after: ask.egress_after,
                egress_limit: ask.egress_limit,
            })
            .await
            .map_err(|error| match error {
                noded_client::Error::Failed { status: 404, .. } => wire::Error::new(
                    refusal::UNKNOWN_REQUEST,
                    "This node does not report traffic observations.",
                ),
                error => refused(error),
            })?;
        let page =
            methods::decode::<methods::traffic::Page>(&abi::encode(&page)).map_err(host_fault)?;
        Ok(methods::ChainTraffic::encode_reply(&page))
    })
}
