//! `op.bulk`: one act's ops signed as one `$bulk` frame that lands whole or not at all. Each step
//! is asked as `op.submit` asks it (`consent::needed`); when any asks, one card shows every step.
use super::*;

pub(in crate::runtime::kernel) fn spawn_bulk(
    view: &mut View,
    id: u64,
    payload: &[u8],
    own: Option<u64>,
) {
    let steps = match methods::decode::<Vec<methods::BulkStep>>(payload) {
        Ok(steps) => steps,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if let Err(why) = well_formed(&steps) {
        return view.refuse(id, refusal::MALFORMED_REQUEST, why);
    }
    let roles = view.connection.on.roster().roles();
    let asks: Vec<Option<consent::Words>> = steps
        .iter()
        .map(|step| {
            let needed =
                consent::needed(view.program, roles.as_ref(), &step.target, &step.body, own);
            match needed {
                Some(_) if view.allowed.holds(&step.target) => None,
                needed => needed,
            }
        })
        .collect();
    let asked = match asks.iter().any(Option::is_some) {
        true => {
            if !may_ask(view, id) {
                return;
            }
            Some(Asked {
                waiting: consent::waiting(),
                program: view.program,
                instance: view.instance,
                roles,
                own,
                asks,
            })
        }
        false => None,
    };
    let program = view.program;
    let send = move |node: Node, _: Vec<u8>, _: Claim| -> Answered {
        Box::pin(async move {
            if let Some(asked) = asked {
                asked.yes(&node, &steps).await?;
            }
            let bulk = abi::bulk::Bulk {
                steps: steps.into_iter().map(step_of).collect(),
            };
            let call = methods::Call {
                target: abi::bulk::PROGRAM.to_owned(),
                body: abi::encode(&bulk),
            };
            let guest = node.on.get().and_then(|network| network.guest());
            if let Some(guest) = guest {
                let (sent, ran) = guest_sent(&node.client, &guest, &call.target, call.body).await?;
                return Ok(methods::encode(&outbox::bulked(sent, ran)?));
            }
            let asks = node.on.get().map(|network| network.outbox.asks());
            match asks {
                Some(asks) => outbox::hold_bulk(asks, node, program, call).await,
                None => Err(outbox::unowned()),
            }
        })
    };
    let stage = "host_call.op.bulk";
    spawn_method(view, id, payload, send, stage, None, Some(Follow::Write));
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

/// A bulk's ask: the card goes up only once every step's row is whole.
struct Asked {
    waiting: &'static consent::Queue,
    program: &'static str,
    instance: u64,
    roles: Option<abi::Roles>,
    own: Option<u64>,
    asks: Vec<Option<consent::Words>>,
}

impl Asked {
    async fn yes(self, node: &Node, steps: &[methods::BulkStep]) -> Result<(), wire::Error> {
        let mut rows = Vec::with_capacity(steps.len());
        for ((index, step), words) in steps.iter().enumerate().zip(self.asks) {
            rows.push(row(node, index, step, words).await.map_err(malformed)?);
        }
        let words = consent::bulk(self.program, self.roles.as_ref(), self.own, rows);
        let refused = |message: &str| wire::Error::new(refusal::CONSENT_REFUSED, message);
        let Some(mut told) = consent::queue_in(self.waiting, self.program, self.instance, words)
        else {
            return Err(refused(
                "another confirmation for this view is still waiting",
            ));
        };
        consent::moved();
        match told.answer().await {
            Some(true) => Ok(()),
            _ => Err(refused("the person did not confirm")),
        }
    }
}

async fn row(
    node: &Node,
    index: usize,
    step: &methods::BulkStep,
    words: Option<consent::Words>,
) -> Result<consent::Row, String> {
    let target = step.target.clone();
    let (worded, warning) = match words {
        Some(words) if !words.described => (Some(words), String::new()),
        Some(words) => (None, words.card.warning),
        None => (None, String::new()),
    };
    if let Some(mut words) = worded {
        if !step.fills.is_empty() {
            return Err(format!(
                "this app words step {} itself, so its card cannot show what an earlier step fills into it",
                index + 1
            ));
        }
        if let Some(removal) = words.removal.clone() {
            let keys = held_keys(node, &step.target, removal.account).await;
            words.removing(&keys, &node.signer().public_key());
        }
        return Ok(consent::Row::Worded { target, words });
    }
    let description = described(node, index, step).await?;
    Ok(consent::Row::Described {
        target,
        description,
        len: step.body.len(),
        warning,
    })
}

async fn described(
    node: &Node,
    index: usize,
    step: &methods::BulkStep,
) -> Result<Option<methods::Description>, String> {
    let sent = description(node, &step.target, step.body.clone()).await;
    if step.fills.is_empty() {
        return Ok(sent);
    }
    let Some(mut shown) = sent else {
        return Err(format!(
            "{} describes no op of step {}, so its card cannot show what an earlier step fills into it",
            step.target,
            index + 1
        ));
    };
    for fill in &step.fills {
        let low = description(node, &step.target, written(&step.body, fill, 0x00)).await;
        let high = description(node, &step.target, written(&step.body, fill, 0xFF)).await;
        consent::fill_shown(&mut shown, low.as_ref(), high.as_ref(), fill.step)?;
    }
    Ok(Some(shown))
}

async fn description(node: &Node, target: &str, op: Vec<u8>) -> Option<methods::Description> {
    super::super::describe::described(node, target, op)
        .await
        .ok()
        .flatten()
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
