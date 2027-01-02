//! The languages a network adds to those the app carries (`crate::code`), out of the code of the program that fills
//! [`ROLE`]: its section [`INDEX`] says each language and the names that mean it, and its section
//! `ducktape.language.<language>` holds that language's module, seated as a view is (`Entries::Grammar`).
//!
//! A name the network gives stands before the app's own, and a language it names with no module is the app's by that
//! name. What it adds is fetched apart from the texts, once for all that ask (`code::making`): one the app reads by
//! itself never waits for it, and one only the network could read is told what the fetch came to. A module reads one
//! text at a time, in a seat kept for the next: a text nobody waits for any more ends the call that reads it, and a call
//! that ended or failed takes its seat along. What was read is kept while a network lists the code; what a node or a
//! runner failed at just now never is, and is asked again.
use std::collections::HashMap;
use std::sync::Arc;

use futures::FutureExt as _;

use super::node::{Node, node_on, section_of};
use super::*;
use crate::code::{self, Grammar, Making, Read};
use crate::contract::{
    Entries, Failure, Landed, Landing, Preparation, Prepared, SeatId, Unanswered, ViewInstance,
    ViewRunner,
};
use crate::runtime::Roster;
use crate::runtime::roster::{On, ProgramListing};

const ROLE: &str = "languages";
const INDEX: &str = "ducktape.languages";
const MODULE: &str = "ducktape.language.";

/// What one code adds, by each name that means it; `None` where it did not come.
type Added = Option<Arc<HashMap<String, Arc<Language>>>>;

fn kept() -> &'static Mutex<HashMap<abi::BlobId, Making<Added>>> {
    static KEPT: OnceLock<Mutex<HashMap<abi::BlobId, Making<Added>>>> = OnceLock::new();
    KEPT.get_or_init(Mutex::default)
}

/// Lets go of what no network's code adds any more; the roster asks as a listing moves.
pub(in crate::runtime) fn keep_listed() {
    let mut kept = kept().lock().expect("the networks' languages");
    let networks = crate::runtime::roster::networks();
    let listed: std::collections::HashSet<abi::BlobId> = (networks.iter())
        .flat_map(|network| network.roster.codes())
        .collect();
    kept.retain(|code, _| listed.contains(code));
    drop(kept);
}

/// `text`'s spans in `language` on the network `on`.
pub(in crate::runtime) async fn spans(on: &On, language: &str, text: &str) -> Read {
    let node = (on.get()).and_then(|network| {
        let connection = network.connection.lock().expect("views rpc").clone();
        node_on(&connection)
    });
    match node {
        Some(node) => read(crate::contract::runner(), &node, language, text).await,
        None => read_by_the_app_alone(language, text).await,
    }
}

/// Read while what the network adds is not known: what the app reads by no grammar of its own is not read yet.
async fn read_by_the_app_alone(language: &str, text: &str) -> Read {
    match code::spans(language, text).await {
        Read::Plain => Read::Unread,
        read => read,
    }
}

async fn read(runner: &Arc<dyn ViewRunner>, node: &Node, language: &str, text: &str) -> Read {
    let code = match filling(&node.roster()) {
        Filling::Code(code) => code,
        Filling::Nobody => return code::spans(language, text).await,
        Filling::NotRead => return read_by_the_app_alone(language, text).await,
    };
    let ask = || reader(runner, node, code, language);
    let found = match ask().now_or_never() {
        Some(found) => found,
        None if code::grammar(language).is_some() => None,
        None => ask().await,
    };
    match found {
        Some(Reader::Network(language, module)) => language.read(&**runner, &module, text).await,
        Some(Reader::App(grammar)) => code::spans_by(grammar, text).await,
        Some(Reader::Nobody) => Read::Plain,
        None => read_by_the_app_alone(language, text).await,
    }
}

/// What reads a language on a network whose program adds some.
enum Reader {
    Network(Arc<Language>, Arc<Module>),
    App(&'static Grammar),
    Nobody,
}

/// What reads `language`; `None` where the network's word on it did not come.
async fn reader(
    runner: &Arc<dyn ViewRunner>,
    node: &Node,
    code: abi::BlobId,
    language: &str,
) -> Option<Reader> {
    let added = added(node, code).await.ok().flatten()?;
    for name in code::names(language) {
        if let Some(language) = added.get(&name) {
            let module = language.module(runner, node, code).await.ok().flatten()?;
            return Some(Reader::Network(language.clone(), module));
        }
        if let Some(grammar) = code::carried(&name) {
            return Some(Reader::App(grammar));
        }
    }
    Some(Reader::Nobody)
}

/// What `code` adds. One that did not come is fetched anew by the next ask.
fn added(node: &Node, code: abi::BlobId) -> Making<Added> {
    let adding = || {
        let node = node.clone();
        code::making(Box::pin(async move {
            let added = index(&node, &code).await;
            if let Err(why) = &added {
                tracing::warn!(target: "ducktape::app", reason = "languages_unread", %why);
                kept()
                    .lock()
                    .expect("the networks' languages")
                    .remove(&code);
            }
            added.ok().map(Arc::new)
        }))
    };
    let mut kept = kept().lock().expect("the networks' languages");
    kept.entry(code).or_insert_with(adding).clone()
}

enum Filling {
    NotRead,
    Nobody,
    Code(abi::BlobId),
}

fn filling(roster: &Roster) -> Filling {
    let Some(roles) = roster.roles() else {
        return Filling::NotRead;
    };
    let Ok(program) = roles.bound(ROLE) else {
        return Filling::Nobody;
    };
    match roster.program_listing(program) {
        ProgramListing::Code(code, _) => Filling::Code(code),
        ProgramListing::Absent => Filling::Nobody,
        ProgramListing::NotRead | ProgramListing::Unread(_) => Filling::NotRead,
    }
}

async fn index(
    node: &Node,
    code: &abi::BlobId,
) -> Result<HashMap<String, Arc<Language>>, crate::backend::blobs::Fetch> {
    let Some(index) = section_of(node, code, INDEX).await? else {
        return Ok(HashMap::new());
    };
    let named = |indexed: &code::Indexed| Arc::new(Language::named(&indexed.language));
    Ok(code::read_index(&index, named).unwrap_or_else(|why| {
        tracing::warn!(target: "ducktape::app", reason = "languages_unreadable", %why);
        HashMap::new()
    }))
}

struct Language {
    name: String,
    module: Mutex<Option<Making<Option<Arc<Module>>>>>,
    idle: tokio::sync::Mutex<Option<Seat>>,
}

enum Module {
    /// The code holds none: the language is the app's own by this name.
    Carried,
    /// No runner takes it.
    Refused,
    Prepared {
        hash: [u8; 32],
        _held: Prepared,
    },
}

impl Language {
    fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            module: Default::default(),
            idle: Default::default(),
        }
    }

    /// Its module, `None` where it did not come, which the next ask fetches anew.
    fn module(
        self: &Arc<Self>,
        runner: &Arc<dyn ViewRunner>,
        node: &Node,
        code: abi::BlobId,
    ) -> Making<Option<Arc<Module>>> {
        let preparing = || {
            let (this, runner, node) = (self.clone(), runner.clone(), node.clone());
            code::making(Box::pin(async move {
                let module = this.prepared(&*runner, &node, code).await;
                if let Err(why) = &module {
                    let language = &*this.name;
                    tracing::warn!(target: "ducktape::app", reason = "language_unread", language, %why);
                    *this.module.lock().expect("a language's module") = None;
                }
                module.ok().map(Arc::new)
            }))
        };
        let mut module = self.module.lock().expect("a language's module");
        module.get_or_insert_with(preparing).clone()
    }

    async fn prepared(
        &self,
        runner: &dyn ViewRunner,
        node: &Node,
        code: abi::BlobId,
    ) -> Result<Module, String> {
        let section = section_of(node, &code, &format!("{MODULE}{}", self.name)).await;
        let Some(module) = section.map_err(|why| why.to_string())? else {
            return Ok(Module::Carried);
        };
        let components = (node.on.get()).and_then(|network| network.components());
        let named = rt::task::blocking(move || {
            let hash = module.sha256();
            if let Some(components) = components {
                components.prepares(&code, &hash);
            }
            (hash, module)
        });
        let (hash, module) = named.await.map_err(|lost| lost.to_string())?;
        // The text can draw before its colours arrive.
        match runner
            .prepare(hash, module.code(), View::view_bytes(), Preparation::Ahead)
            .await
        {
            Ok(prepared) => Ok(Module::Prepared {
                hash,
                _held: prepared,
            }),
            Err(Failure::Unsupported(why)) => {
                let language = &*self.name;
                tracing::warn!(target: "ducktape::app", reason = "language_refused", language, %why);
                Ok(Module::Refused)
            }
            Err(Failure::Runner(why)) => Err(why),
        }
    }

    async fn read(&self, runner: &dyn ViewRunner, module: &Module, text: &str) -> Read {
        match module {
            Module::Carried => code::spans(&self.name, text).await,
            Module::Refused => Read::Plain,
            Module::Prepared { hash, .. } => {
                let answer = self.highlight(runner, *hash, text).await;
                code::answered(&self.name, answer, text)
            }
        }
    }

    async fn highlight(
        &self,
        runner: &dyn ViewRunner,
        hash: [u8; 32],
        text: &str,
    ) -> Result<Vec<u8>, Unanswered> {
        let mut idle = self.idle.lock().await;
        let mut seat = match idle.take() {
            Some(seat) => seat,
            None => Seat::taken(runner, hash).await?,
        };
        seat.running.begin_tick(text.as_bytes().to_vec());
        let Landed::Frame(answer) = landed(&seat.landing).await? else {
            return Err(Unanswered::Module);
        };
        *idle = Some(seat);
        Ok(answer.bytes)
    }
}

struct Seat {
    running: Box<dyn ViewInstance>,
    landing: async_channel::Receiver<Landed>,
}

impl Seat {
    async fn taken(runner: &dyn ViewRunner, hash: [u8; 32]) -> Result<Self, Unanswered> {
        let (land, landing) = Landing::channel();
        runner.instantiate(hash, SeatId(ROLE, 0), Entries::Grammar, land);
        let Landed::Seated(running) = landed(&landing).await? else {
            return Err(Unanswered::Module);
        };
        let mut seat = Self { running, landing };
        seat.running.begin_init();
        landed(&seat.landing).await?;
        Ok(seat)
    }
}

async fn landed(landing: &async_channel::Receiver<Landed>) -> Result<Landed, Unanswered> {
    match landing.recv().await {
        Ok(Landed::Fault(fault)) => Err(fault.into()),
        Ok(landed) => Ok(landed),
        Err(_) => Err(Unanswered::Runner(
            "the runner stopped before it answered".into(),
        )),
    }
}

#[cfg(test)]
mod tests;
