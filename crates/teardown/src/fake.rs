//! A host that runs the programs a founded network runs, answers their queries from a script by how
//! many ops were sent before, and keeps every op; a node that tells its epochs from a script; a
//! computer that keeps what it was asked to do.

use std::path::PathBuf;
use std::sync::Mutex;

use abi::Refusal;
use ducktape_locale::Phrase;
use futures::StreamExt as _;
use noded_client::programs::Unanswered;
use noded_client::wire::{Network, PeerStatus};
use noded_client::{Client, SignError, Signer};
use serde_json::Value;

use crate::{
    Chain, Computer, Ended, Epochs, Found, Host, Node, Place, Reach, Reached, Seat, Standing, What,
    Why, Workspace,
};

/// The programs a teardown asks, by the ids programs' founding.toml founds a network with.
const FOUNDED: [&str; 6] = [
    "valset",
    "identity",
    "crosspond",
    "ducktape-industries/chat",
    "ducktape-industries/conversations",
    "ducktape-industries/model",
];

#[derive(Default)]
pub struct Fake {
    answers: Vec<(String, usize, Value)>,
    refusals: Vec<(String, Unanswered)>,
    sent: Mutex<Vec<(String, Value)>>,
}

impl Fake {
    pub fn answering(answers: &[(&str, Value)]) -> Fake {
        let answers = answers
            .iter()
            .map(|(called, answer)| ((*called).to_owned(), 0, answer.clone()));
        Fake {
            answers: answers.collect(),
            ..Fake::default()
        }
    }

    pub fn once_sent(mut self, sends: usize, called: &str, answer: Value) -> Fake {
        self.answers.push((called.to_owned(), sends, answer));
        self
    }

    pub fn refusing(mut self, called: &str, reason: &'static str) -> Fake {
        let refusal = Refusal::new(reason, format!("{called} is refused"));
        self.refusals
            .push((called.to_owned(), Unanswered::Refused(refusal)));
        self
    }

    /// A send of `called` may have run, and nothing tells whether it did.
    pub fn doubting(mut self, called: &str) -> Fake {
        self.refusals.push((called.to_owned(), Unanswered::InDoubt));
        self
    }

    pub fn sent(&self) -> Vec<(String, Value)> {
        self.sent.lock().expect("the ops sent").clone()
    }

    fn runs(program: &str) -> Result<(), Unanswered> {
        let unknown = || Unanswered::Absent(program.to_owned());
        let founded = FOUNDED.contains(&program);
        founded.then_some(()).ok_or_else(unknown)
    }

    fn called(program: &str, value: &Value) -> String {
        let variant = match value {
            Value::Object(fields) => fields.keys().next().cloned().unwrap_or_default(),
            Value::String(name) => name.clone(),
            _ => String::new(),
        };
        format!("{program} {variant}")
    }
}

impl Host for Fake {
    fn ask<'a>(&'a self, program: &'a str, query: Value) -> rt::Fut<'a, Result<Value, Unanswered>> {
        let called = Fake::called(program, &query);
        let sends = self.sent.lock().expect("the ops sent").len();
        let answer = (self.answers.iter())
            .filter(|(asked, after, _)| *asked == called && *after <= sends)
            .max_by_key(|(_, after, _)| *after)
            .map(|(_, _, answer)| answer.clone());
        let refused = (self.refusals.iter())
            .find(|(refused, _)| *refused == called)
            .map(|(_, refusal)| refusal.clone());
        let unanswered = format!("nothing answers {called}");
        let runs = Fake::runs(program);
        Box::pin(async move {
            runs?;
            match refused {
                Some(refusal) => Err(refusal),
                None => answer.ok_or_else(|| Unanswered::Unasked(Phrase::as_is(unanswered))),
            }
        })
    }

    fn encode<'a>(&'a self, _: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Unanswered>> {
        let bytes = serde_json::to_vec(&op).unwrap_or_default();
        Box::pin(async move { Ok(bytes) })
    }

    fn send<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Unanswered>> {
        let called = Fake::called(program, &op);
        self.sent
            .lock()
            .expect("the ops sent")
            .push((program.to_owned(), op));
        let refused = (self.refusals.iter())
            .find(|(refused, _)| *refused == called)
            .map(|(_, refusal)| refusal.clone());
        let runs = Fake::runs(program);
        Box::pin(async move {
            runs?;
            match refused {
                Some(refusal) => Err(refusal),
                None => Ok(Vec::new()),
            }
        })
    }
}

pub struct Keyless;

impl Signer for Keyless {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        vec![7; 32]
    }

    fn sign<'a>(&'a self, _: &'a [u8], _: &'a [u8]) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
        Box::pin(async { Err(SignError(Phrase::as_is("this signer holds no key"))) })
    }
}

pub fn unreached() -> Client {
    Client::new("http://127.0.0.1:9")
}

/// A node whose epochs are told in order: one now, the next at each block it hears of.
#[derive(Default)]
pub struct Told {
    epochs: Vec<Network>,
    heard: Mutex<usize>,
}

impl Told {
    pub fn seating(epochs: &[&[&str]]) -> Told {
        let member = |key: &&str| PeerStatus {
            key: unhex(key),
            signed: None,
        };
        let epochs = epochs.iter().enumerate().map(|(nth, members)| Network {
            height: nth as u64 + 1,
            members: members.iter().map(member).collect(),
        });
        Told {
            epochs: epochs.collect(),
            heard: Mutex::new(0),
        }
    }

    /// The same epochs, on a node that heard a vote of every member.
    pub fn voting(mut self) -> Told {
        let members = self.epochs.iter_mut().flat_map(|epoch| &mut epoch.members);
        members.for_each(|member| member.signed = Some(1));
        self
    }

    pub fn heard(&self) -> usize {
        *self.heard.lock().expect("the blocks heard")
    }
}

impl Epochs for Told {
    fn members(&self) -> rt::Fut<'_, Result<Network, String>> {
        let told = self.epochs.get(self.heard()).cloned();
        Box::pin(async move { told.ok_or_else(|| "no epoch is told".to_owned()) })
    }

    fn blocks(&self) -> rt::BoxStream<'_, Result<(), String>> {
        let left = self.epochs.len().saturating_sub(self.heard() + 1);
        let hear = |_| {
            *self.heard.lock().expect("the blocks heard") += 1;
            Ok(())
        };
        Box::pin(futures::stream::iter(0..left).map(hear))
    }
}

pub fn unhex(key: &str) -> Vec<u8> {
    let digits: Vec<char> = key.chars().collect();
    let byte = |pair: &[char]| {
        u8::from_str_radix(&pair.iter().collect::<String>(), 16).expect("a hex key")
    };
    digits.chunks(2).map(byte).collect()
}

pub fn reach<'a>(client: &'a Client, host: &'a Fake, told: &'a Told) -> Reach<'a> {
    Reach {
        node: Node {
            client,
            network: "ending",
            signer: &Keyless,
            host,
        },
        epochs: told,
    }
}

pub const NODE_KEY: &str = "abcd";
pub const NODE: &str = "/home/person/.ducktape/nodes/1a2b3c4d";

pub fn standing(seat: Seat) -> Standing {
    Standing {
        reached: Reached {
            valset: "valset".to_owned(),
            crosspond: Some("crosspond".to_owned()),
            identity: "identity".to_owned(),
            me: Some(5),
        },
        node_key: unhex(NODE_KEY),
        seat,
        links: Ok(Vec::new()),
        models: Ok(Vec::new()),
    }
}

pub fn workspace_at(path: &str) -> Workspace {
    Workspace {
        path: PathBuf::from(path),
        bytes: 4096,
        stays: false,
    }
}

#[derive(Default)]
pub struct Desk {
    pub workspaces: Vec<(Chain, Workspace)>,
    pub unsaid: Vec<(PathBuf, Phrase)>,
    pub places: Vec<Place>,
    pub unlisted: Option<Phrase>,
    pub leave_refused: Option<Phrase>,
    pub stop_refused: Option<Phrase>,
    pub stays: Option<What>,
    pub done: Mutex<Vec<String>>,
}

impl Desk {
    pub fn running(nodes: &[(Chain, &str)]) -> Desk {
        let workspaces = (nodes.iter()).map(|(chain, path)| (chain.clone(), workspace_at(path)));
        Desk {
            workspaces: workspaces.collect(),
            ..Desk::default()
        }
    }

    pub fn done(&self) -> Vec<String> {
        self.done.lock().expect("what was done").clone()
    }

    fn did(&self, what: String) {
        self.done.lock().expect("what was done").push(what);
    }
}

impl Computer for Desk {
    fn workspace(&self, chain: &Chain) -> rt::Fut<'static, Result<Found, Phrase>> {
        let named = (self.workspaces.iter())
            .find(|(held, _)| held == chain)
            .map(|(_, workspace)| Found::Here(workspace.path.clone()));
        let unnamed = match self.unsaid.is_empty() {
            true => Found::Nowhere,
            false => Found::Unsaid(self.unsaid.clone()),
        };
        Box::pin(async move { Ok(named.unwrap_or(unnamed)) })
    }

    fn sized(&self, path: PathBuf) -> rt::Fut<'static, Workspace> {
        let sized = (self.workspaces.iter()).find(|(_, workspace)| workspace.path == path);
        let sized = sized.map(|(_, workspace)| workspace.clone());
        let unlisted = Workspace {
            path,
            bytes: 0,
            stays: false,
        };
        Box::pin(async move { sized.unwrap_or(unlisted) })
    }

    fn node_key(&self, _: PathBuf) -> rt::Fut<'static, Result<Vec<u8>, Phrase>> {
        Box::pin(async { Ok(unhex(NODE_KEY)) })
    }

    fn places(&self, _: &Chain) -> rt::Fut<'static, Vec<Result<Place, Phrase>>> {
        let found = self.places.iter().cloned().map(Ok);
        let unlisted = self.unlisted.iter().cloned().map(Err);
        let places: Vec<_> = found.chain(unlisted).collect();
        Box::pin(async move { places })
    }

    fn leave(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        self.did(format!("leave {}", workspace.display()));
        let refused = self.leave_refused.clone();
        Box::pin(async move { refused.map_or(Ok(()), Err) })
    }

    fn stop_node(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>> {
        self.did(format!("stop {}", workspace.display()));
        let refused = self.stop_refused.clone();
        Box::pin(async move { refused.map_or(Ok(()), Err) })
    }

    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, Why>> {
        self.did(format!("remove {what:?}"));
        let stays = self.stays.as_ref() == Some(&what);
        Box::pin(async move {
            match stays {
                true => Err(Why::NotAllowed),
                false => Ok(Ended::Done),
            }
        })
    }
}
