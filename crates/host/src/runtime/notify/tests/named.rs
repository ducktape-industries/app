//! Where a change's notice is filed and what it opens, asked of a network whose answers are played.
use super::*;
use crate::runtime::notify::{NO_WORDS, NOT_THE_READERS, Named, named, reader_change};
use attribution::{Actor, Cause, Change, Filed, Kind, Notice, Object, Reason, Source};
use attribution::{Query, Reply, Strength, Told, Words};

const READER: u64 = 7;
const ANOTHER: u64 = 8;
const SEQ: u64 = 42;
const SECRETS: &str = "ducktape-industries/secrets";

fn change(program: &str, kind: &str, recipient: u64) -> Change {
    Change {
        seq: SEQ,
        source: Source {
            program: program.into(),
            object: Object::new(kind, "m1").unwrap(),
        },
        revision: 1,
        recipient,
        reason: Reason::Mention,
        kind: Kind::Added,
        detail: Vec::new(),
        actor: Actor::Account(ANOTHER),
        cause: Cause::Direct,
        height: 1,
    }
}

fn words(program: &str, link: &str) -> Words {
    Words {
        title: "kevin lets you open github".into(),
        body: String::new(),
        link: Some(link.into()),
        filed: Some(Filed {
            program: program.into(),
            item: "github".into(),
            title: "github".into(),
            conversation: None,
        }),
        leave: None,
        waits: false,
    }
}

fn told(change: Change, words: Option<Words>) -> Result<Vec<u8>, wire::Error> {
    let notice = Notice {
        change,
        strength: Strength::Alert,
    };
    let told = Told {
        notice: abi::open::Open::of(&notice),
        stands: true,
        ends: None,
        words: words.map(|words| abi::open::Open::of(&words)),
        said: abi::open::Later(None),
    };
    Ok(abi::encode(&Reply::Told(Some(abi::open::Open::of(&told)))))
}

fn asked_of_attribution(asked: &[u8]) -> Query {
    abi::decode(asked).unwrap()
}

fn asked_of_conversations(asked: &[u8]) -> conversations::Query {
    abi::decode(asked).unwrap()
}

fn filed(
    answers: impl Fn(&'static str, &[u8]) -> Result<Vec<u8>, wire::Error>,
) -> Result<Named, wire::Error> {
    let read = |program: &'static str, asked: Vec<u8>| {
        let answer = answers(program, &asked);
        async move { answer }
    };
    futures::executor::block_on(async {
        let (change, says) = reader_change(&read, SEQ, READER).await?;
        named(&read, POND, &change.source, says).await
    })
}

#[test]
fn a_program_conversations_knows_nothing_of_has_its_notice_filed_as_it_words_it() {
    let filed = filed(|program, asked| {
        assert_eq!(program, attribution::PROGRAM, "conversations is not asked");
        assert_eq!(asked_of_attribution(asked), Query::Told { seq: SEQ });
        let link = "@ducktape-industries/secrets/open/8/github";
        told(
            change(SECRETS, "reader", READER),
            Some(words(SECRETS, link)),
        )
    });
    let filed = filed.unwrap();
    assert_eq!(filed.program, SECRETS);
    assert_eq!(
        filed.link,
        "duck://duckpond-725bcad1/@ducktape-industries/secrets/open/8/github"
    );
    assert_eq!(filed.thread, None);
}

#[test]
fn a_message_is_filed_under_the_program_whose_room_it_was_said_in() {
    let filed = filed(|program, asked| {
        if program == attribution::PROGRAM {
            let message = change(conversations::PROGRAM, "message", READER);
            let link = "@ducktape-industries/conversations/chat/room/r1/7";
            return told(message, Some(words("chat", link)));
        }
        let message_id = "m1".to_owned();
        let asked = asked_of_conversations(asked);
        assert_eq!(asked, conversations::Query::MessageById { message_id });
        Ok(abi::encode(&conversations::Reply::Message(None)))
    });
    let filed = filed.unwrap();
    assert_eq!(
        (filed.program.as_str(), filed.link.as_str()),
        ("chat", POND_MESSAGE)
    );
}

#[test]
fn a_network_from_before_told_has_conversations_name_what_the_change_is_about() {
    let filed = filed(|program, asked| {
        if program == attribution::PROGRAM {
            return match asked_of_attribution(asked) {
                Query::Change { seq: SEQ } => {
                    let change = change("ducktape-industries/task", "task", READER);
                    Ok(abi::encode(&Reply::Change(Some(change))))
                }
                _ => Err(wire::Error::new(
                    abi::reason::INVALID_INPUT,
                    "Unexpected variant tag: 23",
                )),
            };
        }
        let resource = conversations::Resource::new("ducktape-industries/task", "task", "m1");
        let asked = asked_of_conversations(asked);
        assert_eq!(asked, conversations::Query::Label { resource });
        let label = conversations::Label {
            title: "Water the plants".into(),
            path: vec!["m1".into()],
        };
        Ok(abi::encode(&conversations::Reply::Label(Some(label))))
    });
    let filed = filed.unwrap();
    assert_eq!(filed.program, "ducktape-industries/task");
    assert_eq!(
        filed.link,
        "duck://duckpond-725bcad1/@ducktape-industries/task/m1"
    );
}

#[test]
fn a_notice_its_program_says_nothing_of_any_more_is_not_filed() {
    let refused = filed(|_, _| told(change(SECRETS, "reader", READER), None));
    assert_eq!(refused.err().unwrap().message, NO_WORDS);
}

#[test]
fn a_change_to_another_account_is_not_filed() {
    let link = "@ducktape-industries/secrets/open/8/github";
    let theirs = filed(|_, _| {
        told(
            change(SECRETS, "reader", ANOTHER),
            Some(words(SECRETS, link)),
        )
    });
    assert_eq!(theirs.err().unwrap().message, NOT_THE_READERS);
}

#[test]
fn a_node_that_does_not_answer_is_not_taken_for_an_older_network() {
    let refused = filed(|program, asked| {
        assert_eq!(program, attribution::PROGRAM);
        assert_eq!(asked_of_attribution(asked), Query::Told { seq: SEQ });
        Err(wire::Error::new(methods::refusal::NODE_FAILED, "timed out"))
    });
    assert_eq!(refused.err().unwrap().code, methods::refusal::NODE_FAILED);
}
