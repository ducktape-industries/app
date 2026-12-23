//! A view built before `wire::BODIES_LEVEL`: what it asks is turned into the wire's codec once, as
//! its frame hands it over and with any request it carries, and what answers it is turned back as
//! it leaves (`wire::methods::older`).
use std::collections::HashMap;

use view_wire as wire;
use wire::methods::{older, refusal};

#[derive(Default)]
pub struct Older {
    answered_as: HashMap<u64, String>,
}

impl Older {
    pub fn asked(&mut self, id: u64, kind: &str, payload: &[u8]) -> Result<Vec<u8>, String> {
        let older::Asked { body, answered_as } = older::request(kind, payload)?;
        self.answered_as.insert(id, answered_as);
        Ok(body)
    }

    pub fn answered(&mut self, events: &mut [wire::Event]) {
        for event in events {
            let wire::Event::Response { id, result, done } = event else {
                continue;
            };
            let Some(kind) = self.answered_as.get(id) else {
                continue;
            };
            let turned = std::mem::replace(result, Ok(Vec::new())).and_then(|body| {
                older::reply(kind, &body)
                    .map_err(|error| wire::Error::new(refusal::HOST_FAULT, error))
            });
            *result = turned;
            if *done {
                self.answered_as.remove(id);
            }
        }
    }

    pub fn cancelled(&mut self, id: u64) {
        self.answered_as.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire::methods::{self, Change};

    fn response(id: u64, body: Vec<u8>, done: bool) -> wire::Event {
        wire::Event::Response {
            id,
            result: Ok(body),
            done,
        }
    }

    fn told(older: &mut Older, event: wire::Event) -> Vec<u8> {
        let mut events = [event];
        older.answered(&mut events);
        let [wire::Event::Response { result, .. }] = events else {
            unreachable!()
        };
        result.unwrap()
    }

    #[test]
    fn a_view_built_before_the_level_asks_and_is_answered_in_borsh() {
        let mut older = Older::default();
        let body = older
            .asked(3, "program.changes", &methods::encode(&"chat".to_owned()))
            .unwrap();
        assert_eq!(wire::decode_asked::<String>(&body), Ok("chat".to_owned()));

        let change = Some(Change {
            height: 7,
            keys: Vec::new(),
        });
        for done in [false, true] {
            let read = told(&mut older, response(3, wire::encode(&change), done));
            assert_eq!(methods::decode::<Option<Change>>(&read), Ok(change.clone()));
        }
        assert!(older.answered_as.is_empty());
    }

    #[test]
    fn a_request_that_does_not_read_is_refused_and_leaves_nothing_behind() {
        let mut older = Older::default();
        assert!(older.asked(1, "program.changes", &[1]).is_err());
        older.asked(2, "program.heads", &[]).unwrap();
        older.cancelled(2);
        assert!(older.answered_as.is_empty());
    }

    #[test]
    fn a_program_s_own_answer_leaves_as_it_came() {
        let mut older = Older::default();
        let call = methods::Call {
            target: "chat".into(),
            body: vec![1, 2],
        };
        older
            .asked(4, "program.query", &methods::encode(&call))
            .unwrap();
        assert_eq!(told(&mut older, response(4, vec![9, 9], true)), [9, 9]);
    }
}
