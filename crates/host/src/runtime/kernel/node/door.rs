//! Where a halo answers this app over plain HTTP, and which halo it is: the network's node's, as the
//! node names it, or the one this app runs, as its own run says. The node's address is what answers
//! there as that node, never the URL it is known by alone.
use super::*;
use crate::backend::address_client;
use noded_client::Listing;
use noded_client::hex::hex_decode;

pub(in crate::runtime::kernel) fn door(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let door = match methods::ChainDoor::decode_request(&ask).map_err(malformed)? {
            methods::HaloAt::Node => at_the_node(&node.client).await?,
            methods::HaloAt::Computer => here(&node.client).await?,
        };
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
    let there = address_client(client.endpoint()).status().await;
    let stands = there.is_ok_and(|there| there.identity == node);
    Ok(Some(methods::HaloDoor {
        address: stands.then(|| client.endpoint().to_owned()),
        halo,
        ends_with_app: Some(false),
    }))
}

async fn here(client: &RpcClient) -> Result<Option<methods::HaloDoor>, wire::Error> {
    let Some(halos) = crate::contract::os().halos() else {
        return Ok(None);
    };
    let network = client.status().await.map_err(refused)?;
    let serving = halos.serving(&network.network, network.time);
    let door = serving.map(|serving| {
        let halo = hex_decode(&serving.key).map_err(host_fault)?;
        Ok(methods::HaloDoor {
            address: Some(serving.http),
            halo: Some(halo),
            ends_with_app: Some(true),
        })
    });
    door.transpose()
}
