//! Getting this device's key onto an account from another device. Identity's
//! `AddKey` is signed by the key joining and consented to by a key already
//! on the account, of any scheme; so any of the account's keys can let a
//! new one in: `noded_client::join`, signed by the seated key, through the
//! auth page's relay. The new device shows a short code, the person types
//! it on a device already on the account, compares a fingerprint, and
//! approves. (The desktop's other way in, a recovery key, is the desktop
//! shell's `backend/recovery.rs`.)

use ducktape_locale::{Phrase, phrase};
use noded_client::join::{self, Request};

use super::identity::{invite_spent, standing_invite};
use super::{NetworkSeat, RpcClient, auth_page};

/// How long the relay holds a request, and so how long a code is waited
/// on: five minutes (the auth page says so).
pub const JOIN_WAIT: std::time::Duration = std::time::Duration::from_secs(300);

/// Puts this device's (seated) key up under `code`, waits for a device on
/// the account to consent, and joins with that consent; a code nobody
/// approved in [`JOIN_WAIT`] has run out.
pub async fn join_from_device(
    client: &RpcClient,
    seat: &NetworkSeat,
    code: &str,
) -> Result<(), Phrase> {
    let network = seat.network();
    let key = seat.seated_signer().map_err(|refusal| refusal.0)?;
    let label = crate::contract::os().facts().device_label;
    let relay = auth_page();
    let scheme = seat.seated_scheme().map_err(|refusal| refusal.0)?;
    let invite = standing_invite(client, seat, scheme).await;
    let spends = invite.is_some();
    let joining = join::join_from_device(client, &relay, network, code, &key, label, invite);
    rt::time::timeout(JOIN_WAIT, joining)
        .await
        .unwrap_or_else(|_| {
            Err(phrase(
                "This code ran out. Make a new one.",
                "코드가 만료됐습니다. 새로 만드세요.",
            ))
        })?;
    if spends {
        invite_spent(client);
    }
    Ok(())
}

/// The request a new device put up under `code`, on the auth page's relay.
pub async fn find_request(client: &RpcClient, code: &str) -> Result<Request, Phrase> {
    join::find_request(client, &auth_page(), code).await
}

/// This device (seated, on `account`) consents to `request`'s key joining.
pub async fn approve(
    client: &RpcClient,
    seat: &NetworkSeat,
    account: u64,
    code: &str,
    request: &Request,
) -> Result<(), Phrase> {
    let key = seat.seated_signer().map_err(|refusal| refusal.0)?;
    let network = seat.network();
    join::approve(client, &auth_page(), network, account, code, request, &key).await
}
