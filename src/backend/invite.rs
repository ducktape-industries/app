//! Invites to the network, which the Account view's Invites pane asks for: the validator node this computer runs of it
//! signs them with its key.

use ducktape_host::locale::Phrase;
use view_wire::methods::refusal;

use super::{RpcClient, refused};

const NONE_HERE: Phrase = crate::sentences::only_machine_running_this_node;

pub(crate) async fn mint(client: &RpcClient, ttl_days: u64) -> Result<String, view_wire::Error> {
    let status = client.status().await.map_err(refused)?;
    let unsupported = |said: Phrase| {
        let said = said.said(crate::os::tongue()).to_string();
        view_wire::Error::new(refusal::INVITE_UNSUPPORTED, said)
    };
    let network = (status.network, status.time);
    let signed = super::local_node::invite(client, &network, ttl_days.saturating_mul(24)).await;
    signed.map_err(unsupported)?.ok_or(unsupported(NONE_HERE))
}
