//! Founding navigation. A setup answer is the node's state, not an app-side copy of its progress.

use ducktape_locale::{Both, Phrase, Tongue};
use noded_client::wire::setup::{InputKind, Progress, Step};
use noded_client::wire::{Setup, Waiting, Watching};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Course {
    Back,
    TryAgain,
    RetryStep,
    StartOver,
    OpenDesk,
    Forget,
    Remove,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Stage {
    #[default]
    Closed,
    Where,
    Address,
    Details,
    Installing(Both<Vec<Step>>),
    Attached(Attached),
    Opening(Founded),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Attached {
    pub endpoint: String,
    pub network: Option<String>,
    pub heard: Option<Setup>,
    pub chosen: Vec<String>,
    pub stopped: Option<Phrase>,
    pub refused: Option<Phrase>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Founded {
    pub network: String,
    pub endpoint: String,
    pub steps: Vec<Step>,
    pub stopped: Option<Phrase>,
    pub missing: bool,
}

impl Attached {
    pub fn watching(&self) -> Option<Watching> {
        self.heard.as_ref().map(|setup| Watching {
            founding: setup.founding,
            seen: setup.seen,
        })
    }

    pub fn accept(&mut self, setup: Setup) -> bool {
        if !crate::moved(self.watching(), &setup) {
            return false;
        }
        self.chosen = match &setup.waiting {
            Waiting::Input(input) => match &input.kind {
                InputKind::Choose { choices, .. } => choices
                    .iter()
                    .filter(|choice| choice.chosen)
                    .map(|choice| choice.id.clone())
                    .collect(),
                _ => Vec::new(),
            },
            _ => Vec::new(),
        };
        self.heard = Some(setup);
        self.stopped = None;
        self.refused = None;
        true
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
            Self::Where | Self::Address | Self::Details => {}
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
                actions.push(TryAgain);
                if opening.missing && local {
                    actions.push(Forget);
                }
            }
        }
        actions.push(Back);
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

    #[test]
    fn a_remote_stop_offers_a_retry_and_the_desk_but_never_uninstall() {
        let stage = Stage::Attached(Attached {
            endpoint: "https://other".into(),
            network: Some("pond".into()),
            heard: Some(Setup {
                founding: 1,
                seen: 3,
                progress: vec![],
                waiting: Waiting::Stopped {
                    why: "limit".into(),
                    node: vec![3; 32],
                },
            }),
            chosen: vec![],
            stopped: None,
            refused: None,
        });
        use Course::*;
        assert_eq!(
            stage.courses(false, false),
            [RetryStep, OpenDesk, Back, Forget]
        );
        assert_eq!(stage.courses(true, true), [TryAgain, Back, Remove]);
    }
}
