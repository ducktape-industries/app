//! What a founder's node is given on its network: the validator vote it holds for the founder,
//! every halo code the network approves held on it, and the halo programs placed on it.

use halo_contract as halo;
use noded_client::Error;
use noded_client::wire::{CONSENT, ConsentAsk, Layer};
use serde_json::{Value, json};

use crate::setup::ANOTHER_VERSION;
use crate::team::agent;
use crate::{Node, ask, bound, framed, hex, sent, submit};

pub(crate) const MODEL: &str = "model";
const VOTER: &str = "validator";

pub async fn vote(node: &Node<'_>, founder: u64, key: &[u8]) -> Result<(), String> {
    let valset = bound(node, abi::role::VALIDATORS).await?;
    let identity = bound(node, abi::role::IDENTITY).await?;
    let voices = json!({"voices": {"key": hex(&node.signer.public_key())}});
    let voices = ask(node, &valset, voices).await?;
    if voiced(&voices) {
        return Ok(());
    }
    let account = agent(node, &identity, founder, VOTER).await?;
    join_key(node, &identity, account, key, "node").await
}

fn voiced(voices: &Value) -> bool {
    voices
        .pointer("/voices")
        .and_then(Value::as_array)
        .is_some_and(|voices| !voices.is_empty())
}

async fn join_key(
    node: &Node<'_>,
    identity: &str,
    account: u64,
    key: &[u8],
    label: &str,
) -> Result<(), String> {
    let joined = ask(node, identity, json!({"of_key": {"key": hex(key)}})).await?;
    if joined.pointer("/number").and_then(Value::as_u64).is_some() {
        return Ok(());
    }
    let generation = ask(node, identity, json!({"generation": {"key": hex(key)}}))
        .await?
        .pointer("/generation")
        .and_then(Value::as_u64)
        .ok_or("identity answered no generation for the key")?;
    let consenting = ConsentAsk {
        account,
        generation,
        expires_at: u64::MAX,
    };
    let frame = framed(node, CONSENT, abi::encode(&consenting)).await?;
    let consented = node
        .client
        .consent(frame.encode())
        .await
        .map_err(|error| error.to_string())?;
    let consent = json!({
        "account": account,
        "expires_at": u64::MAX,
        "key": hex(&consented.key),
        "proof": hex(&consented.proof),
    });
    let add = json!({"add_key": {"consent": consent, "label": label, "scheme": "ed25519"}});
    sent(node, identity, add).await
}

pub async fn place(
    node: &Node<'_>,
    key: &[u8],
    program: &str,
    folder: Option<String>,
) -> Result<(), String> {
    node.client.listed().await.map_err(unlisted)?;
    let asked = halo::Query::Node { key: key.to_vec() };
    let halo::Reply::Node(Some(listed)) = halo_asked(node, asked).await? else {
        return Err("This node is not listed on the network.".to_owned());
    };
    if listed.owner.is_none() {
        let target = bound(node, abi::role::HALO).await?;
        let claim = halo::Op::Claim { node: key.to_vec() };
        submit(node, &target, abi::encode(&claim))
            .await
            .map_err(|refusal| refusal.sentence)?;
    }
    let asked = halo::Query::Code {
        program: program.to_owned(),
    };
    let code = match halo_asked(node, asked).await? {
        halo::Reply::Code(Some(code)) => code,
        halo::Reply::Code(None) => {
            return Err(format!("This network keeps no halo code for {program}."));
        }
        other => return Err(format!("halo answered {other:?} for {program}'s code")),
    };
    if placed(node, key, program, &code).await? {
        return Ok(());
    }
    let target = bound(node, abi::role::HALO).await?;
    let valset = bound(node, abi::role::VALIDATORS).await?;
    let place = json!({"place_on": {
        "node": hex(key),
        "program": program,
        "folder": folder,
        "listen": [],
    }});
    let place = node.host.encode(&target, place).await.map_err(|refusal| {
        format!(
            "{target} takes no placement from the vote: {}",
            refusal.sentence
        )
    })?;
    let motion = json!({"vote": {"role": {"role": abi::role::HALO, "op": hex(&place)}}});
    let voted = node
        .host
        .send(&valset, motion)
        .await
        .map_err(|refusal| refusal.sentence)?;
    let voted =
        abi::decode::<valset_contract::Voted>(&voted).map_err(|refusal| refusal.sentence)?;
    match voted {
        valset_contract::Voted::Counted { votes, needed } => Err(format!(
            "Your vote to place {program} on this node is counted, {votes} of the {needed} it needs: it is placed once the other validators vote for it."
        )),
        valset_contract::Voted::Enacted => match placed(node, key, program, &code).await? {
            true => Ok(()),
            false => Err(format!(
                "The validators' vote passed, but halo refused to place {program} on this node."
            )),
        },
    }
}

pub async fn hold_codes(node: &Node<'_>) -> Result<(), String> {
    let mut held = Vec::new();
    let mut after = None;
    loop {
        let asked = halo::Query::Codes {
            after,
            limit: Some(halo::MAX_PAGE),
        };
        let (codes, next) = codes_of(halo_asked(node, asked).await?)?;
        held.extend(codes);
        match next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    if held.is_empty() {
        return Ok(());
    }
    node.host.hold(held).await
}

fn codes_of(reply: halo::Reply) -> Result<(Vec<blob::contract::Entry>, Option<String>), String> {
    match reply {
        halo::Reply::Codes { codes, next, .. } => {
            let held = codes.into_iter().map(|approved| blob::contract::Entry {
                id: approved.code.code,
                kind: ::programs::CODE_KIND.to_owned(),
                len: approved.code.len,
            });
            Ok((held.collect(), next))
        }
        other => Err(format!("halo answered {other:?} for the codes it approves")),
    }
}

fn unlisted(error: Error) -> String {
    match error {
        Error::Failed { status: 404, .. } => ANOTHER_VERSION.to_owned(),
        Error::Failed { sentence, .. } => format!("This node's halo is not running: {sentence}"),
        error => error.to_string(),
    }
}

async fn placed(
    node: &Node<'_>,
    key: &[u8],
    program: &str,
    code: &halo::Code,
) -> Result<bool, String> {
    let same =
        |placement: &halo::Placement| placement.program == program && placement.code == code.code;
    holds(node, key, same).await
}

pub(crate) async fn model_node(node: &Node<'_>, owner: u64) -> Result<Vec<u8>, String> {
    let mut running = Vec::new();
    let mut after = None;
    loop {
        let asked = halo::Query::NodesOf {
            owner,
            after,
            limit: None,
        };
        let (nodes, next) = match halo_asked(node, asked).await? {
            halo::Reply::Nodes { nodes, next, .. } => (nodes, next),
            other => return Err(format!("halo answered {other:?} for your nodes")),
        };
        for listed in nodes {
            let runs_model = |placement: &halo::Placement| placement.program == MODEL;
            if holds(node, &listed.key, runs_model).await? {
                running.push(listed.key);
            }
        }
        match next {
            Some(next) => after = Some(next),
            None => return holder_of(running),
        }
    }
}

fn holder_of(mut running: Vec<Vec<u8>>) -> Result<Vec<u8>, String> {
    match running.len() {
        1 => Ok(running.remove(0)),
        0 => Err(
            "None of your nodes runs model, so none can hold this account. Place model on this computer's node first."
                .to_owned(),
        ),
        _ => Err(
            "More than one of your nodes runs model, so the app can't tell which one holds this account."
                .to_owned(),
        ),
    }
}

async fn holds(
    node: &Node<'_>,
    key: &[u8],
    same: impl Fn(&halo::Placement) -> bool,
) -> Result<bool, String> {
    let mut after = None;
    loop {
        let asked = halo::Query::Placements {
            node: key.to_vec(),
            after,
            limit: Some(halo::MAX_PAGE),
        };
        let (placements, next) = match halo_asked(node, asked).await? {
            halo::Reply::Placements {
                placements, next, ..
            } => (placements, next),
            other => return Err(format!("halo answered {other:?} for the node's placements")),
        };
        if placements.iter().any(&same) {
            return Ok(true);
        }
        match next {
            Some(next) => after = Some(next),
            None => return Ok(false),
        }
    }
}

async fn halo_asked(node: &Node<'_>, asked: halo::Query) -> Result<halo::Reply, String> {
    let answer = node
        .client
        .role_query(
            Layer::Preconfirmed,
            node.signer,
            node.network.as_bytes(),
            abi::role::HALO,
            abi::encode(&asked),
        )
        .await
        .map_err(|asked| match asked {
            noded_client::Asked::Unsigned(refusal) => refusal.0,
            noded_client::Asked::Node(error) => error.to_string(),
        })?;
    abi::decode(&answer).map_err(|refusal| refusal.sentence)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_held_by_the_one_node_of_the_founders_that_runs_model() {
        assert_eq!(holder_of(vec![vec![7; 32]]), Ok(vec![7; 32]));
        assert!(holder_of(Vec::new()).is_err_and(|why| why.starts_with("None of your nodes")));
        let two = vec![vec![7; 32], vec![8; 32]];
        assert!(holder_of(two).is_err_and(|why| why.starts_with("More than one")));
    }

    #[test]
    fn every_approved_code_is_held_as_program_code_and_another_answer_says_what_it_was() {
        let approved = |program: &str, byte: u8| halo::Approved {
            program: program.to_owned(),
            code: halo::Code {
                code: abi::BlobId::Sha256([byte; 32]),
                len: u64::from(byte),
                grants: Vec::new(),
            },
        };
        let page = halo::Reply::Codes {
            height: 9,
            codes: vec![approved("compute", 7), approved("model", 8)],
            next: Some("model".to_owned()),
        };
        let (held, next) = codes_of(page).expect("a page of codes");
        let held: Vec<_> = (held.iter())
            .map(|entry| (entry.id, entry.kind.as_str(), entry.len))
            .collect();
        let kind = ::programs::CODE_KIND;
        let seven = (abi::BlobId::Sha256([7; 32]), kind, 7);
        let eight = (abi::BlobId::Sha256([8; 32]), kind, 8);
        assert_eq!(held, [seven, eight]);
        assert_eq!(next.as_deref(), Some("model"));
        let other = codes_of(halo::Reply::Code(None));
        assert!(other.is_err_and(|why| why.contains("Code(None)")));
    }

    #[test]
    fn a_founder_whose_key_has_a_voice_holds_the_vote_already() {
        assert!(voiced(&json!({"voices": [{"key": "07"}]})));
        assert!(!voiced(&json!({"voices": []})));
        assert!(!voiced(&json!({"other": null})));
    }

    #[test]
    fn a_node_whose_halo_is_not_listed_says_why_and_an_older_node_says_the_versions_differ() {
        let older = Error::Failed {
            status: 404,
            sentence: String::new(),
        };
        assert_eq!(unlisted(older), ANOTHER_VERSION);
        let stopped = Error::Failed {
            status: 503,
            sentence: "the founder halo stopped serving".to_owned(),
        };
        assert_eq!(
            unlisted(stopped),
            "This node's halo is not running: the founder halo stopped serving"
        );
    }
}
