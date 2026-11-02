//! The guide's model turns, sealed on this device: each goes to a sealed gateway (harness
//! `SetGateway`) through harness `Ask`, and its answer opens only with the turn's one-time key.
use futures::StreamExt as _;
use model_wire::{Event, Reply, Request, SealedTurn};
use node_seal::SealKey;
use serde_json::{Value, json};

use super::RpcClient;
use super::founding::{applied, queried};

const HARNESS: &str = "harness";
const SEALED_ANSWERS: &[u8] = b"sealed-answer/";
const ONE_TIME_KEY: usize = 32;

/// A sealed gateway: its name, the model it asks, and the key a turn is sealed to.
#[derive(Clone, Debug, PartialEq)]
pub struct Gateway {
    name: String,
    model: String,
    key: [u8; 32],
}

impl Gateway {
    pub fn model(&self) -> &str {
        &self.model
    }
}

pub async fn gateway(client: &RpcClient, network: &str, name: &str) -> Result<Gateway, String> {
    let reply = queried(client, network, HARNESS, json!({"gateway": {"name": name}}))
        .await
        .map_err(|refusal| refusal.sentence)?;
    let row = reply.get("gateway").filter(|row| !row.is_null());
    let row = row.ok_or_else(|| format!("{network} has no guide gateway named {name}"))?;
    let key = row.get("key").and_then(Value::as_str).and_then(unhex);
    let key = key.and_then(|key| <[u8; 32]>::try_from(key).ok());
    let model = row.get("model").and_then(Value::as_str);
    match (key, model) {
        (Some(key), Some(model)) => Ok(Gateway {
            name: name.to_owned(),
            model: model.to_owned(),
            key,
        }),
        _ => Err(format!("gateway {name} does not read as one")),
    }
}

pub async fn open(client: &RpcClient, network: &str, agent: u64) -> Result<u64, String> {
    let op = json!({"open_external": {"agent": agent, "place": "", "topic": "Guide"}});
    let output = applied(client, network, HARNESS, op)
        .await
        .map_err(|refusal| refusal.sentence)?;
    abi::decode(&output).map_err(|refusal| refusal.sentence)
}

pub async fn ask(
    client: &RpcClient,
    network: &str,
    thread: u64,
    gateway: &Gateway,
    turn: Request,
) -> Result<Reply, String> {
    let reply_key = SealKey::from_seed(rand::random());
    let sealed = SealedTurn {
        reply_to: reply_key.public(),
        turn,
    };
    let plain = serde_json::to_vec(&sealed).map_err(|error| error.to_string())?;
    let (from, text) = node_seal::seal(gateway.key, &plain).map_err(|error| error.to_string())?;
    let body = [from.as_slice(), &text].concat();
    let mut wrote = client
        .changed_keys(HARNESS)
        .await
        .map_err(|error| error.to_string())?;
    let op = json!({"ask": {"thread": thread, "gateway": gateway.name, "sealed": hex(&body)}});
    applied(client, network, HARNESS, op)
        .await
        .map_err(|refusal| refusal.sentence)?;
    loop {
        let answer = answered(client, network, thread).await?;
        if let Some((_, status, body)) = answer.filter(|(turn, _, _)| *turn == from) {
            return opened(&reply_key, status, &body);
        }
        let mut answers_moved = false;
        while !answers_moved {
            let change = wrote.next().await.ok_or_else(|| {
                "the node stopped telling harness's writes before the answer came".to_owned()
            })?;
            let change = change.map_err(|error| error.to_string())?;
            answers_moved = change
                .writes
                .iter()
                .any(|(key, _)| holds(key, SEALED_ANSWERS));
        }
    }
}

async fn answered(
    client: &RpcClient,
    network: &str,
    thread: u64,
) -> Result<Option<([u8; 32], u64, Vec<u8>)>, String> {
    let query = json!({"sealed_answer": {"thread": thread}});
    let reply = queried(client, network, HARNESS, query)
        .await
        .map_err(|refusal| refusal.sentence)?;
    let Some(row) = reply.get("sealed_answer").filter(|row| !row.is_null()) else {
        return Ok(None);
    };
    let turn = row.get("turn").and_then(Value::as_str).and_then(unhex);
    let turn = turn.and_then(|turn| <[u8; 32]>::try_from(turn).ok());
    let status = row.get("status").and_then(Value::as_u64);
    let body = row.get("body").and_then(Value::as_str).and_then(unhex);
    match (turn, status, body) {
        (Some(turn), Some(status), Some(body)) => Ok(Some((turn, status, body))),
        _ => Err("the sealed answer does not read as one".to_owned()),
    }
}

fn opened(reply_key: &SealKey, status: u64, body: &[u8]) -> Result<Reply, String> {
    if status != 200 {
        let said = String::from_utf8_lossy(body);
        return Err(format!("the gateway answered {status}: {said}"));
    }
    let (from, text) = body
        .split_first_chunk::<ONE_TIME_KEY>()
        .ok_or_else(|| "the gateway's answer is shorter than its one-time key".to_owned())?;
    let plain = reply_key
        .open(*from, text)
        .map_err(|unsealed| format!("the gateway's answer does not open: {unsealed}"))?;
    match serde_json::from_slice(&plain).map_err(|error| error.to_string())? {
        Event::Reply(reply) => Ok(reply),
        Event::Failed(failure) => Err(failure.message),
        _ => Err("the gateway answered with no reply".to_owned()),
    }
}

fn holds(key: &[u8], part: &[u8]) -> bool {
    key.windows(part.len()).any(|window| window == part)
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(super) fn unhex(text: &str) -> Option<Vec<u8>> {
    let pairs = (0..text.len()).step_by(2);
    pairs
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests;
