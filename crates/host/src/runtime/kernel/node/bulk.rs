//! `op.bulk`: one act's ops signed as one `$bulk` frame that lands whole or not at all. Each step
//! is asked as `op.submit` asks it (`consent`); when any asks, one card shows every step.
use super::super::super::consent;
use super::asking::description;
use super::*;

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
    if let Err(why) = well_formed(&steps) {
        return view.refuse(id, refusal::MALFORMED_REQUEST, why);
    }
    let roster = view.connection.on.roster();
    let (names, offices) = (roster.names(), roster.offices());
    let formerly = roster.renamed_from(view.program);
    let steps: Vec<Step> = steps
        .into_iter()
        .map(|mut step| {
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
            Step {
                step,
                signing,
                role,
            }
        })
        .collect();
    let role_asks = steps.iter().any(|step| step.role.is_some());
    let Some(admitted) = Admitted::of(view, id, role_asks) else {
        return;
    };
    let asked = Asked {
        asker: Asker::of(view),
        admitted,
    };
    let program = view.program;
    let (out, told) = tokio::sync::watch::channel(false);
    let send = move |node: Node, _: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            asked.yes(&node, &steps).await?;
            out.send_replace(true);
            let bulk = abi::bulk::Bulk {
                steps: steps.into_iter().map(|it| step_of(it.step)).collect(),
            };
            let call = methods::Call {
                target: abi::bulk::PROGRAM.to_owned(),
                body: abi::encode(&bulk),
            };
            outbox::hold_bulk(node, program, call).await
        })
    };
    let stage = "host_call.op.bulk";
    let follows = Some(Follow::Write(told));
    spawn_method(view, id, payload, send, stage, None, follows);
}

fn well_formed(steps: &[methods::BulkStep]) -> Result<(), String> {
    if steps.is_empty() {
        return Err("`op.bulk` names no step".into());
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
    step: methods::BulkStep,
    signing: consent::Signing,
    role: Option<consent::RoleAsk>,
}

/// A bulk's ask: the card goes up only once every step's row is whole.
struct Asked {
    asker: Asker,
    admitted: Admitted,
}

impl Asked {
    async fn yes(self, node: &Node, steps: &[Step]) -> Result<(), wire::Error> {
        let mut taking = Vec::with_capacity(steps.len());
        for (index, step) in steps.iter().enumerate() {
            taking.push(step.takes(node, index).await?);
        }
        let takes_nothing = taking.iter().all(|takes| *takes == consent::Takes::Nothing);
        let role_asks = steps.iter().any(|step| step.role.is_some());
        if takes_nothing && !role_asks {
            return Ok(());
        }
        self.admitted.admit(node)?;
        let mut reads = Vec::with_capacity(steps.len());
        for ((index, step), takes) in steps.iter().enumerate().zip(taking) {
            reads.push(step.read(node, index, takes).await.map_err(malformed)?);
        }
        let Some(first) = steps.first().map(|step| &step.signing) else {
            return Ok(());
        };
        let names = asking::names(node, first.identity(), first.own, &reads).await;
        let shown: Vec<consent::Step> = (steps.iter().zip(&reads))
            .map(|(step, read)| consent::Step {
                signing: &step.signing,
                role: step.role,
                read,
            })
            .collect();
        self.asker.show(consent::bulk(first, &shown, &names)).await
    }
}

impl Step {
    /// What the step takes away. One that takes something away as it stands, or would with what an
    /// earlier step fills in, is refused with a fill: no card could show what it takes.
    async fn takes(&self, node: &Node, index: usize) -> Result<consent::Takes, wire::Error> {
        let mut takes = super::super::describe::takes(node, &self.signing).await?;
        if self.step.fills.is_empty() {
            return Ok(takes);
        }
        for byte in [0x00, 0xFF] {
            let mut filled = self.signing.clone();
            for fill in &self.step.fills {
                filled.body = written(&filled.body, fill, byte);
            }
            let filled = super::super::describe::takes(node, &filled).await?;
            if [&takes, &filled]
                .iter()
                .any(|it| matches!(it, consent::Takes::Away(_)))
            {
                return Err(malformed(format!(
                    "step {} takes something away, and its card cannot show what an earlier step fills into it",
                    index + 1
                )));
            }
            if filled == consent::Takes::Unread {
                takes = filled;
            }
        }
        Ok(takes)
    }

    async fn read(
        &self,
        node: &Node,
        index: usize,
        takes: consent::Takes,
    ) -> Result<consent::Read, String> {
        let (description, filled) = described(node, index, &self.step).await?;
        if self.step.fills.is_empty() {
            return Ok(asking::read(node, &self.signing, takes, description).await);
        }
        Ok(consent::Read {
            description,
            filled,
            takes,
            keys: Vec::new(),
            agreements: Vec::new(),
            signer: Vec::new(),
        })
    }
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
