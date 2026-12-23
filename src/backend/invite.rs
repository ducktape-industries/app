//! Invites to the network, which the Account view's Invites pane asks for: a validator node this computer runs signs
//! them by its own `ducktape invite`. No key of a node's is read here.

use ducktape_host::locale::{Both, Phrase};
use view_wire::methods::refusal;

use super::{RpcClient, refused};

const NONE_HERE: Both<&str> = Both::new(
    "Only the machine running this node can mint its invites.",
    "이 노드를 실행하는 컴퓨터에서만 초대장을 만들 수 있습니다.",
);

pub(crate) async fn mint(client: &RpcClient, ttl_days: u64) -> Result<String, view_wire::Error> {
    let status = client.status().await.map_err(refused)?;
    let unsupported = |said: Phrase| {
        let said = said.of(crate::os::tongue()).to_string();
        view_wire::Error::new(refusal::INVITE_UNSUPPORTED, said)
    };
    let network = (status.network, status.time);
    let signed = super::local_node::invite(&network, ttl_days.saturating_mul(24)).await;
    signed
        .map_err(unsupported)?
        .ok_or_else(|| unsupported(NONE_HERE.into()))
}
