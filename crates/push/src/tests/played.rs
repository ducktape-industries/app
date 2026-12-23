//! A node this test plays, over the wire the app speaks to one: what its network keeps of this device,
//! and each op it took.
use abi::open::Open;
use noded_client::wire::{self, Ask, Status, Submitted};
use notifications_contract as notifications;
use push_contract::{Authority, Op, Path, Query, ROLE, Registration, RelayAt, Reply, Routed};
use std::collections::BTreeSet;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

const PUSH: &str = "org/push";
const IDENTITY: &str = "org/identity";
const NOTICES: &str = "org/notices";
/// Ed25519's base point, a public key a letter seals to, which bytes written at random often are not.
const KEY: [u8; 32] = {
    let mut key = [0x66; 32];
    key[0] = 0x58;
    key
};

pub(super) struct Played {
    pub routed: bool,
    /// Whether it refuses to enroll a device.
    pub refuses: bool,
    pub enrolled: Option<Registration>,
    pub readers: BTreeSet<Vec<u8>>,
    pub took: Vec<&'static str>,
}

pub(super) fn started() -> (String, Arc<Mutex<Played>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let network = Arc::new(Mutex::new(Played {
        routed: true,
        refuses: false,
        enrolled: None,
        readers: BTreeSet::new(),
        took: Vec::new(),
    }));
    let played = network.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (stream, played) = (stream.unwrap(), played.clone());
            std::thread::spawn(move || answer(stream, &played));
        }
    });
    (url, network)
}

fn answer(mut stream: TcpStream, played: &Mutex<Played>) {
    let mut reads = BufReader::new(stream.try_clone().unwrap());
    while let Some((path, body)) = request(&mut reads) {
        let mut played = played.lock().unwrap();
        let answer = match path.as_str() {
            wire::route::STATUS => abi::encode(&status()),
            wire::route::QUERY => abi::encode(&played.reply(&body)),
            wire::route::SUBMIT => abi::encode(&played.take(&body)),
            other => panic!("nothing asks {other}"),
        };
        drop(played);
        let length = answer.len();
        let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\n\r\n");
        if stream
            .write_all(&[head.as_bytes(), &answer].concat())
            .is_err()
        {
            return;
        }
    }
}

fn request(reads: &mut BufReader<TcpStream>) -> Option<(String, Vec<u8>)> {
    let mut line = String::new();
    reads.read_line(&mut line).ok()?;
    let path = line.split(' ').nth(1)?.split('?').next()?.to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        reads.read_line(&mut header).ok()?;
        let header = header.trim().to_lowercase();
        if header.is_empty() {
            break;
        }
        if let Some(said) = header.strip_prefix("content-length: ") {
            length = said.parse().ok()?;
        }
    }
    let mut body = vec![0; length];
    reads.read_exact(&mut body).ok()?;
    Some((path, body))
}

pub(super) fn status() -> Status {
    Status {
        network: "home".into(),
        time: 1,
        block_time_ms: 2,
        epoch_length: 3,
        height: 4,
        tip: [5; 32],
        root: abi::Root([6; 32]),
        epoch: 7,
        identity: vec![8; 32],
        contract: wire::NODE_CONTRACT,
        genesis: [9; 32],
        roles: abi::Roles::from_iter([
            (ROLE, PUSH),
            (abi::role::IDENTITY, IDENTITY),
            (notifications::ROLE, NOTICES),
        ]),
    }
}

impl Played {
    fn reply(&self, body: &[u8]) -> Vec<u8> {
        let asked: wire::Query = abi::decode(body).unwrap();
        let (target, payload) = match asked.ask {
            Ask::Signed(frame) => {
                let frame: wire::Frame = abi::decode(&frame).unwrap();
                (frame.body.target, frame.body.payload)
            }
            Ask::Unsigned { target, payload } => (target, payload),
        };
        match target.as_str() {
            PUSH => abi::encode(&self.push(abi::decode(&payload).unwrap())),
            IDENTITY => abi::encode(&self.identity(abi::decode(&payload).unwrap())),
            NOTICES => abi::encode(&notifications::Reply::Received(Some(0))),
            other => panic!("nothing asks {other}"),
        }
    }

    fn push(&self, asked: Query) -> Reply {
        match asked {
            Query::Outbound => Reply::Authority(Some(Authority {
                path: Path::Local {
                    network: b"home".to_vec(),
                },
                key: KEY,
            })),
            Query::Registered { .. } => Reply::Registered(self.enrolled.clone().map(Open::from)),
            Query::Routed => {
                let route = Routed {
                    link: None,
                    key: KEY,
                    relay: RelayAt {
                        at: "https://relay.example".into(),
                        key: KEY,
                        web: None,
                    },
                };
                Reply::Routed(self.routed.then(|| Open::from(route)))
            }
            _ => panic!("push is asked something else"),
        }
    }

    fn identity(&self, asked: ::identity::Query) -> ::identity::Reply {
        match asked {
            ::identity::Query::Generation { .. } => ::identity::Reply::Generation(2),
            ::identity::Query::ReadsAs { key } => {
                ::identity::Reply::Number(self.readers.contains(&key).then_some(15))
            }
            _ => panic!("identity is asked something else"),
        }
    }

    fn take(&mut self, body: &[u8]) -> Submitted {
        let submit: wire::Submit = abi::decode(body).unwrap();
        let frame: wire::Frame = abi::decode(&submit.frame).unwrap();
        let (target, payload) = (frame.body.target, frame.body.payload);
        let took = match target.as_str() {
            PUSH => self.enroll(abi::decode(&payload).unwrap()),
            IDENTITY => self.read_by(abi::decode(&payload).unwrap()),
            other => panic!("nothing is sent {other}"),
        };
        let outcome = match took {
            Some(took) => {
                self.took.push(took);
                abi::Outcome::Applied { output: Vec::new() }
            }
            None => {
                let refused = abi::Refusal::new(abi::reason::UNAUTHORIZED, "no");
                abi::Outcome::Rejected(refused)
            }
        };
        Submitted::Preconfirmed(wire::Receipt {
            program: target.as_str().into(),
            outcome,
            events: Vec::new(),
            nested: Vec::new(),
        })
    }

    fn enroll(&mut self, op: Op) -> Option<&'static str> {
        match op {
            Op::Unregister => {
                self.enrolled = None;
                Some("unregister")
            }
            Op::Enroll { .. } if self.refuses => None,
            Op::Enroll { sender, sealed } => {
                self.enrolled = Some(Registration {
                    generation: 2,
                    sender,
                    order: 1,
                    sealed: sealed.bytes,
                });
                Some("enroll")
            }
            _ => panic!("push is sent something else"),
        }
    }

    fn read_by(&mut self, op: ::identity::Op) -> Option<&'static str> {
        match op {
            ::identity::Op::AddReaderKey { key, .. } => {
                self.readers.insert(key).then_some("add reader")
            }
            ::identity::Op::RemoveKey { key, .. } => {
                self.readers.remove(&key).then_some("remove reader")
            }
            _ => panic!("identity is sent something else"),
        }
    }
}
