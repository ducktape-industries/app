//! An invite signed by this computer's validator of the asking view's network.
use ducktape_host::contract::MintInvite;
use view_wire::{Error, methods::refusal};

pub(crate) async fn mint(ask: MintInvite) -> Result<String, Error> {
    let status = ask.client.status().await.map_err(super::refused)?;
    if status.network != ask.network {
        return Err(Error::new(
            refusal::STALE_CONNECTION,
            "This computer now runs another workspace",
        ));
    }
    let network = (status.network, status.time);
    super::local_node::invite(&ask.client, &network, ask.confirm).await
}
