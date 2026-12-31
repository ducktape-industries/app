//! What the founding screens say: the path beside them, the one line a wait stands on, what a stop left
//! unmade, and what exists by now, all drawn from the steps the founding's stage holds.

use ducktape_host::locale::{Tongue, Words};
use ducktape_host::session::{FoundingState, Progress, Stage, Step, Waiting};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Names,
    Making,
    Desk,
}

impl Phase {
    pub(super) fn name(self, t: Tongue) -> Words {
        match self {
            Self::Names => say!(t, names),
            Self::Making => say!(t, making),
            Self::Desk => say!(t, desk),
        }
    }

    pub(super) fn id(self) -> &'static str {
        match self {
            Self::Names => "founding-names",
            Self::Making => "founding-making",
            Self::Desk => "founding-desk",
        }
    }
}

#[derive(Debug, PartialEq)]
pub(super) struct Walk<'a> {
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

pub(super) fn shown(state: &FoundingState) -> Walk<'_> {
    let at = match asks_names(state) {
        true => Phase::Names,
        false => Phase::Making,
    };
    let network = match &state.stage {
        Stage::Closed | Stage::Names | Stage::Installing(_) => None,
        Stage::Attached(attached) => attached.network.as_deref(),
        Stage::Opening(opening) => Some(opening.network.as_str()),
    };
    let named = Some(state.network.as_str()).filter(|network| !network.is_empty());
    let network = named.or(network).filter(|_| at != Phase::Names);
    Walk { at, network }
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
    let nothing = || say!(t, founding_stopped);
    let yet = |steps: &[Step]| {
        let failed = steps.iter().rev();
        let mut failed = failed.filter(|step| step.progress == Progress::Failed);
        let said = failed.find(|step| !step.caption.is_empty());
        said.map_or_else(nothing, |step| Words::as_is(step.caption.clone()))
    };
    let lost = !state.error.is_empty();
    match &state.stage {
        Stage::Closed | Stage::Names => None,
        Stage::Installing(steps) => lost.then(|| says(yet(steps.said(t)), None)),
        Stage::Attached(attached) => {
            if attached.stopped.is_some() {
                let quiet = say!(t, node_doesnt_answer);
                return Some(says(quiet, None));
            }
            let steps = attached.heard.iter().flat_map(|heard| &heard.progress);
            let steps: Vec<Step> = steps.cloned().collect();
            if attached.refused.is_some() {
                return Some(says(yet(&steps), None));
            }
            match state.stage.waiting() {
                Some(Waiting::Stopped { .. }) => {
                    let made = say!(t, network_is_already_made_try);
                    Some(says(yet(&steps), Some(made)))
                }
                Some(Waiting::Failed(_)) => Some(says(yet(&steps), None)),
                Some(Waiting::Input(_)) => None,
                _ => lost.then(|| says(nothing(), None)),
            }
        }
        Stage::Opening(opening) => {
            let shut = say!(t, desk_hasnt_opened_yet);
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
    let making = || say!(t, making_your_network);
    let begun = |now: Option<Words>| Wait {
        said: says(making(), None),
        now: now.unwrap_or_else(|| say!(t, making_network)),
    };
    match &state.stage {
        Stage::Closed | Stage::Names => begun(None),
        Stage::Installing(steps) => begun(running(steps.said(t))),
        Stage::Attached(attached) => {
            let Some(heard) = &attached.heard else {
                let reaching = say!(t, connecting_to_node);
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
                now: say!(t, opening_desk),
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

/// What a thing a founding makes is: this computer, or a part by the word its pack says for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Computer,
    Network,
    Person,
    Agent,
    Room,
}

#[derive(Debug, PartialEq)]
pub(super) struct Made {
    pub(super) kind: Option<Kind>,
    pub(super) name: Words,
}

impl Kind {
    fn said(word: &str) -> Option<Self> {
        match word {
            "network" => Some(Self::Network),
            "person" => Some(Self::Person),
            "agent" => Some(Self::Agent),
            "room" => Some(Self::Room),
            _ => None,
        }
    }
}

pub(super) fn made(state: &FoundingState, t: Tongue) -> Vec<Made> {
    let here = state.node.here().is_some();
    let (reached, steps) = match &state.stage {
        Stage::Closed | Stage::Names | Stage::Installing(_) => (false, None),
        Stage::Attached(attached) => {
            let heard = attached.heard.as_ref();
            (here | heard.is_some(), heard.map(|heard| &heard.progress))
        }
        Stage::Opening(opening) => (true, Some(&opening.steps)),
    };
    let computer = Made {
        kind: Some(Kind::Computer),
        name: match here {
            true => say!(t, this_computer),
            false => say!(t, another_computer),
        },
    };
    let parts = steps.into_iter().flatten().flat_map(|step| &step.parts);
    let done = parts
        .filter(|part| part.progress == Progress::Done)
        .map(|part| Made {
            kind: Kind::said(&part.kind),
            name: Words::as_is(part.title.clone()),
        });
    reached
        .then_some(computer)
        .into_iter()
        .chain(done)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Kind, Phase, Said, Wait, made, shown, unmade, wait};
    use super::{asks_names, in_the_last_stage};
    use ducktape_host::locale::{InEach, Phrase, Tongue, Words};
    use ducktape_host::session::{
        Attached, Founded, FoundingState, Heard, Input, InputKind, Part, Progress, Stage, Step,
        Waiting,
    };
    use ducktape_host::teardown::Found;

    const T: Tongue = Tongue::ENGLISH;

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
            kind: String::new(),
        });
        Step {
            about: format!("What {title} makes"),
            parts: parts.collect(),
            ..step(title, "The piece under way", progress)
        }
    }

    fn attached(progress: Vec<Step>, waiting: Waiting) -> Stage {
        Stage::Attached(Box::new(Attached {
            endpoint: "http://127.0.0.1:8844".into(),
            network: Some("pond".into()),
            heard: Some(Heard {
                founding: 1,
                seen: 1,
                progress,
                waiting,
            }),
            ..Attached::default()
        }))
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
        }
    }

    fn said(headline: &str, lead: Option<&str>) -> Said {
        let lead = lead.map(|lead| Words::as_is(lead.to_owned()));
        super::says(Words::as_is(headline.to_owned()), lead)
    }

    fn installing(steps: Vec<Step>) -> Stage {
        Stage::Installing(InEach::made(|_| steps.clone()))
    }

    fn stopped() -> Waiting {
        Waiting::Stopped {
            why: "The account is at its limit".into(),
            node: vec![3; 32],
        }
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
            said: said("Creating your workspace", None),
            now: Words::as_is(now.to_owned()),
        };
        let own = |caption: &str, start: Progress| {
            let download = match start {
                Running => Done,
                _ => Running,
            };
            installing(vec![
                step("Downloading ducktape", caption, download),
                step("Starting Ducktape", "", start),
            ])
        };
        assert_eq!(now(own("", Not)), making("Downloading ducktape"));
        assert_eq!(now(own("43%", Not)), making("Downloading ducktape · 43%"));
        assert_eq!(now(own("100%", Running)), making("Starting Ducktape"));
        let reaching = Stage::Attached(Box::default());
        assert_eq!(now(reaching), making("Connecting to the computer"));
        let fetching = vec![step("This release's programs", "3 of 9", Running)];
        let fetching = now(attached(fetching, Waiting::Working));
        assert_eq!(fetching, making("This release's programs · 3 of 9"));
        let quiet = now(attached(Vec::new(), Waiting::Working));
        assert_eq!(quiet, making("Creating the workspace"));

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
        assert_eq!(opening.now, "Opening your workspace");
    }

    #[test]
    fn a_stop_says_what_the_founder_has_yet_to_get() {
        let mut failing = stage(
            "Making your team",
            &[
                ("chief", Progress::Done),
                ("First things to do", Progress::Failed),
            ],
            Progress::Failed,
        );
        failing.caption = "Your first pages aren't there yet".into();
        let made = "Your workspace is ready. Try again or open it as it is.";
        let stop = on(attached(vec![failing.clone()], stopped()));
        assert_eq!(
            unmade(&stop, T),
            Some(said("Your first pages aren't there yet", Some(made)))
        );
        let failed = Waiting::Failed("no room left".into());
        let failed = on(attached(vec![failing.clone()], failed));
        assert_eq!(
            unmade(&failed, T),
            Some(said("Your first pages aren't there yet", None))
        );
        failing.caption = String::new();
        let quiet = on(attached(vec![failing], stopped()));
        assert_eq!(
            unmade(&quiet, T),
            Some(said("Workspace setup stopped", Some(made)))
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
        let gone = unmade(&on(Stage::Attached(Box::new(gone))), T);
        assert_eq!(gone, Some(said("The computer isn’t responding", None)));

        let refused = Stage::Attached(Box::new(Attached {
            refused: Some(Phrase::as_is("Update the app or node.")),
            ..Attached::default()
        }));
        let refused = unmade(&on(refused), T);
        assert_eq!(
            refused,
            Some(said("Workspace setup stopped", None)),
            "nothing goes on under a line that says it does"
        );

        let mut opening = on(Stage::Opening(founded(Vec::new())));
        assert_eq!(unmade(&opening, T), None);
        opening.error = Phrase::as_is("refused");
        assert_eq!(
            unmade(&opening, T),
            Some(said("Your workspace hasn’t opened yet", None))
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

    fn stands(state: &FoundingState) -> Vec<(Option<Kind>, String)> {
        let made = made(state, T).into_iter();
        made.map(|made| (made.kind, made.name.as_str().to_owned()))
            .collect()
    }

    #[test]
    fn what_is_there_is_told_and_nothing_else() {
        use Progress::{Done, Failed, Running, Waiting as Not};
        assert!(stands(&on(Stage::Names)).is_empty());
        let mut waiting = on(Stage::Attached(Box::default()));
        assert!(stands(&waiting).is_empty(), "nobody answered there yet");
        waiting.node = Found::Here("/nodes/a".into());
        assert_eq!(
            stands(&waiting),
            [(Some(Kind::Computer), "This computer".to_owned())]
        );
        let steps = vec![
            stage("Making it", &[("pond", Done), ("ada", Done)], Done),
            stage(
                "Making your team",
                &[
                    ("chief", Done),
                    ("#founders", Running),
                    ("First things to do", Not),
                ],
                Failed,
            ),
        ];
        let away = on(attached(steps, Waiting::Working));
        let told = [
            (Some(Kind::Computer), "Another computer"),
            (None, "pond"),
            (None, "ada"),
            (None, "chief"),
        ];
        assert_eq!(
            stands(&away),
            told.map(|(kind, name)| (kind, name.to_owned()))
        );
    }

    #[test]
    fn a_part_is_what_its_pack_says_it_is_wherever_it_stands() {
        let said = [
            ("room", Some(Kind::Room)),
            ("person", Some(Kind::Person)),
            ("agent", Some(Kind::Agent)),
            ("network", Some(Kind::Network)),
            ("a word of a later pack", None),
            ("", None),
        ];
        let part = |(kind, _): &(&str, _)| Part {
            title: "#anything".into(),
            progress: Progress::Done,
            kind: (*kind).into(),
        };
        let step = Step {
            parts: said.iter().map(part).collect(),
            ..step("Making it", "", Progress::Done)
        };
        let made = stands(&on(attached(vec![step], Waiting::Working)));
        let kinds: Vec<_> = made.into_iter().map(|(kind, _)| kind).collect();
        assert_eq!(kinds[0], Some(Kind::Computer));
        assert_eq!(kinds[1..], said.map(|(_, kind)| kind));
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
