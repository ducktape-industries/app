//! One thing of a network a reader keeps to, such as a task: how far along it is now, asked of its own
//! program and as that program draws it, and as last read while its network does not answer.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use ducktape_locale::Tongue;
use noded_client::Client;
use noded_client::hex::hex_encode;
use serde::{Deserialize, Serialize};
use store::progress::{Progress, ProgressAsk};

use crate::panels::{faces, files, keep_in, kept_in};
use crate::pieces::{Drawer, Look, drawn, moving};
use crate::said::linked;
use crate::{Items, Network, Own, enrolled, highlight, read, tongue};

/// A shell's folder holds these as an older build wrote them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Followed {
    pub title: String,
    pub link: String,
    /// By the frame each is for.
    pub drawn: BTreeMap<String, Look>,
    /// Its network did not answer, and this is what it said last.
    pub earlier: bool,
    #[serde(default)]
    pub highlight: Option<Own>,
}

/// What a thing is known by from now on, whether or not a panel still shows it: its network, how its program is asked,
/// and its address there.
pub(crate) fn named(network: &Network, asks: ProgressAsk, address: &str) -> String {
    let ProgressAsk { query, reply } = asks;
    format!("{} {query} {reply} {address}", network.chain)
}

struct Thing<'a> {
    chain: &'a str,
    asks: ProgressAsk,
    address: &'a str,
}

impl Thing<'_> {
    fn of(named: &str) -> Option<Thing<'_>> {
        let mut parts = named.splitn(4, ' ');
        Some(Thing {
            chain: parts.next()?,
            asks: ProgressAsk {
                query: parts.next()?.parse().ok()?,
                reply: parts.next()?.parse().ok()?,
            },
            address: parts.next()?,
        })
    }
}

/// How far along the thing `named` (`Row::follows`) is; none once its program says nothing of it, or where this device
/// is on that network no more. `languages` as in `opened`.
pub async fn followed(
    items: &dyn Items,
    folder: &Path,
    named: &str,
    languages: &str,
) -> Option<Followed> {
    let thing = Thing::of(named)?;
    let networks = enrolled(items).await.ok()?;
    let network = networks.iter().find(|kept| kept.chain == thing.chain)?;
    let whose = format!("{} {named}", network.account);
    let file = folder.join(format!("{}.thing", name_of(&whose)));
    let client = read::client(network);
    let highlight = highlight(items).await;
    let asked = read::progress(&client, network, &thing.asks, thing.address).await;
    let Ok(progress) = asked else {
        let last: Followed = kept_in(&file)?;
        return Some(Followed {
            earlier: true,
            highlight,
            ..last
        });
    };
    let spoken = tongue(items, languages).await;
    let thing = (thing.address, progress?);
    let now = shown(&client, network, folder, (spoken, highlight), thing).await;
    keep_in(folder, &file, &now);
    Some(now)
}

async fn shown(
    client: &Client,
    network: &Network,
    folder: &Path,
    (tongue, highlight): (Tongue, Option<Own>),
    (address, progress): (&str, Progress),
) -> Followed {
    let who = progress.who.into_iter().collect();
    let mut known = faces(client, network, folder, who).await;
    let who = progress.who.and_then(|who| known.get(&who));
    let looks = moving(&progress, who.map(|who| who.name.as_str()));
    let (mut accounts, mut pictures) = (BTreeSet::new(), BTreeSet::new());
    for sketch in looks.values() {
        sketch.shows(&mut accounts, &mut pictures);
    }
    accounts.retain(|account| !known.contains_key(account));
    let others = faces(client, network, folder, accounts);
    let (others, pictures) = futures::join!(others, files(client, folder, pictures));
    known.extend(others);
    let program = ducklink::parts(address).map(|(program, _)| program);
    let by = Drawer {
        chain: &network.chain,
        program: &program.unwrap_or_default(),
        tongue,
        faces: &known,
        pictures: &pictures,
    };
    Followed {
        title: progress.title,
        link: linked(&network.chain, Some(address)),
        drawn: drawn(looks, &by),
        earlier: false,
        highlight,
    }
}

fn name_of(named: &str) -> String {
    let id = blob::id_of(abi::HashKind::Sha256, named.as_bytes());
    id.map_or_else(
        |_| hex_encode(named.as_bytes()),
        |id| hex_encode(id.digest()),
    )
}
