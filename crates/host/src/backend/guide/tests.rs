use super::*;
use model_wire::{Block, Class, Failure, Lane, Stop, Usage};

fn sealed_to(key: [u8; 32], event: &Event) -> Vec<u8> {
    let plain = serde_json::to_vec(event).unwrap();
    let (from, text) = node_seal::seal(key, &plain).unwrap();
    [from.as_slice(), &text].concat()
}

fn reply() -> Reply {
    Reply {
        model: "a model".to_owned(),
        lane: Lane::of("anthropic", "a model"),
        said: vec![Block::Text {
            text: "This is Chat.".to_owned(),
            citations: Vec::new(),
        }],
        stop: Stop::EndTurn,
        usage: Usage::default(),
        prompt: None,
        context: None,
        stop_details: None,
    }
}

#[test]
fn an_answer_sealed_to_the_turns_one_time_key_opens_to_its_reply() {
    let reply_key = SealKey::from_seed([3; 32]);
    let body = sealed_to(reply_key.public(), &Event::Reply(reply()));
    assert_eq!(opened(&reply_key, 200, &body), Ok(reply()));
}

#[test]
fn an_answer_sealed_to_another_key_a_failure_or_a_refusal_is_no_reply() {
    let reply_key = SealKey::from_seed([3; 32]);
    let other = SealKey::from_seed([4; 32]);
    let elsewhere = sealed_to(other.public(), &Event::Reply(reply()));
    assert!(opened(&reply_key, 200, &elsewhere).is_err());
    let failure = Failure::new(Class::Wire, "no account answered");
    let failed = sealed_to(reply_key.public(), &Event::Failed(failure));
    assert_eq!(
        opened(&reply_key, 200, &failed),
        Err("no account answered".to_owned())
    );
    let refused = opened(&reply_key, 400, b"a sealed turn starts with its key");
    assert_eq!(
        refused,
        Err("the gateway answered 400: a sealed turn starts with its key".to_owned())
    );
}

#[test]
fn bytes_go_out_as_the_hex_they_come_back_as() {
    let bytes = vec![0, 15, 16, 255];
    assert_eq!(hex(&bytes), "000f10ff");
    assert_eq!(unhex("000f10ff"), Some(bytes));
    assert_eq!(unhex("0g"), None);
    assert_eq!(unhex("abc"), None);
}

#[test]
fn a_write_under_sealed_answers_is_told_apart_from_the_rest() {
    assert!(holds(b"sealed-answer/\x00\x00\x00\x01", SEALED_ANSWERS));
    assert!(!holds(b"thread/1", SEALED_ANSWERS));
}
