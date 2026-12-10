//! What the founding screens say and mark, every word drawn from the one list of steps the
//! founding's stage holds: the path's tag, its rail, and the headline while the node works.

use ducktape_host::session::{Progress, Stage, Step, Waiting};

pub(super) const PHASES: [&str; 2] = ["Node", "Network"];

pub(super) struct Walk<'a> {
    pub(super) at: usize,
    pub(super) steps: &'a [Step],
    pub(super) network: Option<&'a str>,
}

pub(super) fn walk(stage: &Stage) -> Option<Walk<'_>> {
    let (at, steps, network): (usize, &[Step], Option<&str>) = match stage {
        Stage::Closed => return None,
        Stage::Where | Stage::Address => (0, &[], None),
        Stage::Installing(steps) => (0, steps, None),
        Stage::Attached(attached) => {
            let steps = attached
                .heard
                .as_ref()
                .map_or(&[][..], |heard| &heard.steps);
            (1, steps, attached.network.as_deref())
        }
        Stage::Opening(opening) => (1, &opening.steps, Some(opening.network.as_str())),
    };
    Some(Walk { at, steps, network })
}

impl Walk<'_> {
    pub(super) fn tag(&self) -> String {
        let phase = PHASES[self.at];
        match self.steps.len() {
            0 => phase.to_owned(),
            all => format!("{phase} · {} of {all} done", done(self.steps)),
        }
    }
}

pub(super) fn done(steps: &[Step]) -> usize {
    let done = steps.iter().filter(|step| step.progress == Progress::Done);
    done.count()
}

pub(super) fn mark(progress: Progress) -> &'static str {
    match progress {
        Progress::Done => "✓",
        Progress::Running => "…",
        Progress::Waiting => "○",
        Progress::Failed => "×",
    }
}

pub(super) fn working(steps: &[Step], waiting: &Waiting) -> (String, Option<String>) {
    let running = steps.iter().find(|step| step.progress == Progress::Running);
    match (running, waiting) {
        (Some(step), _) => (step.title.clone(), Some(step.caption.clone())),
        (None, Waiting::Done) => (
            "The founding is done".to_owned(),
            Some("Opening it with your account".to_owned()),
        ),
        (None, _) => ("Your node is working".to_owned(), None),
    }
}

pub(super) fn installing(steps: &[Step]) -> &'static str {
    let failed = steps.iter().any(|step| step.progress == Progress::Failed);
    let started = !steps.is_empty() && done(steps) == steps.len();
    match (failed, started) {
        (true, _) => "Your node did not start",
        (false, true) => "Your node is running",
        (false, false) => "Starting your node",
    }
}

#[cfg(test)]
mod tests {
    use super::{PHASES, installing, walk, working};
    use ducktape_host::session::{Attached, Founded, Heard, Progress, Stage, Step, Waiting};

    fn steps(marks: &[Progress]) -> Vec<Step> {
        let marked = marks.iter().enumerate().map(|(nth, progress)| Step {
            title: format!("Step {nth}"),
            caption: format!("What step {nth} does"),
            progress: *progress,
        });
        marked.collect()
    }

    fn attached(marks: &[Progress], waiting: Waiting) -> Stage {
        Stage::Attached(Attached {
            endpoint: "http://127.0.0.1:8844".into(),
            network: Some("pond".into()),
            heard: Some(Heard {
                founding: 1,
                seen: 1,
                steps: steps(marks),
                waiting,
            }),
            chosen: Vec::new(),
            stopped: None,
            refused: None,
        })
    }

    fn states() -> Vec<Stage> {
        use Progress::{Done, Failed, Running, Waiting as Not};
        let stopped = || Waiting::Failed("the node stopped".into());
        vec![
            Stage::Where,
            Stage::Address,
            Stage::Installing(steps(&[Not, Not, Not])),
            Stage::Installing(steps(&[Done, Running, Not])),
            Stage::Installing(steps(&[Done, Failed, Not])),
            Stage::Installing(steps(&[Done, Done, Done])),
            attached(&[Running], Waiting::Working),
            attached(&[Done, Done, Running, Not, Not, Not, Not], Waiting::Working),
            attached(
                &[Done, Done, Done, Done, Done, Done, Running],
                Waiting::Working,
            ),
            attached(&[Done, Done, Failed, Not], stopped()),
            attached(&[Done, Done, Done], Waiting::Done),
            Stage::Opening(Founded {
                network: "pond".into(),
                endpoint: "http://127.0.0.1:8844".into(),
                steps: steps(&[Done, Done, Done]),
                stopped: None,
            }),
        ]
    }

    fn headline(stage: &Stage) -> Option<String> {
        match stage {
            Stage::Installing(steps) => Some(installing(steps).to_owned()),
            Stage::Attached(attached) => {
                let heard = attached.heard.as_ref()?;
                Some(working(&heard.steps, &heard.waiting).0)
            }
            _ => None,
        }
    }

    #[test]
    fn while_a_step_runs_waits_or_failed_nothing_on_the_founding_screens_says_done() {
        for stage in states() {
            let walked = walk(&stage).unwrap();
            let all = walked.steps.len();
            let finished = all > 0 && super::done(walked.steps) == all;
            let says_all_done = walked.tag().ends_with(&format!("{all} of {all} done"));
            assert_eq!(says_all_done, finished, "{} while {stage:?}", walked.tag());
            let Some(headline) = headline(&stage) else {
                continue;
            };
            let claims = ["done", "running", "founded"];
            let claimed = claims
                .iter()
                .any(|word| headline.to_lowercase().contains(word));
            assert!(!claimed || finished, "{headline} while {stage:?}");
        }
    }

    #[test]
    fn the_tag_and_the_rail_read_the_steps_the_stage_holds() {
        assert!(walk(&Stage::Closed).is_none());
        for stage in states() {
            let walked = walk(&stage).unwrap();
            let held: &[Step] = match &stage {
                Stage::Installing(steps) => steps,
                Stage::Attached(attached) => &attached.heard.as_ref().unwrap().steps,
                Stage::Opening(opening) => &opening.steps,
                _ => &[],
            };
            assert_eq!(walked.steps, held);
            let phase = match &stage {
                Stage::Attached(_) | Stage::Opening(_) => "Network",
                _ => "Node",
            };
            assert_eq!(PHASES[walked.at], phase);
            assert!(walked.tag().starts_with(phase));
        }
        let moving = attached(&[Progress::Done, Progress::Running], Waiting::Working);
        assert_eq!(walk(&moving).unwrap().tag(), "Network · 1 of 2 done");
    }

    #[test]
    fn while_the_node_works_the_headline_is_the_running_step() {
        let stage = attached(&[Progress::Done, Progress::Running], Waiting::Working);
        assert_eq!(
            headline(&stage),
            Some("Step 1".to_owned()),
            "the running step titles the screen"
        );
        let Stage::Attached(attached) = &stage else {
            unreachable!()
        };
        let heard = attached.heard.as_ref().unwrap();
        let lead = working(&heard.steps, &heard.waiting).1;
        assert_eq!(lead.as_deref(), Some("What step 1 does"));
    }
}
