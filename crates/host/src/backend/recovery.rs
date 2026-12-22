//! A recovery key: an extra key on the account whose only copy is its 24 words on paper. The words hold an ML-DSA-65
//! key and, from before, an ed25519 one; made from a device on the account, typed on a new device to consent to its
//! key, or typed once on a moved device to move the account's words to their ML-DSA-65 key.

use commonware_codec::{Copying, DecodeExt as _};
use commonware_cryptography::ed25519;
use identity::{CONSENT_NAMESPACE, Consent, Key, Op, Query, Reply};
use noded_client::Signer;
use noded_client::identity::{account_by_number, admission, ask};

use super::identity::{landed, submit_seated};
use super::{NetworkSeat, RpcClient};

const LABEL: &str = "Recovery key";

pub fn new_recovery_phrase() -> String {
    keystore::userkey::mnemonic_of_seed(&rand::random::<[u8; 32]>())
}

pub fn is_a_recovery_phrase(phrase: &str) -> bool {
    keystore::userkey::seed_of_mnemonic(phrase).is_ok()
}

/// The two keys one phrase holds: the ML-DSA-65 key it makes now, and the ed25519 key it made before.
struct Words {
    moved: mldsa::SigningKey,
    classical: ed25519::PrivateKey,
}

fn words_of_phrase(phrase: &str) -> Result<Words, String> {
    let seed = zeroize::Zeroizing::new(
        keystore::userkey::seed_of_mnemonic(phrase)
            .map_err(|_| "Those words aren't a recovery key — check each one.".to_string())?,
    );
    let seed: &[u8; 32] = seed
        .as_slice()
        .try_into()
        .map_err(|_| "Those words make no key.".to_string())?;
    let classical = ed25519::PrivateKey::decode(Copying(seed.as_slice()))
        .map_err(|_| "Those words make no key.".to_string())?;
    Ok(Words {
        moved: mldsa::SigningKey::from_seed(seed),
        classical,
    })
}

async fn account_of(
    client: &RpcClient,
    seat: &NetworkSeat,
    key: Vec<u8>,
) -> Result<Option<u64>, String> {
    match ask(
        client,
        seat.network(),
        Query::OfKey { key },
        &*seat.query_signer(),
    )
    .await?
    {
        Reply::Number(number) => Ok(number),
        _ => Err("identity answered something other than an account number".into()),
    }
}

pub fn holds_classical_words(keys: &[Key]) -> bool {
    keys.iter()
        .any(|key| key.scheme == abi::Scheme::Ed25519 && key.label.as_deref() == Some(LABEL))
}

pub async fn classical_words_held(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
) -> Result<bool, String> {
    let signer = seat.query_signer();
    let held = account_by_number(client, seat.network(), account, &*signer).await?;
    Ok(holds_classical_words(held.keys()))
}

async fn device_account(client: &RpcClient, seat: &NetworkSeat) -> Result<(Vec<u8>, u64), String> {
    let device = seat.seated_key().await.map_err(|refusal| refusal.message)?;
    let account = account_of(client, seat, device.clone())
        .await?
        .ok_or("This device's key holds no account yet.")?;
    Ok((device, account))
}

pub async fn add_recovery_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    phrase: &str,
) -> Result<(), String> {
    let words = words_of_phrase(phrase)?;
    let (device, account) = device_account(client, seat).await?;
    let device_moved =
        seat.seated_scheme().map_err(|refusal| refusal.message)? == abi::Scheme::MlDsa65;
    let recovery: &dyn Signer = match device_moved {
        true => &words.moved,
        false => &words.classical,
    };
    add_words(client, seat, device, account, recovery).await
}

pub async fn move_recovery_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    phrase: &str,
) -> Result<(), String> {
    let words = words_of_phrase(phrase)?;
    let (device, account) = device_account(client, seat).await?;
    let classical = Signer::public_key(&words.classical);
    if account_of(client, seat, classical.clone()).await? != Some(account) {
        return Err("Those aren't the words of this account's recovery key.".into());
    }
    if account_of(client, seat, Signer::public_key(&words.moved)).await? != Some(account) {
        add_words(client, seat, device, account, &words.moved).await?;
    }
    let remove = Op::RemoveKey {
        account,
        key: classical,
    };
    landed(client, seat.network(), &words.classical, &remove)
        .await
        .map(drop)
}

async fn add_words(
    client: &RpcClient,
    seat: &NetworkSeat,
    device: Vec<u8>,
    account: u64,
    recovery: &dyn Signer,
) -> Result<(), String> {
    let admitted = admission(
        client,
        seat.network(),
        recovery.scheme(),
        recovery.public_key(),
        account,
        &*seat.query_signer(),
    )
    .await?;
    let proof = (seat.seats())
        .seated_sign(&device, CONSENT_NAMESPACE, &admitted.preimage())
        .await
        .map_err(|refusal| refusal.message)?;
    let add = Op::AddKey {
        scheme: recovery.scheme(),
        label: Some(LABEL.into()),
        consent: Consent {
            key: device,
            account,
            expires_at: admitted.expires_at,
            proof,
        },
    };
    landed(client, seat.network(), recovery, &add)
        .await
        .map(drop)
}

pub async fn join_with_recovery_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    phrase: &str,
) -> Result<(), String> {
    let words = words_of_phrase(phrase)?;
    let network = seat.network();
    let moved_account = account_of(client, seat, Signer::public_key(&words.moved)).await?;
    let classical_account = account_of(client, seat, Signer::public_key(&words.classical)).await?;
    let (recovery, account): (&dyn Signer, u64) = match (moved_account, classical_account) {
        (Some(account), _) => (&words.moved, account),
        (None, Some(account)) => (&words.classical, account),
        (None, None) => {
            return Err(format!(
                "That recovery key isn't on an account on {network}."
            ));
        }
    };
    let device = seat.seated_key().await.map_err(|refusal| refusal.message)?;
    let scheme = seat.seated_scheme().map_err(|refusal| refusal.message)?;
    let admitted = admission(
        client,
        network,
        scheme,
        device,
        account,
        &*seat.query_signer(),
    )
    .await?;
    let proof = recovery
        .sign(CONSENT_NAMESPACE, &admitted.preimage())
        .await
        .map_err(|refused| refused.0)?;
    let add = Op::AddKey {
        scheme,
        label: Some(crate::contract::os().facts().device_label.into()),
        consent: Consent {
            key: recovery.public_key(),
            account,
            expires_at: admitted.expires_at,
            proof,
        },
    };
    submit_seated(client, seat, &add).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use noded_client::join;

    #[test]
    fn a_recovery_phrase_makes_the_same_two_keys_and_fingerprints_are_short() {
        let phrase = new_recovery_phrase();
        assert_eq!(phrase.split_whitespace().count(), 24);
        assert!(is_a_recovery_phrase(&phrase));
        let (a, b) = (
            words_of_phrase(&phrase).unwrap(),
            words_of_phrase(&phrase).unwrap(),
        );
        assert_eq!(Signer::public_key(&a.moved), Signer::public_key(&b.moved));
        assert_eq!(
            Signer::public_key(&a.classical),
            Signer::public_key(&b.classical)
        );
        assert_eq!(Signer::public_key(&a.moved).len(), mldsa::PUBLIC_KEY_LEN);
        assert_eq!(Signer::scheme(&a.moved), abi::Scheme::MlDsa65);
        assert!(words_of_phrase("not words").is_err());
        assert!(!is_a_recovery_phrase("not words"));
        assert_eq!(join::fingerprint(&Signer::public_key(&a.moved)).len(), 9);
    }

    #[test]
    fn only_classical_words_are_left_to_move() {
        let key = |scheme, label: Option<&str>| Key {
            scheme,
            key: vec![1; 32],
            label: label.map(Into::into),
            added_at: 0,
        };
        let device = key(abi::Scheme::MlDsa65, Some("Laptop"));
        let classical = key(abi::Scheme::Ed25519, Some(LABEL));
        let moved = key(abi::Scheme::MlDsa65, Some(LABEL));
        let other_device = key(abi::Scheme::Ed25519, Some("Phone"));
        assert!(holds_classical_words(&[device.clone(), classical]));
        assert!(!holds_classical_words(&[device.clone(), moved]));
        assert!(!holds_classical_words(&[device, other_device]));
    }
}
