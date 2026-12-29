//! Where the halo of the network's node answers this app over plain HTTP, and which halo it is, as the
//! node names it. The node's address is what answers there as that node, never the URL it is known by
//! alone.
use super::*;
use crate::backend::address_client;
use noded_client::Listing;
use noded_client::endpoint::address_now;

pub(in crate::runtime::kernel) fn door(node: Node, _: Vec<u8>) -> Answered {
    Box::pin(async move {
        let door = at_the_node(&node.client).await?;
        Ok(methods::ChainDoor::encode_reply(&door))
    })
}

async fn at_the_node(client: &RpcClient) -> Result<Option<methods::HaloDoor>, wire::Error> {
    let halo = match client.listed().await {
        Ok(Listing::Listed(halo)) => halo,
        Ok(Listing::Unlisted { .. }) => return Ok(None),
        Err(noded_client::Error::Failed { status: 404, .. }) => None,
        Err(error) => return Err(refused(error)),
    };
    let node = client.status().await.map_err(refused)?.identity;
    let address = address_now(client.endpoint());
    let there = address_client(address.clone()).status().await;
    let stands = there.is_ok_and(|there| there.identity == node);
    Ok(Some(methods::HaloDoor {
        address: stands.then_some(address),
        halo,
        ends_with_app: Some(false),
    }))
}
