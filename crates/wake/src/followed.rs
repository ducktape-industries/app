//! One thing of a network a reader keeps to, such as a task: how far along it is now, asked of its own
//! program, and as last read while its network does not answer.
use std::path::Path;

use abi::open::Open;
use noded_client::hex::hex_encode;
use serde::{Deserialize, Serialize};
use store::progress::{Progress, ProgressAsk};

use crate::card::{Drawn, told};
use crate::panels::{Face, faces, keep_in, kept_in};
use crate::{Items, Network, enrolled, read};

#[derive(Debug, PartialEq, Serialize)]
pub struct Followed {
    #[serde(flatten)]
    pub drawn: Drawn,
    pub face: Option<Face>,
    /// Its network did not answer, and this is what it said last.
    pub earlier: bool,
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

#[derive(Serialize, Deserialize)]
struct Last {
    /// As its program answered it.
    progress: Vec<u8>,
    face: Option<Face>,
}

/// How far along the thing `named` (`Row::follows`) is; none once its program says nothing of it, or where this device
/// is on that network no more.
pub async fn followed(items: &dyn Items, folder: &Path, named: &str) -> Option<Followed> {
    let thing = Thing::of(named)?;
    let networks = enrolled(items).await.ok()?;
    let network = networks.iter().find(|kept| kept.chain == thing.chain)?;
    let whose = format!("{} {named}", network.account);
    let file = folder.join(format!("{}.thing", name_of(&whose)));
    let client = read::client(network);
    let asked = read::progress(&client, network, &thing.asks, thing.address).await;
    let (last, earlier) = match asked {
        Ok(progress) => {
            let progress = progress?;
            let who = progress.who.into_iter().collect();
            let faces = faces(&client, network, folder, who).await;
            let last = Last {
                progress: abi::encode(&Open::of(&progress)),
                face: faces.into_values().next(),
            };
            keep_in(folder, &file, &last);
            (last, false)
        }
        Err(_) => (kept_in::<Last>(&file)?, true),
    };
    let progress: Progress = abi::decode::<Open<Progress>>(&last.progress).ok()?.read()?;
    let link = ducklink::on_chain(thing.chain, thing.address).unwrap_or_default();
    Some(Followed {
        drawn: told(progress, None, link),
        face: last.face,
        earlier,
    })
}

fn name_of(named: &str) -> String {
    let id = blob::id_of(abi::HashKind::Sha256, named.as_bytes());
    id.map_or_else(
        |_| hex_encode(named.as_bytes()),
        |id| hex_encode(id.digest()),
    )
}
