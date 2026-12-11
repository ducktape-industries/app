use super::*;
use crate::wire::{Tip, Tx};

fn located(receipt: Option<Receipt>) -> Located {
    Located {
        height: 9,
        position: 0,
        time: 0,
        tx: Tx {
            hash: [1; 32],
            signer: Vec::new(),
            anchor: Tip {
                height: 7,
                id: [7; 32],
            },
            target: "chat".into(),
            size: 0,
            payload: None,
            receipt,
        },
    }
}

fn applied() -> Receipt {
    Receipt {
        program: "chat".into(),
        outcome: abi::Outcome::Applied { output: Vec::new() },
        events: Vec::new(),
        nested: Vec::new(),
    }
}

const SIGNED: Holding = Holding::Signed {
    until: 263,
    sent: 7,
};

#[test]
fn an_unsigned_write_is_signed_on_the_first_head() {
    assert_eq!(on_head(Holding::Unsigned, 7), Next::Sign);
}

#[test]
fn a_write_sent_on_a_head_waits_for_a_newer_one_before_it_is_looked_up() {
    assert_eq!(on_head(SIGNED, 7), Next::Wait);
    assert_eq!(on_head(SIGNED, 6), Next::Wait);
    assert_eq!(on_head(SIGNED, 8), Next::Look);
}

#[test]
fn a_frame_a_block_carried_ends_the_write_whatever_its_window() {
    for height in [8, 263, 300] {
        assert_eq!(
            looked(SIGNED, height, Ok(Some(located(Some(applied()))))),
            Next::Carried(Box::new(located(Some(applied()))))
        );
    }
    assert_eq!(
        looked(SIGNED, 8, Ok(Some(located(None)))),
        Next::Carried(Box::new(located(None))),
        "carried with no receipt kept is still carried"
    );
}

#[test]
fn a_frame_no_block_carried_is_sent_again_inside_its_window_and_signed_anew_past_it() {
    assert_eq!(looked(SIGNED, 8, Ok(None)), Next::Send);
    assert_eq!(looked(SIGNED, 263, Ok(None)), Next::Send);
    assert_eq!(looked(SIGNED, 264, Ok(None)), Next::Sign);
}

#[test]
fn a_lookup_with_no_answer_waits_for_the_next_head() {
    let lost = Err(Error::Transport("the connection reset".into()));
    assert_eq!(looked(SIGNED, 300, lost), Next::Wait);
    let unreachable = Err(Error::Unreachable("no route".into()));
    assert_eq!(looked(SIGNED, 8, unreachable), Next::Wait);
}

#[test]
fn a_pooled_frame_waits_for_its_block_whatever_the_node_predicts() {
    assert_eq!(after_send(&Ok(applied())), Next::Wait);
    let rejected = Receipt {
        outcome: abi::Outcome::Rejected(Refusal::new(abi::reason::ALREADY_EXISTS, "taken")),
        ..applied()
    };
    assert_eq!(after_send(&Ok(rejected)), Next::Wait);
}

#[test]
fn a_send_whose_answer_went_missing_waits_for_the_next_head() {
    for lost in [
        Error::Transport("the connection reset".into()),
        Error::Unreachable("no route".into()),
        Error::Offline("this device is offline".into()),
        Error::Failed {
            status: 502,
            sentence: "upstream went away".into(),
        },
        Error::Decode(Refusal::new(abi::reason::PROTOCOL, "cut short")),
    ] {
        assert_eq!(after_send(&Err(lost)), Next::Wait);
    }
}

#[test]
fn a_stale_anchor_or_a_carried_frame_is_looked_up_on_the_next_head_not_refused() {
    for reason in [abi::reason::ANCHOR, abi::reason::DUPLICATE] {
        let refused = Err(Error::Refused(Refusal::new(reason, "said by the node")));
        assert_eq!(after_send(&refused), Next::Wait);
    }
}

#[test]
fn any_other_refusal_of_the_node_ends_the_write() {
    let refusal = Refusal::new(abi::reason::UNAUTHORIZED, "the signature does not verify");
    assert_eq!(
        after_send(&Err(Error::Refused(refusal.clone()))),
        Next::Refused(refusal)
    );
}
