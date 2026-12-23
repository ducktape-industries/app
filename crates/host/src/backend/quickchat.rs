//! Asking an agent from Spotlight: the agents harness says the account may ask (`Askable`),
//! quickchat's Ask opening a quickchat with the person's first message in one op, and what
//! became of it as the node answered.

use super::{NetworkSeat, RpcClient, signed_query};
use ducktape_locale::{Phrase, phrase};
use harness::{PageRequest, PageResponse};
use noded_client::identity::node_error;
use noded_client::landing::{Landed, Landing, land};
use noded_client::wire::Layer;
use noded_client::words;

pub use harness::AskableAgent;
pub use quickchat::PROGRAM;

/// What became of one ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The quickchat it opened, by number.
    Opened(u64),
    /// Refused, or never sent: no quickchat was opened.
    Refused(Phrase),
    /// Sent, and its answer went missing: the quickchat may be open.
    Unknown(Phrase),
}

/// A message id no other message on the network holds.
pub fn message_id() -> String {
    format!(
        "ask-{:016x}{:016x}",
        rand::random::<u64>(),
        rand::random::<u64>()
    )
}

/// The op an ask sends: Ask with the text as the conversation's own blocks, or Open when
/// nothing was typed.
pub fn ask_op(agent: u64, message_id: &str, text: &str) -> quickchat::Op {
    let typed = text.trim();
    match typed.is_empty() {
        true => quickchat::Op::Open { agent },
        false => quickchat::Op::Ask {
            agent,
            message_id: message_id.to_owned(),
            blocks: conversations::parse_message(typed),
        },
    }
}

/// The link that opens quickchat `quickchat` of the network whose chain id is `chain`.
pub fn link(chain: &str, quickchat: u64) -> Option<String> {
    ducklink::mint(chain, quickchat::PROGRAM, &[&quickchat.to_string()])
}

/// The quickchat a message was posted in, read off its conversation's key.
pub fn quickchat_of(root_key: &str) -> Option<u64> {
    let resource = conversations::Resource::of_key(root_key)?;
    let of_quickchat = resource.program == quickchat::PROGRAM;
    let names_a_quickchat = resource.kind == quickchat::QUICKCHAT;
    match of_quickchat & names_a_quickchat {
        true => resource.id.parse().ok(),
        false => None,
    }
}

pub async fn askable(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
) -> Result<Vec<AskableAgent>, Phrase> {
    let (network, signer) = (seat.network(), seat.query_signer());
    let mut agents = Vec::new();
    let mut after = None;
    loop {
        let page = PageRequest { after, limit: None };
        let asked = harness::Query::Askable { account, page };
        let answer = client
            .query(
                Layer::Preconfirmed,
                &*signer,
                network.as_bytes(),
                harness::PROGRAM,
                abi::encode(&asked),
            )
            .await
            .map_err(noded_client::Asked::said)?;
        let read = askable_page(network, &answer)?;
        agents.extend(read.items);
        match read.next {
            Some(next) => after = Some(next),
            None => return Ok(agents),
        }
    }
}

fn askable_page(network: &str, answer: &[u8]) -> Result<PageResponse<AskableAgent>, Phrase> {
    match abi::decode::<harness::Reply>(answer) {
        Ok(harness::Reply::Askable(page)) => Ok(page),
        _ => Err(words::misanswered("harness", network)),
    }
}

pub async fn ask(client: &RpcClient, seat: &NetworkSeat, op: quickchat::Op) -> Asked {
    let network = seat.network();
    let signer = match seat.seated_signer() {
        Ok(signer) => signer,
        Err(refusal) => return Asked::Refused(refusal.0),
    };
    let landing = Landing::new(network.as_bytes(), quickchat::PROGRAM, abi::encode(&op));
    let landed = match land(client, &signer, landing).await {
        Ok(landed) => landed,
        Err(error) => return Asked::Refused(node_error(&error)),
    };
    let receipt = match landed {
        Landed::Carried { located, .. } => located.tx.receipt,
        Landed::Refused { refusal, .. } => return Asked::Refused(said(refusal)),
        Landed::Unknown { .. } => {
            return Asked::Unknown(phrase(
                "The network's answer to the ask went missing.",
                "질문에 대한 네트워크의 답이 돌아오지 않았습니다.",
            ));
        }
        Landed::Unsigned(refusal) => return Asked::Refused(refusal.0),
    };
    let Some(receipt) = receipt else {
        return Asked::Unknown(phrase(
            "The question was sent, but this node keeps no record of what came of it.",
            "질문은 전송되었지만, 이 노드에 처리 결과가 남아 있지 않습니다.",
        ));
    };
    let already_posted = |reason: &str| reason == "already_exists";
    match (receipt.outcome, op) {
        (abi::Outcome::Applied { output }, _) => match abi::decode::<u64>(&output) {
            Ok(quickchat) => Asked::Opened(quickchat),
            Err(_) => Asked::Unknown(phrase(
                "The question was sent, but the node's answer did not say where the chat is.",
                "질문은 전송되었지만, 노드의 답에 대화가 어디에 열렸는지 나와 있지 않습니다.",
            )),
        },
        (abi::Outcome::Rejected(refusal), quickchat::Op::Ask { message_id, .. })
            if already_posted(&refusal.reason) =>
        {
            posted(client, seat, &message_id, words::refused(&refusal.sentence)).await
        }
        (abi::Outcome::Rejected(refusal), _) => Asked::Refused(said(refusal)),
    }
}

fn said(refusal: abi::Refusal) -> Phrase {
    let missing = refusal.reason == abi::reason::UNKNOWN_PROGRAM;
    match missing & program::is_id(&refusal.sentence) {
        true => phrase(
            format!("This network runs no program called {}.", refusal.sentence),
            format!("이 네트워크에는 {} 프로그램이 없습니다.", refusal.sentence),
        ),
        false => words::refused(&refusal.sentence),
    }
}

async fn posted(client: &RpcClient, seat: &NetworkSeat, message_id: &str, said: Phrase) -> Asked {
    let asked = conversations::Query::MessageById {
        message_id: message_id.to_owned(),
    };
    let (network, signer) = (seat.network(), seat.query_signer());
    let answer = signed_query(
        client,
        Layer::Preconfirmed,
        &*signer,
        network,
        conversations::PROGRAM,
        abi::encode(&asked),
    )
    .await;
    let row = match answer.map(|bytes| abi::decode::<conversations::Reply>(&bytes)) {
        Ok(Ok(conversations::Reply::Message(Some(row)))) => row,
        _ => return Asked::Refused(said),
    };
    match quickchat_of(&row.root_key) {
        Some(quickchat) => Asked::Opened(quickchat),
        None => Asked::Refused(said),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_that_is_only_a_missing_programs_name_is_said_in_full() {
        let missing = abi::Refusal::new(abi::reason::UNKNOWN_PROGRAM, PROGRAM);
        let named = phrase(
            format!("This network runs no program called {PROGRAM}."),
            format!("이 네트워크에는 {PROGRAM} 프로그램이 없습니다."),
        );
        assert_eq!(said(missing), named);
        let words =
            format!("{PROGRAM} is on the roster at code 0a but does not run: trap: no fuel");
        let stopped = abi::Refusal::new(abi::reason::UNKNOWN_PROGRAM, words.clone());
        assert_eq!(said(stopped), words::refused(&words));
        let other = abi::Refusal::new("unauthorized", "Not your agent.");
        assert_eq!(said(other), words::refused("Not your agent."));
    }

    #[test]
    fn typed_text_asks_with_its_blocks_and_nothing_typed_opens() {
        let asked = ask_op(21, "ask-1", "  why is it slow?  ");
        let blocks = conversations::parse_message("why is it slow?");
        assert_eq!(
            asked,
            quickchat::Op::Ask {
                agent: 21,
                message_id: "ask-1".into(),
                blocks,
            }
        );
        assert_eq!(
            ask_op(21, "ask-1", " \n "),
            quickchat::Op::Open { agent: 21 }
        );
    }

    #[test]
    fn a_message_names_its_quickchat_only_in_a_quickchat() {
        let key = quickchat::resource(quickchat::PROGRAM, 7).key();
        assert_eq!(quickchat_of(&key), Some(7));
        let room = conversations::Resource::new("chat", "room", "7").key();
        assert_eq!(quickchat_of(&room), None);
        assert_eq!(quickchat_of(""), None);
    }

    #[test]
    fn a_quickchat_link_is_minted_from_the_sessions_chain_id_and_parses_back() {
        let minted = link("duckpond#725bcad1", 9).unwrap();
        assert_eq!(
            minted,
            "duck://duckpond-725bcad1/@ducktape-industries/quickchat/9"
        );
        let parsed = ducklink::Link::parse(&minted).unwrap();
        assert_eq!(parsed.program, quickchat::PROGRAM);
        assert_eq!(parsed.tail, vec!["9".to_string()]);
        assert_eq!(link("", 9), None);
    }

    #[test]
    fn harness_askable_page_is_the_list_and_another_reply_is_refused() {
        let page = PageResponse {
            height: 9,
            items: vec![AskableAgent {
                agent: 21,
                name: "tech".into(),
            }],
            next: None,
        };
        let answer = abi::encode(&harness::Reply::Askable(page.clone()));
        assert_eq!(askable_page("n", &answer), Ok(page));
        let other = abi::encode(&harness::Reply::Topic(None));
        assert!(askable_page("n", &other).is_err());
        assert!(askable_page("n", &[0xff]).is_err());
    }

    #[test]
    fn two_message_ids_differ() {
        assert_ne!(message_id(), message_id());
    }
}
