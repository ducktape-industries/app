//! `op.bulk`: one act's ops signed as one `$bulk` frame that lands whole or not at all; and `op.submit_each`: several
//! acts, each in a frame of its own. Each step is asked as `op.submit` asks it (`consent`); when any asks, one card
//! shows every step.
use super::super::super::consent;
use super::super::confirming;
use super::super::describe::Weighed;
use super::asking::description;
use super::*;
use crate::backend::guard::By;

pub(in crate::runtime::kernel) fn spawn_bulk(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    let steps = match wire::decode_asked::<Vec<methods::BulkStep>>(payload) {
        Ok(steps) => steps,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(asked) = Asked::of(view, id, vec![steps], own) else {
        return;
    };
    let program = view.program;
    let (out, told) = tokio::sync::watch::channel(false);
    let send = move |node: Node, _: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            let (acts, signer) = asked.yes(&node).await?;
            out.send_replace(true);
            let steps = acts.into_iter().flatten().collect();
            outbox::hold_bulk(node, program, bulk_of(steps), signer).await
        })
    };
    let stage = "host_call.op.bulk";
    let follows = Some(Follow::Write(told));
    spawn_method(view, id, payload, send, stage, follows);
}

pub(in crate::runtime::kernel) fn spawn_each(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    let acts = match wire::decode_asked::<Vec<Vec<methods::BulkStep>>>(payload) {
        Ok(acts) => acts,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(asked) = Asked::of(view, id, acts, own) else {
        return;
    };
    let program = view.program;
    let (out, told) = tokio::sync::watch::channel(false);
    let send = move |node: Node, _: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            let (acts, signer) = asked.yes(&node).await?;
            out.send_replace(true);
            let sent =
                (acts.into_iter()).map(|steps| act(node.clone(), program, steps, signer.clone()));
            let ends = futures::future::join_all(sent).await.into_iter();
            let ends = ends.map(|answer| methods::EachEnd {
                answer: Some(answer),
            });
            Ok(wire::encode(&ends.collect::<Vec<_>>()))
        })
    };
    let stage = "host_call.op.submit_each";
    let follows = Some(Follow::Write(told));
    spawn_method(view, id, payload, send, stage, follows);
}

/// One act of an `op.submit_each`. One op alone goes as itself, for a network whose nodes run no `$bulk` yet.
async fn act(
    node: Node,
    program: &'static str,
    mut steps: Vec<methods::BulkStep>,
    signer: asking::Signer,
) -> Result<methods::Bulked, wire::Error> {
    let is_one_op = steps.len() == 1;
    let Some(only) = steps.pop_if(|_| is_one_op) else {
        let held = outbox::hold_bulk(node, program, bulk_of(steps), signer).await?;
        return wire::decode(&held).map_err(malformed);
    };
    let call = methods::Call {
        target: only.target,
        body: only.body,
    };
    let held = outbox::hold(node, program, call, signer).await?;
    Ok(match wire::decode(&held).map_err(malformed)? {
        methods::Submitted::Applied {
            frame,
            until,
            output,
        } => methods::Bulked::Applied {
            frame,
            until,
            outputs: vec![output],
        },
        methods::Submitted::Refused {
            frame,
            until,
            refusal,
        } => methods::Bulked::Refused {
            frame,
            until,
            step: 0,
            refusal,
        },
        methods::Submitted::InDoubt { frame, until } => methods::Bulked::InDoubt { frame, until },
    })
}

/// Whether each act answers a request, whatever else it sends with the answer: Approve sends the op that was asked for
/// and, behind it, that it ran. Those requests wait in Approvals on every device of the person's, so any of them goes on
/// there; what nobody asked for waits nowhere.
fn each_answers(steps: &[Step], approvals: &str) -> bool {
    let acts = steps.last().map_or(0, |step| step.act + 1);
    (0..acts).all(|act| {
        let mut own = steps.iter().filter(|step| step.act == act);
        own.any(|step| step.signing.target == approvals)
    })
}

fn bulk_of(steps: Vec<methods::BulkStep>) -> methods::Call {
    let bulk = abi::bulk::Bulk {
        steps: steps.into_iter().map(step_of).collect(),
    };
    methods::Call {
        target: abi::bulk::PROGRAM.to_owned(),
        body: abi::encode(&bulk),
    }
}

fn well_formed(steps: &[methods::BulkStep]) -> Result<(), String> {
    if steps.is_empty() {
        return Err("a bulk names no step".into());
    }
    for (index, step) in steps.iter().enumerate() {
        if !program::is_id(&step.target) {
            return Err(format!(
                "step {index} names {:?}, which is no program a bulk reaches",
                step.target
            ));
        }
        for fill in &step.fills {
            let runs_before = (fill.step as usize) < index;
            if !runs_before {
                return Err(format!(
                    "step {index} fills from step {}, which does not run before it",
                    fill.step
                ));
            }
            let end = u64::from(fill.at) + u64::from(fill.len);
            if end > step.body.len() as u64 {
                return Err(format!(
                    "step {index} fills {} bytes at {}, past its {}-byte body",
                    fill.len,
                    fill.at,
                    step.body.len()
                ));
            }
        }
    }
    Ok(())
}

fn step_of(step: methods::BulkStep) -> abi::bulk::Step {
    abi::bulk::Step {
        target: step.target,
        payload: step.body,
        fills: step
            .fills
            .into_iter()
            .map(|fill| abi::bulk::Fill {
                step: fill.step,
                len: fill.len,
                at: fill.at,
            })
            .collect(),
    }
}

struct Step {
    /// Its act and its place there.
    act: usize,
    index: usize,
    step: methods::BulkStep,
    signing: consent::Signing,
    role: Option<consent::RoleAsk>,
}

/// The one yes several acts wait for: the card goes up only once every step's row is whole.
struct Asked {
    asker: Asker,
    admitted: Admitted,
    own: Option<u64>,
    steps: Vec<Step>,
}

impl Asked {
    /// `None` when the request is refused at once.
    fn of(
        view: &mut View,
        id: u64,
        acts: Vec<Vec<methods::BulkStep>>,
        own: Option<u64>,
    ) -> Option<Self> {
        let formed = match acts.is_empty() {
            true => Err("`op.submit_each` names no act".to_owned()),
            false => acts.iter().try_for_each(|steps| well_formed(steps)),
        };
        if let Err(why) = formed {
            view.refuse(id, refusal::MALFORMED_REQUEST, why);
            return None;
        }
        let roster = view.connection.on.roster();
        let (names, offices) = (roster.names(), roster.offices());
        let formerly = roster.renamed_from(view.program);
        let mut steps = Vec::new();
        for (act, of_it) in acts.into_iter().enumerate() {
            for (index, mut step) in of_it.into_iter().enumerate() {
                step.target = names.asked_by(view.program, &step.target).to_owned();
                let signing = consent::Signing {
                    program: view.program.to_owned(),
                    formerly: formerly.clone(),
                    offices: offices.clone(),
                    target: step.target.clone(),
                    body: step.body.clone(),
                    own,
                };
                let role = signing.role().filter(|_| !view.allowed.holds(&step.target));
                steps.push(Step {
                    act,
                    index,
                    step,
                    signing,
                    role,
                });
            }
        }
        let role_asks = steps.iter().any(|step| step.role.is_some());
        let admitted = Admitted::of(view, id, role_asks)?;
        Some(Self {
            asker: Asker::of(view),
            admitted,
            own,
            steps,
        })
    }

    async fn yes(
        self,
        node: &Node,
    ) -> Result<(Vec<Vec<methods::BulkStep>>, asking::Signer), wire::Error> {
        let Self {
            asker,
            admitted,
            own,
            steps,
        } = self;
        let mut taking = Vec::with_capacity(steps.len());
        let mut counts = false;
        for step in &steps {
            let weighed = step.weighed(node).await?;
            counts |= weighed.counts;
            taking.push(weighed.takes);
        }
        let Some(first) = steps.first().map(|step| step.signing.clone()) else {
            return Ok((Vec::new(), None));
        };
        let by = asking::signs(node, &first, counts).await?;
        if let By::Elsewhere(keys) = &by {
            return Err(asking::signed_elsewhere(keys));
        }
        let takes_nothing = taking.iter().all(|takes| *takes == consent::Takes::Nothing);
        let role_asks = steps.iter().any(|step| step.role.is_some());
        let goes_unasked = takes_nothing && !role_asks && by == By::TheSeat;
        if goes_unasked {
            return Ok((acts_of(steps), None));
        }
        admitted.admit(node)?;
        let mut reads = Vec::with_capacity(steps.len());
        for (step, takes) in steps.iter().zip(taking) {
            let read = step.read(node, takes, by.clone()).await;
            reads.push(read.map_err(malformed)?);
        }
        let signing = steps.iter().map(|step| &step.signing);
        let names = asking::names(node, own, signing, &reads).await;
        let shown: Vec<consent::Step> = (steps.iter().zip(&reads))
            .map(|(step, read)| consent::Step {
                signing: &step.signing,
                role: step.role,
                read,
                act: step.act,
            })
            .collect();
        let card = consent::bulk(&first, &shown, &by, &names);
        asker.show(card).await?;
        let approvals = asking::approvals(node);
        let asks = asking::Counted {
            own,
            names: &names,
            changes_keys: (steps.iter()).any(|step| step.signing.changes_keys()),
            can_go_elsewhere: approvals.is_some_and(|approvals| each_answers(&steps, &approvals)),
        };
        let signer = asking::checked(&asker, &by, asks).await?;
        let signer = signer.ok_or_else(asking::goes_on_elsewhere)?;
        Ok((acts_of(steps), signer))
    }
}

fn acts_of(steps: Vec<Step>) -> Vec<Vec<methods::BulkStep>> {
    let mut acts: Vec<Vec<methods::BulkStep>> = Vec::new();
    for Step { act, step, .. } in steps {
        acts.resize_with(acts.len().max(act + 1), Vec::new);
        acts[act].push(step);
    }
    acts
}

impl Step {
    /// What the step takes away and whether it counts. One that takes something away as it stands, or would with what an
    /// earlier step fills in, is refused with a fill: no card could show what it takes.
    async fn weighed(&self, node: &Node) -> Result<Weighed, wire::Error> {
        let mut weighed = super::super::describe::weighed(node, &self.signing).await?;
        if self.step.fills.is_empty() {
            return Ok(weighed);
        }
        for byte in [0x00, 0xFF] {
            let mut filled = self.signing.clone();
            for fill in &self.step.fills {
                filled.body = written(&filled.body, fill, byte);
            }
            let filled = super::super::describe::weighed(node, &filled).await?;
            weighed.counts |= filled.counts;
            if [&weighed.takes, &filled.takes]
                .iter()
                .any(|it| matches!(it, consent::Takes::Away(_)))
            {
                return Err(malformed(format!(
                    "step {} takes something away, and its card cannot show what an earlier step fills into it",
                    self.index + 1
                )));
            }
            if filled.takes == consent::Takes::Unread {
                weighed.takes = filled.takes;
            }
        }
        Ok(weighed)
    }

    async fn read(
        &self,
        node: &Node,
        takes: consent::Takes,
        by: By,
    ) -> Result<consent::Read, String> {
        let (words, described) = futures::future::join(
            worded(node, &self.step, self.signing.own),
            described(node, self.index, &self.step),
        )
        .await;
        let (description, filled) = described?;
        let read = match self.step.fills.is_empty() {
            true => asking::read(node, &self.signing, takes, by).await,
            false => consent::Read {
                words: Vec::new(),
                description: None,
                filled: Vec::new(),
                takes,
                by,
                account: consent::Held::default(),
            },
        };
        Ok(consent::Read {
            words,
            description,
            filled,
            ..read
        })
    }
}

/// What the program a step goes to says of it, sent by `by`. Of one an earlier step fills in, what it says whatever that
/// step answers: a language whose words change with it is left out.
async fn worded(
    node: &Node,
    step: &methods::BulkStep,
    by: Option<u64>,
) -> Vec<confirming_trait::Said> {
    let words = |body| confirming::words(node, &step.target, body, by);
    if step.fills.is_empty() {
        return words(step.body.clone()).await;
    }
    let filled = |byte| {
        let each = step.fills.iter();
        each.fold(step.body.clone(), |body, fill| written(&body, fill, byte))
    };
    let (mut low, high) = futures::future::join(words(filled(0x00)), words(filled(0xFF))).await;
    low.retain(|said| high.contains(said));
    low
}

/// The step as sent, and where what earlier steps fill in goes among its fields.
async fn described(
    node: &Node,
    index: usize,
    step: &methods::BulkStep,
) -> Result<(Option<methods::Description>, Vec<(usize, u32)>), String> {
    let sent = description(node, &step.target, step.body.clone()).await;
    if step.fills.is_empty() {
        return Ok((sent, Vec::new()));
    }
    let Some(shown) = sent else {
        return Err(format!(
            "{} describes no op of step {}, so its card cannot show what an earlier step fills into it",
            step.target,
            index + 1
        ));
    };
    let mut filled = Vec::with_capacity(step.fills.len());
    for fill in &step.fills {
        let low = description(node, &step.target, written(&step.body, fill, 0x00)).await;
        let high = description(node, &step.target, written(&step.body, fill, 0xFF)).await;
        let field = consent::filled_field(&shown, low.as_ref(), high.as_ref(), fill.step)?;
        filled.push((field, fill.step));
    }
    Ok((Some(shown), filled))
}

fn written(body: &[u8], fill: &methods::BulkFill, byte: u8) -> Vec<u8> {
    let mut written = body.to_vec();
    let at = fill.at as usize;
    if let Some(slot) = written.get_mut(at..at + fill.len as usize) {
        slot.fill(byte);
    }
    written
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(target: &str, body: usize, fills: Vec<methods::BulkFill>) -> methods::BulkStep {
        methods::BulkStep {
            target: target.into(),
            body: vec![0; body],
            fills,
        }
    }

    fn fill(step: u32, len: u32, at: u32) -> methods::BulkFill {
        methods::BulkFill { step, len, at }
    }

    #[test]
    fn a_bulk_the_kernel_would_refuse_is_refused_before_anything_is_signed() {
        assert!(well_formed(&[]).is_err());
        assert!(well_formed(&[step("$bulk", 1, vec![])]).is_err());
        assert!(well_formed(&[step("$carrier", 1, vec![])]).is_err());
        assert!(well_formed(&[step("identity", 8, vec![fill(0, 8, 0)])]).is_err());
        let past_the_body = [
            step("identity", 8, vec![]),
            step("ownership", 9, vec![fill(0, 8, 2)]),
        ];
        assert!(well_formed(&past_the_body).is_err());
        let fits = [
            step("identity", 8, vec![]),
            step("ownership", 9, vec![fill(0, 8, 1)]),
        ];
        assert!(well_formed(&fits).is_ok());
    }

    #[test]
    fn a_fill_is_written_over_its_slot_alone() {
        assert_eq!(
            written(&[1, 2, 3, 4], &fill(0, 2, 1), 0xFF),
            vec![1, 0xFF, 0xFF, 4]
        );
    }

    #[test]
    fn a_step_reaches_the_kernel_byte_for_byte() {
        assert_eq!(
            step_of(step("ownership", 3, vec![fill(0, 2, 1)])),
            abi::bulk::Step {
                target: "ownership".into(),
                payload: vec![0; 3],
                fills: vec![abi::bulk::Fill {
                    step: 0,
                    len: 2,
                    at: 1
                }],
            }
        );
    }
}
