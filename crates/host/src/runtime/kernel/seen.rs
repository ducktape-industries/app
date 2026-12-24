//! The alerts the person saw here, told to the node their network's push role sends from, so it wakes
//! no other device of theirs for one. Only that node opens what it is told.
use push_contract::{Key, Op, Query, ROLE, Reply, Saw};

use super::node::{Node, land_unasked, node_of, query, transport_failed};
use super::*;
use crate::runtime::notify::CenterHandle;

pub(super) async fn telling(center: &CenterHandle, chain: &str, reader: u64) {
    let mut heard = center.lock().heard();
    loop {
        let _seen = *heard.borrow_and_update();
        if let Some(node) = node_of(chain) {
            tell(center, chain, |saw| say(&node, reader, saw)).await;
        }
        if heard.changed().await.is_err() {
            return;
        }
    }
}

async fn tell<Saying: Future<Output = Result<(), wire::Error>>>(
    center: &CenterHandle,
    chain: &str,
    say: impl Fn(Saw) -> Saying,
) {
    loop {
        let changes = center.lock().alerts_seen(chain, Saw::MOST);
        if changes.is_empty() {
            return;
        }
        let saw = Saw {
            changes: changes.clone(),
        };
        if let Err(refused) = say(saw).await {
            tracing::info!(target: "ducktape::app", chain, %refused, "the alerts seen here were not told");
            let unasked = transport_failed(&refused) || refused.code == refusal::SESSION_LOCKED;
            if unasked {
                return;
            }
        }
        center.lock().alerts_told(chain, &changes);
    }
}

async fn say(node: &Node, reader: u64, saw: Saw) -> Result<(), wire::Error> {
    let push = node.client.bound(ROLE).await.map_err(refused)?;
    let key = (node.seat()?.seated_key().await).map_err(backend::unsigned)?;
    let account = reader;
    let ask = wire::encode(&methods::Call {
        target: push.clone(),
        body: abi::encode(&Query::SeenTo { account, key }),
    });
    let answered = query(node.clone(), ask).await?;
    let Ok(Reply::SeenTo(Some(sender))) = abi::decode::<Reply>(&answered) else {
        return Ok(());
    };
    land_unasked(node, ROLE, sealed(&push, sender, &saw)?).await
}

fn sealed(push: &str, sender: Key, saw: &Saw) -> Result<Vec<u8>, wire::Error> {
    let random = delivery::Seeds {
        ephemeral: rand::random(),
        file_key: rand::random(),
        nonce: rand::random(),
    };
    let sealed = saw.seal(push, &sender, &random).map_err(host_fault)?;
    Ok(abi::encode(&Op::Seen { sender, sealed }))
}

#[cfg(test)]
mod tests;
