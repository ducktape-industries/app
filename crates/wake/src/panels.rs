//! What stands for this device's accounts at a glance, for a shell to show with the app closed: the
//! panels each enrolled network's programs make, read with the reader key kept for it, and kept in the
//! shell's folder as last read, for while that network does not answer. Beside them stands what all the
//! networks have for one use as one panel, what is unread here (`talks`) among them, so a shell offers a
//! use and names no program.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use abi::BlobId;
use ducktape_locale::{Phrase, Tongue, Words};
use futures::future::join_all;
use noded_client::Client;
use noded_client::hex::hex_encode;
use notifications_contract::{Panel, PanelAbout, PanelMark, PanelPress, PanelRoom, PanelRow};
use serde::{Deserialize, Serialize};

use crate::pieces::{Drawer, Look, Sketch, in_tongue, seconds};
use crate::read::{self, Who};
use crate::said::linked;
use crate::talks::Told;
use crate::{Items, Network, enrolled, followed, pictures, talks};

const ASKS: &str = "asks";
const WORK: &str = "work";
const LEVELS: &str = "levels";
pub(crate) const UNREAD: &str = "unread";

/// Whether this device is on a network, as far as the rows kept for it say, and has read any.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Joined {
    Yes,
    No,
    /// The rows were refused, as before a phone's first unlock, or no network of theirs has answered here yet.
    Unread,
}

/// Every text is empty where there is none.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Glance {
    pub joined: Joined,
    pub panels: Vec<Shown>,
    /// What all of them have for one use, as one: `asks`, what waits on the reader, `work`, what others are at, and
    /// `unread`, the conversations with something new. Its `id` is the use. What is left of what runs out (`levels`) is
    /// of a thing of its own on each network, so it stands among the panels alone.
    pub uses: Vec<Shown>,
}

/// A shell's folder holds these as an older build wrote them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shown {
    pub id: String,
    pub about: String,
    pub network: String,
    pub title: String,
    pub room: String,
    pub count: String,
    pub link: String,
    pub earlier: bool,
    pub rows: Vec<Row>,
    /// Its program's own look, by the frame each is for; its rows stand for it in every other.
    pub drawn: BTreeMap<String, Look>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Row {
    pub who: Option<Face>,
    pub text: String,
    pub mark: String,
    pub link: String,
    /// Beside the name: how many more they have, the room it was said in, the network it is of.
    pub aside: String,
    pub line: String,
    /// In seconds.
    pub at: Option<f64>,
    pub press: Option<Press>,
    /// What `followed` reads it by from now on, for a row whose program says how far along it is.
    pub follows: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Face {
    pub name: String,
    pub picture: String,
    pub agent: bool,
}

/// What a button says, and what it sends: `op`, as hex, to `program` of the network `chain`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Press {
    pub says: String,
    pub chain: String,
    pub program: String,
    pub op: String,
}

pub(crate) type Faces = BTreeMap<u64, Face>;

/// Which networks are asked now; what the others said stands as it was last read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asks<'a> {
    Every,
    /// The one of this chain.
    One(&'a str),
    Nobody,
}

/// `languages` as in `opened`.
pub async fn glance(
    items: &dyn Items,
    folder: &Path,
    asks: Asks<'_>,
    rows: u8,
    languages: &str,
) -> Glance {
    let networks = match enrolled(items).await {
        Ok(networks) => networks,
        Err(error) => {
            let error = error.of(Tongue::English);
            tracing::warn!(target: "ducktape::wake", %error, "the networks to read panels of are not read");
            return Glance {
                joined: Joined::Unread,
                panels: Vec::new(),
                uses: Vec::new(),
            };
        }
    };
    let tongue = crate::tongue(items, languages).await;
    let last = &Told::last(items).await;
    let shown = networks.iter().map(|network| async move {
        let asked = match asks {
            Asks::Every => true,
            Asks::One(chain) => chain == network.chain,
            Asks::Nobody => false,
        };
        let client = asked.then(|| read::client(network));
        let client = client.as_ref();
        let unread = talks::shown(items, network, client, folder, tongue, rows, last);
        futures::join!(panels(network, client, folder, tongue, rows), unread)
    });
    let (panels, unread): (Vec<_>, Vec<_>) = join_all(shown).await.into_iter().unzip();
    let (unread, read): (Vec<Shown>, Vec<_>) = unread.into_iter().unzip();
    // one that answered has a file, though it makes no panel
    let answered = |network: &Network| file(folder, network).exists();
    let joined = match (networks.is_empty(), networks.iter().any(answered)) {
        (true, _) => Joined::No,
        (false, true) => Joined::Yes,
        (false, false) => Joined::Unread,
    };
    if asks != Asks::Nobody {
        talks::tell(items, &networks, read).await;
    }
    let panels: Vec<Shown> = panels.concat();
    let rows = usize::from(rows);
    let uses = [
        (ASKS, tongue.says("Waiting for you", "답할 일"), &panels),
        (UNREAD, tongue.says("Unread", "안 읽은 대화"), &unread),
        (WORK, tongue.says("Agents", "에이전트"), &panels),
    ];
    let uses = uses.into_iter();
    let uses = uses.filter_map(|(about, title, panels)| as_one(about, title, panels, rows));
    Glance {
        joined,
        uses: uses.collect(),
        panels,
    }
}

/// What every one of `panels` for the use `about` has, newest or nearest first. Only one panel alone keeps the look its
/// program gave it.
fn as_one(about: &str, title: Words, panels: &[Shown], rows: usize) -> Option<Shown> {
    let of: Vec<&Shown> = panels.iter().filter(|panel| panel.about == about).collect();
    let first = *of.first()?;
    let of_several = of.iter().any(|panel| panel.network != first.network);
    let told_apart = |panel: &Shown, row: &Row| match (of_several, row.aside.is_empty()) {
        (false, _) => row.aside.clone(),
        (true, true) => panel.network.clone(),
        (true, false) => format!("{} · {}", row.aside, panel.network),
    };
    let every = of.iter().flat_map(|panel| {
        panel.rows.iter().map(|row| Row {
            aside: told_apart(panel, row),
            ..row.clone()
        })
    });
    let mut every: Vec<Row> = every.collect();
    let since = |row: &Row| row.at.unwrap_or(0.);
    match about {
        WORK => every.sort_by_key(|row| row.mark != "works"),
        _ => every.sort_by(|one, other| since(other).total_cmp(&since(one))),
    }
    if about == ASKS {
        every.retain(|row| row.mark == "due");
    }
    every.truncate(rows);
    let alone = of.len() == 1;
    Some(Shown {
        id: about.to_owned(),
        about: about.to_owned(),
        network: match of_several {
            true => String::new(),
            false => first.network.clone(),
        },
        title: title.as_str().to_owned(),
        room: first.room.clone(),
        count: counted(&of),
        link: first.link.clone(),
        earlier: of.iter().any(|panel| panel.earlier),
        rows: every,
        drawn: match alone {
            true => first.drawn.clone(),
            false => BTreeMap::new(),
        },
    })
}

/// How many there are in all of them, `3+` where one of them has more than it counted; empty where several say it in
/// other words than a number.
fn counted(of: &[&Shown]) -> String {
    if let [only] = of {
        return only.count.clone();
    }
    let mut more = "";
    let mut all = 0;
    for panel in of {
        let (count, plus) = match panel.count.strip_suffix('+') {
            Some(count) => (count, "+"),
            None => (panel.count.as_str(), more),
        };
        let Ok(count) = count.parse::<u64>() else {
            return String::new();
        };
        all += count;
        more = plus;
    }
    format!("{all}{more}")
}

/// What `client`'s network says its programs' panels are, or where none is asked or it does not answer, what it last
/// said.
async fn panels(
    network: &Network,
    client: Option<&Client>,
    folder: &Path,
    tongue: Tongue,
    rows: u8,
) -> Vec<Shown> {
    let Some(client) = client else {
        return kept(folder, network);
    };
    match made(network, client, folder, tongue, rows).await {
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
}

struct Read {
    program: String,
    panel: Panel,
    rows: Vec<PanelRow>,
    /// One at most for a frame.
    drawn: BTreeMap<&'static str, Sketch>,
}

async fn made(
    network: &Network,
    client: &Client,
    folder: &Path,
    tongue: Tongue,
    rows: u8,
) -> Result<Vec<Shown>, Phrase> {
    let panels = read::panels(client, network, rows).await?.into_iter();
    let read = panels.filter_map(|(program, panel)| {
        let panel = panel.read()?;
        let mut drawn = BTreeMap::new();
        for sketch in panel.drawn.0.iter().filter_map(Sketch::of) {
            drawn.entry(sketch.frame).or_insert(sketch);
        }
        Some(Read {
            program: program.to_string(),
            rows: panel.rows.iter().filter_map(|row| row.read()).collect(),
            panel,
            drawn,
        })
    });
    let read: Vec<Read> = read.collect();
    let mut accounts = BTreeSet::new();
    let mut pictures = BTreeSet::new();
    for panel in &read {
        accounts.extend(panel.rows.iter().filter_map(|row| row.who));
        for sketch in panel.drawn.values() {
            sketch.shows(&mut accounts, &mut pictures);
        }
    }
    let faces = faces(client, network, folder, accounts);
    let (faces, pictures) = futures::join!(faces, files(client, folder, pictures));
    let shown = read.into_iter().map(|read| {
        let program = read.program.clone();
        let by = Drawer {
            network,
            program: &program,
            tongue,
            faces: &faces,
            pictures: &pictures,
        };
        shown(read, &by)
    });
    Ok(shown.collect())
}

/// Those of `accounts` their network says anything of.
pub(crate) async fn faces(
    client: &Client,
    network: &Network,
    folder: &Path,
    accounts: BTreeSet<u64>,
) -> Faces {
    let faces = accounts.into_iter().map(|account| async move {
        let who = read::who(client, network, account).await?;
        Some((account, face(client, folder, who).await))
    });
    join_all(faces).await.into_iter().flatten().collect()
}

async fn files(
    client: &Client,
    folder: &Path,
    pictures: BTreeSet<Vec<BlobId>>,
) -> BTreeMap<Vec<BlobId>, String> {
    let files = pictures.into_iter().map(|blobs| async move {
        let file = pictures::kept(client, folder, &pictures::spelled(&blobs)).await?;
        Some((blobs, file))
    });
    join_all(files).await.into_iter().flatten().collect()
}

pub(crate) async fn face(client: &Client, folder: &Path, who: Who) -> Face {
    let picture = pictures::kept(client, folder, &who.face).await;
    Face {
        name: who.name,
        picture: picture.unwrap_or_default(),
        agent: who.agent,
    }
}

fn shown(read: Read, by: &Drawer<'_>) -> Shown {
    let Read {
        program,
        panel,
        rows,
        drawn,
    } = read;
    let network = by.network;
    let asks = panel.progress.0;
    let row = |row: PanelRow| {
        let followed = asks.zip(row.link.as_deref());
        Row {
            who: row.who.and_then(|account| by.faces.get(&account).cloned()),
            text: row.text,
            mark: marked(row.mark).into(),
            follows: followed.map_or_else(String::new, |(asks, link)| {
                followed::named(network, asks, link)
            }),
            link: linked(network, row.link.as_deref()),
            aside: match row.more.0 {
                0 => String::new(),
                more => format!("+{more}"),
            },
            line: row.line.0,
            at: row.at.0.map(seconds),
            press: (row.press.0).map(|press| pressed(network, by.program, press)),
        }
    };
    Shown {
        id: format!("{}/{program}/{}", network.chain, panel.name),
        about: panel.about.0.map_or("", used).into(),
        network: network.network.clone(),
        title: in_tongue(by.tongue, panel.title, &panel.titles.0),
        room: roomed(panel.room).into(),
        count: panel.count.unwrap_or_default(),
        link: linked(network, panel.link.as_deref()),
        earlier: false,
        rows: rows.into_iter().map(row).collect(),
        drawn: drawn
            .into_iter()
            .filter_map(|(frame, sketch)| Some((frame.into(), sketch.drawn(by)?)))
            .collect(),
    }
}

pub(crate) fn pressed(network: &Network, program: &str, press: PanelPress) -> Press {
    Press {
        says: press.says,
        chain: network.chain.clone(),
        program: program.to_owned(),
        op: hex_encode(&press.op),
    }
}

fn used(about: PanelAbout) -> &'static str {
    match about {
        PanelAbout::Asks => ASKS,
        PanelAbout::Work => WORK,
        PanelAbout::Levels => LEVELS,
        PanelAbout::Other(_) => "",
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
    kept_in(&file(folder, network)).unwrap_or_default()
}

fn keep(folder: &Path, network: &Network, panels: &[Shown]) {
    keep_in(folder, &file(folder, network), &panels);
}

pub(crate) fn kept_in<T: serde::de::DeserializeOwned>(file: &Path) -> Option<T> {
    serde_json::from_slice(&std::fs::read(file).ok()?).ok()
}

/// What `file` of `folder` holds from now on, whole or not at all.
pub(crate) fn keep_in(folder: &Path, file: &Path, holds: &impl Serialize) {
    let kept = serde_json::to_vec(holds).map_err(std::io::Error::from);
    let part = folder.join(noded_client::ids::fresh_id("glance"));
    let kept = kept
        .and_then(|kept| std::fs::write(&part, kept))
        .and_then(|()| std::fs::rename(&part, file));
    if let Err(error) = kept {
        tracing::warn!(target: "ducktape::wake", %error, "what a network said at a glance is not kept");
    }
}
