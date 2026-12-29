//! Invites to the network, which the Nodes view asks for: the validator node this computer runs of it
//! signs them with its key.

use super::{RpcClient, refused};

pub(crate) async fn mint(client: &RpcClient, ttl_days: u64) -> Result<String, view_wire::Error> {
    let status = client.status().await.map_err(refused)?;
    let network = (status.network, status.time);
    let signed = super::local_node::invite(client, &network, ttl_days.saturating_mul(24)).await;
    signed.map_err(|unsigned| {
        let said = unsigned.said.said(crate::os::tongue());
        view_wire::Error::new(unsigned.code, said.to_string())
    })
}
