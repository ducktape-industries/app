//! The slow blocks a node remembers, a bounded page at a time, with when and since when it saw them.
use crate::wire::health::{Health, Refused, Slow};
use crate::wire::route;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlowBlocksAsk {
    pub since: u64,
    pub before: Option<u64>,
    pub limit: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlowBlocksPage {
    pub observed_at_ms: u64,
    pub node_started_at_ms: u64,
    pub node_started_at_height: u64,
    pub tip_height: u64,
    pub block_time_ms: u64,
    pub oldest_remembered: Option<u64>,
    pub blocks: Vec<Slow>,
    pub next_before: Option<u64>,
}

fn page(health: Health, ask: &SlowBlocksAsk) -> SlowBlocksPage {
    let mut blocks = health.slow;
    blocks.retain(|block| {
        block.height >= ask.since && ask.before.is_none_or(|before| block.height < before)
    });
    blocks.sort_by_key(|block| std::cmp::Reverse(block.height));
    blocks.dedup_by_key(|block| block.height);
    let more = blocks.len() > ask.limit as usize;
    blocks.truncate(ask.limit as usize);
    let next_before = match more {
        true => blocks.last().map(|block| block.height),
        false => None,
    };
    SlowBlocksPage {
        observed_at_ms: health.now_ms,
        node_started_at_ms: health.build.started_ms,
        node_started_at_height: health.build.started_at,
        tip_height: health.tip.height,
        block_time_ms: health.block_time_ms,
        oldest_remembered: health.remembered.from,
        blocks,
        next_before,
    }
}

/// The route answers in JSON and refuses a height it keeps no block at in JSON too. Who may read is
/// judged before it, as for every read of the chain, and refused as every read is.
fn answered(status: u16, plain: bool, body: &[u8]) -> crate::Result<Health> {
    if status == 200 {
        return serde_json::from_slice(body).map_err(|error| crate::undecoded(&error.to_string()));
    }
    Err(match serde_json::from_slice::<Refused>(body) {
        Ok(refused) => crate::Error::Failed {
            status,
            sentence: refused.error,
        },
        Err(_) => crate::refusal(status, plain, body),
    })
}

impl crate::Client {
    pub async fn slow_blocks(&self, ask: &SlowBlocksAsk) -> crate::Result<SlowBlocksPage> {
        let path = format!("{}?since={}", route::HEALTH, ask.since);
        let read = self.read(&path, |url, pass| async move {
            let answer = self.http().get_with(&url, &crate::carrying(pass)).await?;
            let (status, plain) = (answer.status(), answer.plain());
            answered(status, plain, &answer.bytes().await?)
        });
        Ok(page(read.await?, ask))
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
