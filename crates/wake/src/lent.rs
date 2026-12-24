//! What opens a notice said sealed here: a reader of its MLS group, lent by the view that keeps the group's
//! member (mls-keys' `lend`), which opens what is said in its epoch and signs nothing. Each is kept for the
//! account it was lent to, enrolled yet or not, until the registrar finds the device is no longer that account.
use ducktape_locale::Phrase;
use noded_client::hex::hex_encode;
use notifications_contract::Sealed;
use serde::{Deserialize, Serialize};

use crate::kept::{held, news};
use crate::{Items, Network};

/// The readers kept here: items are read by name alone, so nothing else says which there are.
const LENT: &str = "push-lent";
/// What stands where a reader was: an item is never taken away, and not every store keeps an empty one.
const TAKEN_BACK: &[u8] = b"[]";

/// A reader in that list, which it enters before it is kept and leaves once it is gone: whatever stops
/// between the two, it is still there to be taken back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Listed {
    chain: String,
    account: u64,
    group: String,
    /// This lending's own, so one that comes while the reader before it is taken back stays in the list.
    lending: u64,
}

fn reader_at(chain: &str, account: u64, group: &str) -> String {
    format!("push-lent:{chain}:{account}:{group}")
}

/// The app's: `reader` opens what is said to `account` in `group` from now on, or nothing does.
pub async fn lend(
    items: &dyn Items,
    chain: &str,
    account: u64,
    group: &[u8],
    reader: Option<Vec<u8>>,
) -> Result<(), Phrase> {
    let next = Listed {
        chain: chain.to_owned(),
        account,
        group: hex_encode(group),
        lending: rand::random(),
    };
    let same = |lent: &Listed| {
        (&lent.chain, lent.account, &lent.group) == (&next.chain, next.account, &next.group)
    };
    let Some(reader) = reader else {
        return taken_back(items, same).await;
    };
    let listed = |kept: Option<Vec<u8>>| {
        let mut all: Vec<Listed> = held(kept.as_deref());
        all.retain(|lent| !same(lent));
        all.push(next.clone());
        news(kept.as_deref(), &all)
    };
    items.change(LENT, Box::new(listed)).await?;
    put(items, &reader_at(chain, account, &next.group), &reader).await
}

/// The registrar's: what was lent to an account the device `is_no_longer` on its network opens nothing here
/// any more.
pub async fn take_back(
    items: &dyn Items,
    is_no_longer: impl Fn(&str, u64) -> bool + Send + Sync,
) -> Result<(), Phrase> {
    taken_back(items, |lent| is_no_longer(&lent.chain, lent.account)).await
}

async fn taken_back(
    items: &dyn Items,
    goes: impl Fn(&Listed) -> bool + Send + Sync,
) -> Result<(), Phrase> {
    let mut gone: Vec<Listed> = held(items.get(LENT).await?.as_deref());
    gone.retain(goes);
    if gone.is_empty() {
        return Ok(());
    }
    for lent in &gone {
        let reader = reader_at(&lent.chain, lent.account, &lent.group);
        put(items, &reader, TAKEN_BACK).await?;
    }
    let left = |kept: Option<Vec<u8>>| {
        let mut all: Vec<Listed> = held(kept.as_deref());
        all.retain(|lent| !gone.contains(lent));
        news(kept.as_deref(), &all)
    };
    items.change(LENT, Box::new(left)).await
}

async fn put(items: &dyn Items, name: &str, holds: &[u8]) -> Result<(), Phrase> {
    let put = |kept: Option<Vec<u8>>| Ok((kept.as_deref() != Some(holds)).then(|| holds.to_vec()));
    items.change(name, Box::new(put)).await
}

/// The words `sealed` holds, said by `by` as `item`; none where no reader here opens them.
pub(crate) async fn opened(
    items: &dyn Items,
    network: &Network,
    sealed: &Sealed,
    by: u64,
    item: &str,
) -> Option<String> {
    let group = hex_encode(&sealed_notice::group(sealed)?);
    let reader = reader_at(&network.chain, network.account, &group);
    let reader = items.get(&reader).await.ok()??;
    let said = sealed_notice::Said {
        network: network.network.as_bytes(),
        by,
        item,
    };
    sealed_notice::words(&reader, sealed, &said)
}
