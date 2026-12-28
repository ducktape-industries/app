//! What the founding screens say: the path beside them, the one line a wait stands on, what a stop left
//! unmade, and what exists by now, all drawn from the steps the founding's stage holds.

use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{FoundingState, NodeAt, Progress, Stage, Step, Waiting, WordsStand};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Names,
    Words,
    Making,
    Desk,
}

impl Phase {
    pub(super) fn name(self, t: Tongue) -> Words {
        match self {
            Self::Names => t.says("Names", "이름"),
            Self::Words => t.says("Recovery words", "복구 단어"),
            Self::Making => t.says("Making", "만들기"),
            Self::Desk => t.says("Desk", "데스크"),
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Names => "founding-names",
            Self::Words => "founding-words",
            Self::Making => "founding-making",
            Self::Desk => "founding-desk",
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Walk<'a> {
    pub(super) path: Vec<Phase>,
    pub(super) at: Phase,
    pub(super) network: Option<&'a str>,
}

pub(super) fn asks_names(state: &FoundingState) -> bool {
    match &state.stage {
        Stage::Closed | Stage::Names => true,
        Stage::Attached(attached) => {
            let asked = matches!(state.stage.waiting(), Some(Waiting::Details { .. }));
            let available = attached.stopped.is_none() && attached.refused.is_none();
            asked && available && !state.busy
        }
        Stage::Installing(_) | Stage::Opening(_) => false,
    }
}

pub(super) fn asks_words(state: &FoundingState) -> bool {
    let clear = match &state.stage {
        Stage::Attached(attached) => {
            let going = match state.stage.waiting() {
                Some(Waiting::Working | Waiting::Sign { .. } | Waiting::Input(_)) => true,
                Some(Waiting::Done) => true,
                Some(Waiting::Key { .. }) => state.busy,
                _ => false,
            };
            going & attached.stopped.is_none() & attached.refused.is_none()
        }
        Stage::Opening(opening) => opening.stopped.is_none(),
        Stage::Closed | Stage::Names | Stage::Installing(_) => false,
    };
    clear & state.error.is_empty() & (state.words == WordsStand::ToWrite)
}

fn elsewhere(state: &FoundingState) -> bool {
    match &state.stage {
        Stage::Closed | Stage::Names | Stage::Installing(_) => {
            !state.here | (state.place == NodeAt::Elsewhere)
        }
        Stage::Attached(_) | Stage::Opening(_) => state.node.here().is_none(),
    }
}

pub(super) fn shown(state: &FoundingState) -> Walk<'_> {
    let at = match (asks_names(state), asks_words(state)) {
        (true, _) => Phase::Names,
        (false, true) => Phase::Words,
        (false, false) => Phase::Making,
    };
    let words = elsewhere(state) & (state.words != WordsStand::PutOff);
    let path = match words {
        true => vec![Phase::Names, Phase::Words, Phase::Making, Phase::Desk],
        false => vec![Phase::Names, Phase::Making, Phase::Desk],
    };
    let network = match &state.stage {
        Stage::Closed | Stage::Names | Stage::Installing(_) => None,
        Stage::Attached(attached) => attached.network.as_deref(),
        Stage::Opening(opening) => Some(opening.network.as_str()),
    };
    let named = Some(state.network.as_str()).filter(|network| !network.is_empty());
    let network = named.or(network).filter(|_| at != Phase::Names);
    Walk { path, at, network }
}

#[derive(Debug, PartialEq)]
pub(super) struct Said {
    pub(super) headline: Words,
    pub(super) lead: Option<Words>,
}

fn says(headline: Words, lead: Option<Words>) -> Said {
    let lead = lead.filter(|lead| !lead.is_empty());
    Said { headline, lead }
}

pub(super) fn unmade(state: &FoundingState, t: Tongue) -> Option<Said> {
    let nothing = || t.says("Founding stopped", "네트워크 만들기가 멈췄습니다");
    let yet = |steps: &[Step]| {
        let failed = steps.iter().rev();
        let mut failed = failed.filter(|step| step.progress == Progress::Failed);
        let said = failed.find(|step| !step.caption.is_empty());
        said.map_or_else(nothing, |step| Words::as_is(step.caption.clone()))
    };
    let lost = !state.error.is_empty();
    match &state.stage {
        Stage::Closed | Stage::Names => None,
        Stage::Installing(steps) => lost.then(|| says(yet(steps.of(t)), None)),
        Stage::Attached(attached) => {
            if attached.stopped.is_some() {
                let quiet = t.says("The node doesn’t answer", "노드가 답하지 않습니다");
                return Some(says(quiet, None));
            }
            let steps = attached.heard.iter().flat_map(|heard| &heard.progress);
            let steps: Vec<Step> = steps.cloned().collect();
            if attached.refused.is_some() {
                return Some(says(yet(&steps), None));
            }
            match state.stage.waiting() {
                Some(Waiting::Stopped { .. }) => {
                    let made = t.says(
                        "The network is already made. Try again, or open the desk first.",
                        "네트워크는 이미 만들어졌습니다. 다시 시도하거나, 데스크부터 열어도 됩니다.",
                    );
                    Some(says(yet(&steps), Some(made)))
                }
                Some(Waiting::Failed(_)) => Some(says(yet(&steps), None)),
                Some(Waiting::Input(_)) => None,
                _ => lost.then(|| says(nothing(), None)),
            }
        }
        Stage::Opening(opening) => {
            if opening.words_refused {
                let words = t.says(
                    "Your account doesn’t have the recovery words yet",
                    "복구 단어가 아직 내 계정에 더해지지 않았습니다",
                );
                return Some(says(words, None));
            }
            let shut = t.says(
                "The desk hasn’t opened yet",
                "데스크를 아직 열지 못했습니다",
            );
            (lost | opening.stopped.is_some()).then(|| says(shut, None))
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Wait {
    pub(super) said: Said,
    pub(super) now: Words,
}

pub(super) fn wait(state: &FoundingState, t: Tongue) -> Wait {
    let making = || t.says("Making your network", "네트워크를 만들고 있습니다");
    let begun = |now: Option<Words>| Wait {
        said: says(making(), None),
        now: now.unwrap_or_else(|| t.says("Making the network", "네트워크를 만드는 중")),
    };
    match &state.stage {
        Stage::Closed | Stage::Names => begun(None),
        Stage::Installing(steps) => begun(running(steps.of(t))),
        Stage::Attached(attached) => {
            let Some(heard) = &attached.heard else {
                let reaching = t.says("Connecting to the node", "노드에 연결하는 중");
                return begun(Some(reaching));
            };
            let Some(stage) = staged(&heard.progress) else {
                return begun(running(&heard.progress));
            };
            let now = Some(&stage.caption).filter(|now| !now.is_empty());
            let about = Words::as_is(stage.about.clone());
            Wait {
                said: says(Words::as_is(stage.title.clone()), Some(about)),
                now: Words::as_is(now.unwrap_or(&stage.title).clone()),
            }
        }
        Stage::Opening(opening) => {
            let opening = staged(&opening.steps);
            let opening = opening.map(|stage| Words::as_is(stage.title.clone()));
            Wait {
                said: says(opening.unwrap_or_else(making), None),
                now: t.says("Opening the desk", "데스크를 여는 중"),
            }
        }
    }
}

fn running(steps: &[Step]) -> Option<Words> {
    let running = |step: &&Step| step.progress == Progress::Running;
    let step = steps.iter().find(running)?;
    Some(Words::as_is(match step.caption.is_empty() {
        true => step.title.clone(),
        false => format!("{} · {}", step.title, step.caption),
    }))
}

fn staged(steps: &[Step]) -> Option<&Step> {
    let stages: Vec<&Step> = steps.iter().filter(|step| !step.parts.is_empty()).collect();
    let moving = |step: &&&Step| matches!(step.progress, Progress::Running | Progress::Failed);
    let done = |step: &&&Step| step.progress == Progress::Done;
    let at = stages.iter().find(moving);
    let at = at.or_else(|| stages.iter().rfind(done));
    at.or(stages.first()).copied()
}

pub(super) fn in_the_last_stage(state: &FoundingState) -> bool {
    let Stage::Attached(attached) = &state.stage else {
        return false;
    };
    let waiting = state.stage.waiting();
    let working = matches!(waiting, Some(Waiting::Working | Waiting::Sign { .. }));
    let last = attached
        .heard
        .as_ref()
        .and_then(|heard| heard.progress.last());
    let made =
        last.is_some_and(|step| !step.parts.is_empty() & (step.progress == Progress::Running));
    working & made & attached.stopped.is_none() & state.error.is_empty()
}

#[derive(Debug, PartialEq)]
pub(super) enum Made<'a> {
    Computer(Words),
    Part(&'a str),
}

pub(super) fn made(state: &FoundingState, t: Tongue) -> Vec<Made<'_>> {
    let here = state.node.here().is_some();
    let (reached, steps) = match &state.stage {
        Stage::Closed | Stage::Names | Stage::Installing(_) => (false, None),
        Stage::Attached(attached) => {
            let heard = attached.heard.as_ref();
            (here | heard.is_some(), heard.map(|heard| &heard.progress))
        }
        Stage::Opening(opening) => (true, Some(&opening.steps)),
    };
    let computer = match here {
        true => t.says("This computer", "이 컴퓨터"),
        false => t.says("Another computer", "다른 컴퓨터"),
    };
    let parts = steps.into_iter().flatten().flat_map(|step| &step.parts);
    let done = parts.filter(|part| part.progress == Progress::Done);
    reached
        .then_some(Made::Computer(computer))
        .into_iter()
        .chain(done.map(|part| Made::Part(&part.title)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Made, Phase, Said, Wait, asks_words, made, shown, unmade, wait};
    use super::{asks_names, in_the_last_stage};
    use ducktape_host::locale::{Both, Phrase, Tongue, Words};
    use ducktape_host::session::{
        Attached, Founded, FoundingState, Heard, Input, InputKind, NodeAt, Part, Progress, Stage,
        Step, Waiting, WordsStand,
    };
    use ducktape_host::teardown::Found;

    const T: Tongue = Tongue::English;

    fn step(title: &str, caption: &str, progress: Progress) -> Step {
        Step {
            title: title.into(),
            caption: caption.into(),
            progress,
            about: String::new(),
            parts: Vec::new(),
        }
    }

    fn stage(title: &str, parts: &[(&str, Progress)], progress: Progress) -> Step {
        let parts = parts.iter().map(|(title, progress)| Part {
            title: (*title).into(),
            progress: *progress,
        });
        Step {
            about: format!("What {title} makes"),
            parts: parts.collect(),
            ..step(title, "The piece under way", progress)
        }
    }

    fn attached(progress: Vec<Step>, waiting: Waiting) -> Stage {
        Stage::Attached(Attached {
            endpoint: "http://127.0.0.1:8844".into(),
            network: Some("pond".into()),
            heard: Some(Heard {
                founding: 1,
                seen: 1,
                progress,
                waiting,
            }),
            ..Attached::default()
        })
    }

    fn on(stage: Stage) -> FoundingState {
        FoundingState {
            stage,
            here: true,
            ..FoundingState::default()
        }
    }

    fn founded(steps: Vec<Step>) -> Founded {
        Founded {
            network: "pond".into(),
            endpoint: "http://127.0.0.1:8844".into(),
            steps,
            stopped: None,
            missing: false,
            words_refused: false,
        }
    }

    fn said(headline: &str, lead: Option<&str>) -> Said {
        let lead = lead.map(|lead| Words::as_is(lead.to_owned()));
        super::says(Words::as_is(headline.to_owned()), lead)
    }

    fn installing(steps: Vec<Step>) -> Stage {
        Stage::Installing(Both::new(steps.clone(), steps))
    }

    fn stopped() -> Waiting {
        Waiting::Stopped {
            why: "The account is at its limit".into(),
            node: vec![3; 32],
        }
    }

    #[test]
    fn the_words_are_on_the_path_only_of_a_network_on_another_computer_until_put_off() {
        use Phase::{Desk, Making, Names, Words as Written};
        let mut here = on(Stage::Names);
        assert_eq!(shown(&here).path, [Names, Making, Desk]);
        here.place = NodeAt::Elsewhere;
        assert_eq!(shown(&here).path, [Names, Written, Making, Desk]);
        let mut phone = on(Stage::Names);
        phone.here = false;
        assert_eq!(shown(&phone).path, [Names, Written, Making, Desk]);
        let mut away = on(attached(Vec::new(), Waiting::Working));
        for (words, at) in [
            (WordsStand::Unmade, Making),
            (WordsStand::ToWrite, Written),
            (WordsStand::Written, Making),
        ] {
            away.words = words;
            let walked = shown(&away);
            assert_eq!(walked.path, [Names, Written, Making, Desk]);
            assert_eq!((walked.at, walked.network), (at, Some("pond")));
        }
        away.words = WordsStand::PutOff;
        assert_eq!(shown(&away).path, [Names, Making, Desk]);
        away.words = WordsStand::Unmade;
        away.node = Found::Here("/nodes/a".into());
        assert_eq!(shown(&away).path, [Names, Making, Desk]);
    }

    #[test]
    fn a_stop_is_shown_before_the_words_and_the_words_before_a_question() {
        let asks = |stage: Stage, error: &str| {
            let state = FoundingState {
                words: WordsStand::ToWrite,
                error: Phrase::as_is(error.to_owned()),
                ..on(stage)
            };
            asks_words(&state)
        };
        let question = Waiting::Input(Input {
            title: "Which AI?".into(),
            caption: String::new(),
            kind: InputKind::Secret,
        });
        assert!(asks(attached(Vec::new(), question), ""));
        assert!(asks(attached(Vec::new(), Waiting::Working), ""));
        assert!(asks(Stage::Opening(founded(Vec::new())), ""));
        assert!(!asks(attached(Vec::new(), Waiting::Working), "Refused"));
        assert!(!asks(attached(Vec::new(), stopped()), ""));
        let gone = Attached {
            stopped: Some(Phrase::as_is("the node went away")),
            ..Attached::default()
        };
        assert!(!asks(Stage::Attached(gone), ""));
        let shut = Founded {
            stopped: Some(Phrase::as_is("the node went away")),
            ..founded(Vec::new())
        };
        assert!(!asks(Stage::Opening(shut), ""));
    }

    #[test]
    fn a_node_that_asks_the_names_again_shows_them_until_they_are_sent() {
        let waiting = Waiting::Details {
            level: noded_client::wire::setup::LEVEL,
            node: vec![3; 32],
        };
        let mut state = on(attached(Vec::new(), waiting));
        assert!(asks_names(&state));
        assert_eq!(shown(&state).network, None);
        state.busy = true;
        assert!(!asks_names(&state));
        assert_eq!(shown(&state).at, Phase::Making);
    }

    #[test]
    fn a_wait_says_the_one_thing_under_way() {
        use Progress::{Done, Running, Waiting as Not};
        let now = |stage: Stage| wait(&on(stage), T);
        let making = |now: &str| Wait {
            said: said("Making your network", None),
            now: Words::as_is(now.to_owned()),
        };
        let own = |caption: &str, start: Progress| {
            let download = match start {
                Running => Done,
                _ => Running,
            };
            installing(vec![
                step("Downloading ducktape", caption, download),
                step("Starting the node", "", start),
            ])
        };
        assert_eq!(now(own("", Not)), making("Downloading ducktape"));
        assert_eq!(now(own("43%", Not)), making("Downloading ducktape · 43%"));
        assert_eq!(now(own("100%", Running)), making("Starting the node"));
        let reaching = Stage::Attached(Attached::default());
        assert_eq!(now(reaching), making("Connecting to the node"));
        let fetching = vec![step("This release's programs", "3 of 9", Running)];
        let fetching = now(attached(fetching, Waiting::Working));
        assert_eq!(fetching, making("This release's programs · 3 of 9"));
        let quiet = now(attached(Vec::new(), Waiting::Working));
        assert_eq!(quiet, making("Making the network"));

        let network = |progress| stage("Making it", &[("pond", Done)], progress);
        let team = |progress| stage("Making your team", &[("chief", progress)], progress);
        let first = now(attached(
            vec![network(Running), team(Not)],
            Waiting::Working,
        ));
        assert_eq!(first.said, said("Making it", Some("What Making it makes")));
        assert_eq!(first.now, "The piece under way");
        let later = now(attached(
            vec![network(Done), team(Running)],
            Waiting::Working,
        ));
        assert_eq!(later.said.headline, "Making your team");
        let opening = now(Stage::Opening(founded(vec![network(Done), team(Done)])));
        assert_eq!(opening.said, said("Making your team", None));
        assert_eq!(opening.now, "Opening the desk");
    }

    #[test]
    fn a_stop_says_what_the_founder_has_yet_to_get() {
        let mut failing = stage(
            "Making your team",
            &[("chief", Progress::Done), ("greeting", Progress::Failed)],
            Progress::Failed,
        );
        failing.caption = "chief hasn't greeted you yet".into();
        let made = "The network is already made. Try again, or open the desk first.";
        let stop = on(attached(vec![failing.clone()], stopped()));
        assert_eq!(
            unmade(&stop, T),
            Some(said("chief hasn't greeted you yet", Some(made)))
        );
        let failed = Waiting::Failed("no room left".into());
        let failed = on(attached(vec![failing.clone()], failed));
        assert_eq!(
            unmade(&failed, T),
            Some(said("chief hasn't greeted you yet", None))
        );
        failing.caption = String::new();
        let quiet = on(attached(vec![failing], stopped()));
        assert_eq!(
            unmade(&quiet, T),
            Some(said("Founding stopped", Some(made)))
        );

        let install = vec![step(
            "Downloading ducktape",
            "ducktape isn’t downloaded yet",
            Progress::Failed,
        )];
        let mut install = on(installing(install));
        assert_eq!(unmade(&install, T), None);
        install.error = Phrase::as_is("no network");
        assert_eq!(
            unmade(&install, T),
            Some(said("ducktape isn’t downloaded yet", None))
        );

        let gone = Attached {
            stopped: Some(Phrase::as_is("the node went away")),
            ..Attached::default()
        };
        let gone = unmade(&on(Stage::Attached(gone)), T);
        assert_eq!(gone, Some(said("The node doesn’t answer", None)));

        let refused = Stage::Attached(Attached {
            refused: Some(Phrase::as_is("Update the app or node.")),
            ..Attached::default()
        });
        let refused = unmade(&on(refused), T);
        assert_eq!(
            refused,
            Some(said("Founding stopped", None)),
            "nothing goes on under a line that says it does"
        );

        let mut opening = on(Stage::Opening(founded(Vec::new())));
        assert_eq!(unmade(&opening, T), None);
        opening.error = Phrase::as_is("refused");
        assert_eq!(
            unmade(&opening, T),
            Some(said("The desk hasn’t opened yet", None))
        );
        opening.stage = Stage::Opening(Founded {
            words_refused: true,
            ..founded(Vec::new())
        });
        assert_eq!(
            unmade(&opening, T),
            Some(said(
                "Your account doesn’t have the recovery words yet",
                None
            ))
        );
    }

    #[test]
    fn a_question_answered_with_nothing_is_still_the_question() {
        let question = Waiting::Input(Input {
            title: "Which AI?".into(),
            caption: String::new(),
            kind: InputKind::Secret,
        });
        let mut asked = on(attached(Vec::new(), question));
        asked.error = Phrase::as_is("Write an answer first.");
        assert_eq!(unmade(&asked, T), None);
    }

    #[test]
    fn a_card_stands_for_each_thing_that_is_there_and_for_nothing_else() {
        use Progress::{Done, Failed, Running, Waiting as Not};
        assert!(made(&on(Stage::Names), T).is_empty());
        let mut waiting = on(Stage::Attached(Attached::default()));
        assert!(made(&waiting, T).is_empty(), "nobody answered there yet");
        waiting.node = Found::Here("/nodes/a".into());
        assert_eq!(
            made(&waiting, T),
            [Made::Computer(Words::as_is("This computer"))]
        );
        let steps = vec![
            stage("Making it", &[("pond", Done), ("ada", Done)], Done),
            stage(
                "Making your team",
                &[("chief", Done), ("#founders", Running), ("greeting", Not)],
                Failed,
            ),
        ];
        let away = on(attached(steps, Waiting::Working));
        assert_eq!(
            made(&away, T),
            [
                Made::Computer(Words::as_is("Another computer")),
                Made::Part("pond"),
                Made::Part("ada"),
                Made::Part("chief")
            ]
        );
    }

    #[test]
    fn only_the_wait_of_the_last_stage_has_room_for_a_choice() {
        use Progress::{Done, Running, Waiting as Not};
        let steps = |first, last| {
            vec![
                stage("Making it", &[("pond", first)], first),
                stage("Making your team", &[("chief", last)], last),
            ]
        };
        let last = |steps, waiting| in_the_last_stage(&on(attached(steps, waiting)));
        assert!(last(steps(Done, Running), Waiting::Working));
        let signing = Waiting::Sign { body: Vec::new() };
        assert!(last(steps(Done, Running), signing));
        assert!(!last(steps(Running, Not), Waiting::Working));
        assert!(!last(steps(Done, Running), stopped()));
        assert!(!last(vec![step("Programs", "", Running)], Waiting::Working));
    }
}
