//! The setup channel a node answers under its setup code while it founds a network: the founding's
//! state, watched, and what the founder says to what it waits on.

use abi::founding::{Details, ModelAccount, Reply};
use node_seal::SetupCode;
use noded_client::wire::{Setup, SetupAnswer, SetupAsk, Signed, Watching};
use noded_client::{Client, Error};

const ANOTHER_VERSION: &str =
    "This node and the app are different versions. Update the node, then try again.";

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
    Begin(Details),
    AddModel(ModelAccount),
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

pub fn code(text: &str) -> Result<SetupCode, String> {
    SetupCode::parse(text)
        .map_err(|_| "A setup code is 32 letters and digits, as the node printed it.".to_owned())
}

pub async fn watch(client: &Client, code: &SetupCode, watching: Watching) -> Result<Heard, String> {
    let ask = SetupAsk::WatchAt {
        level: abi::founding::LEVEL,
        watching,
    };
    set_up(client, code, &ask).await
}

pub async fn tell(client: &Client, code: &SetupCode, said: Said) -> Result<Heard, String> {
    let ask = match said {
        Said::Reply(reply) => SetupAsk::Answer(reply),
        Said::Keyed(key) => SetupAsk::Keyed(key),
        Said::Signed(signed) => SetupAsk::Signed(signed),
        Said::Restart => SetupAsk::Restart,
        Said::Begin(details) => SetupAsk::Begin(details),
        Said::AddModel(account) => SetupAsk::AddModel(account),
        Said::OpenDesk => SetupAsk::OpenDesk,
    };
    set_up(client, code, &ask).await
}

async fn set_up(client: &Client, code: &SetupCode, ask: &SetupAsk) -> Result<Heard, String> {
    let closed = code
        .close(&abi::encode(ask))
        .map_err(|unsealed| unsealed.to_string())?;
    let answered = match client.setup(closed).await {
        Ok(answered) => answered,
        Err(Error::Failed { status: 410, .. }) => return Ok(Heard::Over),
        Err(error) => return Err(refused(error)),
    };
    let opened = code
        .open(&answered)
        .map_err(|unsealed| unsealed.to_string())?;
    heard(&opened)
}

fn refused(error: Error) -> String {
    match error {
        Error::Failed { status: 403, .. } => "That setup code does not match this node.".to_owned(),
        Error::Failed { status: 400, .. } => {
            "This node is older than the app. Update it, then try again.".to_owned()
        }
        error => error.to_string(),
    }
}

fn heard(opened: &[u8]) -> Result<Heard, String> {
    let answer: SetupAnswer = abi::decode(opened).map_err(|_| ANOTHER_VERSION.to_owned())?;
    match answer {
        SetupAnswer::State(setup) => Ok(Heard::State(setup)),
        SetupAnswer::Refused(why) => Err(why),
        _ => Err("The node answered something other than its founding's state.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            refused(failed(403)),
            "That setup code does not match this node."
        );
        assert_eq!(
            refused(failed(400)),
            "This node is older than the app. Update it, then try again."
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
        assert_eq!(heard(&refused), Err("not now".to_owned()));
        assert_eq!(state[0], 7);
        assert_eq!(refused[0], 2);
        let update = "Update the app before starting a new network.";
        let mut legacy = vec![2];
        legacy.extend(abi::encode(&update.to_owned()));
        assert_eq!(heard(&legacy), Err(update.to_owned()));
        let joined = SetupAnswer::Joined { node: vec![1] };
        assert!(heard(&abi::encode(&joined)).is_err_and(|why| why.contains("other than")));
        assert!(heard(&[200, 1]).is_err_and(|why| why == ANOTHER_VERSION));
    }
}
