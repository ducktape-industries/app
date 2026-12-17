//! What the founding screens say and mark, every word drawn from the one list of steps the
//! founding's stage holds: the path's tag, its rail, and the headline while the node works.

use ducktape_host::session::{FoundingState, Part, Progress, Stage, Step, Waiting};

pub(super) const PHASES: [&str; 5] = ["Where", "Details", "Node", "Building", "Opening"];

pub(super) struct Walk<'a> {
    pub(super) at: usize,
    pub(super) steps: &'a [Step],
    pub(super) network: Option<&'a str>,
}

pub(super) fn asks_details(state: &FoundingState) -> bool {
    let Stage::Attached(attached) = &state.stage else {
        return false;
    };
    let asked = matches!(state.stage.waiting(), Some(Waiting::Details { .. }));
    let available = attached.stopped.is_none() && attached.refused.is_none();
    let choosing = !state.busy || state.adding.is_some();
    asked && available && choosing
}

pub(super) fn shown(state: &FoundingState) -> Option<Walk<'_>> {
    if asks_details(state) {
        return Some(Walk {
            at: 1,
            steps: &[],
            network: None,
        });
    }
    let mut current = walk(&state.stage)?;
    let named = current.at >= 2 && !state.network.is_empty();
    if named {
        current.network = Some(&state.network);
    }
    Some(current)
}

fn walk(stage: &Stage) -> Option<Walk<'_>> {
    let (at, steps, network): (usize, &[Step], Option<&str>) = match stage {
        Stage::Closed => return None,
        Stage::Where | Stage::Address => (0, &[], None),
        Stage::Details => (1, &[], None),
        Stage::Installing(steps) => (2, steps, None),
        Stage::Attached(attached) => {
            let steps = attached
                .heard
                .as_ref()
                .map_or(&[][..], |heard| &heard.progress);
            let at = match stage.waiting() {
                None | Some(Waiting::Details { .. }) => 2,
                _ => 3,
            };
            (at, steps, attached.network.as_deref())
        }
        Stage::Opening(opening) => (4, &[], Some(opening.network.as_str())),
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
        (Some(step), _) => (step.title.clone(), Some(said(step))),
        (None, Waiting::Done) => (
            "The founding is done".to_owned(),
            Some("Opening it with your account".to_owned()),
        ),
        (None, _) => ("Your node is working".to_owned(), None),
    }
}

fn said(step: &Step) -> String {
    match step.about.is_empty() {
        true => step.caption.clone(),
        false => step.about.clone(),
    }
}

pub(super) fn parts(steps: &[Step]) -> &[Part] {
    let running = steps.iter().find(|step| step.progress == Progress::Running);
    running.map_or(&[][..], |step| step.parts.as_slice())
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
    use ducktape_host::session::{Attached, Founded, Heard, Part, Progress, Stage, Step, Waiting};

    fn steps(marks: &[Progress]) -> Vec<Step> {
        let marked = marks.iter().enumerate().map(|(nth, progress)| Step {
            title: format!("Step {nth}"),
            caption: format!("What step {nth} does"),
            progress: *progress,
            about: String::new(),
            parts: Vec::new(),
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
                progress: steps(marks),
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
            Stage::Details,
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
                missing: false,
            }),
        ]
    }

    fn headline(stage: &Stage) -> Option<String> {
        match stage {
            Stage::Installing(steps) => Some(installing(steps).to_owned()),
            Stage::Attached(attached) => {
                let heard = attached.heard.as_ref()?;
                Some(working(&heard.progress, &heard.waiting).0)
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
    fn a_resumed_question_is_details_until_the_answers_are_sent() {
        let waiting = Waiting::Details {
            level: abi::founding::LEVEL,
            node: vec![3; 32],
        };
        let mut state = super::FoundingState {
            stage: attached(&[], waiting),
            ..Default::default()
        };
        assert_eq!(super::shown(&state).unwrap().tag(), "Details");
        state.busy = true;
        assert_eq!(super::shown(&state).unwrap().tag(), "Node");
    }

    #[test]
    fn the_tag_and_the_rail_read_the_steps_the_stage_holds() {
        assert!(walk(&Stage::Closed).is_none());
        for stage in states() {
            let walked = walk(&stage).unwrap();
            let held: &[Step] = match &stage {
                Stage::Installing(steps) => steps,
                Stage::Attached(attached) => &attached.heard.as_ref().unwrap().progress,
                _ => &[],
            };
            assert_eq!(walked.steps, held);
            let phase = match &stage {
                Stage::Attached(_) => "Building",
                Stage::Opening(_) => "Opening",
                Stage::Where | Stage::Address => "Where",
                Stage::Details => "Details",
                _ => "Node",
            };
            assert_eq!(PHASES[walked.at], phase);
            assert!(walked.tag().starts_with(phase));
        }
        let moving = attached(&[Progress::Done, Progress::Running], Waiting::Working);
        assert_eq!(walk(&moving).unwrap().tag(), "Building · 1 of 2 done");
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
        let lead = working(&heard.progress, &heard.waiting).1;
        assert_eq!(lead.as_deref(), Some("What step 1 does"));
    }

    #[test]
    fn a_stage_that_says_what_it_makes_leads_with_it_and_lists_its_parts() {
        let mut progress = steps(&[Progress::Done, Progress::Running]);
        progress[1].about = "Your agents get their accounts".into();
        progress[1].parts = vec![
            Part {
                title: "Accounts".into(),
                progress: Progress::Done,
            },
            Part {
                title: "Prompts".into(),
                progress: Progress::Running,
            },
        ];
        let (headline, lead) = working(&progress, &Waiting::Working);
        assert_eq!(headline, "Step 1");
        assert_eq!(lead.as_deref(), Some("Your agents get their accounts"));
        assert_eq!(super::parts(&progress), &progress[1].parts[..]);
        assert!(super::parts(&steps(&[Progress::Done])).is_empty());
    }
}
