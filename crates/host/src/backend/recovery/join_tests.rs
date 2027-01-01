//! Coming back by the words, on a chain of one account that keeps keys as identity does.

use std::cell::RefCell;
use std::sync::Arc;

use abi::{Refusal, reason};
use futures::channel::mpsc::{UnboundedSender, unbounded};
use futures::{SinkExt as _, StreamExt as _};
use identity::{Account, Card, Control};
use identity_contract::{Op as Sent, PageResponse, Query as Asked, Reply as Told};
use noded_client::capabilities::TX_FIND;
use noded_client::wire::{
    self, Ask, Frame, Head, Located, Receipt, Submit, Submitted, Tx, TxFind, TxFound, route,
};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use super::*;

const ACCOUNT: u64 = 7;
const LOST: [u8; 4] = *b"lost";
const WORDS_OF_A_TERMINAL: &str = "abandon abandon abandon abandon abandon abandon abandon abandon \
     abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon \
     abandon abandon abandon abandon art";

/// A device as it came onto the account: by which key, and whether that one was a recovery key by then.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Came {
    by: Vec<u8>,
    a_recovery_key: bool,
}

struct Chain {
    height: u64,
    keys: Vec<Key>,
    guards: Vec<Vec<u8>>,
    published: Vec<RecoveryKey>,
    knows_recovery_keys: bool,
    refuse_device: bool,
    device: Vec<u8>,
    came: Option<Came>,
    carried: Vec<Located>,
    heads: Vec<UnboundedSender<Vec<u8>>>,
}

fn held(scheme: abi::Scheme, key: Vec<u8>, label: Option<String>) -> Key {
    Key {
        scheme,
        key,
        label,
        added_at: 0,
    }
}

fn page<T>(items: Vec<T>) -> PageResponse<T> {
    PageResponse {
        height: 1,
        items,
        next: None,
    }
}

impl Chain {
    fn holds(&self, key: &[u8]) -> bool {
        self.keys.iter().any(|held| held.key == key)
    }

    fn publishes(&self, key: &[u8]) -> bool {
        self.published.iter().any(|words| words.key == key)
    }

    fn head(&self) -> Vec<u8> {
        abi::encode(&Head {
            height: self.height,
            id: [1; 32],
            time: 0,
        })
    }

    fn puts_on(&mut self, key: Key, by: Vec<u8>) -> Result<Vec<u8>, Refusal> {
        let lets_it_in = self.holds(&by) && (self.guards.is_empty() || self.guards.contains(&by));
        if !lets_it_in {
            return Err(Refusal::new(
                reason::UNAUTHORIZED,
                "no key that lets one in",
            ));
        }
        if self.holds(&key.key) {
            return Ok(Vec::new());
        }
        if key.key == self.device {
            if self.refuse_device {
                return Err(Refusal::new(reason::UNAUTHORIZED, "the device was refused"));
            }
            self.came = Some(Came {
                a_recovery_key: self.publishes(&by),
                by,
            });
        }
        self.keys.push(key);
        Ok(Vec::new())
    }

    fn ran(&mut self, signer: Vec<u8>, op: Sent) -> Result<Vec<u8>, Refusal> {
        match op {
            Sent::AddKey {
                scheme,
                label,
                consent,
            } => self.puts_on(held(scheme, signer, label), consent.key),
            Sent::AddGuard {
                scheme,
                label,
                consent,
                ..
            } => {
                let guard = consent.key.clone();
                self.puts_on(held(scheme, consent.key, label), signer)?;
                self.guards.push(guard);
                Ok(Vec::new())
            }
            Sent::PublishRecoveryKey {
                scheme,
                sealing_key,
            } if self.holds(&signer) => {
                self.published.push(RecoveryKey {
                    key: signer,
                    scheme,
                    sealing_key,
                    published_at: 0,
                });
                Ok(Vec::new())
            }
            Sent::RemoveKey { key, .. } if key == signer => {
                self.keys.retain(|held| held.key != key);
                self.guards.retain(|guard| *guard != key);
                Ok(Vec::new())
            }
            _ => Err(Refusal::new(reason::INVALID_INPUT, "no op of a return")),
        }
    }

    fn told(&self, reader: &[u8], query: Asked) -> Result<Told, Refusal> {
        let members_only = matches!(query, Asked::Guards { .. } | Asked::RecoveryKeys { .. });
        let refused = members_only && !self.holds(reader);
        if refused {
            return Err(Refusal::new(reason::UNAUTHORIZED, "only a member reads"));
        }
        Ok(match query {
            Asked::OfKey { key } => Told::Number(self.holds(&key).then_some(ACCOUNT)),
            Asked::Generation { .. } => Told::Generation(0),
            Asked::Get { number } => Told::Account(Some(Account {
                number,
                card: Card {
                    name: "ada".into(),
                    avatar: None,
                    bio: None,
                    updated_at: 0,
                },
                control: Control::User {
                    keys: self.keys.clone(),
                },
            })),
            Asked::Guards { .. } => {
                let keys = self.keys.iter();
                let guards = keys.filter(|held| self.guards.contains(&held.key));
                Told::Guards(page(guards.cloned().collect()))
            }
            Asked::RecoveryKeys { .. } if self.knows_recovery_keys => {
                Told::RecoveryKeys(page(self.published.clone()))
            }
            Asked::RecoverySeals { .. } if self.knows_recovery_keys => {
                Told::RecoverySeals(page(Vec::new()))
            }
            _ => return Err(Refusal::new(reason::INVALID_INPUT, "no such query")),
        })
    }

    fn submitted(&mut self, submit: &Submit) -> Submitted {
        let Frame { body, .. } = abi::decode(&submit.frame).unwrap();
        let ran = self.ran(body.signer.clone(), abi::decode(&body.payload).unwrap());
        let receipt = Receipt {
            program: body.target.clone(),
            outcome: match ran {
                Ok(output) => abi::Outcome::Applied { output },
                Err(refusal) => abi::Outcome::Rejected(refusal),
            },
            events: Vec::new(),
            nested: Vec::new(),
        };
        self.height += 1;
        self.carried.push(Located {
            height: self.height,
            position: 0,
            time: 0,
            tx: Tx {
                hash: body.id(),
                signer: body.signer,
                anchor: body.anchor,
                target: body.target,
                size: 0,
                payload: None,
                receipt: Some(receipt.clone()),
            },
        });
        let head = self.head();
        self.heads
            .retain(|to| to.unbounded_send(head.clone()).is_ok());
        Submitted::Preconfirmed(receipt)
    }

    fn answered(&mut self, path: &str, body: &[u8]) -> Result<Vec<u8>, Refusal> {
        match path {
            route::CAPABILITIES => Ok(abi::encode(&vec![TX_FIND.to_owned()])),
            route::SUBMIT => Ok(abi::encode(&self.submitted(&abi::decode(body).unwrap()))),
            route::TX_FIND => {
                let ask: TxFind = abi::decode(body).unwrap();
                let carried = self.carried.iter().find(|it| it.tx.hash == ask.hash);
                Ok(abi::encode(&TxFound {
                    located: Some(carried.expect("this node carries every submit").clone()),
                    covers: None,
                }))
            }
            route::QUERY => {
                let query: wire::Query = abi::decode(body).unwrap();
                let Ask::Signed(frame) = query.ask else {
                    panic!("an unsigned query");
                };
                let frame: Frame = abi::decode(&frame).unwrap();
                if frame.body.target == "programs" {
                    let filled = ::programs::Reply::Filled(Vec::new());
                    return Ok(abi::encode(&abi::encode(&filled)));
                }
                let reply = self.told(
                    &frame.body.signer,
                    abi::decode(&frame.body.payload).unwrap(),
                )?;
                Ok(abi::encode(&abi::encode(&reply)))
            }
            path => Err(Refusal::new(reason::NOT_FOUND, path.to_owned())),
        }
    }
}

async fn serve(chain: &RefCell<Chain>, stream: TcpStream) {
    let mut stream = BufReader::new(stream);
    let mut first = String::new();
    if stream.read_line(&mut first).await.unwrap() == 0 {
        return;
    }
    let path = first.split_whitespace().nth(1).unwrap();
    if path.starts_with(route::HEADS) {
        let (to, mut heads) = unbounded();
        {
            let mut chain = chain.borrow_mut();
            to.unbounded_send(chain.head()).unwrap();
            chain.heads.push(to);
        }
        let (read, write) = tokio::io::split(stream);
        let socket = tokio::io::join(first.as_bytes().chain(read), write);
        let mut socket = tokio_tungstenite::accept_async(socket).await.unwrap();
        while let Some(head) = heads.next().await {
            if socket.send(Message::Binary(head)).await.is_err() {
                return;
            }
        }
        return;
    }
    let (mut line, mut length) = (String::new(), 0);
    while stream.read_line(&mut line).await.unwrap_or(0) > 2 {
        let sized = line
            .split_once(':')
            .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
        if let Some((_, value)) = sized {
            length = value.trim().parse().unwrap();
        }
        line.clear();
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    let answered = chain.borrow_mut().answered(path, &body);
    let (status, answer) = match answered {
        Ok(answer) => ("200 OK", answer),
        Err(refusal) => ("400 Bad Request", abi::encode(&refusal)),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(&[head.as_bytes(), &answer].concat()).await;
}

fn words() -> Words {
    words_of_phrase(WORDS_OF_A_TERMINAL).unwrap()
}

fn moved() -> Vec<u8> {
    Signer::public_key(&words().moved)
}

fn classical() -> Vec<u8> {
    Signer::public_key(&words().classical)
}

fn lost(scheme: abi::Scheme, first: Vec<u8>) -> Chain {
    Chain {
        height: 1,
        keys: vec![
            held(scheme, first, None),
            held(abi::Scheme::MlDsa65, LOST.into(), Some("Phone".into())),
        ],
        guards: Vec::new(),
        published: Vec::new(),
        knows_recovery_keys: true,
        refuse_device: false,
        device: Signer::public_key(&device()),
        came: None,
        carried: Vec::new(),
        heads: Vec::new(),
    }
}

fn device() -> mldsa::SigningKey {
    mldsa::SigningKey::from_seed(&[9; 32])
}

async fn typed(network: &str, chain: &RefCell<Chain>) -> Result<Option<(u64, String)>, Phrase> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let client = RpcClient::at(url);
    client.heard_roles(&crate::backend::test_roles());
    client.heard(wire::Tip {
        height: chain.borrow().height,
        id: [1; 32],
    });
    let seat = crate::backend::test_seat(network);
    seat.seat_key(Arc::new(device())).await;
    let serves = async {
        let mut requests = futures::stream::FuturesUnordered::new();
        loop {
            tokio::select! {
                accepted = listener.accept() => {
                    let (stream, _) = accepted.unwrap();
                    requests.push(serve(chain, stream));
                }
                Some(()) = requests.next(), if !requests.is_empty() => {}
            }
        }
    };
    tokio::select! {
        _ = serves => unreachable!("it serves for as long as it is asked"),
        joined = join_with_recovery_key(&client, &seat, WORDS_OF_A_TERMINAL) => joined,
    }
}

async fn comes_back(network: &str, chain: Chain) -> Chain {
    let chain = RefCell::new(chain);
    let joined = typed(network, &chain).await.unwrap();
    assert_eq!(joined, Some((ACCOUNT, "ada".to_owned())));
    chain.into_inner()
}

fn on(chain: &Chain) -> Vec<Vec<u8>> {
    chain.keys.iter().map(|held| held.key.clone()).collect()
}

fn by_a_recovery_key() -> Option<Came> {
    Some(Came {
        by: moved(),
        a_recovery_key: true,
    })
}

#[tokio::test]
async fn words_from_a_founding_are_the_recovery_key_by_the_time_they_let_a_device_in() {
    let lost = lost(abi::Scheme::MlDsa65, moved());
    let chain = comes_back("back-founding", lost).await;
    assert_eq!(chain.came, by_a_recovery_key());
    assert_eq!(chain.published.len(), 1, "published once");
    assert_eq!(on(&chain), [moved(), LOST.into(), chain.device.clone()]);
}

#[tokio::test]
async fn older_words_let_a_device_in_by_the_key_that_stays() {
    let lost = lost(abi::Scheme::Ed25519, classical());
    let chain = comes_back("back-older", lost).await;
    assert_eq!(chain.came, by_a_recovery_key());
    assert_eq!(on(&chain), [LOST.into(), moved(), chain.device.clone()]);
}

#[tokio::test]
async fn older_words_that_are_a_guard_hand_that_on_before_they_let_a_device_in() {
    let mut lost = lost(abi::Scheme::Ed25519, classical());
    lost.guards = vec![classical()];
    let chain = comes_back("back-guard", lost).await;
    assert_eq!(chain.came, by_a_recovery_key());
    assert_eq!(chain.guards, [moved()]);
    assert_eq!(on(&chain), [LOST.into(), moved(), chain.device.clone()]);
}

#[tokio::test]
async fn on_a_network_from_before_recovery_keys_older_words_let_a_device_in_as_they_stand() {
    let mut lost = lost(abi::Scheme::Ed25519, classical());
    lost.knows_recovery_keys = false;
    let chain = comes_back("back-before", lost).await;
    let by = classical();
    let a_recovery_key = false;
    assert_eq!(chain.came, Some(Came { by, a_recovery_key }));
    assert!(chain.published.is_empty());
}

#[tokio::test]
async fn a_refused_device_leaves_both_keys_for_the_next_press_without_publishing_again() {
    let mut lost = lost(abi::Scheme::Ed25519, classical());
    lost.refuse_device = true;
    let chain = RefCell::new(lost);
    assert!(typed("back-again", &chain).await.is_err());
    let mut lost = chain.into_inner();
    assert_eq!(on(&lost), [classical(), LOST.into(), moved()]);
    assert_eq!(lost.came, None);
    assert_eq!(lost.published.len(), 1);
    lost.refuse_device = false;
    let chain = comes_back("back-again", lost).await;
    assert_eq!(chain.came, by_a_recovery_key());
    assert_eq!(chain.published.len(), 1);
    assert_eq!(on(&chain), [LOST.into(), moved(), chain.device.clone()]);
}
