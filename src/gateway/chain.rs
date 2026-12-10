//! The gateway's chain half: a grant's network found open in the app and checked to run
//! the grant's chain, then a schema read, a query asked or an op sent through the host's
//! own paths, each converted between JSON and the program's bytes.
use borsh_json::discover::Ask;
use ducktape_host::runtime::{OpenNetwork, Sent};
use noded_client::hex::hex_encode;
use serde_json::{Value, json};
use view_wire::methods::refusal;

use super::grants::{Grant, Level};
use super::server::Failure;
use crate::backend::{convert, send};

fn unreached(error: impl std::fmt::Display) -> Failure {
    Failure::Unreached(error.to_string())
}

fn from_host(error: view_wire::Error) -> Failure {
    match error.code.as_str() {
        refusal::SESSION_LOCKED => Failure::Locked,
        refusal::RPC_CLIENT | refusal::NODE_FAILED => Failure::Unreached(error.message),
        _ => Failure::Refused {
            code: error.code,
            sentence: error.message,
        },
    }
}

async fn reached(grant: &Grant) -> Result<OpenNetwork, Failure> {
    let open = ducktape_host::runtime::open_network(&grant.network).ok_or(Failure::NotOpen)?;
    let status = open.client.status().await.map_err(unreached)?;
    match send::runs(&grant.network, Some(grant.founded), &status) {
        true => Ok(open),
        false => Err(Failure::Elsewhere {
            runs: send::chain_name(&status.network, status.time),
        }),
    }
}

/// What the schema ask names, as network_schema takes it.
#[derive(Debug, Default, serde::Deserialize)]
pub(super) struct SchemaAsk {
    program: String,
    op: Option<String>,
    query: Option<String>,
    whole: Option<bool>,
    guide: Option<bool>,
    heading: Option<String>,
}

pub(super) async fn schema(grant: &Grant, ask: SchemaAsk) -> Result<Value, Failure> {
    let SchemaAsk {
        program,
        op,
        query,
        whole,
        guide,
        heading,
    } = ask;
    let asked = Ask::of(Some(program.clone()), op, query, whole, guide, heading)
        .map_err(|unasked| Failure::Unconverted(convert::Unconverted::Unasked(unasked)))?;
    let open = reached(grant).await?;
    let signer = crate::backend::query_signer(&open.network);
    let code = convert::code_of(&open.client, &open.network, &*signer, &program)
        .await
        .map_err(Failure::Unconverted)?;
    convert::schema(&program, &code, asked).map_err(Failure::Unconverted)
}

pub(super) async fn query(grant: &Grant, program: &str, query: &Value) -> Result<Value, Failure> {
    let open = reached(grant).await?;
    let signer = crate::backend::query_signer(&open.network);
    let code = convert::code_of(&open.client, &open.network, &*signer, program)
        .await
        .map_err(Failure::Unconverted)?;
    let interface = convert::interface_of(program, &code).map_err(Failure::Unconverted)?;
    let asked = convert::query_bytes(program, &interface, query).map_err(Failure::Unconverted)?;
    let layer = open.client.known_capabilities().await.read_layer();
    let reply =
        crate::backend::signed_query(&open.client, layer, &*signer, &open.network, program, asked)
            .await
            .map_err(from_host)?;
    convert::reply_json(program, &interface, &reply).map_err(Failure::Unconverted)
}

pub(super) async fn op(
    grant: &Grant,
    program: &str,
    op: &Value,
    approved: impl AsyncFnOnce(&Value) -> bool,
) -> Result<Value, Failure> {
    if grant.rights.level == Level::Read {
        return Err(Failure::ReadOnly);
    }
    let open = reached(grant).await?;
    let signer = crate::backend::query_signer(&open.network);
    let code = convert::code_of(&open.client, &open.network, &*signer, program)
        .await
        .map_err(Failure::Unconverted)?;
    let interface = convert::interface_of(program, &code).map_err(Failure::Unconverted)?;
    let payload = convert::op_bytes(program, &interface, op).map_err(Failure::Unconverted)?;
    let approved_now = match grant.rights.level {
        Level::ApproveEach => approved(op).await,
        Level::Read | Level::Write => true,
    };
    if !approved_now {
        return Err(Failure::Denied);
    }
    let sent = ducktape_host::runtime::send_landed(
        open.client,
        open.network,
        open.guest,
        program.to_owned(),
        payload.clone(),
    )
    .await
    .map_err(from_host)?;
    Ok(match sent {
        Sent::Landed {
            frame,
            height,
            outcome: abi::Outcome::Applied { output },
        } => json!({
            "frame": hex_encode(&frame),
            "height": height,
            "applied": convert::output_json(program, &interface, &payload, &output),
        }),
        Sent::Landed {
            frame,
            height,
            outcome: abi::Outcome::Rejected(refused),
        } => json!({
            "frame": hex_encode(&frame),
            "height": height,
            "refused": { "code": refused.reason, "sentence": refused.sentence },
        }),
        Sent::Refused { frame, refusal, .. } => json!({
            "frame": hex_encode(&frame),
            "refused": { "code": refusal.code, "sentence": refusal.message },
        }),
        Sent::InDoubt { frame, until } => json!({
            "frame": hex_encode(&frame),
            "in_doubt": { "until": until },
        }),
    })
}
