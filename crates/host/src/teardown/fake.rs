//! A host that runs the programs a founded network runs, answers their queries from a script by how many ops were sent
//! before, and keeps every op; a node that hears a number of blocks; a computer that keeps what it was asked to do.

use std::path::PathBuf;
use std::sync::Mutex;

use abi::Refusal;
use ducktape_locale::Phrase;
use futures::StreamExt as _;
use noded_client::programs::{Host, Node, Unanswered};
use noded_client::{Client, SignError, Signer};
use serde_json::Value;

use super::{
    Blocks, Chain, Computer, Counted, Ended, Found, Link, Over, Place, Reach, Standing, Tells,
    Told, What, Why, Workspace,
};

/// The programs a teardown asks, by the ids programs' founding.toml founds a network with.
const FOUNDED: [&str; 3] = ["valset", "identity", "crosspond"];

#[derive(Default)]
pub struct Fake {
    answers: Vec<(String, usize, Value)>,
    refusals: Vec<(String, Unanswered)>,
    unknown: Vec<String>,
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

    /// The program is from before the op `called`.
    pub fn before(mut self, called: &str) -> Fake {
        self.unknown.push(called.to_owned());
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

    fn encode<'a>(
        &'a self,
        program: &'a str,
        op: Value,
    ) -> rt::Fut<'a, Result<Vec<u8>, Unanswered>> {
        let is_unknown = self.unknown.contains(&Fake::called(program, &op));
        let bytes = serde_json::to_vec(&op).unwrap_or_default();
        Box::pin(async move {
            match is_unknown {
                true => Err(Unanswered::Unasked(Phrase::as_is("no such op"))),
                false => Ok(bytes),
            }
        })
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

/// A node that hears so many blocks, one each time it is asked, and none after.
#[derive(Default)]
pub struct Heard(pub usize);

impl Blocks for Heard {
    fn blocks(&self) -> rt::BoxStream<'_, Result<(), String>> {
        Box::pin(futures::stream::iter(0..self.0).map(|_| Ok(())))
    }
}

pub fn reach<'a>(client: &'a Client, host: &'a Fake, blocks: &'a Heard) -> Reach<'a> {
    Reach {
        node: Node {
            client,
            network: "ending",
            signer: &Keyless,
            host,
        },
        blocks,
    }
}

pub const NODE: &str = "/home/person/.ducktape/nodes/1a2b3c4d";

pub fn ending() -> Chain {
    Chain {
        name: "ending".to_owned(),
        founded: 1,
        genesis: None,
    }
}

pub fn standing(counted: Counted) -> Standing {
    Standing {
        counted,
        links: Ok(Vec::new()),
        hears: Ok(None),
    }
}

pub fn link(id: u64, name: &str) -> Link {
    Link {
        id,
        name: name.to_owned(),
        closed: false,
    }
}

pub fn workspace_at(path: &str) -> Workspace {
    Workspace {
        path: PathBuf::from(path),
        bytes: 4096,
        stays: false,
    }
}

pub struct Desk {
    pub workspaces: Vec<(Chain, Workspace)>,
    pub unsaid: Vec<(PathBuf, Phrase)>,
    pub places: Vec<Place>,
    pub unlisted: Option<Phrase>,
    pub counted: Result<Counted, Why>,
    pub leave_refused: Option<Why>,
    /// What a node is taken off over that it stays for, whichever node it is.
    pub node_stays: Vec<Over>,
    pub stays: Option<What>,
    pub done: Mutex<Vec<String>>,
}

impl Default for Desk {
    fn default() -> Desk {
        Desk {
            workspaces: Vec::new(),
            unsaid: Vec::new(),
            places: Vec::new(),
            unlisted: None,
            counted: Ok(Counted::Out),
            leave_refused: None,
            node_stays: Vec::new(),
            stays: None,
            done: Mutex::default(),
        }
    }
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
    fn workspace(&self, network: &Chain) -> rt::Fut<'static, Result<Found, Phrase>> {
        let named = (self.workspaces.iter())
            .find(|(held, _)| held == network)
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

    fn places(&self, _: &Chain) -> rt::Fut<'static, Vec<Result<Place, Phrase>>> {
        let found = self.places.iter().cloned().map(Ok);
        let unlisted = self.unlisted.iter().cloned().map(Err);
        let places: Vec<_> = found.chain(unlisted).collect();
        Box::pin(async move { places })
    }

    fn counted(&self, _: &Chain, _: Option<PathBuf>) -> rt::Fut<'static, Result<Counted, Why>> {
        let counted = self.counted.clone();
        Box::pin(async move { counted })
    }

    fn leave(&self, _: &Chain, node: Option<PathBuf>) -> rt::Fut<'static, Result<(), Why>> {
        let by = node.map_or_else(|| "its halo".to_owned(), |node| node.display().to_string());
        self.did(format!("leave by {by}"));
        let refused = self.leave_refused.clone();
        Box::pin(async move { refused.map_or(Ok(()), Err) })
    }

    fn take_off(
        &self,
        node: PathBuf,
        over: Over,
        tells: Tells,
    ) -> rt::Fut<'static, Result<Ended, Why>> {
        self.did(format!("take off {} over {over:?}", node.display()));
        let stays = self.node_stays.contains(&over);
        Box::pin(async move {
            if stays {
                return Err(Why::Logged);
            }
            let _ = tells.unbounded_send(Told::LetGo);
            Ok(Ended::Done)
        })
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
