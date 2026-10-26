//! Node-local slow-block measurements, with explicit observation and retention metadata.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlowBlocksAsk {
    pub since: u64,
    pub before: Option<u64>,
    pub limit: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlowBlocksPage {
    pub observed_at_ms: u64,
    pub node_started_at_ms: u64,
    pub node_started_at_height: u64,
    pub tip_height: u64,
    pub block_time_ms: u64,
    pub oldest_remembered: Option<u64>,
    pub blocks: Vec<SlowBlock>,
    pub next_before: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlowBlock {
    pub height: u64,
    pub total_ms: u64,
    pub behind_ms: u64,
    pub commands: u64,
    pub commands_ms: u64,
    pub executing_ms: u64,
    pub committing_ms: u64,
    pub verifying_ms: u64,
    pub publishing_ms: u64,
    pub recording_ms: u64,
    pub proposer_ms: u64,
    pub history_ms: u64,
    pub receipting_ms: u64,
    pub seating_ms: u64,
    pub snapshot_ms: u64,
    pub slowest: Option<SlowestTransaction>,
    pub commit_step: Option<SlowestCommitStep>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlowestTransaction {
    pub ms: u64,
    pub program: String,
    pub position: u32,
    pub tx: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlowestCommitStep {
    pub step: String,
    pub program: Option<String>,
    pub ms: u64,
}

#[derive(Deserialize)]
struct Health {
    now_ms: u64,
    block_time_ms: u64,
    build: Build,
    tip: Tip,
    slow: Vec<SlowBlock>,
    remembered: Remembered,
}

#[derive(Deserialize)]
struct Build {
    started_ms: u64,
    started_at: u64,
}

#[derive(Deserialize)]
struct Tip {
    height: u64,
}

#[derive(Deserialize)]
struct Remembered {
    from: Option<u64>,
}

impl Health {
    fn page(mut self, ask: &SlowBlocksAsk) -> SlowBlocksPage {
        self.slow.retain(|block| {
            block.height >= ask.since && ask.before.is_none_or(|before| block.height < before)
        });
        self.slow
            .sort_by_key(|block| std::cmp::Reverse(block.height));
        self.slow.dedup_by_key(|block| block.height);
        let more = self.slow.len() > ask.limit as usize;
        self.slow.truncate(ask.limit as usize);
        let next_before = match more {
            true => self.slow.last().map(|block| block.height),
            false => None,
        };
        SlowBlocksPage {
            observed_at_ms: self.now_ms,
            node_started_at_ms: self.build.started_ms,
            node_started_at_height: self.build.started_at,
            tip_height: self.tip.height,
            block_time_ms: self.block_time_ms,
            oldest_remembered: self.remembered.from,
            blocks: self.slow,
            next_before,
        }
    }
}

impl crate::Client {
    pub async fn slow_blocks(&self, ask: &SlowBlocksAsk) -> crate::Result<SlowBlocksPage> {
        let url = self.url(&format!("/v1/health?since={}", ask.since));
        let answer = self.http.get(&url).await?;
        let status = answer.status();
        let body = answer.bytes().await?;
        if status != 200 {
            #[derive(Deserialize)]
            struct Failed {
                error: String,
            }
            let sentence = serde_json::from_slice::<Failed>(&body)
                .map(|failed| failed.error)
                .unwrap_or_else(|_| String::from_utf8_lossy(&body).into_owned());
            return Err(crate::Error::Failed { status, sentence });
        }
        let health: Health =
            serde_json::from_slice(&body).map_err(|error| crate::undecoded(&error.to_string()))?;
        Ok(health.page(ask))
    }
}

#[cfg(test)]
mod tests;
