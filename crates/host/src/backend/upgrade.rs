//! Which key this device seats on a network, and an earlier build's device's move off its classical one: its
//! ML-DSA-65 key joins the account on the classical key's consent, the seat moves to it, and from there the classical
//! key removes itself, so the seated key is on the account at every step. Of two kept keys the account's own keys say
//! which is seated, so a move cut short goes on at the next seat; a device that only ever had the one is seated on it
//! with no node asked.

use ducktape_locale::Phrase;
use std::sync::Arc;

use identity::{CONSENT_NAMESPACE, Consent, Key, Op};
use noded_client::Signer;
use noded_client::identity::{Missed, account_by_number, admission, number_of_key};

use noded_client::hex::hex_encode;

use super::identity::landed;
use super::{NetworkSeat, Opened, RpcClient, Unopened};
use crate::contract::NetworkKeys;

pub async fn network_keys(keyring: &str) -> Result<NetworkKeys, Phrase> {
    crate::contract::os()
        .network_keys(keyring)
        .await
        .map_err(|refused| refused.sentence())
}

pub async fn network_keys_unasked(keyring: &str) -> Result<Option<NetworkKeys>, Phrase> {
    crate::contract::os()
        .network_keys_unasked(keyring)
        .await
        .map_err(|refused| refused.sentence())
}

async fn made_key(keyring: &str) -> Result<Arc<dyn Signer>, Phrase> {
    crate::contract::os()
        .make_device_key(keyring)
        .await
        .map_err(|refused| refused.sentence())
}

pub async fn moved_key(
    client: &RpcClient,
    network: &str,
    moved: Option<Arc<dyn Signer>>,
    reader: &dyn Signer,
) -> Result<Option<Arc<dyn Signer>>, Missed> {
    let Some(moved) = moved else {
        return Ok(None);
    };
    let account = number_of_key(client, network, moved.public_key(), reader).await?;
    Ok(account.map(|_| moved))
}

pub async fn key_to_open(
    client: &RpcClient,
    seat: &NetworkSeat,
    keyring: &str,
    keys: &NetworkKeys,
) -> Opened {
    let named = super::networks::named_key(seat.chain());
    let is_named = |key: &&Arc<dyn Signer>| named == Some(hex_encode(&key.public_key()));
    if let Some(moved) = keys.moved.as_ref().filter(is_named) {
        return Ok(Some(moved.clone()));
    }
    let reader = seat.query_signer();
    let asked = account_key(client, seat.network(), keyring, keys, &*reader).await;
    match keys.classical.as_ref().filter(is_named) {
        Some(classical) => asked.or_else(|_| Ok(Some(classical.clone()))),
        None => asked,
    }
}

pub async fn account_key(
    client: &RpcClient,
    network: &str,
    keyring: &str,
    keys: &NetworkKeys,
    reader: &dyn Signer,
) -> Opened {
    let from_an_earlier_build = keys.classical.is_some() || keys.password_locked;
    if !from_an_earlier_build {
        return match &keys.moved {
            Some(kept) => Ok(Some(kept.clone())),
            None => Ok(Some(made_key(keyring).await?)),
        };
    }
    let moved = moved_key(client, network, keys.moved.clone(), reader).await;
    let moved = moved.map_err(Unopened::Node)?;
    Ok(moved.or_else(|| keys.classical.clone()))
}

/// Where a device's move stands on its account, from the keys the account holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The ML-DSA-65 key is not on the account yet.
    Add,
    /// Both keys are on it: the classical one removes itself.
    Remove,
    /// Only the ML-DSA-65 key is on it.
    Done,
    /// Neither is: this device acts for the account no more.
    Gone,
}

pub fn step(keys: &[Key], classical: &[u8], moved: &[u8]) -> Step {
    let holds = |wanted: &[u8]| keys.iter().any(|key| key.key == wanted);
    match (holds(moved), holds(classical)) {
        (false, true) => Step::Add,
        (true, true) => Step::Remove,
        (true, false) => Step::Done,
        (false, false) => Step::Gone,
    }
}

pub async fn move_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    keyring: &str,
    account: u64,
    opened: Option<NetworkKeys>,
) -> Result<(), Phrase> {
    let seated = seat.seated_signer().map_err(|refusal| refusal.0)?;
    match seated.scheme() {
        abi::Scheme::MlDsa65 => finish(client, seat, keyring, account, &seated, opened).await,
        _ => start(client, seat, keyring, account, &seated, opened).await,
    }
}

/// Takes the classical key off, from the seat [`start`] moved.
async fn finish(
    client: &RpcClient,
    seat: &NetworkSeat,
    keyring: &str,
    account: u64,
    moved: &dyn Signer,
    opened: Option<NetworkKeys>,
) -> Result<(), Phrase> {
    let classical = match opened {
        Some(opened) => opened.classical,
        None => network_keys(keyring).await?.classical,
    };
    let Some(classical) = classical else {
        return Ok(());
    };
    let held = account_by_number(client, seat.network(), account, &*seat.query_signer()).await?;
    match step(held.keys(), &classical.public_key(), &moved.public_key()) {
        Step::Remove => remove(client, seat.network(), account, &*classical).await,
        Step::Add | Step::Done | Step::Gone => Ok(()),
    }
}

/// Puts the ML-DSA-65 key on the account and seats it, which has the move asked for again, to [`finish`].
async fn start(
    client: &RpcClient,
    seat: &NetworkSeat,
    keyring: &str,
    account: u64,
    classical: &dyn Signer,
    opened: Option<NetworkKeys>,
) -> Result<(), Phrase> {
    let moved = match opened.and_then(|opened| opened.moved) {
        Some(moved) => moved,
        None => made_key(keyring).await?,
    };
    let (classical_key, moved_key) = (classical.public_key(), moved.public_key());
    let pair = [&classical_key, &moved_key];
    seat.seat_device_keys(pair.map(|key| hex_encode(key)).to_vec());
    let held = account_by_number(client, seat.network(), account, &*seat.query_signer()).await?;
    match step(held.keys(), &classical_key, &moved_key) {
        Step::Gone => {
            return Err(phrase!(this_devices_key_is_on));
        }
        Step::Remove | Step::Done => {}
        Step::Add => {
            let label = held
                .keys()
                .iter()
                .find(|key| key.key == classical_key)
                .and_then(|key| key.label.clone());
            let admitted = admission(
                client,
                seat.network(),
                abi::Scheme::MlDsa65,
                moved_key,
                account,
                &*seat.query_signer(),
            )
            .await?;
            let proof = classical
                .sign(CONSENT_NAMESPACE, &admitted.preimage())
                .await
                .map_err(|refused| refused.0)?;
            let add = Op::AddKey {
                scheme: abi::Scheme::MlDsa65,
                label,
                consent: Consent {
                    key: classical_key.clone(),
                    account,
                    expires_at: admitted.expires_at,
                    proof,
                },
            };
            landed(client, seat.network(), &*moved, &add).await?;
        }
    }
    seat.seat_key(moved).await;
    Ok(())
}

async fn remove(
    client: &RpcClient,
    network: &str,
    account: u64,
    classical: &dyn Signer,
) -> Result<(), Phrase> {
    let op = Op::RemoveKey {
        account,
        key: classical.public_key(),
    };
    landed(client, network, classical, &op).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> Key {
        Key {
            scheme: abi::Scheme::Ed25519,
            key: vec![byte; 32],
            label: None,
            added_at: 0,
        }
    }

    #[test]
    fn the_step_is_read_from_the_keys_the_account_holds() {
        let (classical, moved, other) = (vec![1; 32], vec![2; 32], key(3));
        assert_eq!(
            step(&[key(1), other.clone()], &classical, &moved),
            Step::Add
        );
        assert_eq!(step(&[key(1), key(2)], &classical, &moved), Step::Remove);
        assert_eq!(
            step(&[key(2), other.clone()], &classical, &moved),
            Step::Done
        );
        assert_eq!(step(&[other], &classical, &moved), Step::Gone);
    }

    fn signer(seed: u64) -> Arc<dyn Signer> {
        use commonware_cryptography::Signer as _;
        Arc::new(commonware_cryptography::ed25519::PrivateKey::from_seed(
            seed,
        ))
    }

    #[tokio::test]
    async fn a_key_a_node_named_opens_while_no_node_answers() {
        const GENESIS: [u8; 32] = [7; 32];
        let (classical, moved) = (signer(1), signer(2));
        let public = |key: &Arc<dyn Signer>| hex_encode(&key.public_key());
        let keys = NetworkKeys {
            classical: Some(classical.clone()),
            moved: Some(moved.clone()),
            ..NetworkKeys::default()
        };
        let node = crate::backend::RecentEndpoint {
            url: "http://a".into(),
            network: "home".into(),
            founded: 1,
            genesis: Some(GENESIS),
            signed_in: false,
        };
        crate::backend::note_endpoint(node, None);
        let chain = crate::runtime::chain_named("home", &GENESIS);
        let seat = crate::backend::KeySeats::default().of(&chain, "home");
        let away = crate::backend::rpc_client("");
        let unnamed = key_to_open(&away, &seat, "home", &keys).await;
        assert!(matches!(
            unnamed.map(drop),
            Err(Unopened::Node(Missed::Unanswered(_)))
        ));
        for named in [&moved, &classical] {
            let holder = crate::backend::Holder {
                key: public(named),
                name: "eddy".into(),
            };
            crate::backend::note_account("http://a", Some((18, holder)));
            let opened = key_to_open(&away, &seat, "home", &keys).await;
            assert_eq!(opened.unwrap().map(|key| public(&key)), Some(public(named)));
        }
    }

    async fn a_node() -> (tokio::net::TcpListener, RpcClient) {
        let node = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", node.local_addr().unwrap());
        let client = crate::backend::rpc_client(origin);
        client.heard_roles(&abi::Roles::from_iter([(abi::role::IDENTITY, "identity")]));
        client.heard(noded_client::wire::Tip {
            height: 7,
            id: [3; 32],
        });
        (node, client)
    }

    #[tokio::test]
    async fn the_seat_moves_before_the_key_it_leaves_is_taken_off_the_account() {
        let (node, client) = a_node().await;
        let (classical, moved) = (signer(1), signer(2));
        let held = [&classical, &moved].map(|signer| Key {
            key: signer.public_key(),
            ..key(0)
        });
        let account = identity::Account {
            number: 18,
            card: identity::Card {
                name: "eddy".into(),
                avatar: None,
                bio: None,
                updated_at: 0,
            },
            control: identity::Control::User { keys: held.into() },
        };
        let chain = crate::runtime::chain_named("home", &[7; 32]);
        let seat = crate::backend::KeySeats::default().of(&chain, "home");
        seat.seat_key(classical.clone()).await;
        let answers_once = async move {
            let account = identity::Reply::Account(Some(account));
            crate::session::tests::a_query_answered(&node, &account).await;
        };
        let opened = NetworkKeys {
            classical: Some(classical),
            moved: Some(moved.clone()),
            ..NetworkKeys::default()
        };
        let moves = move_key(&client, &seat, "home", 18, Some(opened));
        let (over, ()) = futures::join!(moves, answers_once);
        assert_eq!(over, Ok(()), "it asked for more than the account's keys");
        let onto = crate::backend::KeySeat::Open(hex_encode(&moved.public_key()));
        assert_eq!(seat.key_seat(), onto);
    }

    #[tokio::test]
    async fn a_moved_key_is_known_where_its_account_is_told_to_nobody_outside() {
        let (node, client) = a_node().await;
        let (moved, reader) = (signer(2), signer(9));
        let key = moved.public_key();
        let told = async move {
            let number = identity::Reply::Number(Some(18));
            crate::session::tests::a_query_answered(&node, &number).await;
        };
        let found = moved_key(&client, "home", Some(moved), &*reader);
        let (found, ()) = futures::join!(found, told);
        assert_eq!(found.unwrap().map(|found| found.public_key()), Some(key));
    }

    #[test]
    fn a_move_stopped_after_the_add_is_finished_whatever_the_labels_say() {
        let held = |scheme, byte: u8, label: Option<&str>| Key {
            scheme,
            key: vec![byte; 32],
            label: label.map(Into::into),
            added_at: 0,
        };
        let (classical, moved) = (vec![1; 32], vec![2; 32]);
        let keys = [
            held(abi::Scheme::Ed25519, 1, Some("Desktop")),
            held(abi::Scheme::MlDsa65, 2, None),
            held(abi::Scheme::Ed25519, 3, Some("Phone")),
        ];
        assert_eq!(step(&keys, &classical, &moved), Step::Remove);
    }
}
