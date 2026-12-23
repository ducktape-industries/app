//! The setup channel a node answers under its setup code while it founds a network: the founding's
//! state, watched, and what the founder says to what it waits on.

use ducktape_locale::{Both, Phrase, phrase};
use node_seal::SetupCode;
use noded_client::wire::setup::LEVEL;
use noded_client::wire::setup::{Named, Reply};
use noded_client::wire::{Setup, SetupAnswer, SetupAsk, Signed, Watching};
use noded_client::{Client, Error, words};

const ANOTHER_VERSION: Both<&str> = Both::new(
    "This node and the app are different versions. Update the node, then try again.",
    "이 노드와 앱의 버전이 다릅니다. 노드를 업데이트한 뒤 다시 시도하세요.",
);

/// What the founder says to what the founding waits on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    /// The person's answer to an input.
    Reply(Reply),
    /// The founder's public key, made for the network and founding time asked.
    Keyed(Vec<u8>),
    /// A frame's body and the founder's signature over it.
    Signed(Signed),
    /// Found again from where it stopped.
    Restart,
    /// The network's name and the founder's, as the founding begins.
    Name(Named),
    OpenDesk,
}

/// What the node answers on its setup channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Heard {
    /// The founding's state.
    State(Setup),
    /// The node founds no network now: its founding is over.
    Over,
}

pub fn code(text: &str) -> Result<SetupCode, Phrase> {
    SetupCode::parse(text).map_err(|_| {
        phrase(
            "A setup code is 32 letters and digits, as the node printed it.",
            "설정 코드는 노드가 출력한 영문자와 숫자 32자리입니다.",
        )
    })
}

pub async fn watch(client: &Client, code: &SetupCode, watching: Watching) -> Result<Heard, Phrase> {
    let ask = SetupAsk::WatchAt {
        level: LEVEL,
        watching,
    };
    set_up(client, code, &ask).await
}

pub async fn tell(client: &Client, code: &SetupCode, said: Said) -> Result<Heard, Phrase> {
    let ask = match said {
        Said::Reply(reply) => SetupAsk::Answer(reply),
        Said::Keyed(key) => SetupAsk::Keyed(key),
        Said::Signed(signed) => SetupAsk::Signed(signed),
        Said::Restart => SetupAsk::Restart,
        Said::Name(named) => SetupAsk::Name(named),
        Said::OpenDesk => SetupAsk::OpenDesk,
    };
    set_up(client, code, &ask).await
}

async fn set_up(client: &Client, code: &SetupCode, ask: &SetupAsk) -> Result<Heard, Phrase> {
    let closed = code.close(&abi::encode(ask)).map_err(|unsealed| {
        phrase(
            format!("What you sent could not be sealed for the node: {unsealed}"),
            format!("노드에 보낼 내용을 암호화하지 못했습니다: {unsealed}"),
        )
    })?;
    let answered = match client.setup(closed).await {
        Ok(answered) => answered,
        Err(Error::Failed { status: 410, .. }) => return Ok(Heard::Over),
        Err(error) => return Err(refused(error)),
    };
    let opened = code
        .open(&answered)
        .map_err(|unsealed| words::unread(&unsealed.to_string()))?;
    heard(&opened)
}

fn refused(error: Error) -> Phrase {
    match error {
        Error::Failed { status: 403, .. } => phrase(
            "That setup code does not match this node.",
            "설정 코드가 이 노드와 맞지 않습니다.",
        ),
        Error::Failed { status: 400, .. } => phrase(
            "This node is older than the app. Update it, then try again.",
            "이 노드는 앱보다 오래된 버전입니다. 업데이트한 뒤 다시 시도하세요.",
        ),
        error => error.said(),
    }
}

fn not_taken(why: &str) -> Phrase {
    phrase(
        format!("The node did not take it: {why}"),
        format!("노드가 받아들이지 않았습니다: {why}"),
    )
}

fn heard(opened: &[u8]) -> Result<Heard, Phrase> {
    let answer: SetupAnswer = abi::decode(opened).map_err(|_| Phrase::from(ANOTHER_VERSION))?;
    match answer {
        SetupAnswer::State(setup) => Ok(Heard::State(setup)),
        SetupAnswer::Refused(why) => Err(not_taken(&why)),
        _ => Err(phrase(
            "The node answered something other than its founding's state.",
            "노드가 네트워크를 만드는 상태가 아닌 다른 것으로 응답했습니다.",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Tongue;
    use noded_client::wire::Waiting;

    #[test]
    fn a_setup_code_reads_as_printed_and_refuses_anything_else() {
        let minted = SetupCode::mint();
        assert!(code(&minted.to_string()) == Ok(minted));
        assert!(code("not a code").is_err());
    }

    #[test]
    fn a_refused_setup_says_what_the_node_meant() {
        let failed = |status| Error::Failed {
            status,
            sentence: String::new(),
        };
        assert_eq!(
            refused(failed(403)).of(Tongue::English),
            &"That setup code does not match this node."
        );
        assert_eq!(
            refused(failed(400)).of(Tongue::English),
            &"This node is older than the app. Update it, then try again."
        );
    }

    #[test]
    fn a_founding_cut_off_and_an_answer_not_taken_are_said_in_korean() {
        let cut = refused(Error::Transport(words::own("connection reset by peer")));
        assert_eq!(
            cut.of(Tongue::Korean),
            &"노드의 답이 돌아오지 않았습니다: connection reset by peer"
        );
        let answer = abi::encode(&SetupAnswer::Refused("not now".to_owned()));
        let untaken = heard(&answer).expect_err("a refusal");
        assert_eq!(
            untaken.of(Tongue::Korean),
            &"노드가 받아들이지 않았습니다: not now"
        );
    }

    #[test]
    fn the_node_answers_its_foundings_state_or_its_refusal() {
        let setup = Setup {
            founding: 4,
            seen: 2,
            progress: Vec::new(),
            waiting: Waiting::Working,
        };
        let state = abi::encode(&SetupAnswer::State(setup.clone()));
        assert_eq!(heard(&state), Ok(Heard::State(setup)));
        let refused = abi::encode(&SetupAnswer::Refused("not now".to_owned()));
        assert_eq!(heard(&refused), Err(not_taken("not now")));
        assert_eq!(state[0], 7);
        assert_eq!(refused[0], 2);
        let update = "Update the app before starting a new network.";
        let mut legacy = vec![2];
        legacy.extend(abi::encode(&update.to_owned()));
        assert_eq!(heard(&legacy), Err(not_taken(update)));
        let joined = SetupAnswer::Joined { node: vec![1] };
        assert!(
            heard(&abi::encode(&joined))
                .is_err_and(|why| why.of(Tongue::English).contains("other than"))
        );
        assert!(heard(&[200, 1]).is_err_and(|why| why == ANOTHER_VERSION.into()));
    }
}
