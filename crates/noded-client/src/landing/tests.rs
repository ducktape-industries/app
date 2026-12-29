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
    first: 8,
    until: 263,
    sent: 7,
    may_be_held: true,
};

fn found(located: Option<Located>) -> Result<TxFound> {
    Ok(TxFound {
        located,
        covers: None,
    })
}

fn absent(from: u64, through: u64) -> Result<TxFound> {
    Ok(TxFound {
        located: None,
        covers: Some(Covers { from, through }),
    })
}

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
            looked(SIGNED, height, found(Some(located(Some(applied()))))),
            Next::Carried(Box::new(located(Some(applied()))))
        );
    }
    assert_eq!(
        looked(SIGNED, 8, found(Some(located(None)))),
        Next::Carried(Box::new(located(None))),
        "carried with no receipt kept is still carried"
    );
}

#[test]
fn a_frame_no_block_carried_is_sent_again_inside_its_window_and_signed_anew_past_it() {
    assert_eq!(looked(SIGNED, 8, found(None)), Next::Send);
    assert_eq!(looked(SIGNED, 263, found(None)), Next::Send);
    assert_eq!(looked(SIGNED, 264, absent(8, 264)), Next::Sign);
    assert_eq!(looked(SIGNED, 264, absent(0, 263)), Next::Sign);
}

#[test]
fn a_frame_is_never_signed_anew_on_an_answer_that_leaves_out_a_block_of_its_window() {
    assert_eq!(looked(SIGNED, 1100, absent(9, 1100)), Next::Unknown);
    assert_eq!(
        looked(SIGNED, 264, found(None)),
        Next::Unknown,
        "a node that does not say what it covers"
    );
    assert_eq!(
        looked(SIGNED, 264, absent(8, 262)),
        Next::Wait,
        "a node that has not reached the window's end answers on a later head"
    );
}

#[test]
fn a_frame_no_node_took_is_signed_anew_past_its_window_whatever_the_node_covers() {
    let unsent = Holding::Signed {
        first: 8,
        until: 263,
        sent: 7,
        may_be_held: false,
    };
    assert_eq!(looked(unsent, 5000, found(None)), Next::Sign);
    assert_eq!(looked(unsent, 263, found(None)), Next::Send);
}

#[test]
fn a_lookup_with_no_answer_waits_for_the_next_head() {
    let lost = Err(Error::Transport(crate::words::own("the connection reset")));
    assert_eq!(looked(SIGNED, 300, lost), Next::Wait);
    let unreachable = Err(Error::Unreachable(crate::words::own("no route")));
    assert_eq!(looked(SIGNED, 8, unreachable), Next::Wait);
}

#[test]
fn a_pooled_frame_waits_for_its_block_whatever_the_node_predicts() {
    assert_eq!(after_send(&Ok(applied()), false), Next::Wait);
    let rejected = Receipt {
        outcome: abi::Outcome::Rejected(Refusal::new(abi::reason::ALREADY_EXISTS, "taken")),
        ..applied()
    };
    assert_eq!(after_send(&Ok(rejected), false), Next::Wait);
}

#[test]
fn a_send_whose_answer_went_missing_waits_for_the_next_head() {
    for lost in [
        Error::Transport(crate::words::own("the connection reset")),
        Error::Unreachable(crate::words::own("no route")),
        Error::Offline(crate::words::own("this device is offline")),
        Error::Failed {
            status: 502,
            sentence: "upstream went away".into(),
        },
        Error::NotANode { status: 403 },
        Error::Decode(Refusal::new(abi::reason::PROTOCOL, "cut short")),
    ] {
        assert_eq!(after_send(&Err(lost), false), Next::Wait);
    }
}

#[test]
fn a_stale_anchor_or_a_carried_frame_is_looked_up_on_the_next_head_not_refused() {
    for reason in [abi::reason::ANCHOR, abi::reason::DUPLICATE] {
        let refused = Err(Error::Refused(Refusal::new(reason, "said by the node")));
        assert_eq!(after_send(&refused, false), Next::Wait);
    }
}

#[test]
fn any_other_refusal_of_the_node_ends_the_write() {
    let refusal = Refusal::new(abi::reason::UNAUTHORIZED, "the signature does not verify");
    assert_eq!(
        after_send(&Err(Error::Refused(refusal.clone())), false),
        Next::Refused(refusal)
    );
}

#[test]
fn a_refusal_of_a_frame_a_node_may_already_hold_does_not_end_the_write() {
    let refusal = Refusal::new(abi::reason::UNAUTHORIZED, "the key was removed");
    let refused = Err(Error::Refused(refusal));
    assert_eq!(after_send(&refused, true), Next::Wait);
    assert!(!a_node_may_hold_it_after(&refused));
}

#[test]
fn a_node_took_a_frame_only_once_it_answered_so() {
    let refused = |reason| Err(Error::Refused(Refusal::new(reason, "said by the node")));
    assert!(a_node_took_it(&Ok(applied())));
    assert!(a_node_took_it(&refused(abi::reason::DUPLICATE)));
    let lost = Err(Error::Transport(crate::words::own("the connection reset")));
    for untaken in [refused(abi::reason::ANCHOR), lost] {
        assert!(!a_node_took_it(&untaken), "{untaken:?}");
    }
}

#[test]
fn an_answer_no_node_wrote_is_told_from_one_a_node_did() {
    let of_no_node = [
        Error::Transport(crate::words::own("the connection reset")),
        Error::Unreachable(crate::words::own("no route")),
        Error::Offline(crate::words::own("this device is offline")),
        Error::Failed {
            status: 502,
            sentence: "upstream went away".into(),
        },
        Error::NotANode { status: 403 },
    ];
    for error in of_no_node {
        assert!(came_from_no_node::<()>(&Err(error)));
    }
    let refused = Error::Refused(Refusal::new(abi::reason::ANCHOR, "the node is behind"));
    assert!(!came_from_no_node::<()>(&Err(refused)));
    assert!(!came_from_no_node(&Ok(())));
}

#[test]
fn only_a_send_that_reached_no_node_leaves_a_frame_that_cannot_land() {
    let duplicate = Refusal::new(abi::reason::DUPLICATE, "held");
    for held in [
        Ok(applied()),
        Err(Error::Refused(duplicate)),
        Err(Error::Transport(crate::words::own("the connection reset"))),
        Err(Error::NotANode { status: 403 }),
    ] {
        assert!(a_node_may_hold_it_after(&held), "{held:?}");
    }
    assert!(!a_node_may_hold_it_after(&Err(Error::Unreachable(
        crate::words::own("no route")
    ))));
    assert!(!a_node_may_hold_it_after(&Err(Error::Offline(
        crate::words::own("this device is offline")
    ))));
}
