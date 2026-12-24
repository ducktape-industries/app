//! What this device says of its networks where the app is not open, whichever shell shows it. A push's
//! letter is opened with what the device keeps of each network it enrolled with (`kept`), and what it
//! told of is read from that network alone (`read`), as what stands there at a glance is (`panels`). A
//! card of a lock screen is drawn from what the OS keeps with it (`card`).
//! No gpui and no host, so the phone, its iOS extensions and a browser's worker say one push alike.
mod card;
mod kept;
mod panels;
mod pictures;
mod read;
mod said;
#[cfg(test)]
mod tests;

pub use card::{Card, Doer, Drawn, DrawnStage, drawn, face};
pub use kept::{
    Change, Items, Network, OneByOne, Sealing, Store, enrolled, item_of, keep, received, speaks,
    tongue, unread, without,
};
pub use panels::{Asks, Face, Glance, Joined, Row, Shown, glance};
pub use read::{Links, answer, ended, links, reader_key};
pub use said::{Kind, Woken};

use std::cell::RefCell;
use std::path::Path;

use ducktape_locale::Tongue;
use kept::{arrived, read_later, words_read};
use noded_client::Client;
use push_contract::{Letter, Opened, What};
use serde::Serialize;

struct Heard {
    network: Network,
    opened: Opened,
}

async fn heard(items: &dyn Items, carried: &str) -> Option<Heard> {
    let letter = push_contract::uncarried(carried)?;
    let networks = enrolled(items).await.ok()?;
    networks.into_iter().find_map(|network| {
        let pending = delivery::Pending::from_seed(network.letters);
        let opened = Letter::open(pending, &letter, &network.holder()?)?;
        Some(Heard { network, opened })
    })
}

/// What a push says by itself, no network asked: a ring and an end whole, a notice as one to come and
/// read. A handler shows this first, for a network may not answer in the time its system gives it. It is
/// in the language the app speaks here (`speaks`), and until the app said one, in the first of
/// `languages` (the reader's, as tags, comma apart, the first choice first) the app knows.
pub async fn opened(items: &dyn Items, carried: &str, languages: &str) -> Woken {
    let tongue = tongue(items, languages).await;
    match heard(items, carried).await {
        Some(Heard { network, opened }) => said_alone(&network, &opened, tongue),
        None => Woken::from_no_network(tongue),
    }
}

fn said_alone(network: &Network, opened: &Opened, tongue: Tongue) -> Woken {
    match opened {
        Opened::Told { change, what } => match what {
            What::Notice => Woken::unread(network, Some(*change), tongue),
            What::Ring { by } => Woken::ring(network, *change, by.as_deref(), tongue),
            What::Over { added } => Woken::over(network, *added, tongue),
        },
        Opened::Unread => Woken::unread(network, None, tongue),
    }
}

/// What a push says, a notice's words read from its network. A notice counts as read here only once
/// its words were: one that could not be read stands in `unread` until `read_again` reads it.
/// `languages` as in `opened`.
pub async fn woken(items: &dyn Items, carried: &str, languages: &str) -> Woken {
    let tongue = tongue(items, languages).await;
    match heard(items, carried).await {
        Some(heard) => {
            let client = Client::new(heard.network.url.clone());
            words(items, &client, &heard, tongue).await
        }
        None => Woken::from_no_network(tongue),
    }
}

async fn words(items: &dyn Items, client: &Client, heard: &Heard, tongue: Tongue) -> Woken {
    let Heard { network, opened } = heard;
    let alone = said_alone(network, opened, tongue);
    let &Opened::Told {
        change,
        what: What::Notice,
    } = opened
    else {
        return alone;
    };
    let noted = arrived(items, &network.chain, change).await;
    match read::asked(client, network, change).await {
        Ok(told) => {
            let settled = match noted {
                Ok(()) => words_read(items, &network.chain, change).await,
                Err(error) => Err(error),
            };
            if let Err(error) = settled {
                let error = error.of(Tongue::English);
                tracing::warn!(target: "ducktape::wake", %error, "a notice read here is not kept as read");
            }
            Woken::worded(network, change, told.as_ref(), tongue)
        }
        Err(error) => {
            let error = error.of(Tongue::English);
            tracing::info!(target: "ducktape::wake", %error, "a notice not read from its network");
            alone
        }
    }
}

/// A push as a system draws a message: what it says, who said it and the picture that came with it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Message {
    pub said: Woken,
    /// Nobody until their network says who they are, and with no picture until it is read.
    pub who: Option<Face>,
    /// The name of a file, empty until it is read.
    pub picture: String,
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

/// What a push says, as `woken` says it, then who said it with their face, and beside them the picture it
/// came with, all over the connection its words came by; the pictures are files in `folder`. `stands` is told
/// the message at its words and again each time more of it came, so a handler shows what there is when
/// its system gives it no more time.
pub async fn message(
    items: &dyn Items,
    carried: &str,
    languages: &str,
    folder: &Path,
    stands: &dyn Fn(&Message),
) {
    let tongue = tongue(items, languages).await;
    let of = |said| Message {
        said,
        who: None,
        picture: String::new(),
    };
    let Some(heard) = heard(items, carried).await else {
        return stands(&of(Woken::from_no_network(tongue)));
    };
    let client = Client::new(heard.network.url.clone());
    let said = words(items, &client, &heard, tongue).await;
    let (by, spelled) = (said.by.parse::<u64>(), said.picture.clone());
    let message = of(said);
    stands(&message);
    let standing = Standing {
        message: RefCell::new(message),
        stands,
    };
    let sender = async {
        let who = read::who(&client, &heard.network, by.ok()?).await?;
        let named = Face {
            name: who.name.clone(),
            picture: String::new(),
            agent: who.agent,
        };
        standing.takes(|message| message.who = Some(named));
        let face = panels::face(&client, folder, who).await;
        standing.takes(|message| message.who = Some(face));
        Some(())
    };
    let picture = async {
        let file = pictures::kept(&client, folder, &spelled).await?;
        standing.takes(|message| message.picture = file);
        Some(())
    };
    futures::join!(sender, picture);
}

/// The notices no handler could read as they came, read now, each as `woken` says it.
pub async fn read_again(items: &dyn Items, network: &Network, tongue: Tongue) -> Vec<Woken> {
    let mut said = Vec::new();
    let client = Client::new(network.url.clone());
    for change in unread(items, &network.chain).await {
        let Ok(told) = read::asked(&client, network, change).await else {
            break;
        };
        if read_later(items, &network.chain, change).await.is_err() {
            break;
        }
        said.push(Woken::worded(network, change, told.as_ref(), tongue));
    }
    said
}
