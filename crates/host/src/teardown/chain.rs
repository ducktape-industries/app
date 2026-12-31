//! What a teardown asks of the network itself, by the key the person acts with there: whether that key is their
//! account's last, and, for a network that ends with this computer, that its links close and the other networks hear it,
//! and that everybody in it is told.

use std::collections::BTreeSet;

use futures::StreamExt as _;
use noded_client::programs::{Node, Unanswered};
use serde_json::{Value, json};

use super::{AccountKeys, Chain, Ended, Hears, Link, Tells, Told, Why};

const CROSSPOND: &str = "crosspond";
const PAGE: u64 = 64;
const NAMED: usize = 4;

/// The network a step asks: a node of it, and each block that node hears of.
pub struct Reach<'a> {
    pub node: Node<'a>,
    pub blocks: &'a dyn Blocks,
}

/// Each block a node hears of.
pub trait Blocks: Send + Sync {
    fn blocks(&self) -> rt::BoxStream<'_, Result<(), String>>;
}

impl Blocks for noded_client::Client {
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
                    self.answering(true).await.map_err(failed)?;
                    Ok(Some(((), None)))
                }
            }
        });
        Box::pin(told)
    }
}

/// The programs a teardown asks, as the network binds their roles, and the account the key that asks acts as.
pub(super) struct Reached {
    pub(super) valset: String,
    pub(super) crosspond: Option<String>,
    pub(super) identity: String,
    pub(super) me: Option<u64>,
}

pub(super) async fn reached(node: &Node<'_>, network: &Chain) -> Result<Reached, Why> {
    let status = node.client.status().await;
    let status = status.map_err(|error| error.to_string())?;
    let named = status.network == network.name;
    let founded = status.time == network.founded;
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

async fn account_of(node: &Node<'_>, identity: &str) -> Result<Option<u64>, Why> {
    let of_key = json!({"of_key": {"key": hex(&node.signer.public_key())}});
    match node.host.ask(identity, of_key).await {
        Ok(reply) => Ok(reply.get("number").and_then(Value::as_u64)),
        Err(refused) if refused.reason() == Some(abi::reason::UNAUTHORIZED) => Ok(None),
        Err(refused) => Err(refused.into()),
    }
}

/// Whether the account the person acts as has a key besides the `kept` ones, in hex.
pub(super) async fn account_keys(
    node: &Node<'_>,
    reached: &Reached,
    kept: &[String],
) -> Result<AccountKeys, Why> {
    let Some(me) = reached.me else {
        return Ok(AccountKeys::Unneeded);
    };
    let get = json!({"get": {"number": me}});
    let reply = node.host.ask(&reached.identity, get).await?;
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

/// The links of a network that ends: the open ones, and those closed here that the other end has yet to hear closed.
pub(super) async fn links_of(node: &Node<'_>, reached: &Reached) -> Result<Vec<Link>, Why> {
    let Some(crosspond) = &reached.crosspond else {
        return Ok(Vec::new());
    };
    Ok(links(node, crosspond).await?.left)
}

struct Links {
    left: Vec<Link>,
    /// Whether the crosspond program tells which links the other end has yet to hear closed, as one from before that
    /// question does not.
    tells_the_unheard: bool,
}

async fn links(node: &Node<'_>, crosspond: &str) -> Result<Links, Why> {
    let unheard = match pages(node, crosspond, "untold", "linked").await {
        Ok(rows) => Some(rows.iter().filter_map(Value::as_u64).collect()),
        Err(Unanswered::Unasked(_)) => None,
        Err(unanswered) => return Err(unanswered.into()),
    };
    let tells_the_unheard = unheard.is_some();
    let unheard: BTreeSet<u64> = unheard.unwrap_or_default();
    let rows = pages(node, crosspond, "links", "links").await?;
    let link = |row: &Value| {
        Some(Link {
            id: row.get("link")?.as_u64()?,
            name: row.get("name")?.as_str()?.to_owned(),
            closed: row.get("closed")?.as_bool()?,
        })
    };
    let every = rows.iter().filter_map(link);
    let left = every.filter(|link| !link.closed || unheard.contains(&link.id));
    Ok(Links {
        left: left.collect(),
        tells_the_unheard,
    })
}

async fn pages(
    node: &Node<'_>,
    crosspond: &str,
    query: &str,
    answered: &str,
) -> Result<Vec<Value>, Unanswered> {
    let mut rows = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({ query: {"after": after, "limit": PAGE} });
        let reply = node.host.ask(crosspond, page).await?;
        let page = reply.get(answered);
        let links = page.and_then(|page| page.get("links")?.as_array());
        rows.extend(links.into_iter().flatten().cloned());
        let next = page.and_then(|page| page.get("next"));
        match next.filter(|next| !next.is_null()) {
            Some(next) => after = next.clone(),
            None => return Ok(rows),
        }
    }
}

/// Every link of the network closed, by whoever decides which networks it is linked with, and the other end of each told:
/// the node carries that only as long as it runs, so it stays until they have heard.
pub(super) async fn closed(
    reach: &Reach<'_>,
    reached: &Reached,
    tells: &Tells,
) -> Result<Ended, Why> {
    let node = &reach.node;
    let Some(crosspond) = &reached.crosspond else {
        return Ok(Ended::Gone);
    };
    let mut links = links(node, crosspond).await?;
    let open: Vec<u64> = (links.left.iter())
        .filter(|link| !link.closed)
        .map(|link| link.id)
        .collect();
    if !open.is_empty() {
        close(node, reached, crosspond, &open).await?;
        links = self::links(node, crosspond).await?;
    }
    let mut blocks = reach.blocks.blocks();
    while !links.left.is_empty() {
        let names = links.left.iter().map(|link| link.name.clone());
        let _ = tells.unbounded_send(Told::Waits(names.collect()));
        a_block(&mut blocks).await?;
        links = self::links(node, crosspond).await?;
    }
    Ok(match links.tells_the_unheard {
        true => Ended::Done,
        false => Ended::Unknown,
    })
}

async fn a_block(blocks: &mut rt::BoxStream<'_, Result<(), String>>) -> Result<(), Why> {
    let Some(block) = blocks.next().await else {
        return Err("the node stopped telling its blocks".into());
    };
    Ok(block?)
}

fn its_end(ended: bool) -> Value {
    json!({"vote": {"end": {"ended": ended}}})
}

pub async fn taken_back(reach: &Reach<'_>, network: &Chain) -> Result<(), Why> {
    let node = &reach.node;
    let reached = reached(node, network).await?;
    goes_on(node, &reached).await
}

pub(super) async fn goes_on(node: &Node<'_>, reached: &Reached) -> Result<(), Why> {
    node.host.send(&reached.valset, its_end(false)).await?;
    match is_told(node, reached).await? {
        Some(_) => Err(Why::OthersApprove),
        None => Ok(()),
    }
}

pub(super) async fn hears_of(node: &Node<'_>, reached: &Reached, kept: &[String]) -> Option<Hears> {
    let says_its_end = node
        .host
        .encode(&reached.valset, its_end(true))
        .await
        .is_ok();
    if !says_its_end {
        return None;
    }
    let page = json!({"after": null, "limit": NAMED + 1});
    let people = json!({"find": {"which": {"of": "person"}, "page": page}});
    let Ok(people) = node.host.ask(&reached.identity, people).await else {
        return Some(Hears::People {
            named: Vec::new(),
            more: 0,
        });
    };
    let all = people.pointer("/listed/all").and_then(Value::as_u64);
    let who_ends_it = u64::from(reached.me.is_some());
    let others = all.unwrap_or_default().saturating_sub(who_ends_it);
    if others == 0 {
        let keys = account_keys(node, reached, kept).await;
        return (keys == Ok(AccountKeys::Others)).then_some(Hears::OwnDevices);
    }
    let listed = people
        .pointer("/listed/accounts/items")
        .and_then(Value::as_array);
    let is_me = |person: &&Value| person.get("number").and_then(Value::as_u64) == reached.me;
    let named = listed
        .into_iter()
        .flatten()
        .filter(|person| !is_me(person))
        .filter_map(|person| Some(person.get("name")?.as_str()?.to_owned()));
    let room = match usize::try_from(others) {
        Ok(others) if others <= NAMED => others,
        _ => NAMED - 1,
    };
    let named: Vec<String> = named.take(room).collect();
    let more = others - named.len() as u64;
    Some(Hears::People { named, more })
}

pub(super) async fn told(
    reach: &Reach<'_>,
    reached: &Reached,
    tells: &Tells,
) -> Result<Ended, Why> {
    let node = &reach.node;
    if is_told(node, reached).await?.is_none() {
        node.host.send(&reached.valset, its_end(true)).await?;
    }
    let mut blocks = reach.blocks.blocks();
    loop {
        match is_told(node, reached).await? {
            Some(true) => return Ok(Ended::Done),
            Some(false) => {
                let _ = tells.unbounded_send(Told::Waits(Vec::new()));
            }
            None => return Err(Why::OthersApprove),
        }
        a_block(&mut blocks).await?;
    }
}

async fn is_told(node: &Node<'_>, reached: &Reached) -> Result<Option<bool>, Why> {
    let settings = json!({"settings": {"at_height": null}});
    let settings = node.host.ask(&reached.valset, settings).await?;
    let ended = settings
        .pointer("/settings/ended")
        .filter(|ended| !ended.is_null());
    Ok(ended.map(|ended| ended.get("told") != Some(&json!(false))))
}

async fn close(
    node: &Node<'_>,
    reached: &Reached,
    crosspond: &str,
    open: &[u64],
) -> Result<(), Why> {
    let holder = node.host.ask(crosspond, json!("holder")).await?;
    let decides = holder
        .get("holder")
        .is_some_and(|holder| is_held_by(holder, reached.me));
    let whole = json!("close_all");
    let closes_all_at_once = node.host.encode(crosspond, whole.clone()).await.is_ok();
    let ops = match closes_all_at_once {
        true => vec![whole],
        false => {
            let each = open.iter().map(|link| json!({"close": {"link": link}}));
            each.collect()
        }
    };
    for op in ops {
        if decides {
            node.host.send(crosspond, op).await?;
            continue;
        }
        let op = hex(&node.host.encode(crosspond, op).await?);
        let vote = json!({"vote": {"role": {"role": CROSSPOND, "op": op}}});
        node.host.send(&reached.valset, vote).await?;
    }
    Ok(())
}

fn is_held_by(holder: &Value, me: Option<u64>) -> bool {
    let (Value::Object(holder), Some(me)) = (holder, me) else {
        return false;
    };
    let one = holder.get("account").and_then(Value::as_u64) == Some(me);
    let several = holder.get("accounts").and_then(Value::as_array);
    let among = several.is_some_and(|accounts| accounts.contains(&json!(me)));
    one || among
}

fn hex(bytes: &[u8]) -> String {
    noded_client::hex::hex_encode(bytes)
}
