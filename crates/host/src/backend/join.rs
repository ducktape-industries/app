//! Getting this device's key onto an account from another device, and letting another device's in:
//! core's join (`noded_client::join`) signed by the seated key, which uses up the invite the device
//! came to the node by.

use identity::{Consent, Op};
use noded_client::Signer;
use noded_client::join::{
    self, Device, Failed, Fault, Joining, Landed, Network as _, Request, Unjoined,
};

use super::identity::settled_seated;
use super::{NetworkSeat, RpcClient, guard};

/// What became of this device's request since its code was last drawn.
pub enum Next {
    /// The device is still waiting, and this is what the person may do.
    Again(Joining, Unjoined),
    /// This device is on an account: its number and name.
    Joined(u64, String),
}

pub async fn takes_codes(client: &RpcClient, seat: &NetworkSeat) -> Result<(), Unjoined> {
    join::takes_codes(&device(client, seat, &*seat.query_signer())).await
}

/// The request stands on the network from here on: whoever holds it takes it back unless it ends in a join.
pub async fn ask_to_join(client: &RpcClient, seat: &NetworkSeat) -> Result<Landed, Unjoined> {
    let key = seated(seat)?;
    Landed::ask(&device(client, seat, &key)).await
}

pub async fn found(
    client: &RpcClient,
    seat: &NetworkSeat,
    landed: Landed,
) -> Result<Joining, Unjoined> {
    let key = seated(seat)?;
    landed.found(&device(client, seat, &key)).await
}

pub async fn next(
    client: &RpcClient,
    seat: &NetworkSeat,
    mut joining: Joining,
) -> Result<Next, Unjoined> {
    let key = seated(seat)?;
    let device = device(client, seat, &key);
    let next = joining.next(&device, |consent| add_key(client, seat, consent));
    Ok(match next.await? {
        join::Next::Again(why) => Next::Again(joining, why),
        join::Next::Joined(holder) => Next::Joined(holder.account, holder.name),
    })
}

fn device<'a>(client: &'a RpcClient, seat: &'a NetworkSeat, signer: &'a dyn Signer) -> Device<'a> {
    Device {
        client,
        network: seat.network(),
        signer,
        guard: None,
    }
}

fn seated(seat: &NetworkSeat) -> Result<impl Signer + use<>, Unjoined> {
    seat.seated_signer()
        .map_err(|refusal| join::failed(refusal.0))
}

async fn add_key(
    client: &RpcClient,
    seat: &NetworkSeat,
    consent: Consent,
) -> Result<(), Fault<Failed>> {
    let scheme = seat.seated_scheme();
    let add = Op::AddKey {
        scheme: scheme.map_err(|refusal| Fault::Failed(Failed::Said(refusal.0)))?,
        label: Some(crate::contract::os().facts().device_label.into()),
        consent,
    };
    settled_seated(client, seat, &add).await?;
    Ok(())
}

pub async fn stop_asking(
    client: &RpcClient,
    seat: &NetworkSeat,
    request: u64,
) -> Result<(), Unjoined> {
    let key = seated(seat)?;
    Ok(device(client, seat, &key).stop_asking(request).await?)
}

pub async fn find_request(
    client: &RpcClient,
    seat: &NetworkSeat,
    code: &str,
) -> Result<Request, Unjoined> {
    Request::find(&device(client, seat, &*seat.query_signer()), code).await
}

/// This device (seated, on `account`) consents to `request`'s key joining, by a guard of the account where it has one.
pub async fn approve(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    request: &Request,
) -> Result<(), Unjoined> {
    let key = seated(seat)?;
    let why = phrase!(let_a_device_into_your_account);
    let guard = guard::of_the_person(client, seat, account, &why).await;
    let guard = guard.map_err(join::failed)?;
    let device = Device {
        guard: guard.as_deref(),
        ..device(client, seat, &key)
    };
    request.approve(&device, account).await
}

pub async fn let_in(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    request: &Request,
) -> Result<(), Unjoined> {
    let signer = seat.query_signer();
    request
        .let_in(&device(client, seat, &*signer), account)
        .await
}
