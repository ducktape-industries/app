//! Which of the account's nodes holds its model accounts: the one node of its own that halo places
//! model on.

use halo_contract as halo;
use noded_client::wire::Layer;

use crate::Node;

pub(crate) use model::PROGRAM as MODEL;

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
}
