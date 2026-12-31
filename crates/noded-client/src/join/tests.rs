use std::sync::{Arc, Mutex};

use abi::Refusal;
use futures::SinkExt as _;
use futures::channel::mpsc::{self, UnboundedReceiver, UnboundedSender};
use identity::{Admission, AskingAnswer, CONSENT_NAMESPACE, Consent};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use super::*;
use crate::SignError;
use crate::capabilities::TX_FIND;
use crate::wire::{
    self, Frame, Head, Located, Receipt, Status, Submit, Submitted, Tx, TxFind, TxFound, route,
};

const NET: &str = "testkit";
const PLACE: u64 = 5;
const TAKES: u32 = 8;
const GENERATION: u64 = 3;
const ACCOUNT: u64 = 9;

struct Key(u8);

impl Signer for Key {
    fn scheme(&self) -> abi::Scheme {
        abi::Scheme::Ed25519
    }

    fn public_key(&self) -> Vec<u8> {
        vec![self.0; 32]
    }

    fn sign<'a>(
        &'a self,
        namespace: &'a [u8],
        message: &'a [u8],
    ) -> rt::Fut<'a, Result<Vec<u8>, SignError>> {
        Box::pin(std::future::ready(Ok([namespace, message].concat())))
    }
}

#[derive(Default)]
struct Chain {
    height: u64,
    before_codes: bool,
    later_request: bool,
    later_answers: bool,
    requests: u64,
    made: u64,
    overtaken: bool,
    asking: Option<identity::Asking>,
    answers: Vec<AskingAnswer>,
    joined: Option<(Vec<u8>, u64)>,
    carried: Vec<Located>,
    heads: Vec<UnboundedSender<Vec<u8>>>,
    looks: Option<UnboundedSender<()>>,
}

impl Chain {
    fn head(&self) -> Vec<u8> {
        abi::encode(&Head {
            height: self.height,
            id: [1; 32],
            time: 0,
        })
    }

    fn block(&mut self) {
        self.height += 1;
        let head = self.head();
        self.heads
            .retain(|to| to.unbounded_send(head.clone()).is_ok());
    }

    fn submitted(&mut self, submit: Submit) -> Submitted {
        let Frame { body, .. } = abi::decode(&submit.frame).unwrap();
        let foreseen = self.receipt(&body);
        let carried = match std::mem::take(&mut self.overtaken) {
            true => self.receipt(&body),
            false => foreseen.clone(),
        };
        self.block();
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
                receipt: Some(carried),
            },
        });
        Submitted::Preconfirmed(foreseen)
    }

    fn receipt(&mut self, body: &wire::Body) -> Receipt {
        let ran = self.ran(body.signer.clone(), abi::decode(&body.payload).unwrap());
        Receipt {
            program: identity_contract::PROGRAM.into(),
            outcome: match ran {
                Ok(output) => abi::Outcome::Applied { output },
                Err(refusal) => abi::Outcome::Rejected(refusal),
            },
            events: Vec::new(),
            nested: Vec::new(),
        }
    }

    fn ran(&mut self, signer: Vec<u8>, op: Op) -> Result<Vec<u8>, Refusal> {
        if self.before_codes {
            return Err(Refusal::new(abi::reason::INVALID_INPUT, "no such op"));
        }
        match op {
            Op::Create { .. } => {
                self.made += 1;
                Ok(abi::encode(&(ACCOUNT + self.made)))
            }
            Op::AskToJoin { scheme, hello } => {
                self.requests += 1;
                self.answers.clear();
                self.asking = Some(identity::Asking {
                    request: self.requests,
                    key: signer,
                    scheme,
                    hello,
                    answered: 0,
                    takes: TAKES,
                });
                Ok(abi::encode(&identity::Asked {
                    request: self.requests,
                    place: PLACE,
                }))
            }
            Op::StopAsking { request } => {
                self.asking.take_if(|asking| asking.request == request);
                Ok(Vec::new())
            }
            Op::AnswerAsking {
                request,
                hello,
                sealed,
            } => {
                let standing = self.asking.as_mut();
                let Some(asking) = standing.filter(|asking| asking.request == request) else {
                    return Err(Refusal::new(abi::reason::NOT_FOUND, "no such request"));
                };
                asking.answered += 1;
                self.answers.push(AskingAnswer { hello, sealed });
                Ok(Vec::new())
            }
            _ => Err(Refusal::new(abi::reason::INVALID_INPUT, "no op of a join")),
        }
    }

    fn told(&self, query: Query) -> Result<Reply, Refusal> {
        if self.before_codes {
            return Err(Refusal::new(abi::reason::INVALID_INPUT, "no such query"));
        }
        Ok(match query {
            Query::Asking { place } => {
                if let Some(looks) = &self.looks {
                    let _ = looks.unbounded_send(());
                }
                let asking = self.asking.clone().filter(|_| place == PLACE);
                Reply::Asking(asking.map(|asking| match self.later_request {
                    true => Open::carried(vec![u8::MAX]),
                    false => Open::of(&asking),
                }))
            }
            Query::AskingAnswers { from, limit, .. } => {
                let page = self.answers.iter().skip(from as usize).take(limit as usize);
                let told = page.map(|answer| match self.later_answers {
                    true => Open::carried(vec![u8::MAX]),
                    false => Open::of(answer),
                });
                Reply::AskingAnswers(told.collect())
            }
            Query::OfKey { key } => {
                let joined = self.joined.as_ref().filter(|(on, _)| *on == key);
                Reply::Number(joined.map(|(_, number)| *number))
            }
            Query::Get { number } => Reply::Account(Some(identity::Account {
                number,
                card: identity::Card {
                    name: "ada".into(),
                    avatar: None,
                    bio: None,
                    updated_at: 0,
                },
                control: identity::Control::User { keys: Vec::new() },
            })),
            Query::Generation { .. } => Reply::Generation(GENERATION),
            _ => {
                return Err(Refusal::new(
                    abi::reason::INVALID_INPUT,
                    "no query of a join",
                ));
            }
        })
    }
}

#[derive(Clone)]
struct Node {
    chain: Arc<Mutex<Chain>>,
    url: String,
}

impl Node {
    async fn new() -> Node {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let node = Node {
            chain: Arc::default(),
            url: format!("http://{}", listener.local_addr().unwrap()),
        };
        let serving = node.clone();
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                tokio::spawn(serving.clone().served(stream));
            }
        });
        node
    }

    async fn served(self, stream: TcpStream) {
        let mut asked = [0; 1024];
        let read = stream.peek(&mut asked).await.unwrap();
        let asked = String::from_utf8_lossy(&asked[..read]).into_owned();
        let path = asked.split(' ').nth(1).unwrap_or_default().to_owned();
        let (to, sent) = mpsc::unbounded();
        if path.starts_with(route::HEADS) {
            {
                let mut chain = self.chain.lock().unwrap();
                to.unbounded_send(chain.head()).unwrap();
                chain.heads.push(to);
            }
            return streamed(stream, sent).await;
        }
        let mut stream = tokio::io::BufReader::new(stream);
        let (mut line, mut length) = (String::new(), 0);
        while stream.read_line(&mut line).await.unwrap_or(0) > 2 {
            let sized = line
                .split_once(':')
                .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"));
            if let Some((_, value)) = sized {
                length = value.trim().parse().unwrap_or(0);
            }
            line.clear();
        }
        let mut body = vec![0; length];
        let _ = stream.read_exact(&mut body).await;
        let (status, answer) = match self.answered(&path, &body) {
            Ok(answer) => ("200 OK", answer),
            Err(refusal) => ("400 Bad Request", abi::encode(&refusal)),
        };
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            answer.len()
        );
        let _ = stream.write_all(&[head.as_bytes(), &answer].concat()).await;
    }

    fn answered(&self, path: &str, body: &[u8]) -> Result<Vec<u8>, Refusal> {
        let mut chain = self.chain.lock().unwrap();
        match path {
            route::STATUS => Ok(abi::encode(&Status {
                network: NET.into(),
                time: 1,
                block_time_ms: 1,
                epoch_length: 3,
                height: chain.height,
                tip: [1; 32],
                root: abi::Root([0; 32]),
                epoch: 0,
                identity: vec![8],
                contract: wire::NODE_CONTRACT,
                genesis: [9; 32],
                roles: abi::Roles::from_iter([(abi::role::IDENTITY, identity_contract::PROGRAM)]),
            })),
            route::CAPABILITIES => Ok(abi::encode(&vec![TX_FIND.to_owned()])),
            route::SUBMIT => Ok(abi::encode(&chain.submitted(abi::decode(body).unwrap()))),
            route::TX_FIND => {
                let ask: TxFind = abi::decode(body).unwrap();
                let carried = chain.carried.iter().find(|it| it.tx.hash == ask.hash);
                Ok(abi::encode(&TxFound {
                    located: carried.cloned(),
                    covers: None,
                }))
            }
            route::QUERY => {
                let query: wire::Query = abi::decode(body).unwrap();
                let wire::Ask::Signed(frame) = query.ask else {
                    panic!("an unsigned query");
                };
                let frame: Frame = abi::decode(&frame).unwrap();
                if frame.body.target == abi::carrier::PROGRAM {
                    use abi::carrier::{Answer, Read, valset};
                    use abi::kernel::validators::QueryPolicy;
                    let read: Read = abi::decode(&frame.body.payload).unwrap();
                    assert_eq!(read, Read::Valset(valset::Read::QueryPolicy));
                    let policy = valset::Answer::QueryPolicy(QueryPolicy::Open);
                    return Ok(abi::encode(&abi::encode(&Answer::Valset(policy))));
                }
                let reply = chain.told(abi::decode(&frame.body.payload).unwrap())?;
                Ok(abi::encode(&abi::encode(&reply)))
            }
            path => Err(Refusal::new(abi::reason::NOT_FOUND, path.to_owned())),
        }
    }

    fn client(&self) -> Client {
        Client::new(self.url.clone())
    }

    fn looks(&self) -> UnboundedReceiver<()> {
        let (to, looks) = mpsc::unbounded();
        self.chain.lock().unwrap().looks = Some(to);
        looks
    }

    fn joins(&self, key: &Key, account: u64) {
        let mut chain = self.chain.lock().unwrap();
        chain.asking = None;
        chain.joined = Some((key.public_key(), account));
        chain.block();
    }
}

async fn streamed(stream: TcpStream, mut sent: UnboundedReceiver<Vec<u8>>) {
    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else {
        return;
    };
    while let Some(message) = sent.next().await {
        if socket.send(Message::Binary(message)).await.is_err() {
            return;
        }
    }
}

const NEW: Key = Key(1);

const OLD: Key = Key(2);

fn device<'a>(client: &'a Client, key: &'a Key) -> Device<'a> {
    Device {
        client,
        network: NET,
        signer: key,
        guard: None,
    }
}

async fn asked(new: &Device<'_>) -> Joining {
    let landed = Landed::ask(new).await.unwrap();
    landed.found(new).await.unwrap()
}

async fn unasked(_: Consent) -> Result<(), Fault<Failed>> {
    panic!("no answer opens")
}

fn joined() -> Result<Next<Failed>, Unjoined> {
    Ok(Next::Joined(Holder {
        account: ACCOUNT,
        name: "ada".into(),
    }))
}

async fn lets_in(guard: Option<&Key>) {
    let node = Node::new().await;
    let client = node.client();
    let new = device(&client, &NEW);
    let old = Device {
        guard: guard.map(|guard| guard as &dyn Signer),
        ..device(&client, &OLD)
    };
    assert_eq!(takes_codes(&new).await, Ok(()));
    let mut joining = asked(&new).await;
    let code = joining.code().to_string();
    let request = Request::find(&old, &code).await.unwrap();
    assert_eq!(request.fingerprint(), fingerprint(&NEW.public_key()));

    let admission = Admission {
        network: NET.into(),
        scheme: abi::Scheme::Ed25519,
        key: NEW.public_key(),
        generation: GENERATION,
        account: ACCOUNT,
        expires_at: u64::MAX,
    };
    let consent = Consent {
        key: guard.unwrap_or(&OLD).public_key(),
        account: ACCOUNT,
        expires_at: u64::MAX,
        proof: [CONSENT_NAMESPACE, &admission.preimage()].concat(),
    };
    let mut looks = node.looks();
    let approves = async {
        looks.next().await;
        request.approve(&old, ACCOUNT).await?;
        request.let_in(&old, ACCOUNT).await
    };
    let joins = joining.next(&new, async |given| {
        assert_eq!(given, consent);
        node.joins(&NEW, given.account);
        Ok(())
    });
    let (next, let_in) = futures::join!(joins, approves);
    assert_eq!(next, joined());
    assert_eq!(let_in, Ok(()));
}

#[tokio::test]
async fn a_device_is_let_in_by_the_code_it_shows() {
    lets_in(None).await;
}

#[tokio::test]
async fn on_an_account_with_guards_it_is_the_guards_word_that_lets_it_in() {
    lets_in(Some(&Key(3))).await;
}

#[tokio::test]
async fn a_stream_lost_while_a_side_waits_is_opened_again() {
    let node = Node::new().await;
    let client = node.client();
    let new = device(&client, &NEW);
    let mut joining = asked(&new).await;
    let mut looks = node.looks();
    let cuts = async {
        looks.next().await;
        let mut chain = node.chain.lock().unwrap();
        chain.asking = None;
        chain.joined = Some((NEW.public_key(), ACCOUNT));
        chain.heads.clear();
    };
    let (next, ()) = futures::join!(joining.next(&new, unasked), cuts);
    assert_eq!(next, joined());
}

#[tokio::test]
async fn a_request_taken_back_names_no_device() {
    let node = Node::new().await;
    let client = node.client();
    let (new, old) = (device(&client, &NEW), device(&client, &OLD));
    let mut joining = asked(&new).await;
    let code = joining.code().to_string();
    assert_eq!(new.stop_asking(joining.request()).await, Ok(()));
    assert_eq!(
        Request::find(&old, &code).await.err(),
        Some(Unjoined::NoneWaiting(NET.into()))
    );
    assert_eq!(joining.next(&new, unasked).await, Err(Unjoined::Gone));
}

#[tokio::test]
async fn an_answer_of_a_kind_this_app_does_not_know_leaves_the_device_waiting() {
    let node = Node::new().await;
    let client = node.client();
    let (new, old) = (device(&client, &NEW), device(&client, &OLD));
    let mut joining = asked(&new).await;
    let code = joining.code().to_string();
    let request = Request::find(&old, &code).await.unwrap();
    assert_eq!(request.approve(&old, ACCOUNT).await, Ok(()));
    node.chain.lock().unwrap().later_answers = true;
    assert_eq!(
        joining.next(&new, unasked).await,
        Ok(Next::Again(Unjoined::Unopened))
    );
}

#[tokio::test]
async fn a_request_of_a_kind_this_app_does_not_know_asks_for_its_update_and_is_another_devices() {
    let node = Node::new().await;
    let client = node.client();
    let (new, old) = (device(&client, &NEW), device(&client, &OLD));
    let mut joining = asked(&new).await;
    let code = joining.code().to_string();
    node.chain.lock().unwrap().later_request = true;
    assert_eq!(
        Request::find(&old, &code).await.err(),
        Some(Unjoined::Unread)
    );
    assert_eq!(joining.next(&new, unasked).await, Err(Unjoined::Gone));
}

#[tokio::test]
async fn a_network_from_before_codes_is_said_so() {
    let node = Node::new().await;
    let client = node.client();
    let (new, old) = (device(&client, &NEW), device(&client, &OLD));
    node.chain.lock().unwrap().before_codes = true;
    assert_eq!(takes_codes(&new).await, Err(Unjoined::BeforeCodes));
    assert_eq!(Landed::ask(&new).await.err(), Some(Unjoined::BeforeCodes));
    assert_eq!(
        Request::find(&old, "KQ4M-9XPT").await.err(),
        Some(Unjoined::BeforeCodes)
    );
}

#[tokio::test]
async fn an_account_has_the_number_its_block_gave_and_not_the_one_the_node_foresaw() {
    let node = Node::new().await;
    node.chain.lock().unwrap().overtaken = true;
    let made = crate::identity::account(&node.client(), NET, &NEW, "ada", None).await;
    let account = crate::identity::Signup::Account((ACCOUNT + 2, "ada".into()));
    assert_eq!(made, Ok(account));
}
