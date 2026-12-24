//! What an older view asks, turned into the present wire once, as its frame hands it over, and what
//! answers it turned back as it leaves: its names (`wire::methods::former`) and, from a view built
//! before `wire::BODIES_LEVEL`, its bodies with any request they carry (`wire::methods::older`).
use std::collections::HashMap;

use view_wire as wire;
use wire::methods::former::{self, Turned};
use wire::methods::{older, refusal};

#[derive(Default)]
pub struct Older {
    asked: HashMap<u64, Asked>,
}

struct Asked {
    named: Option<Turned>,
    in_borsh: Option<String>,
}

impl Asked {
    fn told(&self, body: Vec<u8>) -> former::Answer {
        let named = match &self.named {
            Some(turned) => turned.answer(&body)?,
            None => Some(body),
        };
        let (Some(body), Some(kind)) = (&named, &self.in_borsh) else {
            return Ok(named);
        };
        older::reply(kind, body).map(Some)
    }
}

impl Older {
    pub fn asked(
        &mut self,
        request: wire::Request,
        in_borsh: bool,
    ) -> Result<wire::Request, String> {
        let wire::Request { id, kind, payload } = request;
        let payload = match in_borsh {
            true => older::request(&kind, &payload)?,
            false => payload,
        };
        let mut named = former::now(&kind, &payload).transpose()?;
        let in_borsh = in_borsh.then(|| kind.clone());
        let request = match &mut named {
            Some(turned) => wire::Request {
                id,
                kind: turned.kind.to_owned(),
                payload: std::mem::take(&mut turned.payload),
            },
            None => wire::Request { id, kind, payload },
        };
        let is_older = named.is_some() || in_borsh.is_some();
        if is_older {
            self.asked.insert(id, Asked { named, in_borsh });
        }
        Ok(request)
    }

    pub fn answered(&mut self, events: &mut Vec<wire::Event>) {
        events.retain_mut(|event| self.leaves(event));
    }

    fn leaves(&mut self, event: &mut wire::Event) -> bool {
        let wire::Event::Response { id, result, done } = event else {
            return true;
        };
        let Some(asked) = self.asked.get(id) else {
            return true;
        };
        let told = std::mem::replace(result, Ok(Vec::new())).and_then(|body| {
            (asked.told(body)).map_err(|error| wire::Error::new(refusal::HOST_FAULT, error))
        });
        if *done {
            self.asked.remove(id);
        }
        match told {
            Ok(None) => return false,
            Ok(Some(body)) => *result = Ok(body),
            Err(error) => *result = Err(error),
        }
        true
    }

    pub fn cancelled(&mut self, id: u64) {
        self.asked.remove(&id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wire::methods::{self, Change, Method as _};

    fn response(id: u64, body: Vec<u8>, done: bool) -> wire::Event {
        wire::Event::Response {
            id,
            result: Ok(body),
            done,
        }
    }

    fn told(older: &mut Older, event: wire::Event) -> Option<Vec<u8>> {
        let mut events = vec![event];
        older.answered(&mut events);
        let [wire::Event::Response { result, .. }] = &events[..] else {
            return None;
        };
        Some(result.clone().unwrap())
    }

    fn ask(kind: &str, id: u64, payload: Vec<u8>) -> wire::Request {
        wire::Request {
            id,
            kind: kind.into(),
            payload,
        }
    }

    #[test]
    fn a_view_built_before_the_level_asks_and_is_answered_in_borsh() {
        let mut older = Older::default();
        let asked = ask("program.changes", 3, methods::encode(&"chat".to_owned()));
        let asked = older.asked(asked, true).unwrap();
        assert_eq!(asked.kind, "program.changes");
        assert_eq!(
            wire::decode_asked::<String>(&asked.payload),
            Ok("chat".to_owned())
        );

        let change = Some(Change {
            height: 7,
            keys: Vec::new(),
        });
        for done in [false, true] {
            let read = told(&mut older, response(3, wire::encode(&change), done)).unwrap();
            assert_eq!(methods::decode::<Option<Change>>(&read), Ok(change.clone()));
        }
        assert!(older.asked.is_empty());
    }

    #[test]
    fn a_request_that_does_not_read_is_refused_and_leaves_nothing_behind() {
        let mut older = Older::default();
        assert!(
            older
                .asked(ask("program.changes", 1, vec![1]), true)
                .is_err()
        );
        assert!(older.asked(ask("link.open", 1, vec![0xc1]), false).is_err());
        older.asked(ask("program.heads", 2, vec![]), true).unwrap();
        older.cancelled(2);
        assert!(older.asked.is_empty());
    }

    #[test]
    fn a_program_s_own_answer_leaves_as_it_came() {
        let mut older = Older::default();
        let call = methods::Call {
            target: "chat".into(),
            body: vec![1, 2],
        };
        let asked = ask("program.query", 4, methods::encode(&call));
        older.asked(asked, true).unwrap();
        let answer = told(&mut older, response(4, vec![9, 9], true));
        assert_eq!(answer, Some(vec![9, 9]));
    }

    #[test]
    fn a_former_name_reaches_the_app_as_the_one_in_its_place() {
        for in_borsh in [false, true] {
            let mut older = Older::default();
            let link = "duck://duckpond-725bcad1/chat/general".to_owned();
            let body = match in_borsh {
                true => methods::encode(&link),
                false => wire::encode(&link),
            };
            let asked = older.asked(ask("link.window", 5, body), in_borsh).unwrap();
            assert_eq!(asked.kind, methods::LinkVisit::KIND);
            let visit = methods::LinkVisit::decode_request(&asked.payload).unwrap();
            assert_eq!(visit.link, link);
            assert_eq!(visit.place, methods::LinkPlace::Window);
            assert!(told(&mut older, response(5, wire::encode(&()), true)).is_some());
            assert!(older.asked.is_empty());
        }
    }

    #[test]
    fn a_view_that_put_what_the_node_offers_hears_of_its_end_alone() {
        let mut older = Older::default();
        let blob = format!("sha256:{}", "02".repeat(32));
        let asked = ask("op.core_put", 6, wire::encode(&blob));
        let asked = older.asked(asked, false).unwrap();
        assert_eq!(asked.kind, methods::OpPut::KIND);
        let sent = wire::encode(&methods::Putting::Sent(7));
        assert_eq!(told(&mut older, response(6, sent, false)), None);
        let held = wire::encode(&methods::Putting::Held(vec![[2; 32]]));
        let ended = told(&mut older, response(6, held, true)).unwrap();
        assert_eq!(wire::decode::<()>(&ended), Ok(()));
        assert!(older.asked.is_empty());
    }
}
