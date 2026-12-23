//! What this command does with the state a founding shows: answer it from what the run was given,
//! act on it as the app does, or show the person what the founding waits on.

use std::fmt;

use ducktape_founding::{Consent, Next, Press, Unnamed, named, next};
use ducktape_locale::Tongue;
use noded_client::wire::Waiting;
use noded_client::wire::setup::{Input, InputKind, Named, Reply};
use serde::{Deserialize, Serialize};

pub const OLDER_NODE: &str = "This node asks for a model account the way older versions did. Update the node, then start again.";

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

/// An answer to what the founding asks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// A line of text.
    Text(String),
    /// The ids chosen.
    Chosen(Vec<String>),
}

/// What this run was given: an answer to one state, the network and founder's names (the network's
/// also the founder's consent to it), a restart, or the desk opened at a stop.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub answer: Option<(At, Answer)>,
    pub found: Option<String>,
    pub user: Option<String>,
    pub restart: bool,
    pub open_desk: Option<At>,
}

/// What the person is shown when the founding waits on them.
#[derive(Debug, PartialEq, Eq)]
pub enum Shown<'a> {
    Details(Option<Unnamed>),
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
    /// Begin the founding with these names.
    Name(Named),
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
        Next::Begin => match (given.found.as_deref(), given.user.as_deref()) {
            (Some(network), Some(user)) => match named(network, user) {
                Ok(named) => Step::Name(named),
                Err(why) => Step::Show(Shown::Details(Some(why))),
            },
            _ => Step::Show(Shown::Details(None)),
        },
        Next::Stopped(why) => Step::Show(Shown::Stopped(why)),
        Next::OpenDesk => Step::OpenDesk,
        Next::Restart => Step::Restart,
        Next::Wait => Step::Watch,
        Next::Ask(Input {
            kind: InputKind::ModelAccount { .. },
            ..
        }) => Step::Stop(OLDER_NODE.to_owned()),
        Next::Ask(input) => answered(input, at, given).unwrap_or(Step::Show(Shown::Input(input))),
        Next::Confirm { network, founded } => Step::Show(Shown::Key { network, founded }),
        Next::Key { network, founded } => Step::Key { network, founded },
        Next::Sign(body) => match consent {
            Some(consent) => Step::Sign { body, consent },
            None => {
                Step::Stop("No founder key on this machine consented to this frame.".to_owned())
            }
        },
        Next::Refuse(why) => Step::Stop(why.of(Tongue::English).to_string()),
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

fn answered<'a>(input: &'a Input, at: At, given: &'a Given) -> Option<Step<'a>> {
    let (answered_at, answer) = given.answer.as_ref()?;
    if *answered_at != at {
        return None;
    }
    match (&input.kind, answer) {
        (
            InputKind::Text { .. } | InputKind::Open { .. } | InputKind::Secret,
            Answer::Text(text),
        ) => Some(Step::Reply(Reply::Text(text.clone()))),
        (
            InputKind::Choose { .. } | InputKind::Open { .. } | InputKind::Secret,
            Answer::Chosen(ids),
        ) => Some(Step::Reply(Reply::Chosen(ids.clone()))),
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

    fn asked(kind: InputKind) -> Waiting {
        Waiting::Input(Input {
            title: "A model account".to_owned(),
            caption: String::new(),
            kind,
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
            scheme: abi::Scheme::MlDsa65,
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
    fn a_page_and_a_secret_take_text_or_another_way_for_their_own_state_only() {
        let back = "http://127.0.0.1:1455/auth/callback?code=7&state=s";
        let page = asked(InputKind::Open {
            url: "https://example.com/authorize".to_owned(),
            back: "http://127.0.0.1:1455/auth/callback".to_owned(),
        });
        let returned = answering(AT, Answer::Text(back.to_owned()));
        let replied = Step::Reply(Reply::Text(back.to_owned()));
        assert_eq!(step(&page, AT, &[], &returned), replied);
        let secret = asked(InputKind::Secret);
        let keyed = answering(AT, Answer::Text("sk-ant".to_owned()));
        let replied = Step::Reply(Reply::Text("sk-ant".to_owned()));
        assert_eq!(step(&secret, AT, &[], &keyed), replied);
        let later = At { seen: 4, ..AT };
        let shown = step(&secret, later, &[], &keyed);
        assert!(matches!(shown, Step::Show(Shown::Input(_))));
        let another = vec!["claude".to_owned()];
        let chosen = answering(AT, Answer::Chosen(another.clone()));
        let replied = Step::Reply(Reply::Chosen(another));
        assert_eq!(step(&page, AT, &[], &chosen), replied);
        assert_eq!(step(&secret, AT, &[], &chosen), replied);
        assert!(matches!(
            step(&text(), AT, &[], &chosen),
            Step::Show(Shown::Input(_))
        ));
    }

    #[test]
    fn a_node_asking_for_a_model_account_the_old_way_stops_the_run() {
        let old = asked(InputKind::ModelAccount { node: vec![4; 32] });
        let given = Given::default();
        let stopped = step(&old, AT, &[], &given);
        assert_eq!(stopped, Step::Stop(OLDER_NODE.to_owned()));
    }

    #[test]
    fn a_founding_begins_once_both_names_are_given() {
        let start = Waiting::Details {
            level: noded_client::wire::setup::LEVEL,
            node: vec![1; 32],
        };
        let naming = |network: Option<&str>, user: Option<&str>| Given {
            found: network.map(str::to_owned),
            user: user.map(str::to_owned),
            ..Given::default()
        };
        let both = naming(Some(" pond "), Some("Ada"));
        let named = step(&start, AT, &[], &both);
        let Step::Name(named) = named else {
            panic!("not named: {named:?}")
        };
        assert_eq!(
            (named.network.as_str(), named.name.as_str()),
            ("pond", "Ada")
        );
        let shown = Step::Show(Shown::Details(None));
        assert_eq!(step(&start, AT, &[], &naming(Some("pond"), None)), shown);
        assert_eq!(step(&start, AT, &[], &naming(None, Some("Ada"))), shown);
        let unnamed = naming(Some("pond"), Some(" "));
        let blank = step(&start, AT, &[], &unnamed);
        let asked_again = |why| Step::Show(Shown::Details(Some(why)));
        assert_eq!(blank, asked_again(Unnamed::Founder));
        let refused = naming(Some("My Net"), Some("Ada"));
        assert_eq!(
            step(&start, AT, &[], &refused),
            asked_again(Unnamed::Label),
            "a name the node would refuse is asked again"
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
    fn only_a_recoverable_stop_at_the_state_named_can_open_the_desk() {
        let start = Waiting::Details {
            level: noded_client::wire::setup::LEVEL,
            node: vec![1; 32],
        };
        let stopped = Waiting::Stopped {
            why: "full".into(),
            node: vec![1; 32],
        };
        let later = At { seen: 5, ..AT };
        let open = Given {
            open_desk: Some(later),
            ..Given::default()
        };
        assert_eq!(
            step(&stopped, AT, &[], &open),
            Step::Show(Shown::Stopped("full"))
        );
        assert_eq!(step(&stopped, later, &[], &open), Step::OpenDesk);
        assert_eq!(
            step(&start, later, &[], &open),
            Step::Show(Shown::Details(None))
        );
    }

    #[test]
    fn the_node_working_is_watched_and_done_is_done() {
        let given = Given::default();
        assert_eq!(step(&Waiting::Working, AT, &[], &given), Step::Watch);
        assert_eq!(step(&Waiting::Done, AT, &[], &given), Step::Done);
    }
}
