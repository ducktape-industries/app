//! What the device keeps to be woken: a row per network it enrolled with, what was read here, and what the app speaks,
//! draws in and calls each network. An item is the app's, or the push handler's (`push-seen`, some of `talks`), which is
//! another process or worker. It changes only in its turn (`Items::change`), since several of either may run at once.
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, PoisonError};

use ducktape_locale::{Phrase, Tongue};
use noded_client::hex::{hex_decode, hex_encode};
use push_role::Holder;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::Own;

const NETWORKS: &str = "push-networks";
/// Where an app that knew no letter kept what it enrolled with.
const LOCATED: &str = "push-wakes";
/// The language the app speaks, by its tag.
const SPOKEN: &str = "push-tongue";
const DRAWN_IN: &str = "push-highlight";
/// The name a notice says it came from, by its network's chain.
const CALLED: &str = "push-names";
/// Chains with a logo item. Only the app reads this list: a notice reads just its own network's item.
const WORN: &str = "push-logos";
const NONE: &[u8] = b"[]";

/// What an item holds after a change of what it held; none to leave it as it is.
pub type Change<'a> =
    Box<dyn FnOnce(Option<Vec<u8>>) -> Result<Option<Vec<u8>>, Phrase> + Send + 'a>;

/// What this device keeps, by name.
pub trait Items: Send + Sync {
    fn get<'a>(&'a self, name: &'a str) -> rt::Fut<'a, Result<Option<Vec<u8>>, Phrase>>;

    /// Makes `change` of what `name` holds, with no other change of it between that read and this
    /// write, whichever of the item's writers makes one. Kept once it answers.
    fn change<'a>(&'a self, name: &'a str, change: Change<'a>) -> rt::Fut<'a, Result<(), Phrase>>;
}

/// A store that answers at once, each of whose items one process writes.
pub trait Store: Send + Sync {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase>;
    fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase>;
}

/// A `Store` whose changes this process makes one at a time.
#[derive(Default)]
pub struct OneByOne<S> {
    pub store: S,
    one: Mutex<()>,
}

impl<S> OneByOne<S> {
    pub const fn new(store: S) -> Self {
        Self {
            store,
            one: Mutex::new(()),
        }
    }
}

impl<S: Store> OneByOne<S> {
    fn changed(&self, name: &str, change: Change<'_>) -> Result<(), Phrase> {
        let _one = self.one.lock().unwrap_or_else(PoisonError::into_inner);
        match change(self.store.get(name)?)? {
            Some(next) => self.store.set(name, &next),
            None => Ok(()),
        }
    }
}

impl<S: Store> Items for OneByOne<S> {
    fn get<'a>(&'a self, name: &'a str) -> rt::Fut<'a, Result<Option<Vec<u8>>, Phrase>> {
        Box::pin(std::future::ready(self.store.get(name)))
    }

    fn change<'a>(&'a self, name: &'a str, change: Change<'a>) -> rt::Fut<'a, Result<(), Phrase>> {
        Box::pin(std::future::ready(self.changed(name, change)))
    }
}

/// A network this device enrolls with, kept before it hears of the seeds. An app installed later
/// reads the rows kept here, so a field added has a default, and one row this build does not read
/// hides no other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Network {
    pub chain: String,
    /// The network's name, which its frames are signed under.
    pub network: String,
    pub url: String,
    pub account: u64,
    /// The key it enrolled with, hex, and the keyring that holds it.
    pub key: String,
    pub keyring: String,
    pub generation: u64,
    /// The seed that opens what its sender seals.
    pub letters: [u8; 32],
    /// The seed of the key its notices are read with.
    pub reader: [u8; 32],
    /// None until an enrollment was sealed for it.
    #[serde(default)]
    pub sealed: Option<Sealing>,
}

/// The enrollment handed to a network: the bytes it keeps, and what they were sealed for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sealing {
    pub digest: String,
    pub made_for: String,
}

impl Network {
    pub(crate) fn holder(&self) -> Option<Holder> {
        Some(Holder {
            network: self.network.as_bytes().to_vec(),
            account: self.account,
            key: hex_decode(&self.key).ok()?,
            generation: self.generation,
        })
    }
}

/// A network as that app kept it. Its seeds go on, so the reader key it put on the account stays the
/// one this device reads with, and a push sealed to it is still this device's.
#[derive(Deserialize)]
struct Located {
    url: String,
    network: String,
    chain: String,
    account: u64,
    key: Vec<u8>,
    generation: u64,
    locator: [u8; 32],
    reader: [u8; 32],
}

impl From<Located> for Network {
    fn from(row: Located) -> Self {
        Network {
            chain: row.chain,
            network: row.network,
            url: row.url,
            account: row.account,
            key: hex_encode(&row.key),
            keyring: String::new(),
            generation: row.generation,
            letters: row.locator,
            reader: row.reader,
            sealed: None,
        }
    }
}

fn unwritten(error: serde_json::Error) -> Phrase {
    phrase!(what_this_device_keeps_for, error)
}

fn rows<T: DeserializeOwned>(kept: &[u8]) -> Vec<T> {
    let rows: Vec<serde_json::Value> = serde_json::from_slice(kept).unwrap_or_default();
    rows.into_iter()
        .filter_map(|row| serde_json::from_value(row).ok())
        .collect()
}

async fn located(items: &dyn Items) -> Result<Vec<Network>, Phrase> {
    let kept = items.get(LOCATED).await?.unwrap_or_default();
    let located: Vec<Located> = rows(&kept);
    Ok(located.into_iter().map(Network::from).collect())
}

pub async fn enrolled(items: &dyn Items) -> Result<Vec<Network>, Phrase> {
    match items.get(NETWORKS).await? {
        Some(kept) => Ok(rows(&kept)),
        None => located(items).await,
    }
}

/// The bytes of `next`; none where `kept` holds them already.
pub(crate) fn news(kept: Option<&[u8]>, next: &impl Serialize) -> Result<Option<Vec<u8>>, Phrase> {
    let next = serde_json::to_vec(next).map_err(unwritten)?;
    Ok((kept != Some(next.as_slice())).then_some(next))
}

/// Makes `change` of the rows kept in its turn, those an app that knew no letter kept among them, which
/// then holds them no more.
async fn change_rows(
    items: &dyn Items,
    change: impl FnOnce(&mut Vec<Network>) + Send,
) -> Result<(), Phrase> {
    let located = located(items).await?;
    let changed = |kept: Option<Vec<u8>>| {
        let mut networks = kept.as_deref().map_or(located, rows);
        change(&mut networks);
        news(kept.as_deref(), &networks)
    };
    items.change(NETWORKS, Box::new(changed)).await?;
    let emptied = |kept: Option<Vec<u8>>| {
        let holds = kept.is_some_and(|kept| kept != NONE);
        Ok(holds.then(|| NONE.to_vec()))
    };
    items.change(LOCATED, Box::new(emptied)).await
}

/// Keeps what `made` makes of `chain`'s row, none where there is none yet, and answers it. It is made of
/// the row as it stands then: a seed another tab kept a moment before is the one to go on with, for each
/// may have told the network of its own.
pub async fn keep(
    items: &dyn Items,
    chain: &str,
    made: impl FnOnce(Option<Network>) -> Network + Send,
) -> Result<Network, Phrase> {
    let mut kept = None;
    change_rows(items, |networks| {
        let row = networks.iter().find(|row| row.chain == chain).cloned();
        let next = made(row.clone());
        if row.as_ref() != Some(&next) {
            networks.retain(|row| row.chain != chain);
            networks.push(next.clone());
        }
        kept = Some(next);
    })
    .await?;
    kept.ok_or(phrase!(this_devices_store_made_no))
}

pub async fn without(items: &dyn Items, chain: &str) -> Result<(), Phrase> {
    change_rows(items, |networks| {
        networks.retain(|kept| kept.chain != chain)
    })
    .await
}

/// The app's: it speaks `tongue` now, and so does every push that comes while it is closed.
pub async fn speaks(items: &dyn Items, tongue: Tongue) -> Result<(), Phrase> {
    let tag = tongue.language().as_bytes();
    let spoken = |kept: Option<Vec<u8>>| Ok((kept.as_deref() != Some(tag)).then(|| tag.to_vec()));
    items.change(SPOKEN, Box::new(spoken)).await
}

pub async fn tongue(items: &dyn Items, languages: &str) -> Tongue {
    let spoken = items.get(SPOKEN).await.ok().flatten().unwrap_or_default();
    let spoken = std::str::from_utf8(&spoken).unwrap_or_default();
    Tongue::among(std::iter::once(spoken).chain(languages.split(',')))
}

pub async fn draws_in(items: &dyn Items, highlight: Own) -> Result<(), Phrase> {
    let drawn_in = |kept: Option<Vec<u8>>| news(kept.as_deref(), &highlight);
    items.change(DRAWN_IN, Box::new(drawn_in)).await
}

pub async fn highlight(items: &dyn Items) -> Option<Own> {
    let kept = items.get(DRAWN_IN).await.ok().flatten()?;
    serde_json::from_slice(&kept).ok()
}

/// The app's: `names` are what it calls its networks beside their notices, by chain, and so does every
/// push that comes while it is closed. A network it does not name is not told apart there.
pub async fn calls(items: &dyn Items, names: &BTreeMap<String, String>) -> Result<(), Phrase> {
    let called = |kept: Option<Vec<u8>>| news(kept.as_deref(), names);
    items.change(CALLED, Box::new(called)).await
}

pub(crate) async fn called(items: &dyn Items, chain: &str) -> Option<String> {
    let kept = items.get(CALLED).await.ok().flatten();
    let mut names: BTreeMap<String, String> = held(kept.as_deref());
    names.remove(chain)
}

fn logo_of(chain: &str) -> String {
    format!("push-logo/{chain}")
}

/// A PNG in base64 per network. Only the app writes these, one list after another. Clear a logo before forgetting
/// its chain, and remember a chain before keeping its logo, so a restart never leaves a picture nobody knows of.
/// None keeps what stands: the picture hasn't moved or the app is still reading it.
pub async fn wears(
    items: &dyn Items,
    logos: &BTreeMap<String, Option<String>>,
) -> Result<(), Phrase> {
    let before: BTreeSet<String> = held(items.get(WORN).await?.as_deref());
    let now: BTreeSet<_> = logos.keys().cloned().collect();
    for chain in before.difference(&now) {
        keep_logo(items, chain, "").await?;
    }
    let listed = |kept: Option<Vec<u8>>| news(kept.as_deref(), &now);
    items.change(WORN, Box::new(listed)).await?;
    for (chain, logo) in logos {
        if let Some(logo) = logo {
            keep_logo(items, chain, logo).await?;
        }
    }
    Ok(())
}

async fn keep_logo(items: &dyn Items, chain: &str, logo: &str) -> Result<(), Phrase> {
    let put = |kept: Option<Vec<u8>>| news(kept.as_deref(), &logo);
    items.change(&logo_of(chain), Box::new(put)).await
}

pub(crate) async fn worn(items: &dyn Items, chain: &str) -> Option<String> {
    let kept = items.get(&logo_of(chain)).await.ok()??;
    let logo: String = serde_json::from_slice(&kept).ok()?;
    (!logo.is_empty()).then_some(logo)
}

/// The row of the notice or ring `id` names, and its number there.
pub async fn item_of(items: &dyn Items, id: &str) -> Option<(Network, u64)> {
    let (chain, change) = id.rsplit_once('/')?;
    let change = change.parse().ok()?;
    let networks = enrolled(items).await.ok()?;
    let network = networks.into_iter().find(|kept| kept.chain == chain)?;
    Some((network, change))
}

#[derive(Default, Serialize, Deserialize)]
struct Seen {
    newest: u64,
    unread: BTreeSet<u64>,
}

fn seen_at(chain: &str) -> String {
    format!("push-seen:{chain}")
}

fn read_at(chain: &str) -> String {
    format!("push-read:{chain}")
}

pub(crate) fn held<T: DeserializeOwned + Default>(kept: Option<&[u8]>) -> T {
    kept.and_then(|kept| serde_json::from_slice(kept).ok())
        .unwrap_or_default()
}

async fn seen(items: &dyn Items, chain: &str) -> Result<Seen, Phrase> {
    Ok(held(items.get(&seen_at(chain)).await?.as_deref()))
}

async fn read_since(items: &dyn Items, chain: &str) -> BTreeSet<u64> {
    let kept = items.get(&read_at(chain)).await.ok().flatten();
    held(kept.as_deref())
}

async fn move_seen(
    items: &dyn Items,
    chain: &str,
    moved: impl FnOnce(&mut Seen) + Send,
) -> Result<(), Phrase> {
    let since = read_since(items, chain).await;
    let change = |kept: Option<Vec<u8>>| {
        let mut now: Seen = held(kept.as_deref());
        now.unread.retain(|change| !since.contains(change));
        moved(&mut now);
        news(kept.as_deref(), &now)
    };
    items.change(&seen_at(chain), Box::new(change)).await
}

/// The handler's: `change` came, and stands unread until its words are.
pub(crate) async fn arrived(items: &dyn Items, chain: &str, change: u64) -> Result<(), Phrase> {
    move_seen(items, chain, |seen| {
        seen.newest = seen.newest.max(change);
        seen.unread.insert(change);
    })
    .await
}

/// The handler's: `change` was read as it came.
pub(crate) async fn words_read(items: &dyn Items, chain: &str, change: u64) -> Result<(), Phrase> {
    move_seen(items, chain, |seen| {
        seen.unread.remove(&change);
    })
    .await
}

/// The app's: `change`, which no handler read, was read now. Those the handler took in go, by what it
/// held after they were read here, so one another tab read meanwhile stays.
pub(crate) async fn read_later(items: &dyn Items, chain: &str, change: u64) -> Result<(), Phrase> {
    let mut gone = read_since(items, chain).await;
    let still = seen(items, chain).await?.unread;
    gone.retain(|read| !still.contains(read));
    let read = |kept: Option<Vec<u8>>| {
        let mut since: BTreeSet<u64> = held(kept.as_deref());
        since.retain(|read| !gone.contains(read));
        since.insert(change);
        news(kept.as_deref(), &since)
    };
    items.change(&read_at(chain), Box::new(read)).await
}

/// The notices of `chain` that came here and that nothing here has read.
pub async fn unread(items: &dyn Items, chain: &str) -> BTreeSet<u64> {
    let since = read_since(items, chain).await;
    let seen = seen(items, chain).await.unwrap_or_default();
    seen.unread
        .into_iter()
        .filter(|change| !since.contains(change))
        .collect()
}

/// How far this device received the notices of `chain`: every one that came up to here was read.
pub async fn received(items: &dyn Items, chain: &str) -> u64 {
    let newest = seen(items, chain).await.unwrap_or_default().newest;
    match unread(items, chain).await.first() {
        Some(first) => first.saturating_sub(1),
        None => newest,
    }
}
