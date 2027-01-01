//! What this device says of its networks where the app is not open, whichever shell shows it. A push's
//! letter is opened with what the device keeps of each network it enrolled with (`kept`), and says what its
//! notice does; what it leaves out is read from that network alone (`read`), as what stands there at a glance
//! is (`panels`, whose own looks are in `pieces`), with what is unread here (`talks`) and one thing a reader
//! keeps to (`followed`). What was said sealed is opened here, with what the app lent (`lent`). A card of a
//! lock screen is drawn from what the OS keeps with it (`card`).
//! No gpui and no host, so the phone, its iOS extensions and a browser's worker say one push alike.
#[macro_use(phrase, say)]
extern crate ducktape_locale as _;

mod card;
mod followed;
mod kept;
mod lent;
mod once;
mod panels;
mod pictures;
mod pieces;
mod read;
mod said;
#[cfg(unix)]
pub mod swift;
mod talks;
#[cfg(test)]
mod tests;

pub use card::{Card, Doer, Drawn, drawn, face};
pub use followed::{Followed, followed};
pub use kept::{
    Change, Items, Network, OneByOne, Sealing, Store, calls, draws_in, enrolled, highlight,
    item_of, keep, received, speaks, tongue, unread, wears, without,
};
pub use lent::{To, lend, take_back, unsealed};
pub use once::{bannered, came, leaves};
pub use panels::{Asks, Face, Glance, Joined, Press, Row, Shown, glance};
pub use pieces::{Ink, Look, Own, Piece, Style};
pub use read::{Links, answer, ended, leads, links, reader_key};
pub use said::{Kind, Woken};
pub use talks::{Talk, stand};

use std::cell::RefCell;
use std::path::Path;

use ducktape_locale::Tongue;
use kept::{arrived, called, read_later, words_read, worn};
use noded_client::Client;
use push_role::{Letter, Opened, Says, What};
use read::Who;
use said::{Voice, Wordless};
use serde::Serialize;

struct Heard {
    network: Network,
    opened: Opened,
    voice: Voice,
}

impl Heard {
    /// What the notice says as its letter tells it; none where it does not, or in a shape not known here.
    fn says(&self) -> Option<Says> {
        match &self.opened {
            Opened::Told { says, .. } => says.as_ref()?.read(),
            Opened::Unread => None,
        }
    }

    /// The same, or of one whose letter was too small for what was said sealed, the words that stand for it; else
    /// why its letter alone gives none.
    fn says_alone(&self) -> Result<Says, Wordless> {
        let Opened::Told { says, in_short, .. } = &self.opened else {
            return Err(Wordless::Unknown);
        };
        match (says, in_short) {
            (None, None) => Err(Wordless::Awaited),
            (says, in_short) => (says.iter().chain(in_short))
                .find_map(|says| says.read())
                .ok_or(Wordless::Unknown),
        }
    }
}

/// The letter a push carried and the network it is from; what stands for a push that none kept here opens.
async fn heard(items: &dyn Items, carried: &str, tongue: Tongue) -> Result<Heard, Woken> {
    let networks = match enrolled(items).await {
        Ok(networks) => networks,
        Err(error) => {
            let error = error.english();
            tracing::warn!(target: "ducktape::wake", %error, "what opens a push could not be read");
            return Err(Woken::from_a_locked_device(tongue));
        }
    };
    let letter = push_role::uncarried(carried);
    let opened = letter.and_then(|letter| {
        networks.into_iter().find_map(|network| {
            let pending = delivery::Pending::from_seed(network.letters);
            let opened = Letter::open(pending, &letter, &network.holder()?)?;
            Some((network, opened))
        })
    });
    let (network, opened) = opened.ok_or_else(|| Woken::from_no_network(tongue))?;
    let voice = voice(items, &network, tongue).await;
    Ok(Heard {
        network,
        opened,
        voice,
    })
}

async fn voice(items: &dyn Items, network: &Network, tongue: Tongue) -> Voice {
    Voice {
        tongue,
        called: called(items, &network.chain).await,
    }
}

/// What a push says by itself, no network asked: a ring and an end whole, and a notice in the words its
/// letter has, in short where it was too small for the rest, or as one to come and read where that has none. A handler shows this first, for a network may
/// not answer in the time its system gives it. It is in the language the app speaks here (`speaks`), and
/// until the app said one, in the first of `languages` (the reader's, as tags, comma apart, the first choice
/// first) the app knows. The network it came from has the name the app gives it (`calls`).
pub async fn opened(items: &dyn Items, carried: &str, languages: &str) -> Woken {
    let tongue = tongue(items, languages).await;
    match heard(items, carried, tongue).await {
        Ok(heard) => said_alone(items, &heard).await,
        Err(said) => said,
    }
}

async fn said_alone(items: &dyn Items, heard: &Heard) -> Woken {
    let (network, voice) = (&heard.network, &heard.voice);
    match &heard.opened {
        Opened::Told { change, what, .. } => match what {
            What::Notice => match heard.says_alone() {
                Ok(says) => worded(items, network, *change, Some(says), voice).await,
                Err(why) => Woken::unread(network, Some(*change), why, voice),
            },
            What::Ring { by } => {
                let says = heard.says_alone().ok();
                Woken::ring(network, *change, by.as_deref(), says.as_ref(), voice)
            }
            What::Over { added } => Woken::over(network, *added, voice),
        },
        Opened::Unread => Woken::unread(network, None, Wordless::Unknown, voice),
    }
}

/// The end a push says, for an app handed one itself: the notice it names is unread here no more (`talks`). None
/// of a push that ends nothing.
pub async fn over(items: &dyn Items, carried: &str) -> Option<Woken> {
    let heard = heard(items, carried, tongue(items, "").await).await.ok()?;
    let Opened::Told {
        what: What::Over { added },
        ..
    } = &heard.opened
    else {
        return None;
    };
    if let Err(error) = talks::over(items, &heard.network, *added).await {
        let error = error.english();
        tracing::warn!(target: "ducktape::wake", %error, "a notice that is over is not kept as such");
    }
    Some(said_alone(items, &heard).await)
}

/// What a push says, a notice's words read from its network where its letter has none, or only those that stand
/// for what was said sealed. A notice counts as read here only once its words were: one that could not be read
/// stands in `unread` until `read_again` reads it. `languages` as in `opened`.
pub async fn woken(items: &dyn Items, carried: &str, languages: &str) -> Woken {
    let tongue = tongue(items, languages).await;
    match heard(items, carried, tongue).await {
        Ok(heard) => {
            let client = read::client(&heard.network);
            words(items, &client, &heard).await
        }
        Err(said) => said,
    }
}

async fn words(items: &dyn Items, client: &Client, heard: &Heard) -> Woken {
    let Heard {
        network,
        opened,
        voice,
    } = heard;
    let alone = said_alone(items, heard).await;
    let &Opened::Told {
        change,
        what: What::Notice,
        ..
    } = opened
    else {
        return alone;
    };
    let noted = arrived(items, &network.chain, change).await;
    let said = match heard.says() {
        None => match read::asked(client, network, change).await {
            Ok(told) => worded(items, network, change, told.and_then(Says::of), voice).await,
            Err(untold) => {
                let error = untold.said().english();
                tracing::info!(target: "ducktape::wake", %error, "a notice not read from its network");
                return match heard.says_alone() {
                    Err(Wordless::Awaited) => {
                        Woken::unread(network, Some(change), untold.into(), voice)
                    }
                    _ => alone,
                };
            }
        },
        Some(_) => alone,
    };
    let settled = match noted {
        Ok(()) => words_read(items, &network.chain, change).await,
        Err(error) => Err(error),
    };
    if let Err(error) = settled {
        let error = error.english();
        tracing::warn!(target: "ducktape::wake", %error, "a notice read here is not kept as read");
    }
    said
}

/// A notice in its network's words, or, of one said sealed, in those it opens to here; one its network has
/// nothing left to say of is over.
async fn worded(
    items: &dyn Items,
    network: &Network,
    change: u64,
    says: Option<Says>,
    voice: &Voice,
) -> Woken {
    let opened = match says.as_ref().and_then(said::sealed) {
        Some((sealed, by, item)) => unsealed(items, To::of(network), &sealed, by, &item).await,
        None => None,
    };
    Woken::worded(network, change, says.as_ref(), opened, voice)
}

/// A notice as a system draws a message: what it says, who said it and the picture that came with it, and of one nobody
/// said, its network's logo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Message {
    pub said: Woken,
    /// Nobody until the letter or their network says who they are, and with no picture until it is read.
    pub who: Option<Face>,
    /// The name of a file, empty until it is read.
    pub picture: String,
    /// What its network wears in the app (`wears`), empty where somebody said it or the app kept none.
    pub logo: String,
}

impl From<Woken> for Message {
    fn from(said: Woken) -> Self {
        Message {
            said,
            who: None,
            picture: String::new(),
            logo: String::new(),
        }
    }
}

struct Standing<'a> {
    message: RefCell<Message>,
    stands: &'a dyn Fn(&Message),
}

impl Standing<'_> {
    fn takes(&self, more: impl FnOnce(&mut Message)) {
        more(&mut self.message.borrow_mut());
        (self.stands)(&self.message.borrow());
    }
}

/// What a push says, as `woken` says it, drawn (`drawn_as_said`). `stands` is told the message at its words and
/// again each time more of it came, so a handler shows what there is when its system gives it no more time.
pub async fn message(
    items: &dyn Items,
    carried: &str,
    languages: &str,
    folder: &Path,
    stands: &dyn Fn(&Message),
) {
    let tongue = tongue(items, languages).await;
    let heard = match heard(items, carried, tongue).await {
        Ok(heard) => heard,
        Err(said) => return stands(&Message::from(said)),
    };
    if let Err(error) = once::tells(items, &heard.network, &heard.opened).await {
        let error = error.english();
        tracing::warn!(target: "ducktape::wake", %error, "the app may tell this notice again");
    }
    let client = read::client(&heard.network);
    let said = words(items, &client, &heard).await;
    let kept = talks::heard(items, &heard.network, &heard.opened, &said).await;
    if let Err(error) = kept {
        let error = error.english();
        tracing::warn!(target: "ducktape::wake", %error, "what is unread is not kept as a push told it");
    }
    let told = heard.says_alone().ok().and_then(|says| says.by);
    let said = (said, told.map(Who::from));
    drawn_as_said(items, &client, &heard.network, folder, said, stands).await;
}

/// What `message` makes of the push of the notice `id` (`Woken::id`), for the app that tells that notice itself, so
/// that it is drawn alike whichever tells it. Its network is asked for all of it, and nothing is kept as if a push had
/// come. None where that network gives no words for it; one taken back since is over.
pub async fn told_here(items: &dyn Items, id: &str, folder: &Path) -> Option<Message> {
    let (network, change) = item_of(items, id).await?;
    let client = read::client(&network);
    let told = match read::asked(&client, &network, change).await {
        Ok(told) => told,
        Err(untold) => {
            let error = untold.said().english();
            tracing::info!(target: "ducktape::wake", %error, "a notice told here is not read from its network");
            return None;
        }
    };
    let voice = voice(items, &network, tongue(items, "").await).await;
    let said = worded(items, &network, change, told.and_then(Says::of), &voice).await;
    if said.kind == Kind::Unread {
        return None;
    }
    Some(drawn_as_said(items, &client, &network, folder, (said, None), &|_| {}).await)
}

/// `said`, a notice read again (`read_again`), as `message` draws it.
pub async fn told_again(items: &dyn Items, said: Woken, folder: &Path) -> Message {
    match item_of(items, &said.id).await {
        Some((network, _)) => {
            let client = read::client(&network);
            drawn_as_said(items, &client, &network, folder, (said, None), &|_| {}).await
        }
        None => Message::from(said),
    }
}

/// `said` with who said it, whom `told` names where a letter did, and their face, and beside them the picture it came
/// with, each read over one connection and none that stands in `folder`, where the pictures are files. One nobody said
/// has its network's logo from the start, as this device keeps it.
async fn drawn_as_said(
    items: &dyn Items,
    client: &Client,
    network: &Network,
    folder: &Path,
    (said, told): (Woken, Option<Who>),
    stands: &dyn Fn(&Message),
) -> Message {
    let (by, spelled) = (said.by.parse::<u64>(), said.picture.clone());
    let logo = match (said.nobody_said_it, &told) {
        (true, None) => worn(items, &network.chain).await,
        _ => None,
    };
    let message = Message {
        who: told.as_ref().map(Who::unpictured),
        logo: logo.unwrap_or_default(),
        ..Message::from(said)
    };
    stands(&message);
    let standing = Standing {
        message: RefCell::new(message),
        stands,
    };
    let sender = async {
        let who = match told {
            Some(who) => who,
            None => {
                let who = read::who(client, network, by.ok()?).await?;
                standing.takes(|message| message.who = Some(who.unpictured()));
                who
            }
        };
        let face = panels::face(client, folder, who).await;
        standing.takes(|message| message.who = Some(face));
        Some(())
    };
    let picture = async {
        let file = pictures::kept(client, folder, &spelled).await?;
        standing.takes(|message| message.picture = file);
        Some(())
    };
    futures::join!(sender, picture);
    standing.message.into_inner()
}

/// The notices no handler could read as they came, read now, each as `woken` says it.
pub async fn read_again(items: &dyn Items, network: &Network, tongue: Tongue) -> Vec<Woken> {
    let mut said = Vec::new();
    let client = read::client(network);
    let voice = voice(items, network, tongue).await;
    for change in unread(items, &network.chain).await {
        let Ok(told) = read::asked(&client, network, change).await else {
            break;
        };
        if read_later(items, &network.chain, change).await.is_err() {
            break;
        }
        said.push(worded(items, network, change, told.and_then(Says::of), &voice).await);
    }
    said
}

ducktape_locale::sentences!();
