//! The chain's side: what the network holds of this computer's, whether it still counts on this
//! node, the request each linked network's holder is sent, each link closed and each model removed.

use std::collections::BTreeSet;

use futures::StreamExt as _;
use noded_client::programs::Unanswered;
use noded_client::wire::Network;
use serde_json::{Value, json};

use crate::{
    AccountKeys, Chain, Ended, Held, Link, Model, Node, Reach, Seat, Standing, State, Why,
};

const CROSSPOND: &str = "crosspond";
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

/// The programs the chain steps act on, as the network binds their roles, and the account the key
/// that asks acts as.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reached {
    pub valset: String,
    pub crosspond: Option<String>,
    pub identity: String,
    pub me: Option<u64>,
}

/// Who sits in the epoch at the chain's tip, as a node tells it, and each block it hears of.
pub trait Epochs: Send + Sync {
    fn members(&self) -> rt::Fut<'_, Result<Network, String>>;
    fn blocks(&self) -> rt::BoxStream<'_, Result<(), String>>;
}

impl Epochs for noded_client::Client {
    fn members(&self) -> rt::Fut<'_, Result<Network, String>> {
        Box::pin(async move { self.network().await.map_err(|error| error.to_string()) })
    }

    fn blocks(&self) -> rt::BoxStream<'_, Result<(), String>> {
        let told = futures::stream::try_unfold(None, move |heads| async move {
            let failed = |error: noded_client::Error| error.to_string();
            let mut heads = match heads {
                Some(heads) => heads,
                None => self.heads_kept().await.map_err(failed)?,
            };
            match heads.next().await {
                Some(Ok(_)) => Ok(Some(((), Some(heads)))),
                Some(Err(_)) | None => {
                    self.answering(self.block_time(), true)
                        .await
                        .map_err(failed)?;
                    Ok(Some(((), None)))
                }
            }
        });
        Box::pin(told)
    }
}

pub(crate) async fn reach(node: &Node<'_>, chain: &Chain) -> Result<Reached, Why> {
    let status = node
        .client
        .status()
        .await
        .map_err(|error| error.to_string())?;
    let named = status.network == chain.name;
    let founded = status.time == chain.founded;
    let asked_for = named && founded;
    if !asked_for {
        return Err(Why::ConnectedTo(status.network));
    }
    let bound = |role: &str| {
        let program = status.roles.bound(role).cloned();
        program.map_err(|refusal| refusal.sentence)
    };
    let identity = bound(abi::role::IDENTITY)?;
    Ok(Reached {
        valset: bound(abi::role::VALIDATORS)?,
        crosspond: bound(CROSSPOND).ok(),
        me: account_of(node, &identity).await?,
        identity,
    })
}

async fn account_of(node: &Node<'_>, identity: &str) -> Result<Option<u64>, String> {
    let of_key = json!({"of_key": {"key": hex(&node.signer.public_key())}});
    match node.host.ask(identity, of_key).await {
        Ok(reply) => Ok(reply.get("number").and_then(Value::as_u64)),
        Err(refused) if refused.reason() == Some(abi::reason::UNAUTHORIZED) => Ok(None),
        Err(refused) => Err(refused.logged()),
    }
}

pub(crate) async fn standing(
    reach: &Reach<'_>,
    reached: Reached,
    node_key: Vec<u8>,
) -> Result<Standing, Why> {
    let node = &reach.node;
    let own = hex(&node_key);
    let seat = seat(reach, &reached.valset, &node_key).await?;
    let ends_network = seat == Seat::Alone;
    let links = match (ends_network, reached.crosspond.as_deref()) {
        (true, Some(crosspond)) => links(node, crosspond).await,
        _ => Ok(Vec::new()),
    };
    let models = match reached.me {
        Some(me) => models(node, me, ends_network, &own).await,
        None => Ok(Vec::new()),
    };
    Ok(Standing {
        reached,
        node_key,
        seat,
        links,
        models,
    })
}

async fn validators(node: &Node<'_>, valset: &str) -> Result<Vec<String>, String> {
    let reply = ask(node, valset, json!("validators")).await?;
    let keys = reply.get("validators").and_then(Value::as_array);
    let keys = keys.ok_or("The network did not name its validators.")?;
    let keys = keys
        .iter()
        .filter_map(|key| key.as_str().map(str::to_owned));
    Ok(keys.collect())
}

async fn is_member(node: &Node<'_>, valset: &str, key: &str) -> Result<bool, String> {
    let reply = ask(node, valset, json!({"membership": {"key": key}})).await?;
    let held = reply.get("membership");
    let held = held.ok_or("The network did not say whether this node is a member.")?;
    Ok(!held.is_null())
}

/// What the network counts this node as now. valset says whether it is a member, and the epoch lists
/// each member it opened with, residents too: a validator voted down to resident sits in both until
/// it leaves. A vote heard from a member says nothing of its seat.
async fn seat(reach: &Reach<'_>, valset: &str, node_key: &[u8]) -> Result<Seat, String> {
    let own = hex(node_key);
    let validators = validators(&reach.node, valset).await?;
    if validators == [own.as_str()] {
        return Ok(Seat::Alone);
    }
    if is_member(&reach.node, valset, &own).await? {
        return Ok(Seat::Member);
    }
    let epoch = reach.epochs.members().await?;
    let sits = epoch.members.iter().any(|member| member.key == node_key);
    Ok(match sits {
        true => Seat::Leaving,
        false => Seat::None,
    })
}

/// Waits until the network counts on this node no more: valset let it go, and the epoch it sat in
/// closed. No block past that one is waited for, because the others drop a key their epoch does not
/// hold, so none may reach this node.
pub(crate) async fn handed_over(reach: &Reach<'_>, standing: &Standing) -> Result<(), String> {
    let mut blocks = reach.epochs.blocks();
    loop {
        let now = seat(reach, &standing.reached.valset, &standing.node_key).await?;
        if now == Seat::None {
            return Ok(());
        }
        let block = blocks.next().await;
        block.ok_or("The node stopped telling its blocks.")??;
    }
}

/// Refuses to stop a node the network counts on now, whatever the plan read before. An epoch still
/// open is passed only where the walk waited for it, or the person went on without knowing.
pub(crate) async fn lets_go(reach: &Reach<'_>, standing: &Standing) -> Result<(), Why> {
    let now = seat(reach, &standing.reached.valset, &standing.node_key).await?;
    match (now, standing.hands_over()) {
        (Seat::Member, _) => Err(Why::LeavesFirst),
        (Seat::Leaving, false) => Err(Why::StillCounted),
        (Seat::Leaving, true) | (Seat::None | Seat::Alone, _) => Ok(()),
    }
}

pub(crate) async fn account_keys(
    node: &Node<'_>,
    reached: &Reached,
    kept: &[String],
) -> Result<AccountKeys, Why> {
    let Some(me) = reached.me else {
        return Ok(AccountKeys::Unneeded);
    };
    let reply = ask(node, &reached.identity, json!({"get": {"number": me}})).await?;
    let keys = reply.pointer("/account/control/user/keys");
    let Some(keys) = keys.and_then(Value::as_array) else {
        return Ok(AccountKeys::Unneeded);
    };
    let elsewhere = |key: &Value| {
        let key = key.get("key").and_then(Value::as_str);
        key.is_some_and(|key| !kept.iter().any(|kept| kept == key))
    };
    Ok(match keys.iter().any(elsewhere) {
        true => AccountKeys::Others,
        false => AccountKeys::Only,
    })
}

async fn links(node: &Node<'_>, crosspond: &str) -> Result<Vec<Link>, Why> {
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
) -> Result<Vec<Model>, Why> {
    let mut mine = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"accounts": {"page": {"after": after, "limit": MODELS_PAGE}}});
        let page = match node.host.ask(model::PROGRAM, page).await {
            Ok(page) => page,
            Err(refused) if refused.reason() == Some(abi::reason::UNKNOWN_PROGRAM) => {
                return Ok(mine);
            }
            Err(refused) => return Err(refused.into()),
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

/// Asks the holder of a link to close its end, or closes at once one nobody holds the other end of.
pub(crate) async fn ask_or_close(node: &Node<'_>, reached: &Reached, link: &Link) -> State {
    if !link.confirmed {
        return State::Ended(close_link(node, reached, link.id).await);
    }
    State::Held(match ask_peer(node, reached, link).await {
        Ok(id) => Held::Asked(id),
        Err(why) => Held::Unasked(why.into()),
    })
}

async fn ask_peer(node: &Node<'_>, reached: &Reached, link: &Link) -> Result<String, String> {
    let me = reached.me.ok_or("Your key has no account here.")?;
    let room = pond_room(link.id);
    let id = format!("teardown-{me}-{}", link.id);
    let at = json!({"resource": {"program": chat::PROGRAM, "kind": chat::ROOM, "id": room}, "anchor": []});
    let post = json!({"post_text": {"at": at, "message_id": id, "text": REQUEST}});
    match node.host.send(conversations::PROGRAM, post).await {
        Ok(_) => Ok(id),
        Err(Unanswered::InDoubt) => Ok(id),
        Err(refused) if refused.reason() == Some(abi::reason::ALREADY_EXISTS) => Ok(id),
        Err(refused) => Err(refused.logged()),
    }
}

pub(crate) async fn delivery(
    node: &Node<'_>,
    link: u64,
    message_id: &str,
) -> Result<Delivery, String> {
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
    link: u64,
    message_id: &str,
) -> Result<Option<Ended>, String> {
    match delivery(node, link, message_id).await? {
        Delivery::Delivered | Delivery::Refused(_) => {
            Ok(Some(close_link(node, reached, link).await))
        }
        Delivery::Unsent | Delivery::Owed => Ok(None),
    }
}

pub async fn close_link(node: &Node<'_>, reached: &Reached, link: u64) -> Ended {
    match closed(node, reached, link).await {
        Ok(ended) => ended,
        Err(error) => Ended::Refused(error.into()),
    }
}

async fn closed(node: &Node<'_>, reached: &Reached, link: u64) -> Result<Ended, String> {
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
    let held_by = |holder: &Value| match (holder, reached.me) {
        (Value::Object(holder), Some(me)) => {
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
            let op = op.map_err(Unanswered::logged)?;
            let vote = json!({"vote": {"role": {"role": CROSSPOND, "op": hex(&op)}}});
            node.host.send(&reached.valset, vote).await
        }
    };
    if let Err(refused) = sent {
        return Ok(Ended::Refused(refused.into()));
    }
    let row = read().await?;
    let closed = row.pointer("/link/closed").and_then(Value::as_bool) == Some(true);
    Ok(match closed {
        true => Ended::Done,
        false => Ended::Refused(Why::OthersDecide),
    })
}

pub(crate) async fn remove_model(node: &Node<'_>, model: &Model) -> Ended {
    let remove = json!({"remove": {"provider": model.provider, "name": model.name}});
    match node.host.send(model::PROGRAM, remove).await {
        Ok(_) => Ended::Done,
        Err(refused) if refused.reason() == Some(NOT_FOUND) => Ended::Gone,
        Err(refused) => Ended::Refused(refused.into()),
    }
}

fn pond_room(link: u64) -> String {
    format!("pond@{link}")
}

async fn ask(node: &Node<'_>, program: &str, query: Value) -> Result<Value, String> {
    let asked = node.host.ask(program, query).await;
    asked.map_err(Unanswered::logged)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
