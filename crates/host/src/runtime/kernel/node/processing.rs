//! The connected node's remembered slow blocks, bounded by the view's requested range.
use super::*;

pub(in crate::runtime::kernel) fn slow_blocks(node: Node, ask: Vec<u8>) -> Answered {
    Box::pin(async move {
        let ask = methods::ChainSlowBlocks::decode_request(&ask).map_err(malformed)?;
        let page = node
            .client
            .slow_blocks(&noded_client::health::SlowBlocksAsk {
                since: ask.since,
                before: ask.before,
                limit: ask.limit,
            })
            .await
            .map_err(refused)?;
        Ok(methods::encode(&methods::SlowBlocksPage {
            observed_at_ms: page.observed_at_ms,
            node_started_at_ms: page.node_started_at_ms,
            node_started_at_height: page.node_started_at_height,
            tip_height: page.tip_height,
            block_time_ms: page.block_time_ms,
            oldest_remembered: page.oldest_remembered,
            next_before: page.next_before,
            blocks: page
                .blocks
                .into_iter()
                .map(|block| methods::SlowBlock {
                    height: block.height,
                    total_ms: block.total_ms,
                    behind_ms: block.behind_ms,
                    commands: block.commands,
                    commands_ms: block.commands_ms,
                    executing_ms: block.executing_ms,
                    committing_ms: block.committing_ms,
                    verifying_ms: block.verifying_ms,
                    publishing_ms: block.publishing_ms,
                    recording_ms: block.recording_ms,
                    proposer_ms: block.proposer_ms,
                    history_ms: block.history_ms,
                    receipting_ms: block.receipting_ms,
                    seating_ms: block.seating_ms,
                    snapshot_ms: block.snapshot_ms,
                    slowest: block.slowest.map(|tx| methods::SlowestTransaction {
                        ms: tx.ms,
                        program: tx.program,
                        position: tx.position,
                        tx: tx.tx,
                    }),
                    commit_step: block.commit_step.map(|step| methods::SlowestCommitStep {
                        ms: step.ms,
                        program: step.program,
                        step: step.step,
                    }),
                })
                .collect(),
        }))
    })
}
