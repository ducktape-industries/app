use super::*;
use crate::wire::health::Slow;

#[test]
fn a_page_is_cut_out_of_the_nodes_account_of_its_health() {
    let slow = |height| Slow {
        height,
        total_ms: 60,
        ..Slow::default()
    };
    let mut health = Health {
        now_ms: 2000,
        block_time_ms: 50,
        slow: [4, 12, 6, 10, 8].map(slow).to_vec(),
        ..Health::default()
    };
    health.build.started_ms = 1000;
    health.build.started_at = 3;
    health.tip.height = 12;
    health.remembered.from = Some(4);
    let asked = SlowBlocksAsk {
        since: 4,
        before: Some(11),
        limit: 2,
    };
    let page = page(&health, &asked);
    let heights = page.blocks.iter().map(|block| block.read().unwrap().height);
    assert_eq!(heights.collect::<Vec<_>>(), [10, 8]);
    let observed = SlowBlocksPage {
        observed_at_ms: 2000,
        node_started_at_ms: 1000,
        node_started_at_height: 3,
        tip_height: 12,
        block_time_ms: 50,
        oldest_remembered: Some(4),
        next_before: Some(8),
        blocks: page.blocks.clone(),
    };
    assert_eq!(page, observed);
}

#[test]
fn a_reader_turned_away_is_refused_in_the_networks_words_and_a_height_in_the_routes() {
    let sentence = "this network answers its own accounts";
    let refusal = Refusal::new(reason::UNAUTHORIZED, sentence);
    let turned_away = healthy(400, false, &abi::encode(&refusal)).unwrap_err();
    assert!(
        matches!(&turned_away, Error::Refused(said) if said.sentence == sentence),
        "{turned_away:?}"
    );
    let pruned = br#"{"error":"the node keeps no block at 4"}"#;
    let pruned = healthy(400, false, pruned).unwrap_err();
    assert!(
        matches!(
            &pruned,
            Error::Failed { status: 400, sentence } if sentence == "the node keeps no block at 4"
        ),
        "{pruned:?}"
    );
}
