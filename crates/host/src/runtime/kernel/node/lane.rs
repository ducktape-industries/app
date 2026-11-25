//! `lane.call`: one stream to a node on a lane under the asking view's own program, carried by the
//! connected node (`/v1/lane/call`), and the bytes the far node wrote back.
use super::*;

pub(in crate::runtime::kernel) fn own_lane(program: &str, ask: &[u8]) -> Result<(), String> {
    let call = methods::CallLane::decode_request(ask).map_err(|error| error.to_string())?;
    let under = format!("{program}/");
    match call.lane.starts_with(&under) {
        true => Ok(()),
        false => Err(format!(
            "`lane.call` reaches the lanes under {under}, not {}",
            call.lane
        )),
    }
}

pub(in crate::runtime::kernel) fn lane_call(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let call = methods::CallLane::decode_request(&ask).map_err(malformed)?;
        let call = noded_client::wire::LaneCall {
            node: call.node,
            lane: call.lane,
            meta: call.meta,
            body: call.body,
        };
        let answer = node
            .client
            .lane_call(&call)
            .await
            .map_err(|error| match error {
                noded_client::Error::Failed { status: 404, .. } => wire::Error::new(
                    refusal::UNKNOWN_REQUEST,
                    "This node does not carry lane calls.",
                ),
                error => refused(error),
            })?;
        Ok(methods::CallLane::encode_reply(&answer))
    })
}
