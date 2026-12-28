//! What the app does for what a founding waits on: the names it begins with, nothing while the node
//! works, a question for the person, the founder's one press for its key, or a frame signed for it.

use ducktape_locale::{Both, Phrase, phrase};
use noded_client::Signer;
use noded_client::wire::setup::LEVEL;
use noded_client::wire::setup::{Input, Named};
use noded_client::wire::{Body, FRAME_NAMESPACE, Said, Setup, Waiting, Watching};

/// The founder's one press: the network it founds, the founding time its key was made for, and that
/// key; every frame the founding signs is this network's, by this key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Consent {
    pub network: String,
    pub founded: u64,
    pub key: Vec<u8>,
}

impl Consent {
    pub fn is_for(&self, network: &str, founded: u64) -> bool {
        self.network == network && self.founded == founded
    }
}

/// What the app does next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Next<'a> {
    /// The node works; nothing to do.
    Wait,
    /// The person answers this.
    Ask(&'a Input),
    Confirm {
        network: &'a str,
        founded: u64,
    },
    Restart,
    OpenDesk,
    Key {
        network: &'a str,
        founded: u64,
    },
    /// Sign this frame's body, checked as the consented network's by the founder's key.
    Sign(&'a [u8]),
    /// A frame the founder did not consent to; the sentence says why it is not signed.
    Refuse(Phrase),
    /// The founding is done.
    Done,
    /// The founding stopped; the sentence says why.
    Failed(&'a str),
    /// The founding begins once the network and the founder are named.
    Begin,
    /// The founding stopped at a step the person can retry; the sentence says why.
    Stopped(&'a str),
}

pub fn next<'a>(waiting: &'a Waiting, consent: Option<&Consent>) -> Next<'a> {
    match waiting {
        Waiting::Working => Next::Wait,
        Waiting::Input(input) => Next::Ask(input),
        Waiting::Key { network, founded } => Next::Confirm {
            network,
            founded: *founded,
        },
        Waiting::Sign { body } => signable(body, consent),
        Waiting::Done => Next::Done,
        Waiting::Failed(why) => Next::Failed(why),
        Waiting::Details { .. } => Next::Begin,
        Waiting::Stopped { why, .. } => Next::Stopped(why),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Press<'a> {
    #[default]
    None,
    Found(&'a str),
    Retry,
    OpenDesk,
}

impl<'a> Next<'a> {
    pub fn press(self, press: Press<'_>) -> Self {
        match (self, press) {
            (Self::Confirm { network, founded }, Press::Found(name)) if name == network => {
                Self::Key { network, founded }
            }
            (Self::Failed(_) | Self::Stopped(_), Press::Retry) => Self::Restart,
            (Self::Stopped(_), Press::OpenDesk) => Self::OpenDesk,
            (next, _) => next,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unnamed {
    Network,
    Label,
    Founder,
}

impl Unnamed {
    pub fn said(self) -> Phrase {
        match self {
            Self::Network => phrase("Name the network first.", "먼저 네트워크 이름을 지으세요."),
            Self::Label => phrase(
                "A network's name is lowercase letters, digits and - only, like my-network.",
                "네트워크 이름에는 영어 소문자, 숫자, -만 쓸 수 있습니다. 예: my-network",
            ),
            Self::Founder => phrase("Enter your name first.", "먼저 이름을 입력하세요."),
        }
    }
}

pub fn named(network: &str, name: &str) -> Result<Named, Unnamed> {
    let (network, name) = (network.trim(), name.trim());
    if network.is_empty() {
        return Err(Unnamed::Network);
    }
    if ducklink::network_label(network).is_err() {
        return Err(Unnamed::Label);
    }
    if name.is_empty() {
        return Err(Unnamed::Founder);
    }
    Ok(Named {
        level: LEVEL,
        network: network.to_owned(),
        name: name.to_owned(),
    })
}

fn signable<'a>(shown: &'a [u8], consent: Option<&Consent>) -> Next<'a> {
    let Some(consent) = consent else {
        return Next::Refuse(phrase(
            "This network was started on another device or in another browser. Finish it there.",
            "다른 기기나 다른 브라우저에서 만들기 시작한 네트워크입니다. 그곳에서 이어서 만드세요.",
        ));
    };
    let Ok(body) = abi::decode::<Body>(shown) else {
        return Next::Refuse(phrase(
            "The node asked this device to sign something not a frame.",
            "노드가 이 기기에 프레임이 아닌 것의 서명을 요청했습니다.",
        ));
    };
    let this_network = body.network == consent.network.as_bytes();
    if !this_network {
        let named = String::from_utf8_lossy(&body.network).into_owned();
        return Next::Refuse(phrase(
            format!(
                "The node asked this device to sign for {named}, not for {}.",
                consent.network
            ),
            format!(
                "노드가 {}이(가) 아니라 {named}의 서명을 이 기기에 요청했습니다.",
                consent.network
            ),
        ));
    }
    let founders_key = body.signer == consent.key;
    if !founders_key {
        return Next::Refuse(phrase(
            format!(
                "The node asked this device to sign for {} with a key other than its founder's.",
                consent.network
            ),
            format!(
                "노드가 {}의 창립자 키가 아닌 다른 키로 서명하라고 이 기기에 요청했습니다.",
                consent.network
            ),
        ));
    }
    Next::Sign(shown)
}

pub async fn signed(founder: &dyn Signer, shown: &[u8]) -> Result<Said, Phrase> {
    let proof = founder
        .sign(FRAME_NAMESPACE, shown)
        .await
        .map_err(|refused| refused.0)?;
    Ok(Said::Signed(proof))
}

pub fn keyed(founder: &dyn Signer) -> Said {
    Said::Keyed {
        scheme: founder.scheme(),
        key: founder.public_key(),
    }
}

pub const FOUNDED_ALREADY: Both<&str> = Both::new(
    "This node is founded already. Connect to it instead.",
    "이 노드에는 이미 네트워크가 있습니다. 대신 그 네트워크에 연결하세요.",
);

pub fn moved(last: Option<Watching>, setup: &Setup) -> bool {
    match last {
        None => true,
        Some(last) if last.founding != setup.founding => true,
        Some(last) => setup.seen > last.seen,
    }
}

pub fn over(consent: Option<&Consent>) -> Result<&Consent, Phrase> {
    consent.ok_or_else(|| FOUNDED_ALREADY.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Tongue;
    use noded_client::wire::Tip;
    use noded_client::wire::setup::InputKind;

    #[test]
    fn a_founding_begins_whatever_level_its_node_names_and_a_stop_is_retried_or_left_for_the_desk()
    {
        for level in [LEVEL, LEVEL + 1] {
            let waiting = Waiting::Details {
                level,
                node: vec![7; 32],
            };
            assert_eq!(next(&waiting, None), Next::Begin);
        }
        let stopped = Waiting::Stopped {
            why: "no account".into(),
            node: vec![7; 32],
        };
        assert_eq!(next(&stopped, None), Next::Stopped("no account"));
        assert_eq!(next(&stopped, None).press(Press::Retry), Next::Restart);
        assert_eq!(next(&stopped, None).press(Press::OpenDesk), Next::OpenDesk);
        let failed = Waiting::Failed("before genesis".into());
        assert_eq!(
            next(&failed, None).press(Press::OpenDesk),
            Next::Failed("before genesis")
        );
    }

    fn consent() -> Consent {
        Consent {
            network: "pond".to_owned(),
            founded: 7,
            key: vec![5; 32],
        }
    }

    fn body(network: &str, signer: Vec<u8>) -> Body {
        Body {
            scheme: abi::Scheme::MlDsa65,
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
        let input = noded_client::wire::setup::Input {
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
        let pressed = Next::Confirm {
            network: "pond",
            founded: 7,
        };
        assert_eq!(next(&key, None), pressed);
        assert_eq!(next(&key, None).press(Press::Found("lake")), pressed);
        assert_eq!(
            next(&key, None).press(Press::Found("pond")),
            Next::Key {
                network: "pond",
                founded: 7
            }
        );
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
        assert!(
            matches!(unpressed, Next::Refuse(why) if why.of(Tongue::English).contains("on another device"))
        );
        let other = sign(&body("other", vec![5; 32]));
        let elsewhere = next(&other, Some(&consent));
        assert!(
            matches!(elsewhere, Next::Refuse(why) if why.of(Tongue::English).contains("for other, not for pond"))
        );
        let theirs = sign(&body("pond", vec![6; 32]));
        let stranger = next(&theirs, Some(&consent));
        assert!(
            matches!(stranger, Next::Refuse(why) if why.of(Tongue::English).contains("other than its founder's"))
        );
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
        assert_eq!(over(None), Err(FOUNDED_ALREADY.into()));
    }

    #[test]
    fn a_founding_is_named_by_both_names_trimmed_at_the_channels_level() {
        let named = named("  pond ", " Ada ").unwrap();
        assert_eq!(named.level, LEVEL);
        assert_eq!(
            (named.network.as_str(), named.name.as_str()),
            ("pond", "Ada")
        );
        assert_eq!(super::named(" ", "Ada"), Err(Unnamed::Network));
        assert_eq!(super::named("pond", ""), Err(Unnamed::Founder));
    }

    #[test]
    fn a_name_the_nodes_genesis_would_refuse_is_refused_before_it_is_sent() {
        for refused in ["My Net", "Pond", "pond_1", "연못", "pond.net"] {
            assert_eq!(
                super::named(refused, "Ada"),
                Err(Unnamed::Label),
                "{refused}"
            );
        }
        assert!(super::named("my-net-2", "Ada").is_ok());
    }
}
