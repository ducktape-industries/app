//! This device's move to its ML-DSA-65 key on a network: the new key joins the account on the classical key's
//! consent, the classical key removes itself, and the seat moves to the new key. Which key a device seats is read
//! from the account's keys alone, so a move cut short goes on where it stopped at the next seat.

use std::sync::Arc;

use identity::{CONSENT_NAMESPACE, Consent, Key, Op};
use noded_client::Signer;
use noded_client::identity::{account_by_number, account_of_key, admission, submit_signed};

use noded_client::hex::hex_encode;

use super::{RpcClient, note_device_key, query_signer, seat_device_keys, seat_key, seated_signer};
use crate::contract::{KeyKind, NetworkKeys};

pub async fn network_keys(network: &str, keyring: &str) -> Result<NetworkKeys, String> {
    crate::contract::os()
        .network_keys(keyring, network)
        .await
        .map_err(|refused| refused.sentence())
}

async fn made_key(
    network: &str,
    keyring: &str,
    kind: KeyKind,
) -> Result<Option<Arc<dyn Signer>>, String> {
    crate::contract::os()
        .make_device_key(keyring, network, kind)
        .await
        .map_err(|refused| refused.sentence())
}

pub async fn moved_key(
    client: &RpcClient,
    network: &str,
    moved: Option<Arc<dyn Signer>>,
    reader: &dyn Signer,
) -> Result<Option<Arc<dyn Signer>>, String> {
    let Some(moved) = moved else {
        return Ok(None);
    };
    let account = account_of_key(client, network, moved.public_key(), reader).await?;
    Ok(account.map(|_| moved))
}

pub async fn account_key(
    client: &RpcClient,
    network: &str,
    keyring: &str,
    keys: &NetworkKeys,
    reader: &dyn Signer,
) -> Result<Option<Arc<dyn Signer>>, String> {
    if let Some(moved) = moved_key(client, network, keys.moved.clone(), reader).await? {
        return Ok(Some(moved));
    }
    match &keys.classical {
        Some(classical) => Ok(Some(classical.clone())),
        None => made_key(network, keyring, KeyKind::Ed25519).await,
    }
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
    network: &str,
    keyring: &str,
    account: u64,
    opened: Option<NetworkKeys>,
) -> Result<(), String> {
    let seated = seated_signer(network).map_err(|refusal| refusal.message)?;
    match seated.scheme() {
        abi::Scheme::MlDsa65 => finish(client, network, keyring, account, &seated, opened).await,
        _ => start(client, network, keyring, account, &seated, opened).await,
    }
}

async fn finish(
    client: &RpcClient,
    network: &str,
    keyring: &str,
    account: u64,
    moved: &dyn Signer,
    opened: Option<NetworkKeys>,
) -> Result<(), String> {
    let classical = match opened {
        Some(opened) => opened.classical,
        None => network_keys(network, keyring).await?.classical,
    };
    let Some(classical) = classical else {
        return Ok(());
    };
    let held = account_by_number(client, network, account, &*query_signer(network)).await?;
    match step(held.keys(), &classical.public_key(), &moved.public_key()) {
        Step::Remove => remove(client, network, account, &*classical).await,
        Step::Add | Step::Done | Step::Gone => Ok(()),
    }
}

async fn start(
    client: &RpcClient,
    network: &str,
    keyring: &str,
    account: u64,
    classical: &dyn Signer,
    opened: Option<NetworkKeys>,
) -> Result<(), String> {
    let moved = match opened.and_then(|opened| opened.moved) {
        Some(moved) => moved,
        None => made_key(network, keyring, KeyKind::MlDsa65)
            .await?
            .ok_or("This device's key store made no ML-DSA-65 key.")?,
    };
    let (classical_key, moved_key) = (classical.public_key(), moved.public_key());
    let held = account_by_number(client, network, account, &*query_signer(network)).await?;
    match step(held.keys(), &classical_key, &moved_key) {
        Step::Gone => return Err("This device's key is on the account no more.".into()),
        Step::Done => {}
        Step::Add => {
            let label = held
                .keys()
                .iter()
                .find(|key| key.key == classical_key)
                .and_then(|key| key.label.clone());
            let admitted = admission(
                client,
                network,
                abi::Scheme::MlDsa65,
                moved_key,
                account,
                &*query_signer(network),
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
            submit_signed(client, network, &add, &*moved).await?;
            remove(client, network, account, classical).await?;
        }
        Step::Remove => remove(client, network, account, classical).await?,
    }
    let pair = [classical.public_key(), moved.public_key()];
    seat_device_keys(network, pair.iter().map(|key| hex_encode(key)).collect());
    let shown = seat_key(network, moved).await;
    note_device_key(keyring, &shown);
    Ok(())
}

async fn remove(
    client: &RpcClient,
    network: &str,
    account: u64,
    classical: &dyn Signer,
) -> Result<(), String> {
    let op = Op::RemoveKey {
        account,
        key: classical.public_key(),
    };
    submit_signed(client, network, &op, classical)
        .await
        .map(drop)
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
