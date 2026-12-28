//! The eight facts a node from before `/v1/tells` answers, each at the route it had for it then. Closed:
//! whatever a node learns to tell later it tells by its name, so nothing is added here, and all of it
//! goes with the last such node.
use abi::reason;

use super::untold;
use crate::wire::health::{Health, Refused};
use crate::wire::tells::{self, SlowBlocksAsk, SlowBlocksPage, Tell as _};
use crate::wire::{CoreAsk, route};
use crate::{Client, Error, Refusal, Result, accepted, carrying};

pub(super) async fn told(node: &Client, name: &str, asked: Vec<u8>) -> Result<Vec<u8>> {
    match name {
        tells::Network::NAME => got(node, route::NETWORK).await,
        tells::SlowBlocks::NAME => slow_blocks(node, &asked).await,
        tells::Storage::NAME => node.told_at(route::STORAGE, asked).await,
        tells::Traffic::NAME => node.told_at(route::TRAFFIC, asked).await,
        tells::Catalog::NAME => node.told_at(route::CATALOG, asked).await,
        tells::Pack::NAME => node.told_at(route::PACK, asked).await,
        tells::Core::NAME => {
            let taking_nothing = abi::encode(&CoreAsk::default());
            node.told_at(route::CORE, taking_nothing).await
        }
        tells::CoreSource::NAME => got(node, route::CORE_SOURCE).await,
        _ => Err(untold(name)),
    }
}

async fn got(node: &Client, route: &str) -> Result<Vec<u8>> {
    node.read(route, |url, pass| async move {
        let answer = node.http().get_with(&url, &carrying(pass)).await?;
        Ok(accepted(answer).await?.bytes().await?.to_vec())
    })
    .await
}

async fn slow_blocks(node: &Client, asked: &[u8]) -> Result<Vec<u8>> {
    let asked: SlowBlocksAsk = abi::open::read(asked).ok_or_else(|| {
        let sentence = "the body is no ask for slow blocks";
        Error::Refused(Refusal::new(reason::INVALID_INPUT, sentence))
    })?;
    let path = format!("{}?since={}", route::HEALTH, asked.since);
    let health = node.read(&path, |url, pass| async move {
        let answer = node.http().get_with(&url, &carrying(pass)).await?;
        let (status, plain) = (answer.status(), answer.plain());
        healthy(status, plain, &answer.bytes().await?)
    });
    Ok(abi::encode(&page(&health.await?, &asked)))
}

/// The route answers in JSON and refuses a height it keeps no block at in JSON too. Who may read is
/// judged before it, as for every read of the chain, and refused as every read is.
fn healthy(status: u16, plain: bool, body: &[u8]) -> Result<Health> {
    if status == 200 {
        return serde_json::from_slice(body).map_err(|error| crate::undecoded(&error.to_string()));
    }
    Err(match serde_json::from_slice::<Refused>(body) {
        Ok(refused) => Error::Failed {
            status,
            sentence: refused.error,
        },
        Err(_) => crate::refusal(status, plain, body),
    })
}

fn page(health: &Health, asked: &SlowBlocksAsk) -> SlowBlocksPage {
    let observed = SlowBlocksPage {
        observed_at_ms: health.now_ms,
        node_started_at_ms: health.build.started_ms,
        node_started_at_height: health.build.started_at,
        tip_height: health.tip.height,
        block_time_ms: health.block_time_ms,
        oldest_remembered: health.remembered.from,
        ..SlowBlocksPage::default()
    };
    observed.of(asked, &health.slow)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
