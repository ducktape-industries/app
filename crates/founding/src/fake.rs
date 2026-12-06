//! A host that answers each program's queries from a script, a query scripted more than once in
//! turn, and keeps every op it is sent, and a signer that holds no key, for the steps' tests.

use std::sync::Mutex;

use abi::Refusal;
use noded_client::{Client, SignError, Signer};
use serde_json::Value;

use crate::{Host, Node};

#[derive(Default)]
pub struct Fake {
    answers: Mutex<Vec<(String, Value)>>,
    refusals: Vec<(String, Refusal)>,
    sent: Mutex<Vec<(String, Value)>>,
}

impl Fake {
    pub fn answering(answers: &[(&str, Value)]) -> Fake {
        let answers = answers
            .iter()
            .map(|(called, answer)| ((*called).to_owned(), answer.clone()));
        Fake {
            answers: Mutex::new(answers.collect()),
            ..Fake::default()
        }
    }

    pub fn refusing(mut self, called: &str, refusal: Refusal) -> Fake {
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
        let mut answers = self.answers.lock().expect("the answers");
        let first = answers.iter().position(|(asked, _)| *asked == called);
        let last = answers.iter().rposition(|(asked, _)| *asked == called);
        let answer = match first {
            Some(first) if Some(first) != last => Some(answers.remove(first).1),
            Some(first) => Some(answers[first].1.clone()),
            None => None,
        };
        drop(answers);
        let unanswered = format!("nothing answers {called}");
        Box::pin(async move {
            answer.ok_or_else(|| Refusal::new(abi::reason::INVALID_INPUT, unanswered))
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

    fn put<'a>(
        &'a self,
        blobs: Vec<(String, Vec<u8>)>,
    ) -> rt::Fut<'a, Result<Vec<[u8; 32]>, String>> {
        let ids = (0..blobs.len()).map(|at| [at as u8; 32]).collect();
        Box::pin(async move { Ok(ids) })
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
        network: "founding",
        signer: &Keyless,
        host,
    }
}
