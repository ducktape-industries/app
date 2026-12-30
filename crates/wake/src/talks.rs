//! The conversations with something unread here. The app says how far it was told of notices, what of that
//! stands unread (`stand`) and what a push it was handed said is over (`over`), and a push's handler what
//! came after (`heard`), each in an item of its own: a system may hand an end to the app and a notice to its
//! handler, as iOS does. Both keep numbers alone: what one says is read from its network as it is shown, and
//! kept, as last read, in a third, which holds nothing of a network once this device has left it. Each says
//! whose it is, so another account this device becomes there is shown none of it.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ducktape_locale::{Phrase, Tongue};
use futures::future::join_all;
use noded_client::Client;
use push_role::{Opened, Says, What};
use rt::time::{SystemTime, UNIX_EPOCH};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::kept::{held, news};
use crate::panels::{Faces, Row, Shown, UNREAD, faces};
use crate::said::Voice;
use crate::{Items, Kind, Network, Woken, read, voice, worded};

/// The newest unread notice of a conversation, by its number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    /// The conversation as a notice's `Woken::group` names it.
    pub place: String,
    pub change: u64,
    /// In Unix seconds.
    pub at: i64,
}

/// What is kept for the one account this device is on a network.
#[derive(Default, Serialize, Deserialize)]
struct Of<T> {
    account: u64,
    keeps: T,
}

impl<T: Default + DeserializeOwned> Of<T> {
    fn read(kept: Option<&[u8]>, account: u64) -> T {
        let of: Of<T> = held(kept);
        match of.account == account {
            true => of.keeps,
            false => T::default(),
        }
    }

    async fn at(items: &dyn Items, name: &str, account: u64) -> T {
        let kept = items.get(name).await.ok().flatten();
        Of::read(kept.as_deref(), account)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Standing {
    /// The newest notice the app was told of.
    through: u64,
    talks: Vec<Talk>,
    /// What a push said is over before the app was told so, of `talks` and of what came after `through`.
    over: BTreeSet<u64>,
}

/// What the conversations of every network said as they were last read.
const TOLD: &str = "talks-told";

fn standing_at(chain: &str) -> String {
    format!("talks-standing:{chain}")
}

fn since_at(chain: &str) -> String {
    format!("talks-since:{chain}")
}

/// The newest notice of each conversation of one network, by its number, as it was read.
type Read = BTreeMap<u64, Row>;

/// What was read of each network, by its chain.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Told(BTreeMap<String, Of<Read>>);

impl Told {
    pub(crate) async fn last(items: &dyn Items) -> Told {
        held(items.get(TOLD).await.ok().flatten().as_deref())
    }

    fn of(&self, network: &Network) -> Option<&Read> {
        let told = self.0.get(&network.chain)?;
        (told.account == network.account).then_some(&told.keeps)
    }
}

/// The widgets': what was `read` now of each of `networks` that was asked. They are all this device is on.
pub(crate) async fn tell(items: &dyn Items, networks: &[Network], read: Vec<Option<Read>>) {
    let told = |kept: Option<Vec<u8>>| {
        let Told(mut before) = held(kept.as_deref());
        let now = networks.iter().zip(read).filter_map(|(network, read)| {
            let account = network.account;
            let told = match read {
                Some(keeps) => Of { account, keeps },
                None => before.remove(&network.chain)?,
            };
            Some((network.chain.clone(), told))
        });
        news(kept.as_deref(), &Told(now.collect()))
    };
    if let Err(error) = items.change(TOLD, Box::new(told)).await {
        let error = error.english();
        tracing::warn!(target: "ducktape::wake", %error, "what stands unread is not kept as it was read");
    }
}

/// The app's: `talks` are those of `network` with something unread among every notice up to `through`.
pub async fn stand(
    items: &dyn Items,
    network: &Network,
    through: u64,
    talks: Vec<Talk>,
) -> Result<(), Phrase> {
    let stands = |standing: Standing| {
        let mut over = standing.over;
        let still = |over: &u64| talks.iter().any(|talk| talk.change == *over);
        over.retain(|over| *over > through || still(over));
        Standing {
            through,
            talks,
            over,
        }
    };
    change(items, &standing_at(&network.chain), network.account, stands).await
}

/// The app's: a push said the notice `added` is over.
pub(crate) async fn over(items: &dyn Items, network: &Network, added: u64) -> Result<(), Phrase> {
    let over = |mut standing: Standing| {
        standing.over.insert(added);
        standing
    };
    change(items, &standing_at(&network.chain), network.account, over).await
}

/// Makes `next` of what the item `name` keeps for `account`.
async fn change<T: Default + Serialize + DeserializeOwned>(
    items: &dyn Items,
    name: &str,
    account: u64,
    next: impl FnOnce(T) -> T + Send,
) -> Result<(), Phrase> {
    let changed = |kept: Option<Vec<u8>>| {
        let keeps = next(Of::read(kept.as_deref(), account));
        news(kept.as_deref(), &Of { account, keeps })
    };
    items.change(name, Box::new(changed)).await
}

/// The handler's: a push `opened` to `said`.
pub(crate) async fn heard(
    items: &dyn Items,
    network: &Network,
    opened: &Opened,
    said: &Woken,
) -> Result<(), Phrase> {
    let Opened::Told {
        change: came,
        what: What::Notice,
        ..
    } = opened
    else {
        return Ok(());
    };
    if said.kind == Kind::Over || said.group.is_empty() || said.by.is_empty() {
        return Ok(());
    }
    let at = SystemTime::now().duration_since(UNIX_EPOCH);
    let came = Talk {
        place: said.group.clone(),
        change: *came,
        at: at.map_or(0, |at| at.as_secs() as i64),
    };
    let through = through(items, network).await;
    let moved = |mut since: Vec<Talk>| {
        since.retain(|talk| talk.change > through && talk.place != came.place);
        since.push(came);
        since
    };
    change(items, &since_at(&network.chain), network.account, moved).await
}

/// How far the app was told of the notices of `network`.
pub(crate) async fn through(items: &dyn Items, network: &Network) -> u64 {
    let standing: Standing = Of::at(items, &standing_at(&network.chain), network.account).await;
    standing.through
}

/// Each conversation of `network` with something unread, the newest first.
async fn unread(items: &dyn Items, network: &Network) -> Vec<Talk> {
    let (chain, account) = (&network.chain, network.account);
    let standing: Standing = Of::at(items, &standing_at(chain), account).await;
    let since: Vec<Talk> = Of::at(items, &since_at(chain), account).await;
    let came = since.into_iter();
    let came = came.filter(|talk| talk.change > standing.through);
    let stands = standing.talks.into_iter().chain(came);
    let mut newest: BTreeMap<String, Talk> = BTreeMap::new();
    for talk in stands.filter(|talk| !standing.over.contains(&talk.change)) {
        newest.insert(talk.place.clone(), talk);
    }
    let mut newest: Vec<Talk> = newest.into_values().collect();
    newest.sort_by_key(|talk| std::cmp::Reverse((talk.at, talk.change)));
    newest
}

/// The conversations of `network` with something unread, each by its newest notice in the words `client`'s network gives
/// it now, or where none is asked or it does not answer, in those it `last` gave; and beside them those words.
pub(crate) async fn shown(
    items: &dyn Items,
    network: &Network,
    client: Option<&Client>,
    folder: &Path,
    tongue: Tongue,
    rows: u8,
    last: &Told,
) -> (Shown, Option<Read>) {
    let talks = unread(items, network).await;
    let first = &talks[..talks.len().min(rows.into())];
    let last = last.of(network);
    let (said, faces) = match client {
        Some(client) => said(items, network, client, folder, tongue, first).await,
        None => (first.iter().map(|_| None).collect(), Faces::new()),
    };
    let mut count = talks.len();
    let mut earlier = false;
    let mut read = Read::new();
    let mut shown = Vec::new();
    for (talk, said) in first.iter().zip(said) {
        let row = match said {
            Some(said) if said.kind == Kind::Over => {
                count -= 1;
                continue;
            }
            Some(said) => Some(row(talk, said, &faces)),
            None => {
                earlier |= client.is_some();
                last.and_then(|last| last.get(&talk.change)).cloned()
            }
        };
        if let Some(row) = row {
            read.insert(talk.change, row.clone());
            shown.push(row);
        }
    }
    let shown = Shown {
        id: format!("{}//{UNREAD}", network.chain),
        about: UNREAD.into(),
        network: network.network.clone(),
        room: "wide".into(),
        count: count.to_string(),
        earlier,
        rows: shown,
        ..Shown::default()
    };
    (shown, client.is_some().then_some(read))
}

/// What each of `talks` says now, none for one its network does not answer, and the faces of those who said them.
async fn said(
    items: &dyn Items,
    network: &Network,
    client: &Client,
    folder: &Path,
    tongue: Tongue,
    talks: &[Talk],
) -> (Vec<Option<Woken>>, Faces) {
    let voice: &Voice = &voice(items, network, tongue).await;
    let said = talks.iter().map(|talk| async move {
        let told = read::asked(client, network, talk.change).await.ok()?;
        Some(worded(items, network, talk.change, told.and_then(Says::of), voice).await)
    });
    let said = join_all(said).await;
    let by = said
        .iter()
        .flatten()
        .filter_map(|said| said.by.parse().ok());
    let faces = faces(client, network, folder, by.collect()).await;
    (said, faces)
}

fn row(talk: &Talk, said: Woken, faces: &Faces) -> Row {
    let by = said.by.parse().ok();
    let text = match said.text.is_empty() {
        true => said.body.as_str().to_owned(),
        false => said.text,
    };
    Row {
        who: by.and_then(|by: u64| faces.get(&by).cloned()),
        text,
        aside: said.room,
        link: said.link,
        at: Some(talk.at as f64),
        ..Row::default()
    }
}
