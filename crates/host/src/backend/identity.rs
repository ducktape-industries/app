//! The identity program as this app's own flows onto an account use it, on
//! top of `noded_client::identity`: mint a plain account, submit an op
//! signed by the seated key.
//! `passkey` and `join` build on it; the rail's foot and the sign-in screen
//! call it directly. A device that came to the node by an invite (`access`)
//! binds its key with the invited op, which uses the invite up.

use ducktape_locale::Phrase;
use identity::Op;
use noded_client::hex::hex_encode;
pub use noded_client::identity::Holds;
use noded_client::identity::{Invited, Missed, Unlanded, settled};

use super::{NetworkSeat, RpcClient};

/// A self-serve account on `network` whose one key is this device's
/// (seated) key: identity's `Create`, no passkey. Its number and name, as
/// the rail shows them. A key that already holds an account (a retry after
/// a lost answer, or the founder's, which the founding made) is not an error
/// here: that account is the answer, named as asked.
pub async fn create_plain_account(
    client: &RpcClient,
    seat: &NetworkSeat,
    name: &str,
) -> Result<(u64, String), Missed> {
    let scheme = seat.seated_scheme().map_err(|refusal| refusal.0)?;
    let invite = standing_invite(client, seat, scheme).await;
    let spends = invite.is_some();
    let signer = seat.seated_signer().map_err(|refusal| refusal.0)?;
    let made =
        noded_client::identity::account(client, seat.network(), &signer, name, invite).await?;
    if spends {
        invite_spent(client);
    }
    Ok(made)
}

pub async fn create_seated(
    client: &RpcClient,
    seat: &NetworkSeat,
    name: &str,
) -> Result<u64, Phrase> {
    let create = Op::Create {
        name: name.to_owned(),
        scheme: seat.seated_scheme().map_err(|refusal| refusal.0)?,
    };
    let output = submit_seated(client, seat, &create).await?;
    abi::decode::<u64>(&output).map_err(|refusal| noded_client::words::unread(&refusal.sentence))
}

/// [`noded_client::identity::holds`], asked in a frame the seated key (or, locked, the reader key)
/// signs. The rail's foot reads it.
pub async fn holds(
    client: &RpcClient,
    seat: &NetworkSeat,
    key: Vec<u8>,
    last: Option<u64>,
) -> Result<Holds, Phrase> {
    let (network, signer) = (seat.network(), seat.query_signer());
    noded_client::identity::holds(client, network, key, last, &*signer).await
}

/// The account the seated key has just come onto, by its number and name. None where the node does not say: the key
/// is on it all the same, and [`holds`] names it later.
pub async fn named(client: &RpcClient, seat: &NetworkSeat, number: u64) -> Option<(u64, String)> {
    let (network, signer) = (seat.network(), seat.query_signer());
    let held = noded_client::identity::account_by_number(client, network, number, &*signer);
    Some((number, held.await.ok()?.card.name))
}

pub async fn key_elsewhere(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    signer: &str,
) -> Result<bool, Phrase> {
    let (network, reader) = (seat.network(), seat.query_signer());
    let held = noded_client::identity::account_by_number(client, network, account, &*reader);
    Ok(elsewhere(held.await?.keys(), &seat.device_keys(), signer))
}

fn elsewhere(held: &[identity::Key], device: &[String], signer: &str) -> bool {
    let here = |key: &String| key == signer || device.contains(key);
    held.iter().any(|key| !here(&hex_encode(&key.key)))
}

pub async fn foreign(
    client: &RpcClient,
    seat: &NetworkSeat,
    link: u64,
    account: u64,
) -> Result<Option<u64>, Phrase> {
    let asked = identity::Query::OfForeign { link, account };
    let (network, signer) = (seat.network(), seat.query_signer());
    match noded_client::identity::ask(client, network, asked, &*signer).await? {
        identity::Reply::Number(number) => Ok(number),
        _ => Err(noded_client::words::misanswered("identity", network)),
    }
}

pub async fn submit_seated(
    client: &RpcClient,
    seat: &NetworkSeat,
    op: &Op,
) -> Result<Vec<u8>, Phrase> {
    settled_seated(client, seat, op)
        .await
        .map_err(Unlanded::said)
}

pub(super) async fn settled_seated(
    client: &RpcClient,
    seat: &NetworkSeat,
    op: &Op,
) -> Result<Vec<u8>, Unlanded> {
    let signer = seat
        .seated_signer()
        .map_err(|refusal| Unlanded::Unsent(refusal.0))?;
    let (op, spends) = invited_op(client, seat, op.clone()).await;
    let output = settled(client, seat.network(), &signer, &op).await?;
    if spends {
        invite_spent(client);
    }
    Ok(output)
}

/// `op` as this device signs it on `client`'s node: a `Create` or `AddKey` in its invited form
/// while this device holds a standing invite there, and whether it uses that invite up.
pub async fn invited_op(client: &RpcClient, seat: &NetworkSeat, op: Op) -> (Op, bool) {
    let invite = match &op {
        Op::Create { scheme, .. } | Op::AddKey { scheme, .. } => {
            standing_invite(client, seat, *scheme).await
        }
        _ => None,
    };
    let spends = invite.is_some();
    (noded_client::identity::invited(op, invite), spends)
}

/// The invite this device came to `client`'s node by, while identity says it stands, with its
/// secret's proof that the seated key binds under `scheme` with it; one that stands no more is let
/// go.
#[cfg(feature = "reach")]
pub(super) async fn standing_invite(
    client: &RpcClient,
    seat: &NetworkSeat,
    scheme: abi::Scheme,
) -> Option<Invited> {
    let url = client.endpoint();
    let invite = super::access::invite_at(url)?;
    let key = invite.key().to_vec();
    let asked = identity::Query::Invite { key: key.clone() };
    let (network, signer) = (seat.network(), seat.query_signer());
    let answer = noded_client::identity::ask(client, network, asked, &*signer).await;
    if matches!(answer, Ok(identity::Reply::Number(None))) {
        super::spend_invite(url);
        return None;
    }
    let seated = seat.seated_signer().ok()?;
    let used = identity::InviteUse {
        network: network.as_bytes().to_vec(),
        scheme,
        key: noded_client::Signer::public_key(&seated),
    };
    let proof = invite.proves(&used);
    Some(Invited { key, proof })
}

#[cfg(not(feature = "reach"))]
pub(super) async fn standing_invite(
    _: &RpcClient,
    _: &NetworkSeat,
    _: abi::Scheme,
) -> Option<Invited> {
    None
}

pub async fn is_uninvited(client: &RpcClient, seat: &NetworkSeat) -> Result<bool, Phrase> {
    let scheme = seat.seated_scheme().map_err(|refusal| refusal.0)?;
    let (network, signer) = (seat.network(), seat.query_signer());
    match noded_client::identity::by_invite_alone(client, network, &*signer).await? {
        true => Ok(standing_invite(client, seat, scheme).await.is_none()),
        false => Ok(false),
    }
}

pub async fn answers_without_a_persons_key(
    client: &RpcClient,
    seat: &NetworkSeat,
) -> Result<bool, Phrase> {
    use noded_client::identity::{by_invite_alone, reads_as};
    let (network, reader) = (seat.network(), crate::contract::os().reader());
    if !by_invite_alone(client, network, &*reader).await? {
        return Ok(true);
    }
    let key = noded_client::Signer::public_key(&*reader).to_vec();
    let account = reads_as(client, network, key, &*reader).await?;
    Ok(account.is_some())
}

#[cfg(feature = "reach")]
pub fn invite_spent(client: &RpcClient) {
    super::spend_invite(client.endpoint());
}

#[cfg(not(feature = "reach"))]
pub fn invite_spent(_: &RpcClient) {}

pub(super) async fn landed(
    client: &RpcClient,
    network: &str,
    signer: &dyn noded_client::Signer,
    op: &Op,
) -> Result<Vec<u8>, Phrase> {
    settled(client, network, signer, op)
        .await
        .map_err(Unlanded::said)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_that_moves_on_this_device_is_no_key_elsewhere() {
        let key = |byte: u8| identity::Key {
            scheme: abi::Scheme::Ed25519,
            key: vec![byte; 32],
            label: None,
            added_at: 0,
        };
        let named = |byte: u8| hex_encode(&[byte; 32]);
        let device = [named(1), named(2)];
        assert!(!elsewhere(&[key(1)], &[], &named(1)));
        let stopped_halfway = [key(1), key(2)];
        assert!(!elsewhere(&stopped_halfway, &device, &named(1)));
        assert!(elsewhere(&[key(2), key(3)], &device, &named(2)));
    }
}
