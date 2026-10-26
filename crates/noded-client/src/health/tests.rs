//! Bounded node-local slow-block reads preserve gaps and observation metadata.
use super::*;

fn health(heights: &[u64]) -> Health {
    Health {
        now_ms: 2000,
        block_time_ms: 50,
        build: Build {
            started_ms: 1000,
            started_at: 3,
        },
        tip: Tip { height: 12 },
        slow: heights
            .iter()
            .map(|height| SlowBlock {
                height: *height,
                total_ms: 60,
                ..Default::default()
            })
            .collect(),
        remembered: Remembered { from: Some(4) },
    }
}

#[test]
fn pages_are_newest_first_exclusive_and_bounded() {
    let ask = SlowBlocksAsk {
        since: 4,
        before: Some(11),
        limit: 2,
    };
    let first = health(&[4, 12, 6, 10, 8, 10]).page(&ask);
    assert_eq!(
        first.blocks.iter().map(|b| b.height).collect::<Vec<_>>(),
        [10, 8]
    );
    assert_eq!(first.next_before, Some(8));
    let next = health(&[4, 12, 6, 10, 8]).page(&SlowBlocksAsk {
        before: first.next_before,
        ..ask
    });
    assert_eq!(
        next.blocks.iter().map(|b| b.height).collect::<Vec<_>>(),
        [6, 4]
    );
    assert_eq!(next.next_before, None);
    assert_eq!(first.node_started_at_height, 3);
    assert_eq!(first.node_started_at_ms, 1000);
    assert_eq!(first.observed_at_ms, 2000);
    assert_eq!(first.oldest_remembered, Some(4));
    assert_eq!(first.tip_height, 12);
}

#[test]
fn absent_or_zero_limit_never_invents_measurements_or_a_cursor() {
    for heights in [vec![], vec![4, 6]] {
        let page = health(&heights).page(&SlowBlocksAsk {
            since: 0,
            before: None,
            limit: 0,
        });
        assert!(page.blocks.is_empty());
        assert_eq!(page.next_before, None);
    }
    let page = health(&[4, 6]).page(&SlowBlocksAsk {
        since: 7,
        before: None,
        limit: 10,
    });
    assert!(page.blocks.is_empty());
    assert_eq!(page.oldest_remembered, Some(4));
}
