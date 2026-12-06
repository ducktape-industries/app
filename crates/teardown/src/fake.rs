//! A host that answers each program's queries from a script, by how many ops were sent before,
//! and keeps every op; a computer that keeps what it was asked to do; for the steps' tests.

use std::path::PathBuf;
use std::sync::Mutex;

use abi::Refusal;
use noded_client::{Client, SignError, Signer};
use serde_json::Value;

use crate::{Chain, Computer, Ended, Host, Node, Place, What, Workspace};

#[derive(Default)]
pub struct Fake {
    answers: Vec<(String, usize, Value)>,
    refusals: Vec<(String, Refusal)>,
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
        self.refusals.push((called.to_owned(), refusal));
        self
    }

    pub fn sent(&self) -> Vec<(String, Value)> {
        self.sent.lock().expect("the ops sent").clone()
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
    fn ask<'a>(&'a self, program: &'a str, query: Value) -> rt::Fut<'a, Result<Value, Refusal>> {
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
        Box::pin(async move {
            match refused {
                Some(refusal) => Err(refusal),
                None => answer.ok_or_else(|| Refusal::new(abi::reason::INVALID_INPUT, unanswered)),
            }
        })
    }

    fn encode<'a>(&'a self, _: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Refusal>> {
        let bytes = serde_json::to_vec(&op).unwrap_or_default();
        Box::pin(async move { Ok(bytes) })
    }

    fn send<'a>(&'a self, program: &'a str, op: Value) -> rt::Fut<'a, Result<Vec<u8>, Refusal>> {
        let called = Fake::called(program, &op);
        self.sent
            .lock()
            .expect("the ops sent")
            .push((program.to_owned(), op));
        let refused = (self.refusals.iter())
            .find(|(refused, _)| *refused == called)
            .map(|(_, refusal)| refusal.clone());
        Box::pin(async move {
            match refused {
                Some(refusal) => Err(refusal),
                None => Ok(Vec::new()),
            }
        })
    }

    fn hold<'a>(&'a self, _: Vec<blob::contract::Entry>) -> rt::Fut<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn put<'a>(&'a self, _: Vec<(String, Vec<u8>)>) -> rt::Fut<'a, Result<Vec<[u8; 32]>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

pub struct Keyless;

impl Signer for Keyless {
    fn public_key(&self) -> [u8; 32] {
        [7; 32]
    }

    fn sign<'a>(&'a self, _: &'a [u8], _: &'a [u8]) -> rt::Fut<'a, Result<[u8; 64], SignError>> {
        Box::pin(async { Err(SignError("this signer holds no key".to_owned())) })
    }
}

pub fn unreached() -> Client {
    Client::new("http://127.0.0.1:9")
}

pub fn node<'a>(client: &'a Client, host: &'a Fake) -> Node<'a> {
    Node {
        client,
        network: "ending",
        signer: &Keyless,
        host,
    }
}

pub const NODE: &str = "/home/person/.ducktape/nodes/1a2b3c4d";

pub fn workspace_at(path: &str) -> Workspace {
    Workspace {
        path: PathBuf::from(path),
        bytes: 4096,
    }
}

#[derive(Default)]
pub struct Desk {
    pub workspaces: Vec<(Chain, Workspace)>,
    pub places: Vec<Place>,
    pub leave_refused: Option<String>,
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
    fn profile(&self) -> Option<String> {
        None
    }

    fn workspace(&self, chain: &Chain) -> rt::Fut<'static, Result<Option<Workspace>, String>> {
        let named = (self.workspaces.iter())
            .find(|(held, _)| held == chain)
            .map(|(_, workspace)| workspace.clone());
        Box::pin(async move { Ok(named) })
    }

    fn places(&self, _: &Chain, _: Option<&str>) -> rt::Fut<'static, Result<Vec<Place>, String>> {
        let places = self.places.clone();
        Box::pin(async move { Ok(places) })
    }

    fn leave(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), String>> {
        self.did(format!("leave {}", workspace.display()));
        let refused = self.leave_refused.clone();
        Box::pin(async move { refused.map_or(Ok(()), Err) })
    }

    fn stop_node(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), String>> {
        self.did(format!("stop {}", workspace.display()));
        Box::pin(async { Ok(()) })
    }

    fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, String>> {
        self.did(format!("remove {what:?}"));
        Box::pin(async { Ok(Ended::Done) })
    }
}
