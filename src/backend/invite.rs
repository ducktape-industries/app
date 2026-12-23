//! Invites to the network: a grant signed by the key of the validator node this
//! device runs, read from the node's workspace. The Account view's Invites pane mints them.

use std::path::{Path, PathBuf};

use abi::carrier::valset::{Grant, INVITE_NAMESPACE, Invite};
use commonware_codec::{Copying, DecodeExt as _};
use commonware_cryptography::{Signer as _, ed25519};
use view_wire::methods::refusal;

use ducktape_host::locale::{Phrase, phrase};
use noded_client::hex::{hex_decode, hex_encode};
use noded_client::wire::Layer;
use noded_client::words::failed_at;

use super::{RpcClient, refused, signed_query};

const NODE_KEY: &str = "identity.key";
const DAY_MS: u64 = 24 * 60 * 60 * 1000;

pub(crate) fn node_keys() -> Result<Vec<ed25519::PrivateKey>, Phrase> {
    keys_of(&super::local_node::workspaces()?)
}

fn keys_of(workspaces: &[PathBuf]) -> Result<Vec<ed25519::PrivateKey>, Phrase> {
    let keys = workspaces.iter().map(|workspace| node_key(workspace));
    Ok(keys
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .flatten()
        .collect())
}

pub(crate) fn public_key_in(workspace: &Path) -> Result<Vec<u8>, Phrase> {
    let key = node_key(workspace)?;
    let absent = || {
        let place = workspace.display();
        phrase(
            format!("{place} holds no node key."),
            format!("{place}에 노드 키가 없습니다."),
        )
    };
    Ok(key.ok_or_else(absent)?.public_key().as_ref().to_vec())
}

fn node_key(workspace: &Path) -> Result<Option<ed25519::PrivateKey>, Phrase> {
    let path = workspace.join(NODE_KEY);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failed_at(path.display(), error)),
    };
    let seed = hex_decode(text.trim()).map_err(|error| failed_at(path.display(), error))?;
    let key = ed25519::PrivateKey::decode(Copying(seed.as_slice()))
        .map_err(|error| failed_at(path.display(), error))?;
    Ok(Some(key))
}

pub(crate) async fn mint(
    client: &RpcClient,
    keys: Vec<ed25519::PrivateKey>,
    ttl_days: u64,
    now_ms: u64,
) -> Result<String, view_wire::Error> {
    let status = client.status().await.map_err(refused)?;
    let runs_this_node =
        |key: &ed25519::PrivateKey| key.public_key().as_ref() == status.identity.as_slice();
    let Some(key) = keys.into_iter().find(runs_this_node) else {
        return Err(view_wire::Error::new(
            refusal::INVITE_UNSUPPORTED,
            crate::os::tongue().says(
                "Only the machine running this node can mint its invites.",
                "이 노드를 실행하는 컴퓨터에서만 초대장을 만들 수 있습니다.",
            ),
        ));
    };
    let role = status
        .roles
        .bound(abi::role::VALIDATORS)
        .map_err(|refusal| view_wire::Error::new(refusal.reason, refusal.sentence))?;
    let validators = validators(client, &status.network, role).await?;
    let validates = validators.contains(&status.identity);
    if !validates {
        return Err(view_wire::Error::new(
            refusal::INVITE_UNSUPPORTED,
            crate::os::tongue().says(
                "Only a validator's node can mint invites, and this node is a resident.",
                "검증자의 노드만 초대장을 만들 수 있는데, 이 노드는 레지던트입니다.",
            ),
        ));
    }
    let grant = Grant {
        network: status.network.into_bytes(),
        nonce: rand::random(),
        expires: now_ms + ttl_days * DAY_MS,
    };
    let signature = key.sign(INVITE_NAMESPACE, &grant.preimage());
    let invite = Invite {
        issuer: status.identity,
        grant,
        signature: signature.as_ref().to_vec(),
    };
    Ok(hex_encode(&abi::encode(&invite)))
}

async fn validators(
    client: &RpcClient,
    network: &str,
    program: &str,
) -> Result<Vec<Vec<u8>>, view_wire::Error> {
    let validators = abi::encode(&valset::Query::Validators);
    let reply = signed_query(
        client,
        Layer::Preconfirmed,
        &*ducktape_host::contract::os().reader(),
        network,
        program,
        validators,
    )
    .await?;
    match abi::decode(&reply) {
        Ok(valset::Reply::Validators(validators)) => Ok(validators),
        Ok(_) => Err(view_wire::Error::new(
            view_wire::code::UNEXPECTED_REPLY,
            "the validators program answered another question",
        )),
        Err(refusal) => Err(view_wire::Error::new(
            view_wire::code::UNEXPECTED_REPLY,
            refusal.sentence,
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_node_key_is_the_workspaces_hex_seed_and_absent_without_one() {
        let workspace = tempfile::tempdir().unwrap();
        assert!(node_key(workspace.path()).unwrap().is_none());
        let seed = [9u8; 32];
        std::fs::write(
            workspace.path().join(NODE_KEY),
            format!("{}\n", hex_encode(&seed)),
        )
        .unwrap();
        let key = node_key(workspace.path()).unwrap().unwrap();
        let expected = ed25519::PrivateKey::decode(Copying(seed.as_slice())).unwrap();
        assert_eq!(key.public_key(), expected.public_key());
        std::fs::write(workspace.path().join(NODE_KEY), "not hex").unwrap();
        assert!(node_key(workspace.path()).is_err());
    }

    #[test]
    fn the_keys_are_those_of_the_node_workspaces_under_the_home_not_the_homes_own() {
        use commonware_cryptography::Signer as _;
        let home = tempfile::tempdir().unwrap();
        let write_seed = |dir: std::path::PathBuf, seed: u8| {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(NODE_KEY), hex_encode(&[seed; 32])).unwrap();
        };
        write_seed(home.path().to_path_buf(), 1);
        write_seed(home.path().join("local"), 2);
        write_seed(home.path().join("nodes").join("0000abcd"), 3);
        std::fs::create_dir_all(home.path().join("nodes").join("0000beef")).unwrap();
        let workspaces = super::super::local_node::workspaces_in(home.path()).unwrap();
        let keys: Vec<_> = keys_of(&workspaces)
            .unwrap()
            .iter()
            .map(|key| key.public_key())
            .collect();
        assert_eq!(
            keys,
            vec![seeded_key(2).public_key(), seeded_key(3).public_key()]
        );
    }

    fn local_node_serving_routes(routes: Vec<(&'static str, Vec<u8>)>) -> RpcClient {
        use std::io::{BufRead as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let client = RpcClient::new(format!("http://{}", listener.local_addr().unwrap()));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let routes = routes.clone();
                std::thread::spawn(move || {
                    let mut request = String::new();
                    std::io::BufReader::new(&stream)
                        .read_line(&mut request)
                        .unwrap();
                    let path = request.split_whitespace().nth(1).unwrap_or_default();
                    let body = routes
                        .iter()
                        .find(|(route, _)| path.starts_with(route))
                        .map(|(_, body)| body.clone())
                        .unwrap_or_default();
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .unwrap();
                    stream.write_all(&body).unwrap();
                });
            }
        });
        client
    }

    fn seeded_key(seed: u8) -> commonware_cryptography::ed25519::PrivateKey {
        use commonware_codec::DecodeExt as _;
        commonware_cryptography::ed25519::PrivateKey::decode(Copying(&[seed; 32])).unwrap()
    }

    fn validator_node(identity: &[u8], validators: Vec<Vec<u8>>) -> RpcClient {
        let status = noded_client::wire::Status {
            network: "test-network".into(),
            time: 12,
            block_time_ms: 1000,
            epoch_length: 64,
            height: 9,
            tip: [2; 32],
            root: abi::Root([3; 32]),
            epoch: 0,
            identity: identity.to_vec(),
            contract: noded_client::wire::NODE_CONTRACT,
            genesis: [5; 32],
            roles: crate::backend::test_roles(),
        };
        local_node_serving_routes(vec![
            (noded_client::wire::route::STATUS, abi::encode(&status)),
            (
                noded_client::wire::route::QUERY,
                abi::encode(&abi::encode(&valset::Reply::Validators(validators))),
            ),
        ])
    }

    #[tokio::test]
    async fn an_invite_is_the_validator_nodes_signed_grant_for_its_network() {
        use abi::carrier::valset::{INVITE_NAMESPACE, Invite};
        use commonware_codec::DecodeExt as _;
        use commonware_cryptography::{Signer as _, Verifier as _, ed25519};
        let key = seeded_key(7);
        let identity = key.public_key().as_ref().to_vec();
        let held = validator_node(&identity, vec![vec![1; 32], identity.clone()]);
        let now = 1_000_000;
        let hex = mint(&held, vec![seeded_key(8), key.clone()], 7, now)
            .await
            .unwrap();
        let invite: Invite = abi::decode(&noded_client::hex::hex_decode(&hex).unwrap()).unwrap();
        assert_eq!(invite.issuer, identity);
        assert_eq!(invite.grant.network, b"test-network");
        assert_eq!(invite.grant.expires, now + 7 * 24 * 60 * 60 * 1000);
        let signature = ed25519::Signature::decode(Copying(invite.signature.as_slice())).unwrap();
        assert!(
            key.public_key()
                .verify(INVITE_NAMESPACE, &invite.grant.preimage(), &signature)
        );
        let again = mint(&held, vec![key], 7, now).await.unwrap();
        let again: Invite = abi::decode(&noded_client::hex::hex_decode(&again).unwrap()).unwrap();
        assert_ne!(again.grant.nonce, invite.grant.nonce);
    }

    #[tokio::test]
    async fn only_the_machine_running_a_validator_node_mints_its_invites() {
        use commonware_cryptography::Signer as _;
        let key = seeded_key(7);
        let identity = key.public_key().as_ref().to_vec();
        let held = validator_node(&identity, vec![identity.clone()]);
        for keys in [vec![], vec![seeded_key(8)]] {
            let refusal = mint(&held, keys, 7, 0).await.unwrap_err();
            assert_eq!(refusal.code, refusal::INVITE_UNSUPPORTED);
            assert_eq!(
                refusal.message,
                "Only the machine running this node can mint its invites."
            );
        }
        let resident = validator_node(&identity, vec![vec![1; 32]]);
        let refusal = mint(&resident, vec![key], 7, 0).await.unwrap_err();
        assert_eq!(refusal.code, refusal::INVITE_UNSUPPORTED);
        assert_eq!(
            refusal.message,
            "Only a validator's node can mint invites, and this node is a resident."
        );
    }
}
