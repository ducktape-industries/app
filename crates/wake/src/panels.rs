//! What stands for this device's accounts at a glance, for a shell to show with the app closed: the
//! panels each enrolled network's programs make, read with the reader key kept for it, and kept in the
//! shell's folder as last read, for while that network does not answer.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use abi::ProgramId;
use ducktape_locale::{Phrase, Tongue};
use futures::future::join_all;
use noded_client::Client;
use noded_client::hex::hex_encode;
use notifications_contract::{Panel, PanelMark, PanelRoom, PanelRow};
use serde::{Deserialize, Serialize};

use crate::read::{self, Who};
use crate::said::linked;
use crate::{Items, Network, enrolled, pictures};

/// Whether this device is on a network, as far as the rows kept for it say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Joined {
    Yes,
    No,
    /// The rows were refused, as before a phone's first unlock.
    Unread,
}

/// Every text is empty where there is none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Glance {
    pub joined: Joined,
    pub panels: Vec<Shown>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    pub id: String,
    pub network: String,
    pub title: String,
    pub room: String,
    pub count: String,
    pub link: String,
    #[serde(default)]
    pub earlier: bool,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub who: Option<Face>,
    pub text: String,
    pub mark: String,
    pub link: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Face {
    pub name: String,
    pub picture: String,
    pub agent: bool,
}

/// Which networks are asked now; what the others said stands as it was last read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks<'a> {
    Every,
    /// The one of this chain.
    One(&'a str),
    Nobody,
}

pub async fn glance(items: &dyn Items, folder: &Path, asks: Asks<'_>, rows: u8) -> Glance {
    let networks = match enrolled(items).await {
        Ok(networks) => networks,
        Err(error) => {
            let error = error.of(Tongue::English);
            tracing::warn!(target: "ducktape::wake", %error, "the networks to read panels of are not read");
            return Glance {
                joined: Joined::Unread,
                panels: Vec::new(),
            };
        }
    };
    let joined = match networks.is_empty() {
        true => Joined::No,
        false => Joined::Yes,
    };
    let panels = networks.iter().map(|network| async move {
        let asked = match asks {
            Asks::Every => true,
            Asks::One(chain) => chain == network.chain,
            Asks::Nobody => false,
        };
        if !asked {
            return kept(folder, network);
        }
        match made(network, folder, rows).await {
            Ok(panels) => {
                keep(folder, network, &panels);
                panels
            }
            Err(error) => {
                let error = error.of(Tongue::English);
                tracing::info!(target: "ducktape::wake", %error, "a network's panels were not read");
                let mut panels = kept(folder, network);
                panels.iter_mut().for_each(|panel| panel.earlier = true);
                panels
            }
        }
    });
    Glance {
        joined,
        panels: join_all(panels).await.concat(),
    }
}

async fn made(network: &Network, folder: &Path, rows: u8) -> Result<Vec<Shown>, Phrase> {
    let client = Client::new(network.url.clone());
    let read: Vec<(ProgramId, Panel, Vec<PanelRow>)> = read::panels(&client, network, rows)
        .await?
        .into_iter()
        .filter_map(|(program, panel)| {
            let panel = panel.read()?;
            let rows = panel.rows.iter().filter_map(|row| row.read()).collect();
            Some((program, panel, rows))
        })
        .collect();
    let whom: BTreeSet<u64> = read
        .iter()
        .flat_map(|(_, _, rows)| rows.iter().filter_map(|row| row.who))
        .collect();
    let client = &client;
    let faces = whom.into_iter().map(|account| async move {
        let who = read::who(client, network, account).await?;
        Some((account, face(client, folder, who).await))
    });
    let faces: BTreeMap<u64, Face> = join_all(faces).await.into_iter().flatten().collect();
    let shown = read
        .into_iter()
        .map(|(program, panel, rows)| shown(network, &program, panel, rows, &faces));
    Ok(shown.collect())
}

pub(crate) async fn face(client: &Client, folder: &Path, who: Who) -> Face {
    let picture = pictures::kept(client, folder, &who.face).await;
    Face {
        name: who.name,
        picture: picture.unwrap_or_default(),
        agent: who.agent,
    }
}

fn shown(
    network: &Network,
    program: &ProgramId,
    panel: Panel,
    rows: Vec<PanelRow>,
    faces: &BTreeMap<u64, Face>,
) -> Shown {
    let row = |row: PanelRow| Row {
        who: row.who.and_then(|account| faces.get(&account).cloned()),
        text: row.text,
        mark: marked(row.mark).into(),
        link: linked(network, row.link.as_deref()),
    };
    Shown {
        id: format!("{}/{program}/{}", network.chain, panel.name),
        network: network.network.clone(),
        title: panel.title,
        room: roomed(panel.room).into(),
        count: panel.count.unwrap_or_default(),
        link: linked(network, panel.link.as_deref()),
        earlier: false,
        rows: rows.into_iter().map(row).collect(),
    }
}

fn marked(mark: PanelMark) -> &'static str {
    match mark {
        PanelMark::Works => "works",
        PanelMark::Waits => "waits",
        PanelMark::Due => "due",
        PanelMark::Done => "done",
        PanelMark::Rests | PanelMark::Other(_) => "rests",
    }
}

fn roomed(room: PanelRoom) -> &'static str {
    match room {
        PanelRoom::Square => "square",
        PanelRoom::Wide | PanelRoom::Other(_) => "wide",
    }
}

fn file(folder: &Path, network: &Network) -> PathBuf {
    let chain = hex_encode(network.chain.as_bytes());
    folder.join(format!("{chain}-{}.panels", network.account))
}

fn kept(folder: &Path, network: &Network) -> Vec<Shown> {
    std::fs::read(file(folder, network))
        .ok()
        .and_then(|kept| serde_json::from_slice(&kept).ok())
        .unwrap_or_default()
}

fn keep(folder: &Path, network: &Network, panels: &[Shown]) {
    let kept = serde_json::to_vec(panels).map_err(std::io::Error::from);
    let part = folder.join(noded_client::ids::fresh_id("panels"));
    let kept = kept
        .and_then(|kept| std::fs::write(&part, kept))
        .and_then(|()| std::fs::rename(&part, file(folder, network)));
    if let Err(error) = kept {
        tracing::warn!(target: "ducktape::wake", %error, "a network's panels are not kept");
    }
}
