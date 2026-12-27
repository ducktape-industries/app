//! What a terminal is told as a founding's steps move on: each step's line whenever it changes, and
//! what comes of the step once, as it has begun.

use noded_client::wire::setup::{Progress, Step};

/// The steps as they were told last.
#[derive(Default)]
pub struct Told(Vec<Step>);

impl Told {
    pub fn lines(&mut self, steps: &[Step]) -> Vec<String> {
        let mut lines = Vec::new();
        for (nth, step) in steps.iter().enumerate() {
            let before = self.0.get(nth);
            if before.is_some_and(|before| line(before) == line(step)) {
                continue;
            }
            let Some(line) = line(step) else {
                continue;
            };
            lines.push(line);
            let has_begun = before.is_none_or(|before| before.progress == Progress::Waiting);
            if has_begun && !step.about.is_empty() {
                lines.push(format!("{:>6}  {}", "", step.about));
            }
        }
        self.0 = steps.to_vec();
        lines
    }
}

fn line(step: &Step) -> Option<String> {
    let mark = match step.progress {
        Progress::Waiting => return None,
        Progress::Running => "...",
        Progress::Done => "done",
        Progress::Failed => "failed",
    };
    Some(format!("{mark:>6}  {}  {}", step.title, step.caption))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(caption: &str, progress: Progress) -> Step {
        Step {
            title: "Making your network".into(),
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
            ["   ...  Making your network  Reading the programs", about]
        );
        assert!(told.lines(&begun).is_empty());
        assert_eq!(
            told.lines(&[step("", Progress::Done)]),
            ["  done  Making your network  "]
        );
        assert_eq!(
            Told::default().lines(&[step("", Progress::Done)]),
            ["  done  Making your network  ", about],
            "a run that finds the step done tells it too"
        );
    }
}
