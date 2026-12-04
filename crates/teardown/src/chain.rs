//! The chain's steps: what the network holds of this computer's, the request each linked
//! network's holder is sent, each link closed and each model account removed.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::{Ended, Link, Model, Node, Standing};

const CROSSPOND: &str = "crosspond";
const MODEL: &str = "model";
const NOT_FOUND: &str = "not_found";
const LINKS_PAGE: u32 = 64;
const MODELS_PAGE: u64 = 100;
const REQUEST: &str =
    "This network is being ended. Please close your link to it and archive this room.";

/// What became of the request posted in a link's pond room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Delivery {
    /// Not carried to the other network.
    Unsent,
    /// Carried, and waiting for the other network to take it.
    Owed,
    /// The other network took it.
    Delivered,
    /// The other network turned it away, for this reason.
    Refused(String),
}

/// The programs the chain steps act on, as the network binds their roles, and the key of the node
/// that answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reached {
    pub valset: String,
    pub crosspond: Option<String>,
    pub node_key: Vec<u8>,
}

pub(crate) async fn reach(node: &Node<'_>) -> Result<Reached, String> {
    let status = node
        .client
        .status()
        .await
        .map_err(|error| error.to_string())?;
    let valset =
        (status.roles.bound(abi::role::VALIDATORS).cloned()).map_err(|refusal| refusal.sentence)?;
    let crosspond = status.roles.bound(CROSSPOND).ok().cloned();
    Ok(Reached {
        valset,
        crosspond,
        node_key: status.identity,
    })
}

pub(crate) async fn standing(
    node: &Node<'_>,
    reached: Reached,
    me: u64,
) -> Result<Standing, String> {
    let validators = ask(node, &reached.valset, json!("validators")).await?;
    let keys: Vec<String> = (validators.pointer("/validators").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .filter_map(|key| key.as_str().map(str::to_owned))
        .collect();
    let own = hex(&reached.node_key);
    let validating = keys.contains(&own);
    let links = match reached.crosspond.as_deref() {
        Some(crosspond) => links(node, crosspond).await?,
        None => Vec::new(),
    };
    let ends_network = validating && keys.len() == 1;
    let models = models(node, me, ends_network, &own).await?;
    Ok(Standing {
        reached,
        validators: keys.len(),
        validating,
        links,
        models,
    })
}

async fn links(node: &Node<'_>, crosspond: &str) -> Result<Vec<Link>, String> {
    let mut ids = BTreeSet::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"relays": {"after": after, "limit": LINKS_PAGE}});
        let page = ask(node, crosspond, page).await?;
        let rows = page.pointer("/relays/relays").and_then(Value::as_array);
        ids.extend(
            rows.into_iter()
                .flatten()
                .filter_map(|row| row.get(0)?.as_u64()),
        );
        match page.pointer("/relays/next").and_then(Value::as_u64) {
            Some(next) => after = json!(next),
            None => break,
        }
    }
    let ports = ask(node, crosspond, json!("ports")).await?;
    let ported = (ports.pointer("/ports").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .filter_map(|port| port.get(1)?.as_array())
        .flatten()
        .filter_map(Value::as_u64);
    ids.extend(ported);
    let mut open = Vec::new();
    for id in ids {
        let row = ask(node, crosspond, json!({"link": {"link": id}})).await?;
        let Some(row) = row.get("link").filter(|row| !row.is_null()) else {
            continue;
        };
        let closed = row.get("closed").and_then(Value::as_bool).unwrap_or(true);
        if closed {
            continue;
        }
        let name = row.get("name").and_then(Value::as_str).unwrap_or_default();
        let confirmed = row.get("peer").is_some_and(|peer| !peer.is_null());
        open.push(Link {
            id,
            name: name.to_owned(),
            confirmed,
        });
    }
    Ok(open)
}

async fn models(
    node: &Node<'_>,
    me: u64,
    ends_network: bool,
    this_node: &str,
) -> Result<Vec<Model>, String> {
    let mut mine = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"accounts": {"page": {"after": after, "limit": MODELS_PAGE}}});
        let page = match node.host.ask(MODEL, page).await {
            Ok(page) => page,
            Err(refusal) if refusal.reason == abi::reason::UNKNOWN_PROGRAM => return Ok(mine),
            Err(refusal) => return Err(refusal.sentence),
        };
        let rows = page.pointer("/accounts/items").and_then(Value::as_array);
        for row in rows.into_iter().flatten() {
            let Some(account) = row.get("account") else {
                continue;
            };
            let added_by_me = account.get("owner").and_then(Value::as_u64) == Some(me);
            let sealed_to = account.get("node").and_then(Value::as_str);
            let sealed_to_this_node = sealed_to == Some(this_node);
            let here = ends_network || sealed_to_this_node;
            let word = |field: &str| {
                account
                    .get(field)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            };
            let taken = added_by_me && here;
            if let (true, Some(provider), Some(name)) = (taken, word("provider"), word("name")) {
                mine.push(Model { provider, name });
            }
        }
        match page
            .pointer("/accounts/next")
            .filter(|next| !next.is_null())
        {
            Some(next) => after = next.clone(),
            None => return Ok(mine),
        }
    }
}

pub async fn ask_peer(node: &Node<'_>, me: u64, link: &Link) -> Result<String, String> {
    let room = pond_room(link.id);
    let id = format!("teardown-{me}-{}", link.id);
    let at = json!({"resource": {"program": chat::PROGRAM, "kind": chat::ROOM, "id": room}, "anchor": []});
    let post = json!({"post_text": {"at": at, "message_id": id, "text": REQUEST}});
    match node.host.send(conversations::PROGRAM, post).await {
        Ok(_) => Ok(id),
        Err(refusal) if refusal.reason == abi::reason::ALREADY_EXISTS => Ok(id),
        Err(refusal) => Err(refusal.sentence),
    }
}

pub async fn delivery(node: &Node<'_>, link: u64, message_id: &str) -> Result<Delivery, String> {
    let asked = json!({"deliveries": {"channel_id": pond_room(link), "message_ids": [message_id]}});
    let reply = ask(node, chat::PROGRAM, asked).await?;
    let said = (reply.pointer("/deliveries").and_then(Value::as_array))
        .into_iter()
        .flatten()
        .find(|row| row.get(0).and_then(Value::as_str) == Some(message_id))
        .and_then(|row| row.get(1));
    let refused = |why: &Value| {
        let sentence = why.get("sentence").and_then(Value::as_str);
        Delivery::Refused(sentence.unwrap_or("refused").to_owned())
    };
    Ok(match said {
        None => Delivery::Unsent,
        Some(Value::String(word)) if word == "owed" => Delivery::Owed,
        Some(Value::String(word)) if word == "delivered" => Delivery::Delivered,
        Some(Value::Object(said)) => said.get("refused").map(refused).unwrap_or(Delivery::Unsent),
        Some(_) => Delivery::Unsent,
    })
}

pub async fn close_when_delivered(
    node: &Node<'_>,
    reached: &Reached,
    me: u64,
    link: u64,
    message_id: &str,
) -> Result<Option<Ended>, String> {
    match delivery(node, link, message_id).await? {
        Delivery::Delivered | Delivery::Refused(_) => {
            Ok(Some(close_link(node, reached, me, link).await))
        }
        Delivery::Unsent | Delivery::Owed => Ok(None),
    }
}

pub async fn close_link(node: &Node<'_>, reached: &Reached, me: u64, link: u64) -> Ended {
    match closed(node, reached, me, link).await {
        Ok(ended) => ended,
        Err(error) => Ended::Refused(error),
    }
}

async fn closed(node: &Node<'_>, reached: &Reached, me: u64, link: u64) -> Result<Ended, String> {
    let Some(crosspond) = reached.crosspond.as_deref() else {
        return Ok(Ended::Gone);
    };
    let read = || ask(node, crosspond, json!({"link": {"link": link}}));
    let row = read().await?;
    let Some(row) = row.get("link").filter(|row| !row.is_null()) else {
        return Ok(Ended::Gone);
    };
    if row.get("closed").and_then(Value::as_bool) == Some(true) {
        return Ok(Ended::Gone);
    }
    let holder = ask(node, crosspond, json!("holder")).await?;
    let held_by = |holder: &Value| match holder {
        Value::Object(holder) => {
            let one = holder.get("account").and_then(Value::as_u64) == Some(me);
            let several = holder.get("accounts").and_then(Value::as_array);
            let among = several.is_some_and(|accounts| accounts.contains(&json!(me)));
            one || among
        }
        _ => false,
    };
    let close = json!({"close": {"link": link}});
    let sent = match holder.get("holder").is_some_and(held_by) {
        true => node.host.send(crosspond, close).await,
        false => {
            let op = node.host.encode(crosspond, close).await;
            let op = op.map_err(|refusal| refusal.sentence)?;
            let vote = json!({"vote": {"role": {"role": CROSSPOND, "op": hex(&op)}}});
            node.host.send(&reached.valset, vote).await
        }
    };
    if let Err(refusal) = sent {
        return Ok(Ended::Refused(refusal.sentence));
    }
    let row = read().await?;
    let closed = row.pointer("/link/closed").and_then(Value::as_bool) == Some(true);
    Ok(match closed {
        true => Ended::Done,
        false => Ended::Refused(
            "The vote to close it is counted, and waits for the other validators.".to_owned(),
        ),
    })
}

pub async fn remove_model(node: &Node<'_>, model: &Model) -> Ended {
    let remove = json!({"remove": {"provider": model.provider, "name": model.name}});
    match node.host.send(MODEL, remove).await {
        Ok(_) => Ended::Done,
        Err(refusal) if refusal.reason == NOT_FOUND => Ended::Gone,
        Err(refusal) => Ended::Refused(refusal.sentence),
    }
}

fn pond_room(link: u64) -> String {
    format!("pond@{link}")
}

async fn ask(node: &Node<'_>, program: &str, query: Value) -> Result<Value, String> {
    let asked = node.host.ask(program, query).await;
    asked.map_err(|refusal| refusal.sentence)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
