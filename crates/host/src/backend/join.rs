//! Getting this device's key onto an account from another device, and letting another device's in:
//! `noded_client::join` signed by the seated key, using up the invite the device came to the node by.

use ducktape_locale::Phrase;
use identity::{Consent, Op};
use noded_client::Signer;
use noded_client::join::{self, Heard, Joining, Request, Unjoined};

use super::identity::submit_seated;
use super::{NetworkSeat, RpcClient};

/// What became of this device's request since its code was last drawn.
pub enum Next {
    /// The device is still waiting, and this is what the person may do.
    Again(Joining, Unjoined),
    /// This device is on an account: its number and name.
    Joined(u64, String),
}

pub async fn takes_codes(client: &RpcClient, seat: &NetworkSeat) -> Result<(), Unjoined> {
    join::takes_codes(client, seat.network(), &*seat.query_signer()).await
}

pub async fn ask_to_join(client: &RpcClient, seat: &NetworkSeat) -> Result<Joining, Unjoined> {
    let key = seated(seat)?;
    join::ask_to_join(client, seat.network(), &key).await
}

pub async fn next(
    client: &RpcClient,
    seat: &NetworkSeat,
    mut joining: Joining,
) -> Result<Next, Unjoined> {
    let key = seated(seat)?;
    loop {
        match joining.heard(client, seat.network(), &key).await? {
            Heard::Consent(consent) => {
                let account = consent.account;
                if let Err(why) = add_key(client, seat, consent).await {
                    return Ok(Next::Again(joining, Unjoined::Refused(account, why)));
                }
            }
            Heard::Unopened => return Ok(Next::Again(joining, Unjoined::Unopened)),
            Heard::Joined(number, name) => return Ok(Next::Joined(number, name)),
        }
    }
}

fn seated(seat: &NetworkSeat) -> Result<impl Signer + use<>, Unjoined> {
    seat.seated_signer()
        .map_err(|refusal| Unjoined::Failed(refusal.0))
}

async fn add_key(client: &RpcClient, seat: &NetworkSeat, consent: Consent) -> Result<(), Phrase> {
    let add = Op::AddKey {
        scheme: seat.seated_scheme().map_err(|refusal| refusal.0)?,
        label: Some(crate::contract::os().facts().device_label.into()),
        consent,
    };
    submit_seated(client, seat, &add).await.map(drop)
}

pub async fn stop_asking(
    client: &RpcClient,
    seat: &NetworkSeat,
    request: u64,
) -> Result<(), Unjoined> {
    let key = seated(seat)?;
    join::stop_asking(client, seat.network(), request, &key).await
}

pub async fn find_request(
    client: &RpcClient,
    seat: &NetworkSeat,
    code: &str,
) -> Result<Request, Unjoined> {
    join::find_request(client, seat.network(), code, &*seat.query_signer()).await
}

/// This device (seated, on `account`) consents to `request`'s key joining.
pub async fn approve(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    request: &Request,
) -> Result<(), Unjoined> {
    let key = seated(seat)?;
    join::approve(client, seat.network(), account, request, &key).await
}

pub async fn let_in(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    request: &Request,
) -> Result<(), Unjoined> {
    let signer = seat.query_signer();
    join::let_in(client, seat.network(), account, request, &*signer).await
}
