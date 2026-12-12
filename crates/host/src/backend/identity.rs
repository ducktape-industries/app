//! The identity program as this app's own flows onto an account use it, on
//! top of `noded_client::identity`: mint a plain account, submit an op
//! signed by the seated key.
//! `passkey` and `join` build on it; the rail's foot and the sign-in screen
//! call it directly.

use identity::Op;
use noded_client::identity::{node_error, rejected};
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
    let seat = super::founding::Seat::new(client.clone(), seat)?;
    ducktape_founding::account(&seat.node(), name).await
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

pub async fn answering_agents(
    client: &RpcClient,
    seat: &NetworkSeat,
    reader: u64,
) -> Result<Vec<super::AnsweringAgent>, String> {
    let (network, signer) = (seat.network(), seat.query_signer());
    let mut accounts = Vec::new();
    let mut after = None;
    loop {
        let page = identity::PageRequest { after, limit: None };
        let asked = identity::Query::List { page };
        let identity::Reply::Accounts(read) =
            noded_client::identity::ask(client, network, asked, &*signer).await?
        else {
            return Err(format!(
                "identity on {network} answered List with another reply"
            ));
        };
        accounts.extend(read.items);
        let Some(next) = read.next else {
            break;
        };
        after = Some(next);
    }
    let mut narrowed = Vec::new();
    let mut after = None;
    loop {
        let page = identity::PageRequest { after, limit: None };
        let asked = identity::Query::Narrowed { page };
        let identity::Reply::Narrowed(read) =
            noded_client::identity::ask(client, network, asked, &*signer).await?
        else {
            return Err(format!(
                "identity on {network} answered Narrowed with another reply"
            ));
        };
        narrowed.extend(read.items);
        let Some(next) = read.next else {
            break;
        };
        after = Some(next);
    }
    Ok(super::answering(&accounts, &narrowed, reader))
}

pub async fn submit_seated(
    client: &RpcClient,
    seat: &NetworkSeat,
    op: &Op,
) -> Result<Vec<u8>, String> {
    let signer = seat.seated_signer().map_err(|refusal| refusal.message)?;
    landed(client, seat.network(), &signer, op).await
}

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
        Landed::Unsigned(unsigned) => Err(unsigned.0),
    }
}
