//! What a terminal is told as a founding's steps move on: each step's line whenever it changes, and
//! what comes of the step as soon as the founding says it, again only where it says otherwise.

use ducktape_locale::{Tongue, say};
use noded_client::wire::setup::{Progress, Step};

/// The steps as they were told last.
#[derive(Default)]
pub struct Told {
    before: Vec<Step>,
    tongue: Tongue,
}

impl Told {
    pub fn new(tongue: Tongue) -> Self {
        Self {
            tongue,
            ..Self::default()
        }
    }

    pub fn lines(&mut self, steps: &[Step]) -> Vec<String> {
        let mut lines = Vec::new();
        let line = |step: &Step| line(step, self.tongue);
        for (nth, step) in steps.iter().enumerate() {
            let Some(now) = line(step) else {
                continue;
            };
            let before = self.before.get(nth);
            let begun = before.filter(|before| before.progress != Progress::Waiting);
            if begun.and_then(line).as_ref() != Some(&now) {
                lines.push(now);
            }
            let told = begun.map_or("", |before| before.about.as_str());
            if !step.about.is_empty() && step.about != told {
                lines.push(format!("{:>6}  {}", "", step.about));
            }
        }
        self.before = steps.to_vec();
        lines
    }
}

fn line(step: &Step, t: Tongue) -> Option<String> {
    let mark = match step.progress {
        Progress::Waiting => return None,
        Progress::Running => ducktape_locale::Words::as_is("..."),
        Progress::Done => say!(t, done),
        Progress::Failed => say!(t, failed),
    };
    let mark: &str = &mark;
    Some(format!("{mark:>6}  {}  {}", step.title, step.caption))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(caption: &str, progress: Progress) -> Step {
        Step {
            title: "Creating your workspace".into(),
            caption: caption.into(),
            progress,
            about: "Updates come from harbor.".into(),
            parts: Vec::new(),
        }
    }

    #[test]
    fn what_comes_of_a_step_is_told_once_as_it_has_begun() {
        let mut told = Told::default();
        assert!(told.lines(&[step("", Progress::Waiting)]).is_empty());
        let begun = [step("Reading the programs", Progress::Running)];
        let about = "        Updates come from harbor.";
        assert_eq!(
            told.lines(&begun),
            [
                "   ...  Creating your workspace  Reading the programs",
                about
            ]
        );
        assert!(told.lines(&begun).is_empty());
        assert_eq!(
            told.lines(&[step("", Progress::Done)]),
            ["  done  Creating your workspace  "]
        );
        assert_eq!(
            Told::default().lines(&[step("", Progress::Done)]),
            ["  done  Creating your workspace  ", about],
            "a run that finds the step done tells it too"
        );
    }

    #[test]
    fn what_comes_of_a_step_is_told_when_it_is_said_and_again_only_where_it_changed() {
        let mut told = Told::default();
        let says = |about: &str, caption: &str| Step {
            about: about.into(),
            ..step(caption, Progress::Running)
        };
        let asking = "   ...  Creating your workspace  Asking";
        let starting = "   ...  Creating your workspace  Starting";
        assert_eq!(told.lines(&[says("", "Asking")]), [asking]);
        let updates = "Updates come from harbor.";
        let about = "        Updates come from harbor.";
        assert_eq!(told.lines(&[says(updates, "Starting")]), [starting, about]);
        assert!(told.lines(&[says(updates, "Starting")]).is_empty());
        assert_eq!(told.lines(&[says(updates, "Asking")]), [asking]);
        let none = "Updates do not come yet.";
        assert_eq!(
            told.lines(&[says(none, "Asking")]),
            ["        Updates do not come yet."]
        );
    }
}
