//! What the app does for what a founding waits on: nothing while the node works, a question for
//! the person, the founder's one press for its key, or a frame signed for the founder it consented to.

use abi::founding::{Input, InputKind};
use noded_client::Signer;
use noded_client::wire::{Body, FRAME_NAMESPACE, Setup, Signed, Waiting, Watching};

use crate::setup::Said;

/// The founder's one press: the network it founds, the founding time its key was made for, and that
/// key; every frame the founding signs is this network's, by this key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consent {
    pub network: String,
    pub founded: u64,
    pub key: Vec<u8>,
}

/// What the app does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next<'a> {
    /// The node works; nothing to do.
    Wait,
    /// The person answers this.
    Ask(&'a Input),
    /// The founder presses once to make its key for this network and founding time.
    Key { network: &'a str, founded: u64 },
    /// Sign this frame's body, checked as the consented network's by the founder's key.
    Sign(&'a [u8]),
    /// A frame the founder did not consent to; the sentence says why it is not signed.
    Refuse(String),
    /// The founding is done.
    Done,
    /// The founding stopped; the sentence says why.
    Failed(&'a str),
}

pub fn next<'a>(waiting: &'a Waiting, consent: Option<&Consent>) -> Next<'a> {
    match waiting {
        Waiting::Working => Next::Wait,
        Waiting::Input(input) => Next::Ask(input),
        Waiting::Key { network, founded } => Next::Key {
            network,
            founded: *founded,
        },
        Waiting::Sign { body } => signable(body, consent),
        Waiting::Done => Next::Done,
        Waiting::Failed(why) => Next::Failed(why),
    }
}

fn signable<'a>(shown: &'a [u8], consent: Option<&Consent>) -> Next<'a> {
    let Some(consent) = consent else {
        return Next::Refuse(
            "The node asked this device to sign before you pressed Found on it.".to_owned(),
        );
    };
    let Ok(body) = abi::decode::<Body>(shown) else {
        return Next::Refuse(
            "The node asked this device to sign something not a frame.".to_owned(),
        );
    };
    let this_network = body.network == consent.network.as_bytes();
    if !this_network {
        let named = String::from_utf8_lossy(&body.network).into_owned();
        return Next::Refuse(format!(
            "The node asked this device to sign for {named}, not for {}.",
            consent.network
        ));
    }
    let founders_key = body.signer == consent.key;
    if !founders_key {
        return Next::Refuse(format!(
            "The node asked this device to sign for {} with a key other than its founder's.",
            consent.network
        ));
    }
    Next::Sign(shown)
}

pub async fn signed(founder: &dyn Signer, shown: &[u8]) -> Result<Said, String> {
    let proof = founder
        .sign(FRAME_NAMESPACE, shown)
        .await
        .map_err(|refused| refused.to_string())?;
    Ok(Said::Signed(Signed {
        body: shown.to_vec(),
        proof: proof.to_vec(),
    }))
}

pub const FOUNDED_ALREADY: &str = "This node is founded already. Connect to it instead.";

pub fn moved(last: Option<Watching>, setup: &Setup) -> bool {
    match last {
        None => true,
        Some(last) if last.founding != setup.founding => true,
        Some(last) => setup.seen > last.seen,
    }
}

pub fn over(consent: Option<&Consent>) -> Result<&Consent, &'static str> {
    consent.ok_or(FOUNDED_ALREADY)
}

pub fn sealing_for(waiting: &Waiting) -> Option<&[u8]> {
    match waiting {
        Waiting::Input(Input {
            kind: InputKind::ModelAccount { node },
            ..
        }) => Some(node.as_slice()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use abi::founding::InputKind;
    use noded_client::wire::Tip;

    fn consent() -> Consent {
        Consent {
            network: "pond".to_owned(),
            founded: 7,
            key: vec![5; 32],
        }
    }

    fn body(network: &str, signer: Vec<u8>) -> Body {
        Body {
            scheme: abi::Scheme::Ed25519,
            signer,
            network: network.as_bytes().to_vec(),
            anchor: Tip {
                height: 3,
                id: [9; 32],
            },
            salt: Some(1),
            target: "identity".to_owned(),
            payload: vec![1, 2],
            client: None,
        }
    }

    fn sign(body: &Body) -> Waiting {
        Waiting::Sign {
            body: abi::encode(body),
        }
    }

    #[test]
    fn each_waiting_names_what_the_app_does() {
        let input = abi::founding::Input {
            title: "Name your network".to_owned(),
            caption: String::new(),
            kind: InputKind::Text {
                default: String::new(),
            },
        };
        let asked = Waiting::Input(input.clone());
        assert_eq!(next(&Waiting::Working, None), Next::Wait);
        assert_eq!(next(&asked, None), Next::Ask(&input));
        let key = Waiting::Key {
            network: "pond".to_owned(),
            founded: 7,
        };
        let pressed = Next::Key {
            network: "pond",
            founded: 7,
        };
        assert_eq!(next(&key, None), pressed);
        assert_eq!(next(&Waiting::Done, None), Next::Done);
        let failed = Waiting::Failed("no".to_owned());
        assert_eq!(next(&failed, None), Next::Failed("no"));
    }

    #[test]
    fn only_a_frame_of_the_consented_network_by_the_founders_key_is_signed() {
        let consent = consent();
        let ours = body("pond", vec![5; 32]);
        let shown = sign(&ours);
        let Waiting::Sign { body: bytes } = &shown else {
            unreachable!("a sign")
        };
        assert_eq!(next(&shown, Some(&consent)), Next::Sign(bytes));
        let unpressed = next(&shown, None);
        assert!(matches!(unpressed, Next::Refuse(why) if why.contains("before you pressed")));
        let other = sign(&body("other", vec![5; 32]));
        let elsewhere = next(&other, Some(&consent));
        assert!(matches!(elsewhere, Next::Refuse(why) if why.contains("for other, not for pond")));
        let theirs = sign(&body("pond", vec![6; 32]));
        let stranger = next(&theirs, Some(&consent));
        assert!(matches!(stranger, Next::Refuse(why) if why.contains("other than its founder's")));
        let garbled = Waiting::Sign { body: vec![1] };
        assert!(matches!(next(&garbled, Some(&consent)), Next::Refuse(_)));
    }

    fn setup(founding: u64, seen: u64) -> Setup {
        Setup {
            founding,
            seen,
            progress: Vec::new(),
            waiting: Waiting::Working,
        }
    }

    #[test]
    fn a_state_has_moved_when_it_is_another_foundings_or_a_later_one() {
        let last = Some(Watching {
            founding: 4,
            seen: 2,
        });
        assert!(moved(None, &setup(4, 0)));
        assert!(moved(last, &setup(5, 0)));
        assert!(moved(last, &setup(4, 3)));
        assert!(!moved(last, &setup(4, 2)));
        assert!(!moved(last, &setup(4, 1)));
    }

    #[test]
    fn an_over_founding_is_done_for_its_founder_and_founded_already_for_anyone_else() {
        let founder = consent();
        assert_eq!(over(Some(&founder)), Ok(&founder));
        assert_eq!(over(None), Err(FOUNDED_ALREADY));
    }

    #[test]
    fn a_model_account_is_sealed_to_the_node_key_its_question_names() {
        let asked = Waiting::Input(abi::founding::Input {
            title: "Model account".to_owned(),
            caption: String::new(),
            kind: InputKind::ModelAccount { node: vec![3; 32] },
        });
        assert_eq!(sealing_for(&asked), Some(&[3u8; 32][..]));
        assert_eq!(sealing_for(&Waiting::Working), None);
    }
}
