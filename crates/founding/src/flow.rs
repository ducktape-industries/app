//! Founding navigation. A setup answer is the node's state, not an app-side copy of its progress.

use ducktape_locale::{Both, Phrase, Tongue};
use noded_client::wire::setup::{Choice, Input, InputKind, LATER, Progress, Step};
use noded_client::wire::{Setup, Waiting, Watching};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Course {
    Back,
    Leave,
    TryAgain,
    RetryStep,
    StartOver,
    OpenDesk,
    WithoutWords,
    Forget,
    Remove,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Closed,
    Names,
    Installing(Both<Vec<Step>>),
    Attached(Attached),
    Opening(Founded),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Attached {
    pub endpoint: String,
    pub network: Option<String>,
    pub heard: Option<Setup>,
    pub choosing: Vec<Choosing>,
    pub pasted: bool,
    pub stopped: Option<Phrase>,
    pub refused: Option<Phrase>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Choosing {
    pub input: Input,
    pub seen: u64,
    pub chosen: Vec<String>,
    pub sent: Option<String>,
    during: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Founded {
    pub network: String,
    pub endpoint: String,
    pub steps: Vec<Step>,
    pub stopped: Option<Phrase>,
    pub missing: bool,
    pub words_refused: bool,
}

impl Choosing {
    fn asked(input: &Input, setup: &Setup) -> Option<Self> {
        let InputKind::Choose { choices, .. } = &input.kind else {
            return None;
        };
        let chosen = choices.iter().filter(|choice| choice.chosen);
        Some(Self {
            input: input.clone(),
            seen: setup.seen,
            chosen: chosen.map(|choice| choice.id.clone()).collect(),
            sent: None,
            during: setup.progress.clone(),
        })
    }

    fn led_on(&mut self) {
        if let Some(sent) = self.sent.take() {
            self.chosen = vec![sent];
        }
    }

    pub fn choices(&self) -> &[Choice] {
        match &self.input.kind {
            InputKind::Choose { choices, .. } => choices,
            _ => &[],
        }
    }

    pub fn listed(&self) -> Vec<&Choice> {
        let apart = self.at_once();
        let choices = self.choices().iter();
        choices
            .filter(|choice| !(apart & (choice.id == LATER)))
            .collect()
    }

    pub fn offers(&self, id: &str) -> bool {
        self.choices().iter().any(|choice| choice.id == id)
    }

    pub fn at_once(&self) -> bool {
        match &self.input.kind {
            InputKind::Choose { choices, many } => {
                !many && choices.iter().all(|choice| !choice.chosen)
            }
            _ => false,
        }
    }

    pub fn opened(&self) -> Option<&str> {
        let chosen = self.chosen.first().filter(|_| self.at_once());
        self.sent.as_ref().or(chosen).map(String::as_str)
    }
}

impl Attached {
    pub fn watching(&self) -> Option<Watching> {
        self.heard.as_ref().map(Setup::standing)
    }

    pub fn accept(&mut self, setup: Setup) -> bool {
        if !crate::moved(self.watching(), &setup) {
            return false;
        }
        self.choosing.retain(|held| held.during == setup.progress);
        if let Waiting::Input(input) = &setup.waiting {
            self.asked(input, &setup);
        }
        self.heard = Some(setup);
        self.pasted = false;
        self.stopped = None;
        self.refused = None;
        true
    }

    fn asked(&mut self, input: &Input, setup: &Setup) {
        if let Some(at) = self.sent_at() {
            self.choosing.truncate(at + 1);
            self.choosing[at].led_on();
        }
        self.choosing.retain(|held| held.opened().is_some());
        let Some(asked) = Choosing::asked(input, setup) else {
            return;
        };
        let again = |held: &Choosing| held.chosen.iter().any(|id| asked.offers(id));
        let stand = match asked.at_once() {
            true => self.choosing.iter().position(again),
            false => Some(0),
        };
        if let Some(stand) = stand {
            self.choosing.truncate(stand);
        }
        self.choosing.push(asked);
    }

    pub fn sent_at(&self) -> Option<usize> {
        self.choosing.iter().position(|held| held.sent.is_some())
    }

    pub fn later(&self) -> Option<&Choice> {
        let at_once = self.choosing.iter().filter(|held| held.at_once());
        let mut offered = at_once.flat_map(Choosing::choices);
        offered.find(|choice| choice.id == LATER)
    }
}

impl Stage {
    pub fn waiting(&self) -> Option<&Waiting> {
        let Self::Attached(attached) = self else {
            return None;
        };
        attached.heard.as_ref().map(|setup| &setup.waiting)
    }

    pub fn courses(&self, local: bool, failed: bool) -> Vec<Course> {
        use Course::*;
        let mut actions = Vec::new();
        match self {
            Self::Closed => return actions,
            Self::Names => return vec![Back],
            Self::Installing(steps) => {
                if (steps.of(Tongue::English).iter()).any(|step| step.progress == Progress::Failed)
                {
                    actions.push(TryAgain);
                }
            }
            Self::Attached(attached) => {
                let lost = attached.stopped.is_some() || failed;
                match self.waiting() {
                    _ if lost => actions.push(TryAgain),
                    Some(Waiting::Failed(_)) => actions.push(StartOver),
                    Some(Waiting::Stopped { .. }) => actions.extend([RetryStep, OpenDesk]),
                    _ => {}
                }
            }
            Self::Opening(opening) => {
                if opening.stopped.is_some() | failed {
                    actions.push(TryAgain);
                }
                if opening.words_refused {
                    actions.push(WithoutWords);
                }
                if opening.missing && local {
                    actions.push(Forget);
                }
            }
        }
        actions.push(Leave);
        if local {
            actions.push(Remove);
        } else if matches!(self, Self::Attached(_) | Self::Opening(_)) {
            actions.push(Forget);
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(seen: u64, steps: &[Progress], waiting: Waiting) -> Setup {
        let progress = steps.iter().map(|progress| Step {
            title: "Your team".into(),
            caption: String::new(),
            progress: *progress,
            about: String::new(),
            parts: Vec::new(),
        });
        Setup {
            founding: 1,
            seen,
            progress: progress.collect(),
            waiting,
        }
    }

    fn asking(title: &str, kind: InputKind) -> Waiting {
        Waiting::Input(Input {
            title: title.into(),
            caption: String::new(),
            kind,
        })
    }

    fn offering(ids: &[&str], chosen: Option<&str>, many: bool) -> Waiting {
        let choices = ids.iter().map(|id| Choice {
            id: (*id).into(),
            title: (*id).into(),
            caption: String::new(),
            chosen: chosen == Some(*id),
        });
        let kind = InputKind::Choose {
            choices: choices.collect(),
            many,
        };
        asking("Sign in to a model", kind)
    }

    const PRODUCTS: [&str; 3] = [LATER, "claude", "gemini"];
    const WAYS: [&str; 3] = ["claude/plan", "claude/key", LATER];

    fn opened(attached: &Attached) -> Vec<Option<&str>> {
        attached.choosing.iter().map(Choosing::opened).collect()
    }

    fn press(attached: &mut Attached, id: &str) {
        let held = attached.choosing.iter_mut().rev();
        let level = held.into_iter().find(|held| held.offers(id)).unwrap();
        level.sent = Some(id.into());
    }

    #[test]
    fn a_remote_stop_offers_a_retry_and_the_desk_but_never_uninstall() {
        let stage = Stage::Attached(Attached {
            endpoint: "https://other".into(),
            network: Some("pond".into()),
            heard: Some(heard(
                3,
                &[],
                Waiting::Stopped {
                    why: "limit".into(),
                    node: vec![3; 32],
                },
            )),
            ..Attached::default()
        });
        use Course::*;
        assert_eq!(
            stage.courses(false, false),
            [RetryStep, OpenDesk, Leave, Forget]
        );
        assert_eq!(stage.courses(true, true), [TryAgain, Leave, Remove]);
    }

    #[test]
    fn words_an_account_refused_never_hold_the_founder_at_the_door() {
        let opening = |words_refused| {
            Stage::Opening(Founded {
                network: "pond".into(),
                endpoint: "http://10.0.0.7:8545".into(),
                steps: Vec::new(),
                stopped: None,
                missing: false,
                words_refused,
            })
        };
        use Course::*;
        assert_eq!(
            opening(true).courses(false, true),
            [TryAgain, WithoutWords, Leave, Forget]
        );
        assert_eq!(
            opening(false).courses(false, true),
            [TryAgain, Leave, Forget]
        );
        assert_eq!(opening(false).courses(false, false), [Leave, Forget]);
    }

    #[test]
    fn a_question_one_choice_led_to_stands_under_it_until_the_founding_goes_on() {
        use Progress::{Done, Running};
        let mut attached = Attached::default();
        attached.accept(heard(1, &[Running], offering(&PRODUCTS, None, false)));
        assert_eq!(opened(&attached), [None]);
        press(&mut attached, "claude");
        attached.accept(heard(2, &[Running], Waiting::Working));
        assert_eq!(opened(&attached), [Some("claude")]);
        attached.accept(heard(3, &[Running], offering(&WAYS, None, false)));
        assert_eq!(opened(&attached), [Some("claude"), None]);
        assert_eq!(attached.choosing[0].seen, 1, "the products stand as asked");
        press(&mut attached, "claude/key");
        attached.accept(heard(4, &[Running], asking("Key", InputKind::Secret)));
        assert_eq!(opened(&attached), [Some("claude"), Some("claude/key")]);
        attached.accept(heard(5, &[Running], Waiting::Working));
        assert_eq!(attached.choosing.len(), 2, "the key is being checked");
        press(&mut attached, "gemini");
        assert_eq!(attached.sent_at(), Some(0));
        attached.accept(heard(6, &[Running], asking("Key", InputKind::Secret)));
        assert_eq!(opened(&attached), [Some("gemini")], "one way asks at once");
        press(&mut attached, "claude");
        attached.accept(heard(7, &[Running], offering(&WAYS, None, false)));
        assert_eq!(opened(&attached), [Some("claude"), None]);
        press(&mut attached, "claude/plan");
        attached.accept(heard(8, &[Running], offering(&WAYS, None, false)));
        assert_eq!(
            opened(&attached),
            [Some("claude"), None],
            "the same ways asked again take their own place"
        );
        attached.accept(heard(9, &[Running], offering(&PRODUCTS, None, false)));
        assert_eq!(opened(&attached), [None], "and so do the products");
        press(&mut attached, "claude");
        attached.accept(heard(10, &[Done, Running], Waiting::Working));
        assert!(attached.choosing.is_empty(), "the account answered");
    }

    #[test]
    fn a_question_this_device_led_nobody_to_stands_alone() {
        use Progress::Running;
        let mut taken_up = Attached::default();
        taken_up.accept(heard(3, &[Running], asking("Claude", InputKind::Secret)));
        assert!(taken_up.choosing.is_empty());
        let mut elsewhere = Attached::default();
        elsewhere.accept(heard(1, &[Running], offering(&PRODUCTS, None, false)));
        elsewhere.accept(heard(2, &[Running], offering(&WAYS, None, false)));
        assert_eq!(
            opened(&elsewhere),
            [None],
            "another device answered the first"
        );
        assert!(elsewhere.choosing[0].offers("claude/key"));
        let mut marked = Attached::default();
        marked.accept(heard(1, &[Running], offering(&PRODUCTS, None, false)));
        press(&mut marked, "claude");
        marked.accept(heard(
            2,
            &[Running],
            offering(&WAYS, Some("claude/key"), false),
        ));
        assert_eq!(
            marked.choosing.len(),
            1,
            "one with a choice made asks on its own"
        );
    }

    #[test]
    fn going_on_without_one_is_offered_wherever_a_press_answers() {
        let mut attached = Attached::default();
        let mut offered = |seen: u64, ids: &[&str], chosen: Option<&str>| {
            attached.accept(heard(seen, &[], offering(ids, chosen, false)));
            let listed = attached.choosing[0].listed().len();
            (attached.later().map(|later| later.id.clone()), listed)
        };
        let apart = Some(LATER.to_owned());
        assert_eq!(offered(1, &PRODUCTS, None), (apart, 2));
        assert_eq!(offered(2, &["a", "b"], None), (None, 2));
        assert_eq!(offered(3, &PRODUCTS, Some("claude")), (None, 3), "a row");
    }

    #[test]
    fn only_one_choice_with_nothing_chosen_for_the_person_answers_at_once() {
        let mut attached = Attached::default();
        let mut asked = |seen: u64, chosen: Option<&str>, many: bool| {
            attached.accept(heard(seen, &[], offering(&PRODUCTS, chosen, many)));
            let choosing = attached.choosing.last().unwrap();
            (choosing.at_once(), choosing.chosen.len())
        };
        assert_eq!(asked(1, None, false), (true, 0));
        assert_eq!(asked(2, Some("claude"), false), (false, 1));
        assert_eq!(asked(3, None, true), (false, 0));
        assert_eq!(asked(4, Some("claude"), true), (false, 1));
    }
}
