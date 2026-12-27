//! Bounded node-local slow-block reads preserve gaps and observation metadata.
use super::*;

fn health(heights: &[u64]) -> Health {
    let mut health = Health {
        now_ms: 2000,
        block_time_ms: 50,
        slow: heights
            .iter()
            .map(|height| Slow {
                height: *height,
                total_ms: 60,
                ..Slow::default()
            })
            .collect(),
        ..Health::default()
    };
    health.build.started_ms = 1000;
    health.build.started_at = 3;
    health.tip.height = 12;
    health.remembered.from = Some(4);
    health
}

#[test]
fn pages_are_newest_first_exclusive_and_bounded() {
    let ask = SlowBlocksAsk {
        since: 4,
        before: Some(11),
        limit: 2,
    };
    let first = page(health(&[4, 12, 6, 10, 8, 10]), &ask);
    assert_eq!(
        first.blocks.iter().map(|b| b.height).collect::<Vec<_>>(),
        [10, 8]
    );
    assert_eq!(first.next_before, Some(8));
    let next = page(
        health(&[4, 12, 6, 10, 8]),
        &SlowBlocksAsk {
            before: first.next_before,
            ..ask
        },
    );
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
        let page = page(
            health(&heights),
            &SlowBlocksAsk {
                since: 0,
                before: None,
                limit: 0,
            },
        );
        assert!(page.blocks.is_empty());
        assert_eq!(page.next_before, None);
    }
    let page = page(
        health(&[4, 6]),
        &SlowBlocksAsk {
            since: 7,
            before: None,
            limit: 10,
        },
    );
    assert!(page.blocks.is_empty());
    assert_eq!(page.oldest_remembered, Some(4));
}

#[test]
fn a_reader_turned_away_is_refused_in_the_networks_words_and_a_height_in_the_routes() {
    let sentence = "this network answers its own accounts";
    let refusal = abi::Refusal::new(abi::reason::UNAUTHORIZED, sentence);
    let turned_away = answered(400, false, &abi::encode(&refusal)).unwrap_err();
    assert!(
        matches!(&turned_away, crate::Error::Refused(said) if said.sentence == sentence),
        "{turned_away:?}"
    );
    let pruned = br#"{"error":"the node keeps no block at 4"}"#;
    let pruned = answered(400, false, pruned).unwrap_err();
    assert!(
        matches!(
            &pruned,
            crate::Error::Failed { status: 400, sentence } if sentence == "the node keeps no block at 4"
        ),
        "{pruned:?}"
    );
}
