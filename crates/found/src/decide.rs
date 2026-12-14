//! What this command does with the state a founding shows: answer it from what the run was given,
//! act on it as the app does, or show the person what the founding waits on.

use std::fmt;

use abi::founding::{Input, InputKind, Reply};
use ducktape_founding::{Consent, Next, Press, next};
use noded_client::wire::Waiting;
use serde::{Deserialize, Serialize};

/// The state an answer was made for: the founding the node counts in and how many states it has had.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct At {
    pub founding: u64,
    pub seen: u64,
}

impl At {
    pub fn parse(text: &str) -> Result<At, String> {
        let unread = || format!("--at takes the pair the question printed, like 7.3, not {text:?}");
        let (founding, seen) = text.trim().split_once('.').ok_or_else(unread)?;
        let founding = founding.parse().map_err(|_| unread())?;
        let seen = seen.parse().map_err(|_| unread())?;
        Ok(At { founding, seen })
    }
}

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.founding, self.seen)
    }
}

/// How a model account is made: with an API key, or by signing in to a plan in the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Making {
    /// The API key the account calls with.
    Key(String),
    /// A plan's browser sign-in, finished by a later answer with its code.
    Plan,
}

/// A model account to make for the node the founding names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelGiven {
    pub provider: String,
    pub name: String,
    pub making: Making,
}

/// An answer to what the founding asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A line of text.
    Text(String),
    /// The ids chosen.
    Chosen(Vec<String>),
    /// A model account to make.
    Model(ModelGiven),
    /// The code a begun sign-in came back with.
    Paste(String),
}

/// What this run was given: an answer to one state, the founder's consent to a network, a restart.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub answer: Option<(At, Answer)>,
    pub found: Option<String>,
    pub restart: bool,
    pub open_desk: Option<At>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Begin,
    Replace,
    Answer,
}

/// What the person is shown when the founding waits on them.
#[derive(Debug, PartialEq, Eq)]
pub enum Shown<'a> {
    Details,
    Stopped(&'a str),
    /// A question.
    Input(&'a Input),
    /// The founder's consent to make its key for this network and founding time.
    Key {
        network: &'a str,
        founded: u64,
    },
    /// The founding stopped, and the sentence says why.
    Failed(&'a str),
}

/// What this run does next.
#[derive(Debug, PartialEq, Eq)]
pub enum Step<'a> {
    OpenDesk,
    /// Watch for the founding's next state.
    Watch,
    /// Tell the node this answer.
    Reply(Reply),
    /// Make this model account, sealed to the node key the question names.
    Model {
        given: &'a ModelGiven,
        purpose: Purpose,
        node: &'a [u8],
    },
    /// Finish the begun sign-in with this code, sealed to the node key the question names.
    Paste {
        code: &'a str,
        node: &'a [u8],
        purpose: Purpose,
    },
    /// Make the founder's key for this network and founding time.
    Key {
        network: &'a str,
        founded: u64,
    },
    /// Sign this frame body with the consent's key.
    Sign {
        body: &'a [u8],
        consent: &'a Consent,
    },
    /// Found again from where it stopped.
    Restart,
    /// Show the person what the founding waits on.
    Show(Shown<'a>),
    /// The founding is done.
    Done,
    /// The founding can't go on from here; the sentence says why.
    Stop(String),
}

pub fn step<'a>(waiting: &'a Waiting, at: At, held: &'a [Consent], given: &'a Given) -> Step<'a> {
    let (next, consent) = consented(waiting, held);
    let press = match (
        given.open_desk == Some(at),
        given.restart,
        given.found.as_deref(),
    ) {
        (true, _, _) => Press::OpenDesk,
        (_, true, _) => Press::Retry,
        (_, _, Some(name)) => Press::Found(name),
        _ => Press::None,
    };
    match next.press(press) {
        Next::Begin { node } => {
            login(at, given, node, Purpose::Begin).unwrap_or(Step::Show(Shown::Details))
        }
        Next::Stopped { node, why } => {
            login(at, given, node, Purpose::Replace).unwrap_or(Step::Show(Shown::Stopped(why)))
        }
        Next::OpenDesk => Step::OpenDesk,
        Next::Restart => Step::Restart,
        Next::Wait => Step::Watch,
        Next::Ask(input) => answered(input, at, given).unwrap_or(Step::Show(Shown::Input(input))),
        Next::Confirm { network, founded } => Step::Show(Shown::Key { network, founded }),
        Next::Key { network, founded } => Step::Key { network, founded },
        Next::Sign(body) => match consent {
            Some(consent) => Step::Sign { body, consent },
            None => {
                Step::Stop("No founder key on this machine consented to this frame.".to_owned())
            }
        },
        Next::Refuse(why) => Step::Stop(why),
        Next::Done => Step::Done,
        Next::Failed(why) => Step::Show(Shown::Failed(why)),
    }
}

fn consented<'a>(waiting: &'a Waiting, held: &'a [Consent]) -> (Next<'a>, Option<&'a Consent>) {
    let mut refused = next(waiting, None);
    for consent in held {
        let checked = next(waiting, Some(consent));
        if let Next::Sign(_) = checked {
            return (checked, Some(consent));
        }
        refused = checked;
    }
    (refused, None)
}

fn login<'a>(at: At, given: &'a Given, node: &'a [u8], purpose: Purpose) -> Option<Step<'a>> {
    match &given.answer {
        Some((for_at, Answer::Model(given))) if *for_at == at => Some(Step::Model {
            given,
            node,
            purpose,
        }),
        Some((for_at, Answer::Paste(code))) if *for_at == at => Some(Step::Paste {
            code,
            node,
            purpose,
        }),
        _ => None,
    }
}

fn answered<'a>(input: &'a Input, at: At, given: &'a Given) -> Option<Step<'a>> {
    let (answered_at, answer) = given.answer.as_ref()?;
    if *answered_at != at {
        return None;
    }
    match (&input.kind, answer) {
        (InputKind::Text { .. }, Answer::Text(text)) => {
            Some(Step::Reply(Reply::Text(text.clone())))
        }
        (InputKind::Choose { .. }, Answer::Chosen(ids)) => {
            Some(Step::Reply(Reply::Chosen(ids.clone())))
        }
        (InputKind::ModelAccount { node }, _) => login(at, given, node, Purpose::Answer),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noded_client::wire::{Body, Tip};

    const AT: At = At {
        founding: 7,
        seen: 3,
    };

    fn text() -> Waiting {
        Waiting::Input(Input {
            title: "Name your network".to_owned(),
            caption: String::new(),
            kind: InputKind::Text {
                default: String::new(),
            },
        })
    }

    fn model_account() -> Waiting {
        Waiting::Input(Input {
            title: "Model account".to_owned(),
            caption: String::new(),
            kind: InputKind::ModelAccount { node: vec![4; 32] },
        })
    }

    fn answering(at: At, answer: Answer) -> Given {
        Given {
            answer: Some((at, answer)),
            ..Given::default()
        }
    }

    fn consent(network: &str, key: u8) -> Consent {
        Consent {
            network: network.to_owned(),
            founded: 9,
            key: vec![key; 32],
        }
    }

    fn sign(network: &str, signer: u8) -> Waiting {
        let body = Body {
            scheme: abi::Scheme::Ed25519,
            signer: vec![signer; 32],
            network: network.as_bytes().to_vec(),
            anchor: Tip {
                height: 3,
                id: [9; 32],
            },
            salt: Some(1),
            target: "identity".to_owned(),
            payload: vec![1],
            client: None,
        };
        Waiting::Sign {
            body: abi::encode(&body),
        }
    }

    #[test]
    fn an_at_reads_as_the_question_printed_it_and_nothing_else() {
        assert_eq!(At::parse(" 7.3 "), Ok(AT));
        assert_eq!(AT.to_string(), "7.3");
        assert!(At::parse("3").is_err());
        assert!(At::parse("7.x").is_err());
    }

    #[test]
    fn a_question_is_answered_only_by_an_answer_made_for_its_state() {
        let asked = text();
        let pond = Answer::Text("pond".to_owned());
        let given = answering(AT, pond.clone());
        let replied = Step::Reply(Reply::Text("pond".to_owned()));
        assert_eq!(step(&asked, AT, &[], &given), replied);
        let other_founding = answering(At { founding: 8, ..AT }, pond.clone());
        let later_state = answering(At { seen: 4, ..AT }, pond);
        for stale in [other_founding, later_state, Given::default()] {
            let shown = step(&asked, AT, &[], &stale);
            assert!(matches!(shown, Step::Show(Shown::Input(_))));
        }
    }

    #[test]
    fn an_answer_of_another_kind_shows_the_question_again() {
        let chosen = answering(AT, Answer::Chosen(vec!["chat".to_owned()]));
        assert!(matches!(
            step(&text(), AT, &[], &chosen),
            Step::Show(Shown::Input(_))
        ));
    }

    #[test]
    fn a_model_account_is_made_or_finished_for_the_node_the_question_names() {
        let asked = model_account();
        let model = ModelGiven {
            provider: "anthropic".to_owned(),
            name: "claude".to_owned(),
            making: Making::Plan,
        };
        let given = answering(AT, Answer::Model(model.clone()));
        let made = step(&asked, AT, &[], &given);
        assert_eq!(
            made,
            Step::Model {
                given: &model,
                purpose: Purpose::Answer,
                node: &[4; 32]
            }
        );
        let pasted = answering(AT, Answer::Paste("c0de".to_owned()));
        let finished = step(&asked, AT, &[], &pasted);
        assert_eq!(
            finished,
            Step::Paste {
                code: "c0de",
                purpose: Purpose::Answer,
                node: &[4; 32]
            }
        );
    }

    #[test]
    fn the_founders_key_is_made_only_with_consent_to_the_network_shown() {
        let key = Waiting::Key {
            network: "pond".to_owned(),
            founded: 9,
        };
        let made = Step::Key {
            network: "pond",
            founded: 9,
        };
        let shown = Step::Show(Shown::Key {
            network: "pond",
            founded: 9,
        });
        let consenting = |found: Option<&str>| Given {
            found: found.map(str::to_owned),
            ..Given::default()
        };
        assert_eq!(step(&key, AT, &[], &consenting(Some("pond"))), made);
        assert_eq!(step(&key, AT, &[], &consenting(Some("lake"))), shown);
        assert_eq!(step(&key, AT, &[], &consenting(None)), shown);
    }

    #[test]
    fn a_frame_is_signed_only_by_the_key_kept_for_its_network() {
        let held = [consent("lake", 1), consent("pond", 2)];
        let ours = sign("pond", 2);
        let Waiting::Sign { body } = &ours else {
            unreachable!("a sign")
        };
        let none = Given::default();
        let signed = step(&ours, AT, &held, &none);
        assert_eq!(
            signed,
            Step::Sign {
                body,
                consent: &held[1]
            }
        );
        let sea = sign("sea", 2);
        assert!(matches!(step(&sea, AT, &held, &none), Step::Stop(_)));
        let later = sign("pond", 3);
        assert!(matches!(step(&later, AT, &held, &none), Step::Stop(_)));
        assert!(matches!(step(&ours, AT, &[], &none), Step::Stop(_)));
    }

    #[test]
    fn a_stopped_founding_runs_again_only_when_asked() {
        let failed = Waiting::Failed("no programs".to_owned());
        let none = Given::default();
        let shown = step(&failed, AT, &[], &none);
        assert_eq!(shown, Step::Show(Shown::Failed("no programs")));
        let again = Given {
            restart: true,
            ..Given::default()
        };
        assert_eq!(step(&failed, AT, &[], &again), Step::Restart);
    }

    #[test]
    fn a_login_is_for_one_state_and_only_a_recoverable_stop_can_open_the_desk() {
        let start = Waiting::Details {
            level: abi::founding::LEVEL,
            node: vec![1; 32],
        };
        let stopped = Waiting::Stopped {
            why: "full".into(),
            node: vec![1; 32],
        };
        let paste = answering(AT, Answer::Paste("code".into()));
        assert!(matches!(
            step(&start, AT, &[], &paste),
            Step::Paste {
                purpose: Purpose::Begin,
                ..
            }
        ));
        let later = At { seen: 5, ..AT };
        assert_eq!(
            step(&stopped, later, &[], &paste),
            Step::Show(Shown::Stopped("full"))
        );
        assert!(matches!(
            step(&stopped, AT, &[], &paste),
            Step::Paste {
                purpose: Purpose::Replace,
                ..
            }
        ));
        let open = Given {
            open_desk: Some(later),
            ..Given::default()
        };
        assert_eq!(
            step(&stopped, AT, &[], &open),
            Step::Show(Shown::Stopped("full"))
        );
        assert_eq!(step(&stopped, later, &[], &open), Step::OpenDesk);
        assert_eq!(step(&start, later, &[], &open), Step::Show(Shown::Details));
    }

    #[test]
    fn the_node_working_is_watched_and_done_is_done() {
        let given = Given::default();
        assert_eq!(step(&Waiting::Working, AT, &[], &given), Step::Watch);
        assert_eq!(step(&Waiting::Done, AT, &[], &given), Step::Done);
    }
}
