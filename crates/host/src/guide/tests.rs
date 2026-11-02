use super::*;
use model_wire::{Lane, Stop, Usage};

fn reply(said: Vec<Block>) -> Reply {
    Reply {
        model: "a model".to_owned(),
        lane: Lane::of("anthropic", "a model"),
        said,
        stop: Stop::ToolUse,
        usage: Usage::default(),
        prompt: None,
        context: None,
        stop_details: None,
    }
}

fn called(id: &str, name: &str, input: Value) -> Block {
    Block::ToolUse {
        id: id.to_owned(),
        name: name.to_owned(),
        input: input.to_string(),
    }
}

fn words(text: &str) -> Block {
    Block::Text {
        text: text.to_owned(),
        citations: Vec::new(),
    }
}

fn guide() -> Guide {
    Guide::new(
        "Kevin",
        "duckpond",
        vec![("chat".to_owned(), "Chat".to_owned())],
    )
}

fn last_blocks(guide: &Guide) -> Vec<UserBlock> {
    match guide.turn("m").messages.last() {
        Some(Message::User { blocks }) => blocks.clone(),
        other => panic!("the turn ends with no person's message: {other:?}"),
    }
}

fn result(call: &str, failed: bool, text: &str) -> UserBlock {
    UserBlock::Result {
        call: call.to_owned(),
        failed,
        content: vec![Shown::Text {
            text: text.to_owned(),
        }],
    }
}

fn opened() -> Outcome {
    Outcome {
        line: Some((Done::Opened, "Opened Chat".to_owned())),
        told: Ok("chat opened".to_owned()),
    }
}

#[test]
fn a_new_guide_greets_the_person_and_offers_the_tour_unseeing() {
    let guide = guide();
    assert!(matches!(&guide.lines()[0], Line::Said(said) if said.starts_with("Hi Kevin")));
    assert_eq!(guide.replies(), [SHOW_ME_AROUND, ON_MY_OWN]);
    assert_eq!(*guide.stage(), Stage::Listening);
    assert!(!guide.seeing());
}

#[test]
fn the_persons_words_ask_a_turn_that_carries_the_tools_and_the_views() {
    let mut guide = guide();
    assert_eq!(guide.say(SHOW_ME_AROUND), Heard::Ask);
    assert_eq!(*guide.stage(), Stage::Asking);
    assert!(guide.replies().is_empty());
    let turn = guide.turn("claude-opus-5-5");
    assert_eq!(turn.model, "claude-opus-5-5");
    let named: Vec<&str> = turn.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(named, [OPEN, LOOK, POINT, WAIT, REPLIES]);
    assert!(turn.system[0].contains("duck://chat"));
    let said = UserBlock::Text {
        text: SHOW_ME_AROUND.to_owned(),
    };
    assert_eq!(last_blocks(&guide), [said]);
}

#[test]
fn a_call_that_sees_is_refused_until_the_person_lets_it_see() {
    let mut guide = guide();
    guide.say(SHOW_ME_AROUND);
    let calls = guide.answered(reply(vec![
        words("This is Chat."),
        called("open", OPEN, json!({"link": "duck://chat"})),
        called("look", LOOK, json!({"window": "chat"})),
    ]));
    let open = Call::Open {
        link: "duck://chat".to_owned(),
    };
    assert_eq!(calls, Then::Perform(vec![("open".to_owned(), open)]));
    assert_eq!(*guide.stage(), Stage::Doing);
    assert!(guide.done("open", opened()));
    assert_eq!(*guide.stage(), Stage::Asking);
    let told = [
        result("look", true, UNSEEN),
        result("open", false, "chat opened"),
    ];
    assert_eq!(last_blocks(&guide), told);
    guide.let_see(true);
    let calls = guide.answered(reply(vec![called(
        "again",
        LOOK,
        json!({"window": "chat"}),
    )]));
    let look = Call::Look {
        view: "chat".to_owned(),
    };
    assert_eq!(calls, Then::Perform(vec![("again".to_owned(), look)]));
}

#[test]
fn a_reply_whose_calls_are_all_refused_asks_again_with_the_refusal() {
    let mut guide = guide();
    guide.say(SHOW_ME_AROUND);
    let then = guide.answered(reply(vec![called("look", LOOK, json!({"window": "chat"}))]));
    assert_eq!(then, Then::Ask);
    assert_eq!(*guide.stage(), Stage::Asking);
    assert_eq!(last_blocks(&guide), [result("look", true, UNSEEN)]);
}

#[test]
fn words_kept_while_a_turn_is_asked_are_asked_once_its_reply_has_no_calls() {
    let mut guide = guide();
    guide.say(SHOW_ME_AROUND);
    assert_eq!(guide.say("and quickly"), Heard::Kept);
    let then = guide.answered(reply(vec![words("Sure.")]));
    assert_eq!(then, Then::Ask);
    assert_eq!(*guide.stage(), Stage::Asking);
    let kept = UserBlock::Text {
        text: "and quickly".to_owned(),
    };
    assert_eq!(last_blocks(&guide), [kept]);
}

#[test]
fn offered_replies_wait_for_the_person_and_answer_before_their_words() {
    let mut guide = guide();
    guide.say(SHOW_ME_AROUND);
    let calls = guide.answered(reply(vec![
        words("Ready?"),
        called(
            "offer",
            REPLIES,
            json!({"replies": ["Next", "What's a room?"]}),
        ),
    ]));
    assert_eq!(calls, Then::Listen);
    assert_eq!(*guide.stage(), Stage::Listening);
    assert_eq!(guide.replies(), ["Next", "What's a room?"]);
    assert_eq!(guide.say("Next"), Heard::Ask);
    let next = UserBlock::Text {
        text: "Next".to_owned(),
    };
    assert_eq!(
        last_blocks(&guide),
        [result("offer", false, "Shown."), next]
    );
}

#[test]
fn words_while_calls_run_interrupt_them_and_go_with_their_results() {
    let mut guide = guide();
    guide.let_see(true);
    guide.say(SHOW_ME_AROUND);
    let wait = json!({"window": "chat", "name": "hello"});
    guide.answered(reply(vec![called("wait", WAIT, wait)]));
    assert_eq!(guide.say("done"), Heard::Interrupt);
    let ended = Outcome {
        line: None,
        told: Err("The person wrote to you first.".to_owned()),
    };
    assert!(guide.done("wait", ended));
    let done = UserBlock::Text {
        text: "done".to_owned(),
    };
    let told = [result("wait", true, "The person wrote to you first."), done];
    assert_eq!(last_blocks(&guide), told);
}

#[test]
fn words_after_a_failed_turn_join_the_message_it_asked_with() {
    let mut guide = guide();
    guide.say(SHOW_ME_AROUND);
    guide.failed("the gateway answered 502".to_owned());
    assert!(guide.retry());
    assert!(!guide.retry());
    guide.failed("again".to_owned());
    assert_eq!(guide.say("hello?"), Heard::Ask);
    let turn = guide.turn("m");
    assert_eq!(turn.messages.len(), 1, "two person's messages in a row");
    assert_eq!(last_blocks(&guide).len(), 2);
}

#[test]
fn flipping_the_switch_with_nothing_said_between_keeps_one_line() {
    let mut guide = guide();
    let before = guide.lines().len();
    guide.let_see(true);
    guide.let_see(false);
    guide.let_see(true);
    assert_eq!(guide.lines().len(), before + 1);
    let seeing = Line::Did(Done::Seeing, "Can see your windows".to_owned());
    assert_eq!(guide.lines().last(), Some(&seeing));
    guide.say("hi");
    guide.let_see(false);
    assert_eq!(guide.lines().len(), before + 3);
}
