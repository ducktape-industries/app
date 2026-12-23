//! The identity program as this app's own flows onto an account use it, on
//! top of `noded_client::identity`: mint a plain account, submit an op
//! signed by the seated key.
//! `passkey` and `join` build on it; the rail's foot and the sign-in screen
//! call it directly. A device that came to the node by an invite (`access`)
//! binds its key with the invited op, which uses the invite up.

use identity::Op;
use noded_client::identity::{Invited, node_error, rejected};
use noded_client::landing::{Landed, Landing, land};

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
) -> Result<(u64, String), String> {
    let scheme = seat.seated_scheme().map_err(|refusal| refusal.message)?;
    let invite = standing_invite(client, seat, scheme).await;
    let spends = invite.is_some();
    let seat = super::founding::Seat::new(client.clone(), seat)?;
    let made = ducktape_founding::account(&seat.node(), name, invite).await?;
    if spends {
        invite_spent(client);
    }
    Ok(made)
}

pub async fn create_seated(
    client: &RpcClient,
    seat: &NetworkSeat,
    name: &str,
) -> Result<u64, String> {
    let create = Op::Create {
        name: name.to_owned(),
        scheme: seat.seated_scheme().map_err(|refusal| refusal.message)?,
    };
    let output = submit_seated(client, seat, &create).await?;
    abi::decode::<u64>(&output).map_err(|refusal| refusal.sentence)
}

/// `noded_client::identity::account_of_key`, asked in a frame the seated
/// key (or, locked, the reader key) signs. The rail's foot reads it.
pub async fn account_of_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    key: Vec<u8>,
) -> Result<Option<(u64, String)>, String> {
    let (network, signer) = (seat.network(), seat.query_signer());
    noded_client::identity::account_of_key(client, network, key, &*signer).await
}

pub async fn keys_held(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
) -> Result<usize, String> {
    let (network, signer) = (seat.network(), seat.query_signer());
    let held = noded_client::identity::account_by_number(client, network, account, &*signer);
    Ok(held.await?.keys().len())
}

pub async fn foreign(
    client: &RpcClient,
    seat: &NetworkSeat,
    link: u64,
    account: u64,
) -> Result<Option<u64>, String> {
    let asked = identity::Query::OfForeign { link, account };
    let (network, signer) = (seat.network(), seat.query_signer());
    match noded_client::identity::ask(client, network, asked, &*signer).await? {
        identity::Reply::Number(number) => Ok(number),
        _ => Err(format!(
            "identity on {network} answered OfForeign with another reply"
        )),
    }
}

pub async fn submit_seated(
    client: &RpcClient,
    seat: &NetworkSeat,
    op: &Op,
) -> Result<Vec<u8>, String> {
    let signer = seat.seated_signer().map_err(|refusal| refusal.message)?;
    let (op, spends) = invited_op(client, seat, op.clone()).await;
    let output = landed(client, seat.network(), &signer, &op).await?;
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
    let key = super::access::invite_key(url)?;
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
    let proof = super::access::invite_signs(url, identity::INVITE_NAMESPACE, &used.preimage())?;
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
) -> Result<Vec<u8>, String> {
    let target = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| node_error(error.to_string()))?;
    let landing = Landing::new(network.as_bytes(), &target, abi::encode(op));
    let landed = land(client, signer, landing)
        .await
        .map_err(|error| node_error(error.to_string()))?;
    match landed {
        Landed::Carried { located, .. } => {
            match located.tx.receipt.map(|receipt| receipt.outcome) {
                Some(abi::Outcome::Applied { output }) => Ok(output),
                Some(abi::Outcome::Rejected(refusal)) => Err(rejected(refusal)),
                None => Err("A block carried the op, but its node keeps no receipt.".into()),
            }
        }
        Landed::Refused { refusal, .. } => Err(rejected(refusal)),
        Landed::Unknown { .. } => Err(
            "The network's answer went missing, so this may already be done. Look before you try it again."
                .into(),
        ),
        Landed::Unsigned(unsigned) => Err(unsigned.0),
    }
}
