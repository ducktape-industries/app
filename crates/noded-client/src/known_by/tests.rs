use abi::Refusal;
use abi::prove::Change;
use header_fixture::{EPOCH_LENGTH, NAME, Signed, proved, seat_keys, stamped};
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};

use super::*;
use crate::wire::{self, Ask, Frame, Layer, Query, Status};
use crate::{FixedSigner, Signer};

type Set = &'static [u64];

const KNOWN: Set = &[1, 2, 3, 4];
const NEXT: Set = &[3, 4, 5, 6];
const LAST: Set = &[5, 6, 7, 8];
const STRANGERS: Set = &[11, 12, 13, 14];

fn seated(epoch: u64, set: Set) -> Trust {
    let mut validators = seat_keys(set);
    validators.sort();
    Trust {
        network: NAME.into(),
        epoch_length: EPOCH_LENGTH,
        epoch,
        validators,
    }
}

fn header(epoch: u64, set: Set) -> Header {
    proved(Signed::by(epoch, set)).header
}

fn tip(header: &Header) -> Tip {
    light::tip(header).unwrap()
}

#[derive(Default)]
struct Chain {
    height: u64,
    newest: Option<Header>,
    changes: Vec<Change>,
    proofs: usize,
    refuses: Vec<Tip>,
    signed_over: Vec<Tip>,
    hangs_up_on_proofs: bool,
    asked: Vec<String>,
}

#[derive(Clone)]
struct Node {
    chain: Arc<Mutex<Chain>>,
    base: String,
}

impl Node {
    async fn at(height: u64, newest: Header) -> Node {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let chain = Chain {
            height,
            newest: Some(newest),
            ..Chain::default()
        };
        let node = Node {
            chain: Arc::new(Mutex::new(chain)),
            base: format!("http://{}", listener.local_addr().unwrap()),
        };
        let serving = node.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serving.clone().served(stream));
            }
        });
        node
    }

    fn grows(&self, height: u64, newest: Header) {
        let mut chain = self.chain.lock().unwrap();
        chain.height = height;
        chain.newest = Some(newest);
    }

    async fn served(self, stream: TcpStream) {
        let mut stream = BufReader::new(stream);
        let (mut line, mut length) = (String::new(), 0);
        stream.read_line(&mut line).await.unwrap();
        let path = line.split(' ').nth(1).unwrap_or_default().to_owned();
        line.clear();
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
        let hangs_up = {
            let mut chain = self.chain.lock().unwrap();
            chain.asked.push(path.clone());
            path == route::PROVE && chain.hangs_up_on_proofs
        };
        if hangs_up {
            return;
        }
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

    fn answered(&self, path: &str, body: &[u8]) -> std::result::Result<Vec<u8>, Refusal> {
        let mut chain = self.chain.lock().unwrap();
        match path {
            route::STATUS => Ok(abi::encode(&Status {
                network: NAME.into(),
                time: 1,
                block_time_ms: 1,
                epoch_length: EPOCH_LENGTH,
                height: chain.height,
                tip: [1; 32],
                root: abi::Root([0; 32]),
                epoch: 0,
                identity: vec![8],
                contract: wire::NODE_CONTRACT,
                genesis: [9; 32],
                roles: abi::Roles::default(),
            })),
            route::PROVE => {
                chain.proofs += 1;
                Ok(abi::encode(&Proved {
                    header: chain.newest.clone().unwrap(),
                    rows: Vec::new(),
                }))
            }
            route::PROVE_CHANGES => {
                let asked: ProveChanges = abi::decode(body).unwrap();
                let after = asked.after.unwrap();
                let since = chain.changes.iter().filter(|change| change.epoch > after);
                Ok(abi::encode(&Changes {
                    changes: since.cloned().collect(),
                    next: None,
                }))
            }
            route::QUERY => {
                let query: Query = abi::decode(body).unwrap();
                let Ask::Signed(frame) = query.ask else {
                    panic!("an unsigned query");
                };
                let frame: Frame = abi::decode(&frame).unwrap();
                chain.signed_over.push(frame.body.anchor);
                match chain.refuses.contains(&frame.body.anchor) {
                    true => Err(Refusal::new(abi::reason::ANCHOR, "an old block")),
                    false => Ok(abi::encode(&vec![7_u8])),
                }
            }
            path => Err(Refusal::new(abi::reason::NOT_FOUND, path.to_owned())),
        }
    }

    fn known_by(&self, seated: Trust) -> (Client, Arc<Mutex<Vec<Trust>>>) {
        let told: Arc<Mutex<Vec<Trust>>> = Arc::default();
        let tells = told.clone();
        let moved = Box::new(move |trust: &Trust| tells.lock().unwrap().push(trust.clone()));
        hold(&self.base, Arc::new(KnownBy::new(seated, moved)));
        (Client::new(self.base.clone()), told)
    }

    fn proofs(&self) -> usize {
        self.chain.lock().unwrap().proofs
    }

    fn signed_over(&self) -> Vec<Tip> {
        self.chain.lock().unwrap().signed_over.clone()
    }
}

async fn asks(client: &Client) -> std::result::Result<Vec<u8>, crate::Asked> {
    let name = NAME.as_bytes();
    let asked = client.query(Layer::Confirmed, &FixedSigner, name, "chat", vec![1]);
    asked.await
}

#[tokio::test]
async fn a_block_is_proven_once_for_all_that_is_signed_in_half_its_window() {
    let first = header(2, KNOWN);
    let node = Node::at(9, first.clone()).await;
    let (client, _) = node.known_by(seated(0, KNOWN));
    asks(&client).await.unwrap();
    asks(&client).await.unwrap();
    assert_eq!(node.signed_over(), [tip(&first); 2]);
    assert_eq!(node.proofs(), 1);

    let later = stamped(Signed::by(40, KNOWN), 160, 159).header;
    node.grows(160, later.clone());
    client.status().await.unwrap();
    asks(&client).await.unwrap();
    assert_eq!(node.signed_over().last(), Some(&tip(&later)));
    assert_eq!(node.proofs(), 2);
    let_go(&node.base);
}

#[tokio::test]
async fn a_node_that_only_goes_by_the_networks_name_gets_nothing_signed() {
    let node = Node::at(9, header(2, STRANGERS)).await;
    let (client, told) = node.known_by(seated(0, KNOWN));
    let refused = asks(&client).await;
    assert!(matches!(
        refused,
        Err(crate::Asked::Node(Error::Another(_)))
    ));
    assert_eq!(node.signed_over(), []);
    assert!(told.lock().unwrap().is_empty());
    let_go(&node.base);
}

#[tokio::test]
async fn a_device_that_was_away_follows_each_change_and_tells_who_runs_the_network_now() {
    let newest = header(9, LAST);
    let node = Node::at(37, newest.clone()).await;
    node.chain.lock().unwrap().changes = vec![
        Change {
            epoch: 5,
            header: header(5, NEXT),
        },
        Change {
            epoch: 7,
            header: header(7, LAST),
        },
    ];
    let (client, told) = node.known_by(seated(0, KNOWN));
    assert_eq!(client.anchor().await.unwrap(), tip(&newest));
    assert_eq!(*told.lock().unwrap(), [seated(9, LAST)]);
    let_go(&node.base);
}

#[tokio::test]
async fn a_node_behind_what_the_device_has_seen_gets_nothing_signed() {
    let node = Node::at(9, header(2, KNOWN)).await;
    let (client, _) = node.known_by(seated(7, KNOWN));
    assert!(matches!(client.anchor().await, Err(Error::Another(_))));
    let_go(&node.base);
}

#[tokio::test]
async fn a_block_is_proven_once_for_all_who_are_to_sign_over_one() {
    let node = Node::at(9, header(2, KNOWN)).await;
    let (client, _) = node.known_by(seated(0, KNOWN));
    let beside = Client::new(&node.base);
    let (one, other) = tokio::join!(client.anchor(), beside.anchor());
    assert_eq!(one.unwrap(), other.unwrap());
    assert_eq!(node.chain.lock().unwrap().asked, [route::PROVE]);
    let_go(&node.base);
}

#[tokio::test]
async fn a_block_the_node_turned_down_is_not_signed_over_again() {
    let first = header(2, KNOWN);
    let later = header(3, KNOWN);
    let node = Node::at(9, first.clone()).await;
    let (client, _) = node.known_by(seated(0, KNOWN));
    assert_eq!(client.anchor().await.unwrap(), tip(&first));
    node.chain.lock().unwrap().refuses = vec![tip(&first)];
    node.grows(13, later.clone());
    asks(&client).await.unwrap();
    assert_eq!(node.signed_over(), [tip(&first), tip(&later)]);
    let_go(&node.base);
}

/// A read that cannot say who asks is not asked: a node that answers its own alone would refuse this device as a
/// stranger, and that refusal is no word about it.
#[tokio::test]
async fn a_read_is_not_asked_by_nobody_where_its_block_was_not_proven() {
    let node = Node::at(9, header(2, KNOWN)).await;
    let (client, _) = node.known_by(seated(0, KNOWN));
    let reader = |_: &str| -> Arc<dyn Signer> { Arc::new(FixedSigner) };
    let client = client.reading_as(Arc::new(reader));
    node.chain.lock().unwrap().hangs_up_on_proofs = true;
    let cut = client.whereabouts().await.err().unwrap();
    assert!(cut.unanswered(), "{cut}");
    assert_eq!(node.chain.lock().unwrap().asked, [route::PROVE]);
    let_go(&node.base);
}
