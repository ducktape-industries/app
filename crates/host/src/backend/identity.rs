//! The identity program as this app's own flows onto an account use it, on
//! top of `noded_client::identity`: mint a plain account, submit an op
//! signed by the seated key.
//! `passkey` and `join` build on it; the rail's foot and the sign-in screen
//! call it directly. A device that came to the node by an invite (`access`)
//! binds its key with the invited op, which uses the invite up.

use std::collections::{BTreeMap, BTreeSet};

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

/// The names `accounts` have, by number, as far as `ask` is answered. One identity names nothing for
/// is left out.
pub async fn names<F: Future<Output = Option<identity::Reply>>>(
    accounts: &BTreeSet<u64>,
    ask: impl Fn(identity::Query) -> F,
) -> BTreeMap<u64, String> {
    let paths: Vec<Vec<String>> = (accounts.iter())
        .map(|account| vec![account.to_string()])
        .collect();
    let limit = paths.len() as u64;
    let mut names = BTreeMap::new();
    let mut next = None;
    while names.len() < accounts.len() {
        let asked = identity::Query::LinkPreviews(store::labels::LinkPreviews {
            paths: paths.clone(),
            page: store::PageRequest::resume(next, limit),
        });
        let Some(identity::Reply::LinkPreviews(page)) = ask(asked).await else {
            break;
        };
        let named = page.items.into_iter().filter_map(|(path, name)| {
            let account = path.first()?.parse().ok()?;
            Some((account, name?))
        });
        names.extend(named);
        next = page.next;
        if next.is_none() {
            break;
        }
    }
    names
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
    use std::cell::RefCell;

    /// The numbers one ask names, and the page it goes on from.
    type Asked = (Vec<String>, Option<Vec<u8>>);

    /// The names of 15, 21 and 99 where identity's answers are `pages`, and what it was asked.
    fn named(pages: Vec<Option<store::labels::Labels>>) -> (BTreeMap<u64, String>, Vec<Asked>) {
        let pages = RefCell::new(pages.into_iter());
        let asked = RefCell::new(Vec::new());
        let ask = |ask| {
            let identity::Query::LinkPreviews(ask) = ask else {
                panic!("the accounts' own links")
            };
            (asked.borrow_mut()).push((ask.paths.concat(), ask.page.after));
            let page = pages.borrow_mut().next().flatten();
            std::future::ready(page.map(identity::Reply::LinkPreviews))
        };
        let accounts = BTreeSet::from([15, 21, 99]);
        let names = futures::executor::block_on(names(&accounts, ask));
        (names, asked.into_inner())
    }

    fn page(items: &[(u64, Option<&str>)], next: Option<&[u8]>) -> Option<store::labels::Labels> {
        let label = |(account, name): &(u64, Option<&str>)| {
            (vec![account.to_string()], name.map(str::to_owned))
        };
        Some(store::PageResponse {
            height: 1,
            items: items.iter().map(label).collect(),
            next: next.map(<[u8]>::to_vec),
        })
    }

    #[test]
    fn names_are_read_a_page_at_a_time_and_one_there_is_none_for_is_left_out() {
        let first = page(&[(15, Some("orthory"))], Some(b"on"));
        let last = page(&[(21, Some("tech")), (99, None)], None);
        let (names, asked) = named(vec![first, last]);
        let read = [(15, "orthory".to_owned()), (21, "tech".to_owned())];
        assert_eq!(names, BTreeMap::from(read));
        let accounts = ["15", "21", "99"].map(str::to_owned).to_vec();
        let asks = [(accounts.clone(), None), (accounts, Some(b"on".to_vec()))];
        assert_eq!(asked, asks);
    }

    #[test]
    fn names_read_before_an_ask_fails_are_kept() {
        let (names, asked) = named(vec![page(&[(15, Some("orthory"))], Some(b"on")), None]);
        assert_eq!(names, BTreeMap::from([(15, "orthory".to_owned())]));
        assert_eq!(asked.len(), 2);
    }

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
