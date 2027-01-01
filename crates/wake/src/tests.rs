//! Pushes as a device hears them, against a node this test plays: what each says, what it leaves kept,
//! and when a ring is over.
#![expect(
    clippy::unwrap_used,
    reason = "a test fails where one of these is none"
)]
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use abi::open::{Later as Grown, Open};
use abi::{BlobId, HashKind, ProgramId, Refusal};
use conversations::{Block as Paragraph, SealedPost, group_id};
use ducktape_locale::{Phrase, Words as Spoken};
use email_contract::{Envelope, Keyring, Noted, Person, Sender};
use encryption_role::Noted as Entered;
use futures::{SinkExt as _, StreamExt as _};
use mls_keys::mls_member::Member;
use noded_client::wire::{self, Ask, Outcome, Pushed, Status, Watch};
use notifications_role::{
    Actor, Cause, Change, Filed, Kind as Told, Notice, Object, Panel, Picture, Query, ROLE, Reason,
    Reply, Said as Drawn, Sealed, Source, Strength, Told as Answered, Words,
};
use push_role::{Enrolled, Reads, SaidBy};
use store::PageResponse;
use store::progress::{LinkProgress, Progress, ProgressAsk};
use thing_keys::{At, Lent, ThingKey, notice_of};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message;

use super::*;

mod glance;
mod logos;

const PROGRAM: &str = "org/notices";
const IDENTITY: &str = "org/identity";
const CHAIN: &str = "net#00000001";
const WORK: &str = "org/work";
/// How `WORK` is asked how far along one of its things is.
const MOVES: ProgressAsk = ProgressAsk {
    query: 33,
    reply: 25,
};

#[derive(Default)]
struct Shelf(Mutex<HashMap<String, Vec<u8>>>);

type Kept = OneByOne<Shelf>;

impl Store for Shelf {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
        Ok(self.0.lock().unwrap().get(name).cloned())
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
        self.0.lock().unwrap().insert(name.into(), value.to_vec());
        Ok(())
    }
}

struct Locked;

impl Store for Locked {
    fn get(&self, _: &str) -> Result<Option<Vec<u8>>, Phrase> {
        Err(Phrase::as_is("not unlocked yet"))
    }

    fn set(&self, _: &str, _: &[u8]) -> Result<(), Phrase> {
        Err(Phrase::as_is("not unlocked yet"))
    }
}

/// What the played node answers; `Shut` breaks every connection it holds.
struct Node {
    url: String,
    told: Mutex<BTreeMap<u64, Open<Answered>>>,
    accounts: Mutex<BTreeMap<u64, identity::Account>>,
    blobs: Mutex<BTreeMap<BlobId, Vec<u8>>>,
    panels: Mutex<Vec<(ProgramId, Open<Panel>)>>,
    moved: Mutex<Option<Progress>>,
    head: std::sync::atomic::AtomicU64,
    readers: Mutex<Vec<Vec<u8>>>,
    signers_of_blob_passes: Mutex<Vec<Option<Vec<u8>>>>,
    says: tokio::sync::broadcast::Sender<Said>,
    follows: tokio::sync::Semaphore,
    down: std::sync::atomic::AtomicBool,
    refuses: Mutex<Option<Refusal>>,
    asked: Mutex<Vec<String>>,
    held_back: tokio::sync::watch::Sender<Option<BlobId>>,
}

#[derive(Clone, Debug)]
enum Said {
    Moved,
    Cut,
}

impl Node {
    async fn started() -> Arc<Node> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let node = Arc::new(Node {
            url: format!("http://{}", listener.local_addr().unwrap()),
            told: Mutex::default(),
            accounts: Mutex::default(),
            blobs: Mutex::default(),
            panels: Mutex::default(),
            moved: Mutex::default(),
            head: 0.into(),
            readers: Mutex::default(),
            signers_of_blob_passes: Mutex::default(),
            says: tokio::sync::broadcast::channel(8).0,
            follows: tokio::sync::Semaphore::new(0),
            down: false.into(),
            refuses: Mutex::default(),
            asked: Mutex::default(),
            held_back: tokio::sync::watch::channel(None).0,
        });
        let answering = node.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                if answering.is_down() {
                    continue;
                }
                let node = answering.clone();
                tokio::spawn(async move { node.answer(stream).await });
            }
        });
        node
    }

    fn is_down(&self) -> bool {
        self.down.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn goes_down(&self) {
        self.down.store(true, std::sync::atomic::Ordering::SeqCst);
        self.says.send(Said::Cut).ok();
    }

    fn says(&self, change: u64, told: Open<Answered>) {
        self.told.lock().unwrap().insert(change, told);
        self.comes_to(change);
    }

    fn knows(&self, number: u64, name: &str, control: identity::Control) {
        let own = self.holds(name.as_bytes());
        self.knows_wearing(number, name, control, Some(own));
    }

    fn knows_wearing(
        &self,
        number: u64,
        name: &str,
        control: identity::Control,
        avatar: Option<BlobId>,
    ) {
        let account = identity::Account {
            number,
            card: identity::Card {
                name: name.into(),
                avatar,
                bio: None,
                updated_at: 1,
            },
            control,
        };
        self.accounts.lock().unwrap().insert(number, account);
    }

    fn holds(&self, body: &[u8]) -> BlobId {
        let framed = [format!("chunk {}\0", body.len()).as_bytes(), body].concat();
        let id = blob::id_of(HashKind::Sha256, &framed).unwrap();
        self.blobs.lock().unwrap().insert(id, framed);
        id
    }

    fn holds_back(&self, blob: BlobId) {
        self.held_back.send_replace(Some(blob));
    }

    fn lets_go(&self) {
        self.held_back.send_replace(None);
    }

    fn comes_to(&self, change: u64) {
        self.head
            .fetch_max(change, std::sync::atomic::Ordering::SeqCst);
    }

    fn moves(&self) {
        self.says.send(Said::Moved).map(drop).unwrap();
    }

    /// Once the question `follow` asks was answered, or answered again. A node that fails at it drops the
    /// connection, which ends the follow, and this wait with it.
    async fn followed(&self, follow: &mut tokio::task::JoinHandle<bool>) {
        tokio::select! {
            answered = self.follows.acquire() => answered.unwrap().forget(),
            ended = follow => panic!("the follow ended with no answer: {ended:?}"),
        }
    }

    async fn answer(&self, mut stream: TcpStream) {
        let mut opening = [0; 32];
        let read = stream.peek(&mut opening).await.unwrap_or_default();
        if opening[..read].starts_with(b"GET /v1/watch") {
            return self.follow(stream).await;
        }
        let looks_for_a_session = opening[..read].starts_with(b"GET /v1/session");
        if looks_for_a_session {
            return;
        }
        while let Some((path, pass, body)) = request(&mut stream).await {
            if self.is_down() {
                return;
            }
            self.asked.lock().unwrap().push(path.clone());
            let refusal = self.refuses.lock().unwrap().clone();
            let (status, answer) = match refusal.filter(|_| path == wire::route::QUERY) {
                Some(refusal) => (400, abi::encode(&refusal)),
                None => (200, self.answered(&path, pass, &body).await),
            };
            let head = format!(
                "HTTP/1.1 {status} Answered\r\ncontent-length: {}\r\n\r\n",
                answer.len()
            );
            let answer = [head.as_bytes(), &answer].concat();
            if stream.write_all(&answer).await.is_err() {
                return;
            }
        }
    }

    async fn answered(&self, path: &str, pass: Option<Vec<u8>>, body: &[u8]) -> Vec<u8> {
        match path {
            wire::route::STATUS => abi::encode(&status()),
            wire::route::CAPABILITIES => abi::encode(&Vec::<String>::new()),
            wire::route::QUERY => abi::encode(&self.reply(body)),
            wire::route::BLOB_GET => {
                let id: BlobId = abi::decode(body).unwrap();
                self.signers_of_blob_passes.lock().unwrap().push(pass);
                let mut held_back = self.held_back.subscribe();
                held_back.wait_for(|held| *held != Some(id)).await.unwrap();
                abi::encode(&self.blobs.lock().unwrap().get(&id).cloned())
            }
            other => panic!("nothing asks {other}"),
        }
    }

    fn reply(&self, body: &[u8]) -> Vec<u8> {
        let wire::Query {
            ask: Ask::Signed(frame),
            ..
        } = abi::decode(body).unwrap()
        else {
            panic!("a notice was asked for with no key");
        };
        let frame: wire::Frame = abi::decode(&frame).unwrap();
        self.readers.lock().unwrap().push(frame.body.signer.clone());
        match frame.body.target.as_str() {
            PROGRAM => abi::encode(&self.notices(abi::decode(&frame.body.payload).unwrap())),
            IDENTITY => abi::encode(&self.identity(abi::decode(&frame.body.payload).unwrap())),
            WORK => {
                let asked: (u8, LinkProgress) = abi::decode(&frame.body.payload).unwrap();
                assert_eq!(asked.0, MOVES.query);
                let moved = self.moved.lock().unwrap().clone().map(Open::from);
                let page = PageResponse {
                    height: 4,
                    items: asked.1.paths.into_iter().zip([moved]).collect(),
                    next: None,
                };
                abi::encode(&(MOVES.reply, page))
            }
            other => panic!("nothing asks {other}"),
        }
    }

    fn notices(&self, query: Query) -> Reply {
        match query {
            Query::Told { seq } => Reply::Told(self.told.lock().unwrap().get(&seq).cloned()),
            Query::Head => Reply::Head(self.head.load(std::sync::atomic::Ordering::SeqCst)),
            Query::Panels { of } => {
                assert_eq!((of.account, of.rows), (18, 3));
                Reply::Panels(self.panels.lock().unwrap().clone())
            }
            _ => panic!("more than one notice's words was asked"),
        }
    }

    fn identity(&self, query: identity_contract::Query) -> identity_contract::Reply {
        use identity_contract::{Query, Reply};
        match query {
            Query::Get { number } => {
                Reply::Account(self.accounts.lock().unwrap().get(&number).cloned())
            }
            Query::Faces { accounts } => {
                let known = self.accounts.lock().unwrap();
                let shown = |number: &u64| {
                    let mut known = identity::Known::of(known.get(number)?);
                    known.avatar.get_or_insert(self.holds(b"lent"));
                    identity_contract::Face::of(known).map(Open::from)
                };
                Reply::Faces(accounts.iter().map(shown).collect())
            }
            _ => panic!("identity is asked something else"),
        }
    }

    /// Answers the one question asked on a follow, and answers it again each time its answer moves.
    async fn follow(&self, stream: TcpStream) {
        let mut said = self.says.subscribe();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let Some(Ok(Message::Binary(stood))) = socket.next().await else {
            panic!("a follow that asks nothing");
        };
        let Watch::Ask { id, frame } = abi::decode(&stood).unwrap() else {
            panic!("a follow that drops what it never asked");
        };
        let frame: wire::Frame = abi::decode(&frame).unwrap();
        assert_eq!(frame.body.target, PROGRAM);
        let answer = || {
            let query = abi::decode(&frame.body.payload).unwrap();
            Outcome::Answered(abi::encode(&self.notices(query)))
        };
        let mut pushed = Pushed::Answer {
            id,
            height: 8,
            outcome: answer(),
        };
        loop {
            let said_of_it = Message::Binary(abi::encode(&pushed));
            socket.send(said_of_it).await.unwrap();
            self.follows.add_permits(1);
            let Ok(Said::Moved) = said.recv().await else {
                return;
            };
            pushed = Pushed::Block {
                height: 9,
                root: abi::Root([0; 32]),
                writes: Vec::new(),
                answers: vec![(id, answer())],
            };
        }
    }
}

async fn request(stream: &mut TcpStream) -> Option<(String, Option<Vec<u8>>, Vec<u8>)> {
    let mut read = Vec::new();
    let head = loop {
        if let Some(end) = read.windows(4).position(|end| end == b"\r\n\r\n") {
            break end + 4;
        }
        let mut more = [0; 4096];
        match stream.read(&mut more).await {
            Ok(0) | Err(_) => return None,
            Ok(count) => read.extend_from_slice(&more[..count]),
        }
    };
    let said = String::from_utf8_lossy(&read[..head]).to_lowercase();
    let length = said
        .lines()
        .find_map(|line| line.strip_prefix("content-length: ")?.trim().parse().ok())
        .unwrap_or(0);
    let mut body = read[head..].to_vec();
    while body.len() < length {
        let mut more = [0; 4096];
        match stream.read(&mut more).await {
            Ok(0) | Err(_) => return None,
            Ok(count) => body.extend_from_slice(&more[..count]),
        }
    }
    let path = said.split(' ').nth(1)?.split('?').next()?.to_owned();
    let pass = said
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{}: ", wire::READ_HEADER)));
    let signed = |pass: &str| -> wire::Frame {
        let frame = noded_client::hex::hex_decode(pass.trim()).unwrap();
        abi::decode(&frame).unwrap()
    };
    let signer = pass.map(|pass| signed(pass).body.signer);
    Some((path, signer, body))
}

fn status() -> Status {
    Status {
        network: "net".into(),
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
        roles: abi::Roles::from_iter([(ROLE, PROGRAM), (abi::role::IDENTITY, IDENTITY)]),
    }
}

fn row(url: &str) -> Network {
    Network {
        chain: CHAIN.into(),
        network: "net".into(),
        url: url.into(),
        account: 18,
        key: "03".repeat(mldsa::PUBLIC_KEY_LEN),
        keyring: "net".into(),
        generation: 7,
        letters: [19; 32],
        reader: [29; 32],
        sealed: None,
    }
}

async fn kept(items: &dyn Items, row: &Network) {
    let row = row.clone();
    let chain = row.chain.clone();
    keep(items, &chain, |_| row).await.unwrap();
}

async fn enrolled_at(url: &str) -> Kept {
    let items = Kept::default();
    kept(&items, &row(url)).await;
    items
}

fn carried_to(letters: [u8; 32], plain: &[u8]) -> String {
    let random = delivery::Seeds {
        ephemeral: [1; delivery::KEY],
        file_key: [2; delivery::FILE_KEY],
        nonce: [3; delivery::PAYLOAD_NONCE],
    };
    let to = delivery::Pending::from_seed(letters).recipient();
    push_role::carried(&delivery::seal(to, &random, plain).unwrap())
}

fn letter(change: u64, what: What) -> push_role::Told {
    let phone = row("");
    let enrolled = Enrolled {
        holder: phone.holder().unwrap(),
        sender: [1; 32],
        letters: Reads::new(delivery::Pending::from_seed(phone.letters).recipient()),
        token: push_role::Sealed::new(Vec::new()),
        by_digest: Grown(true),
    };
    enrolled.told(change, what)
}

/// A letter that says nothing of its notice, as one from before letters did.
fn carried(change: u64, what: What) -> String {
    carried_to([19; 32], &Letter::Told(letter(change, what)).written())
}

/// Change 43's letter, that says what the notifications role answers of it and who said it.
fn saying(told: &Open<Answered>, by: Option<SaidBy>) -> String {
    saying_as(What::Notice, told, by)
}

fn saying_as(what: What, told: &Open<Answered>, by: Option<SaidBy>) -> String {
    let says = Says::of(told.read().unwrap()).unwrap();
    let letter = letter(43, what).saying(Says { by, ..says });
    carried_to([19; 32], &Letter::Told(letter).written())
}

fn told(stands: bool, words: Option<Words>) -> Open<Answered> {
    message(stands, words, None)
}

const RENAMED: &str = "org/talk-now";

fn message(stands: bool, words: Option<Words>, said: Option<Drawn>) -> Open<Answered> {
    let change = Change {
        seq: 43,
        source: Source {
            program: ProgramId::from("org/talk"),
            object: Object::new("message", "design-7").unwrap(),
        },
        revision: 1,
        recipient: 18,
        reason: Reason::Mention,
        kind: Told::Added,
        detail: Vec::new(),
        actor: Actor::Account(5),
        cause: Cause::Direct,
        height: 6,
    };
    let notice = Notice {
        change,
        strength: Strength::Alert,
    };
    Open::from(Answered {
        notice: Open::from(notice),
        stands,
        ends: None,
        words: words.map(Open::from),
        said: Grown(said.map(|said| (ProgramId::from(RENAMED), Open::from(said)))),
        thread: Grown(None),
        at: Grown(None),
    })
}

fn words() -> Words {
    Words {
        title: "ada in #design".into(),
        body: "is this ready?".into(),
        link: Some("@org/talk/design/7".into()),
        filed: Some(Filed {
            program: ProgramId::from("org/talk"),
            item: "design/7".into(),
            title: "#design".into(),
            conversation: Some("chat/design".into()),
        }),
        leave: Some("@org/talk/design/7/leave".into()),
        waits: false,
    }
}

#[tokio::test]
async fn a_ring_names_its_caller_and_an_end_what_it_ends_with_no_network_asked() {
    let items = enrolled_at("http://127.0.0.1:1").await;
    let rings = |by: Option<&str>| What::Ring {
        by: by.map(str::to_owned),
    };
    let ring = opened(&items, &carried(43, rings(Some("ada"))), "en").await;
    assert_eq!((ring.kind, ring.title.as_str()), (Kind::Ring, "ada"));
    assert_eq!(ring.id, "net#00000001/43");
    let says = told(true, Some(words()));
    let titled = async |by: Option<&str>| {
        let ring = saying_as(rings(by), &says, None);
        opened(&items, &ring, "en").await.title.to_string()
    };
    assert_eq!(titled(Some("ada")).await, "ada");
    assert_eq!(titled(None).await, "ada in #design", "its program words it");
    let end = opened(&items, &carried(51, What::Over { added: 43 }), "en").await;
    assert_eq!((end.kind, end.id), (Kind::Over, ring.id));
    let notice = opened(&items, &carried(43, What::Notice), "en").await;
    assert_eq!((notice.kind, notice.title.as_str()), (Kind::Unread, "net"));
    let notice = opened(&items, &carried(43, What::Notice), "fr,ko-KR").await;
    assert_eq!(
        notice.body,
        "새 알림에 내용이 빠져 있고 워크스페이스에서도 아직 내용을 받지 못했습니다."
    );
}

#[tokio::test]
async fn a_notice_that_stands_without_its_words_says_which_reason_left_it_so() {
    let node = Node::started().await;
    let silent = enrolled_at("http://127.0.0.1:1").await;
    let answered = enrolled_at(&node.url).await;
    let in_no_shape = Answered {
        notice: Open::carried(vec![0xff; 64]),
        ..told(true, Some(words())).read().unwrap()
    };
    node.says(43, Open::from(in_no_shape));
    node.says(44, Open::carried(vec![0xff; 64]));
    let notice = carried(43, What::Notice);
    let mut grown = letter(43, What::Notice);
    grown.says = Grown(Some(Open::carried(vec![0xff; 64])));
    let grown = carried_to([19; 32], &Letter::Told(grown).written());
    let locked = OneByOne::new(Locked);
    let awaited =
        "Something new, but it came without its words and the workspace hasn't given them yet.";
    let unanswered =
        "Something new, but this device got no answer from the workspace when it asked what.";
    let behind = "Something new, but its words could not be read: the computer running the workspace hasn’t received this notice yet";
    let refused = "Something new, but its words could not be read: The workspace refused: no reader has this key";
    let unknown =
        "Something new, in a form this version of Ducktape can't show. Update the app to read it.";
    let nobodys = "A notice came that this device could not open. Open Ducktape to see it.";
    let unopened = "A notice came, but the keys kept on this device could not be read. Open Ducktape to see it.";
    let cases: [(&dyn Items, String, &str, &str, &str); 8] = [
        (&silent, notice.clone(), "net", awaited, unanswered),
        (&answered, notice.clone(), "net", awaited, unknown),
        (
            &answered,
            carried(44, What::Notice),
            "net",
            awaited,
            unknown,
        ),
        (&answered, carried(45, What::Notice), "net", awaited, behind),
        (&silent, grown, "net", unknown, unknown),
        (
            &silent,
            carried_to([19; 32], &[250, 1, 2]),
            "net",
            unknown,
            unknown,
        ),
        (&silent, "not a letter".into(), "Ducktape", nobodys, nobodys),
        (&locked, notice.clone(), "Ducktape", unopened, unopened),
    ];
    for (items, push, title, unasked, asked) in cases {
        let alone = opened(items, &push, "en").await;
        let says = (alone.kind, alone.title.as_str(), alone.body.as_str());
        assert_eq!(says, (Kind::Unread, title, unasked), "no network asked");
        let shown = woken(items, &push, "en").await;
        let says = (shown.kind, shown.title.as_str(), shown.body.as_str());
        assert_eq!(says, (Kind::Unread, title, asked));
        assert_eq!(shown.id, alone.id, "and it stands in the same place");
    }
    *node.refuses.lock().unwrap() = Some(Refusal {
        reason: "unauthorized".into(),
        sentence: "no reader has this key".into(),
    });
    assert_eq!(woken(&answered, &notice, "en").await.body, refused);
}

fn located(chain: &str) -> serde_json::Value {
    serde_json::json!({
        "url": "http://127.0.0.1:1",
        "network": "net",
        "chain": chain,
        "account": 18,
        "key": vec![3u8; 32],
        "generation": 7,
        "locator": vec![19u8; 32],
        "reader": vec![29u8; 32],
    })
}

#[tokio::test]
async fn what_an_app_that_knew_no_letter_enrolled_goes_on_with_its_seeds() {
    let items = Kept::default();
    let before = serde_json::json!([located(CHAIN), located("other#00000002")]);
    let before = before.to_string();
    items.store.set("push-wakes", before.as_bytes()).unwrap();
    let adopted = Network {
        key: "03".repeat(32),
        keyring: String::new(),
        ..row("http://127.0.0.1:1")
    };
    assert_eq!(enrolled(&items).await.unwrap()[0], adopted);
    let locator = carried_to([19; 32], b"a change's number, as that app read it");
    let said = opened(&items, &locator, "en").await;
    assert_eq!((said.kind, said.title.as_str()), (Kind::Unread, "net"));

    kept(&items, &row("http://127.0.0.1:2")).await;
    let chains: Vec<String> = (enrolled(&items).await.unwrap().into_iter())
        .map(|network| network.chain)
        .collect();
    assert_eq!(chains, ["other#00000002", CHAIN]);
    let left = items.store.get("push-wakes").unwrap();
    assert_eq!(left.as_deref(), Some(&b"[]"[..]), "one row holds a seed");
}

#[tokio::test]
async fn a_notice_shows_the_words_its_network_gives_it_and_is_read_here() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.says(43, told(true, Some(words())));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    let expected = Woken {
        kind: Kind::Notice,
        id: "net#00000001/43".into(),
        chain: CHAIN.into(),
        program: "org/talk".into(),
        tag: "org/talk/message/design-7".into(),
        group: "org/talk/chat/design".into(),
        title: Spoken::as_is("ada in #design"),
        body: Spoken::as_is("is this ready?"),
        link: "duck://net-00000001/@org/talk/design/7".into(),
        nobody_said_it: true,
        ..Woken::default()
    };
    assert_eq!(shown, expected);
    assert_eq!(*node.readers.lock().unwrap(), [reader_key(&[29; 32])]);
    assert_eq!(
        (
            received(&items, CHAIN).await,
            unread(&items, CHAIN).await.len()
        ),
        (43, 0)
    );
}

#[tokio::test]
async fn a_message_of_a_programs_room_opens_as_a_link_of_its_own_network() {
    let room = ["@ducktape-industries", "chat", "room", "general", "7"];
    let program = "ducktape-industries/conversations";
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let said_there = Words {
        link: ducklink::path(program, &room),
        ..words()
    };
    assert_eq!(
        said_there.link.as_deref(),
        Some("@ducktape-industries/conversations/%40ducktape-industries/chat/room/general/7")
    );
    node.says(43, told(true, Some(said_there)));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    let opened = ducklink::Link::parse(&shown.link).unwrap();
    assert_eq!(opened.chain.to_string(), CHAIN);
    assert_eq!(
        (opened.program.as_str(), opened.tail),
        (program, room.map(str::to_owned).to_vec())
    );
}

fn later<T: borsh::BorshSerialize>(value: &T) -> Open<T> {
    Open::carried([abi::encode(value), b"a field of a later program".to_vec()].concat())
}

#[tokio::test]
async fn a_notice_a_later_program_says_more_of_reads_as_it_did() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let told = told(true, Some(words())).read().unwrap();
    let grown = Answered {
        notice: later(&told.notice.read().unwrap()),
        words: Some(later(&words())),
        ..told
    };
    node.says(43, later(&grown));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(
        (shown.kind, shown.title.as_str(), shown.body.as_str()),
        (Kind::Notice, "ada in #design", "is this ready?")
    );
}

#[tokio::test]
async fn a_notice_for_a_reason_a_later_program_adds_still_says_one_came_and_holds_up_no_other() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let told = told(true, Some(words())).read().unwrap();
    let unknown = Answered {
        notice: Open::carried(vec![0xff; 64]),
        ..told
    };
    node.says(43, Open::from(unknown));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(
        (shown.kind, shown.id.as_str()),
        (Kind::Unread, "net#00000001/43")
    );
    assert_eq!(received(&items, CHAIN).await, 43);
}

#[tokio::test]
async fn a_notice_filed_nowhere_is_the_program_that_reported_its() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let nowhere = Words {
        filed: None,
        ..words()
    };
    node.says(43, told(true, Some(nowhere)));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(
        (shown.kind, shown.title.as_str()),
        (Kind::Notice, "ada in #design")
    );
    assert_eq!(
        (shown.program.as_str(), shown.group.as_str()),
        ("org/talk", "")
    );
    assert_eq!(shown.tag, "org/talk/message/design-7");
}

#[tokio::test]
async fn a_notice_its_program_has_nothing_left_to_say_of_is_over() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.says(43, told(true, None));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(
        (shown.kind, shown.id.as_str()),
        (Kind::Over, "net#00000001/43")
    );
}

#[tokio::test]
async fn a_notice_already_taken_back_is_over() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.says(43, told(false, Some(words())));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(
        (shown.kind, shown.id.as_str()),
        (Kind::Over, "net#00000001/43")
    );
    assert_eq!(received(&items, CHAIN).await, 43);
}

#[tokio::test]
async fn a_notice_whose_network_is_silent_is_shown_as_unread_and_is_not_received() {
    let node = Node::started().await;
    let items = enrolled_at("http://127.0.0.1:1").await;
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(
        (shown.kind, shown.id.as_str()),
        (Kind::Unread, "net#00000001/43")
    );
    assert_eq!(shown.link, "");
    kept(&items, &row(&node.url)).await;
    node.says(45, told(true, Some(words())));
    woken(&items, &carried(45, What::Notice), "en").await;
    assert_eq!(
        received(&items, CHAIN).await,
        42,
        "45 was read, and 43 was not"
    );

    let silent = read_again(&items, &row("http://127.0.0.1:1"), Tongue::ENGLISH).await;
    assert_eq!((silent.len(), received(&items, CHAIN).await), (0, 42));
    node.says(43, told(true, Some(words())));
    let read = read_again(&items, &row(&node.url), Tongue::ENGLISH).await;
    assert_eq!((read.len(), read[0].kind), (1, Kind::Notice));
    assert_eq!(read[0].id, "net#00000001/43");
    assert_eq!(received(&items, CHAIN).await, 45);

    node.says(46, told(true, None));
    woken(&items, &carried(46, What::Notice), "en").await;
    assert_eq!(
        (
            received(&items, CHAIN).await,
            unread(&items, CHAIN).await.len()
        ),
        (46, 0)
    );
}

#[tokio::test]
async fn a_node_behind_the_notice_takes_nothing_down_and_reads_nothing() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.comes_to(42);
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(
        (shown.kind, shown.id.as_str()),
        (Kind::Unread, "net#00000001/43")
    );
    assert_eq!(received(&items, CHAIN).await, 42, "43 was counted as read");
    let network = row(&node.url);
    assert!(links(&network, 43).await.is_err());
    let behind = read_again(&items, &network, Tongue::ENGLISH).await;
    assert_eq!((behind.len(), unread(&items, CHAIN).await.len()), (0, 1));

    node.comes_to(43);
    let gone = read_again(&items, &network, Tongue::ENGLISH).await;
    assert_eq!((gone.len(), gone[0].kind), (1, Kind::Over));
    assert_eq!(received(&items, CHAIN).await, 43);
}

#[tokio::test]
async fn a_push_names_its_network_once_and_only_where_the_app_tells_it_from_another() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.says(43, told(true, Some(words())));
    let unworded = carried(44, What::Notice);
    let ring = carried(43, What::Ring { by: None });
    let over = carried(43, What::Over { added: 43 });
    let named = async |push: &str| {
        let said = woken(&items, push, "en").await;
        (said.title.to_string(), said.network)
    };
    let of = |title: &str, network: &str| (title.to_owned(), network.to_owned());
    let notice = carried(43, What::Notice);
    assert_eq!(named(&notice).await, of("ada in #design", ""));
    assert_eq!(named(&ring).await, of("net", ""));
    assert_eq!(named(&unworded).await, of("net", ""));

    let several = BTreeMap::from([
        (CHAIN.to_owned(), "net-00000001".to_owned()),
        ("net#00000002".to_owned(), "net-00000002".to_owned()),
    ]);
    calls(&items, &several).await.unwrap();
    assert_eq!(named(&notice).await, of("ada in #design", "net-00000001"));
    assert_eq!(named(&ring).await, of("net-00000001", ""));
    assert_eq!(named(&unworded).await, of("net-00000001", ""));
    assert_eq!(named(&over).await, of("net-00000001", ""));
    arrived(&items, CHAIN, 43).await.unwrap();
    let again = read_again(&items, &row(&node.url), Tongue::ENGLISH).await;
    assert_eq!(again[0].network, "net-00000001");

    calls(&items, &BTreeMap::new()).await.unwrap();
    assert_eq!(named(&notice).await, of("ada in #design", ""));
}

#[tokio::test]
async fn a_letter_this_app_does_not_read_is_still_shown() {
    let items = enrolled_at("http://127.0.0.1:1").await;
    for (letters, named) in [([19; 32], "net"), ([20; 32], "Ducktape")] {
        let later = carried_to(letters, &[250, 1, 2]);
        let shown = woken(&items, &later, "en").await;
        assert_eq!((shown.kind, shown.title.as_str()), (Kind::Unread, named));
        assert!(!shown.body.is_empty());
    }
    let nothing = woken(&items, "not a letter", "ko").await;
    assert_eq!(nothing.title, "Ducktape");
    assert_eq!(received(&items, CHAIN).await, 0);
}

#[tokio::test]
async fn a_ring_ends_as_the_one_question_its_node_holds_is_answered_otherwise() {
    let node = Node::started().await;
    node.says(43, told(true, Some(words())));
    let network = row(&node.url);
    let mut following = tokio::spawn(async move { ended(&network, 43).await });
    node.followed(&mut following).await;
    node.says(43, told(true, None));
    node.moves();
    node.followed(&mut following).await;
    assert!(!following.is_finished(), "a ring that stands was ended");
    node.says(43, told(false, None));
    node.moves();
    node.goes_down();
    assert!(
        following.await.unwrap(),
        "the answer that ended it was passed over"
    );
    let asked = node.readers.lock().unwrap().len();
    assert_eq!(asked, 0, "what the node had just answered was asked again");
}

#[tokio::test]
async fn a_ring_rings_on_while_its_node_is_behind_and_once_its_network_is_lost() {
    let node = Node::started().await;
    node.comes_to(42);
    let network = row(&node.url);
    let mut following = tokio::spawn(async move { ended(&network, 43).await });
    node.followed(&mut following).await;
    while node.readers.lock().unwrap().len() < 2 {
        assert!(!following.is_finished(), "a node behind the ring ended it");
        tokio::task::yield_now().await;
    }
    node.says(43, told(true, Some(words())));
    node.goes_down();
    assert!(!following.await.unwrap(), "a lost network ended the ring");
    assert!(!ended(&row("http://127.0.0.1:1"), 43).await);
}

#[tokio::test]
async fn a_ring_is_answered_and_left_by_the_links_its_network_gives() {
    let node = Node::started().await;
    node.says(43, told(true, Some(words())));
    let links = links(&row(&node.url), 43).await.unwrap();
    assert_eq!(links.answer, "duck://net-00000001/@org/talk/design/7");
    assert_eq!(links.leave, "duck://net-00000001/@org/talk/design/7/leave");
}

#[tokio::test]
async fn a_notice_not_read_as_it_came_leads_where_its_network_says_once_it_answers() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.comes_to(42);
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!((shown.kind, shown.link.as_str()), (Kind::Unread, ""));
    let why = async |id: &str| leads(&items, id).await.unwrap_err().english().to_string();
    assert_eq!(
        why(&shown.id).await,
        "the computer running the workspace hasn’t received this notice yet"
    );

    node.says(43, told(true, Some(words())));
    let link = leads(&items, &shown.id).await.unwrap();
    assert_eq!(link, "duck://net-00000001/@org/talk/design/7");

    node.says(43, told(false, None));
    assert_eq!(
        why(&shown.id).await,
        "its workspace has nothing of it any more"
    );
    let of_no_number = woken(&items, &carried_to([19; 32], &[250, 1]), "en").await;
    let of_no_network = woken(&items, "not a letter", "en").await;
    for unknown in [of_no_number.id, of_no_network.id] {
        assert_eq!(
            why(&unknown).await,
            "this device cannot tell which notice it was"
        );
    }
}

#[tokio::test]
async fn a_notice_with_no_link_leads_to_its_program() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let linkless = Words {
        link: None,
        ..words()
    };
    node.says(43, told(true, Some(linkless)));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(shown.link, "duck://net-00000001/@org/talk");
    assert_eq!(leads(&items, &shown.id).await.unwrap(), shown.link);
}

#[tokio::test]
async fn a_message_is_drawn_by_who_said_it_where_and_with_what() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let photo = [node.holds(b"half a duck, "), node.holds(b"and the rest")];
    let said = || Drawn {
        by: Some(5),
        room: Some("#design".into()),
        text: "is this ready?".into(),
        picture: Some(Picture {
            content_type: "image/png".into(),
            size: 25,
            chunks: photo.to_vec(),
        }),
        answer: Some(vec![7, 1]),
        sealed: Grown(None),
    };
    let push = carried(43, What::Notice);
    node.says(43, message(true, Some(words()), Some(said())));
    let drawn = woken(&items, &push, "en").await;
    let asked = node.readers.lock().unwrap().len();
    assert_eq!(asked, 1, "the words waited for more than the notice");
    assert_eq!(drawn.body, Spoken::as_is("is this ready?"));
    let made = [&drawn.by, &drawn.room, &drawn.text, &drawn.answers];
    assert_eq!(made, ["5", "#design", "is this ready?", "yes"]);

    let folder = tempfile::tempdir().unwrap();
    let kept = |name: &str| std::fs::read(folder.path().join(name)).unwrap();
    let last = stood(&items, &push, folder.path()).await.pop().unwrap();
    assert_eq!((&last.said, &last.who), (&drawn, &None), "nobody is known");
    assert_eq!(kept(&last.picture), b"half a duck, and the rest");

    let user = identity::Control::User { keys: Vec::new() };
    node.knows(5, "ada", user);
    let last = stood(&items, &push, folder.path()).await.pop().unwrap();
    let ada = last.who.clone().unwrap();
    assert_eq!((ada.name.as_str(), ada.agent), ("ada", false));
    assert_eq!(kept(&ada.picture), b"ada");

    node.blobs.lock().unwrap().clear();
    let again = stood(&items, &push, folder.path()).await.pop().unwrap();
    assert_eq!(again, last, "a picture kept here was read once more");
    let missing = Drawn {
        picture: Some(Picture {
            content_type: "image/png".into(),
            size: 12,
            chunks: vec![photo[1]],
        }),
        ..said()
    };
    node.says(43, message(true, Some(words()), Some(missing)));
    let last = stood(&items, &push, folder.path()).await.pop().unwrap();
    assert_eq!((last.who, last.picture.as_str()), (Some(ada), ""));
    let files = std::fs::read_dir(folder.path()).unwrap().count();
    assert_eq!(files, 2, "a picture not read whole was left there");

    let to_one = Drawn {
        room: None,
        answer: None,
        picture: None,
        ..said()
    };
    node.says(43, message(true, Some(words()), Some(to_one)));
    let drawn = woken(&items, &push, "en").await;
    let made = [&drawn.by, &drawn.room, &drawn.picture, &drawn.answers];
    assert_eq!(made, ["5", "", "", ""]);
}

fn said_by_ada(face: BlobId) -> (Open<Answered>, Option<SaidBy>) {
    let said = Drawn {
        by: Some(5),
        room: Some("#design".into()),
        text: "is this ready?".into(),
        picture: None,
        answer: Some(vec![7, 1]),
        sealed: Grown(None),
    };
    let ada = SaidBy {
        name: "ada".into(),
        face: Some(face),
        agent: false,
    };
    (message(true, Some(words()), Some(said)), Some(ada))
}

#[tokio::test]
async fn a_notice_shows_the_words_its_letter_has_and_who_said_them_with_its_network_silent() {
    let items = enrolled_at("http://127.0.0.1:1").await;
    let (told, ada) = said_by_ada(BlobId::Sha256([4; 32]));
    let push = saying(&told, ada);
    let alone = opened(&items, &push, "en").await;
    let seen = (alone.kind, alone.title.as_str(), alone.body.as_str());
    assert_eq!(seen, (Kind::Notice, "ada in #design", "is this ready?"));
    let made = [&alone.by, &alone.room, &alone.text, &alone.answers];
    assert_eq!(made, ["5", "#design", "is this ready?", "yes"]);

    let folder = tempfile::tempdir().unwrap();
    let ada = Face {
        name: "ada".into(),
        ..Face::default()
    };
    for stands in stood(&items, &push, folder.path()).await {
        assert_eq!(
            (stands.said, stands.who),
            (alone.clone(), Some(ada.clone()))
        );
    }
    assert_eq!(received(&items, CHAIN).await, 43, "it was not read here");
}

#[tokio::test]
async fn a_letter_that_says_who_said_it_asks_its_network_for_their_face_alone_and_once() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let (told, ada) = said_by_ada(node.holds(b"ada"));
    let push = saying(&told, ada);
    let folder = tempfile::tempdir().unwrap();
    let drawn = stood(&items, &push, folder.path()).await.pop().unwrap();
    let face = drawn.who.clone().unwrap().picture;
    assert_eq!(std::fs::read(folder.path().join(face)).unwrap(), b"ada");
    let none: [Vec<u8>; 0] = [];
    assert_eq!(*node.readers.lock().unwrap(), none, "its letter had it");

    node.goes_down();
    let again = stood(&items, &push, folder.path()).await.pop().unwrap();
    assert_eq!(again, drawn);
}

#[tokio::test]
async fn a_letter_that_says_a_notice_in_a_shape_not_known_here_leaves_it_to_its_network() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.says(43, told(true, Some(words())));
    let mut unknown = letter(43, What::Notice);
    unknown.says = Grown(Some(Open::carried(vec![0xff; 64])));
    let push = carried_to([19; 32], &Letter::Told(unknown).written());
    assert_eq!(opened(&items, &push, "en").await.kind, Kind::Unread);
    let shown = woken(&items, &push, "en").await;
    assert_eq!(shown.body, Spoken::as_is("is this ready?"));
}

#[tokio::test]
async fn a_blob_that_is_not_what_its_name_says_is_no_picture() {
    let node = Node::started().await;
    let asked = node.holds(b"ada");
    let eve = node.holds(b"eve");
    let other = node.blobs.lock().unwrap().remove(&eve);
    node.blobs.lock().unwrap().insert(asked, other.unwrap());
    let folder = tempfile::tempdir().unwrap();
    let spelled = pictures::spelled(&[asked]);
    let client = Client::new(node.url.clone());
    let read = pictures::kept(&client, folder.path(), &spelled).await;
    assert_eq!(read, None);
}

#[tokio::test]
async fn a_picture_is_asked_for_with_the_key_its_network_reads_this_device_by() {
    let node = Node::started().await;
    node.knows(5, "ada", identity::Control::User { keys: Vec::new() });
    let folder = tempfile::tempdir().unwrap();
    let face = card::face(&row(&node.url), 5, folder.path()).await.unwrap();
    assert!(!face.picture.is_empty());
    let reader = Some(reader_key(&[29; 32]));
    assert_eq!(*node.signers_of_blob_passes.lock().unwrap(), [reader]);
}

#[tokio::test]
async fn one_who_set_no_picture_is_drawn_with_the_one_their_network_lends() {
    let node = Node::started().await;
    let user = identity::Control::User { keys: Vec::new() };
    node.knows_wearing(5, "ada", user, None);
    let folder = tempfile::tempdir().unwrap();
    let face = card::face(&row(&node.url), 5, folder.path()).await.unwrap();
    let drawn = std::fs::read(folder.path().join(face.picture)).unwrap();
    assert_eq!(drawn, b"lent");
}

async fn stood(items: &dyn Items, push: &str, folder: &Path) -> Vec<super::Message> {
    let stood = RefCell::new(Vec::new());
    let stands = |message: &super::Message| stood.borrow_mut().push(message.clone());
    super::message(items, push, "en", folder, &stands).await;
    stood.into_inner()
}

#[tokio::test]
async fn a_push_that_came_is_known_here_until_the_app_was_told_of_its_notice() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let folder = tempfile::tempdir().unwrap();
    let comes = async |change: u64| {
        node.says(change, told(true, Some(words())));
        stood(&items, &carried(change, What::Notice), folder.path()).await;
    };
    let came = async |change: u64| came(&items, CHAIN, change).await;
    comes(43).await;
    comes(44).await;
    assert!(came(43).await && came(44).await);
    assert!(!came(45).await, "a push that never came");
    assert!(!super::came(&items, "other#00000002", 43).await);
    let network = enrolled(&items).await.unwrap().remove(0);
    stand(&items, &network, 43, Vec::new()).await.unwrap();
    comes(45).await;
    assert!(!came(43).await, "kept for good");
    assert!(came(44).await && came(45).await);
}

/// The app tells a notice itself while it is in front, and its push tells the next: they are drawn alike.
#[tokio::test]
async fn a_notice_the_app_tells_itself_is_drawn_as_its_push_is_and_counts_as_no_push() {
    const NOTICE: &str = "net#00000001/43";
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let folder = tempfile::tempdir().unwrap();
    let ours = async |id: &str| told_here(&items, id, folder.path()).await;
    let user = || identity::Control::User { keys: Vec::new() };
    node.knows(5, "ada", user());
    node.knows_wearing(6, "bo", user(), None);
    let photo = node.holds(b"a duck");
    let said = |by: Option<u64>, room: Option<&str>, chunks: Vec<BlobId>| Drawn {
        by,
        room: room.map(str::to_owned),
        text: "is this ready?".into(),
        picture: (!chunks.is_empty()).then(|| Picture {
            content_type: "image/png".into(),
            size: 6,
            chunks,
        }),
        answer: Some(vec![7, 1]),
        sealed: Grown(None),
    };
    let ada = said(Some(5), Some("#design"), vec![photo]);
    let bo = said(Some(6), None, vec![]);
    let nobody = said(None, None, vec![]);
    let cases = [
        (Some(ada), Some("ada"), ["ada", "a duck"]),
        (Some(bo), Some("bo"), ["lent", ""]),
        (Some(nobody), None, ["", ""]),
        (None, None, ["", ""]),
    ];
    for (said, name, pictures) in cases {
        node.says(43, message(true, Some(words()), said));
        let ours = ours(NOTICE).await.unwrap();
        let of_a_push = tempfile::tempdir().unwrap();
        let push = Kept::default();
        kept(&push, &row(&node.url)).await;
        let push = stood(&push, &carried(43, What::Notice), of_a_push.path()).await;
        assert_eq!(Some(&ours), push.last(), "said by {name:?}");
        assert_eq!(ours.who.as_ref().map(|who| who.name.as_str()), name);
        let face = ours.who.map(|who| who.picture).unwrap_or_default();
        let read = [face, ours.picture].map(|name| match name.as_str() {
            "" => String::new(),
            name => std::fs::read_to_string(folder.path().join(name)).unwrap(),
        });
        assert_eq!(read, pictures);
    }
    assert!(!came(&items, CHAIN, 43).await, "the app would not tell it");
    assert_eq!(unread(&items, CHAIN).await.len(), 0);

    node.says(43, told(false, Some(words())));
    assert_eq!(ours(NOTICE).await.unwrap().said.kind, Kind::Over);
    node.says(45, Open::carried(vec![0xff; 64]));
    for untold in ["net#00000001/45", "net#00000001/46", "other#00000002/43"] {
        assert_eq!(ours(untold).await, None, "{untold} has no words here");
    }
}

#[tokio::test]
async fn a_push_read_again_is_drawn_as_one_read_as_it_came() {
    let node = Node::started().await;
    let items = enrolled_at("http://127.0.0.1:1").await;
    let folder = tempfile::tempdir().unwrap();
    let (told, _) = said_by_ada(node.holds(b"ada"));
    node.knows(5, "ada", identity::Control::User { keys: Vec::new() });
    node.says(43, told);
    let push = carried(43, What::Notice);
    let first = stood(&items, &push, folder.path()).await.pop().unwrap();
    assert_eq!((first.said.kind, first.who), (Kind::Unread, None));

    let network = row(&node.url);
    kept(&items, &network).await;
    let mut read = read_again(&items, &network, Tongue::ENGLISH).await;
    let again = told_again(&items, read.pop().unwrap(), folder.path()).await;
    let as_it_came = stood(&items, &push, folder.path()).await.pop().unwrap();
    assert_eq!(again, as_it_came);
    assert_eq!(again.who.map(|who| who.name).as_deref(), Some("ada"));
}

#[tokio::test]
async fn who_said_a_message_stands_while_its_picture_is_still_on_its_way() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let photo = node.holds(b"a duck");
    node.knows(5, "ada", identity::Control::User { keys: Vec::new() });
    let said = Drawn {
        by: Some(5),
        room: None,
        text: "is this ready?".into(),
        picture: Some(Picture {
            content_type: "image/png".into(),
            size: 6,
            chunks: vec![photo],
        }),
        answer: None,
        sealed: Grown(None),
    };
    node.says(43, message(true, Some(words()), Some(said)));
    node.holds_back(photo);
    let folder = tempfile::tempdir().unwrap();
    let stood = RefCell::new(Vec::new());
    let stands = |message: &super::Message| {
        let who = message.who.clone().unwrap_or_default();
        let face = !who.picture.is_empty();
        if face {
            node.lets_go();
        }
        let picture = !message.picture.is_empty();
        stood.borrow_mut().push((who.name, face, picture));
    };
    let push = carried(43, What::Notice);
    super::message(&items, &push, "en", folder.path(), &stands).await;
    let parts = [
        (String::new(), false, false),
        ("ada".into(), false, false),
        ("ada".into(), true, false),
        ("ada".into(), true, true),
    ];
    assert_eq!(*stood.borrow(), parts);
    let asked = node.asked.lock().unwrap();
    let statuses = asked.iter().filter(|path| *path == wire::route::STATUS);
    assert_eq!(statuses.count(), 1, "the node was met anew: {asked:?}");
}

#[tokio::test]
async fn a_message_whose_network_goes_silent_stands_at_what_it_had_given() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let folder = tempfile::tempdir().unwrap();
    let said = Drawn {
        by: Some(5),
        room: None,
        text: "is this ready?".into(),
        picture: None,
        answer: None,
        sealed: Grown(None),
    };
    node.knows(5, "ada", identity::Control::User { keys: Vec::new() });
    node.says(43, message(true, Some(words()), Some(said)));
    let stood = RefCell::new(Vec::new());
    let stands = |message: &super::Message| {
        node.goes_down();
        stood.borrow_mut().push(message.clone());
    };
    let push = carried(43, What::Notice);
    super::message(&items, &push, "en", folder.path(), &stands).await;
    let stood = stood.into_inner();
    let [words] = stood.as_slice() else {
        panic!("a silent network said more: {stood:?}");
    };
    assert_eq!(words.said.body, Spoken::as_is("is this ready?"));
    assert_eq!((&words.who, words.picture.as_str()), (&None, ""));
}

#[tokio::test]
async fn a_typed_answer_is_what_its_notice_asks_with_the_words_last() {
    let node = Node::started().await;
    let answered = |answer: Option<Vec<u8>>| {
        let said = Drawn {
            by: Some(5),
            room: None,
            text: "is this ready?".into(),
            picture: None,
            answer,
            sealed: Grown(None),
        };
        node.says(43, message(true, Some(words()), Some(said)));
    };
    let row = row(&node.url);
    answered(Some(vec![7, 1]));
    let (program, op) = answer(&row, 43, "on my way").await.unwrap();
    assert_eq!(program, RENAMED, "sent to what the program runs as now");
    let typed = abi::encode(&"on my way".to_owned());
    assert_eq!(op, [vec![7, 1], typed].concat());
    answered(None);
    assert!(answer(&row, 43, "on my way").await.is_err());
    node.says(43, told(true, Some(words())));
    assert!(answer(&row, 43, "on my way").await.is_err());
}

const ROOM: &str = "dm-5-18";

/// Ada, account 5, in a sealed conversation, and what the person enrolled here lends of it.
fn talking() -> (Member, Vec<u8>) {
    let member = |account| Member::new(b"net", account, group_id).unwrap();
    let (mut ada, mut here) = (member(5), member(18));
    ada.found(ROOM).unwrap();
    let package = here.key_package(false).unwrap();
    let (_, welcome) = ada.propose(ROOM, &[package], &[]).unwrap();
    ada.settle(ROOM, true).unwrap();
    here.join(ROOM, &welcome.unwrap()).unwrap();
    let reader = here.reader(ROOM).unwrap();
    (ada, reader)
}

fn said_sealed(ada: &mut Member, text: &str) -> Open<Answered> {
    let said = SealedPost {
        message_id: "design-7".into(),
        said: vec![Paragraph::paragraph(text)].into(),
    };
    let plain = borsh::to_vec(&said).unwrap();
    let sealed = Sealed {
        form: SealedPost::FORM.into(),
        message: ada.say(ROOM, &plain).unwrap(),
    };
    let words = Words {
        body: "ada: Sent you a message".into(),
        ..words()
    };
    let drawn = Drawn {
        by: Some(5),
        room: None,
        text: "Sent you a message".into(),
        picture: None,
        answer: None,
        sealed: Grown(Some(sealed)),
    };
    message(true, Some(words), Some(drawn))
}

#[tokio::test]
async fn what_was_said_sealed_shows_the_words_it_opens_to_with_what_the_app_lent() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    let (mut ada, reader) = talking();
    let room = group_id(b"net", ROOM);
    node.says(43, said_sealed(&mut ada, "is this ready?\nI think so"));
    let push = carried(43, What::Notice);
    let shown = async || {
        let shown = woken(&items, &push, "en").await;
        (shown.body.as_str().to_owned(), shown.text)
    };
    let unopened = ("ada: Sent you a message", "Sent you a message");
    let unopened = (unopened.0.to_owned(), unopened.1.to_owned());
    assert_eq!(shown().await, unopened, "nothing was lent");

    let lent = Some(reader.clone());
    lend(&items, CHAIN, 18, &room, lent).await.unwrap();
    let (body, text) = shown().await;
    assert_eq!(body, "ada: is this ready?");
    assert_eq!(text, "is this ready?\nI think so");
    let folder = tempfile::tempdir().unwrap();
    let ours = told_here(&items, "net#00000001/43", folder.path()).await;
    assert_eq!(ours.unwrap().said.text, text, "told by the app itself");
    let sealed = node.told.lock().unwrap()[&43].clone();
    let alone = opened(&items, &saying(&sealed, None), "en").await;
    assert_eq!((alone.body.as_str(), alone.text), (&*body, text));

    lend(&items, CHAIN, 18, &room, None).await.unwrap();
    assert_eq!(shown().await, unopened, "it was taken back");
}

/// The notice of a mail to mailbox 1 that begins with these words, sealed to key 3 of it.
fn mailed(first_words: &str) -> Open<Answered> {
    const ADDRESS: &str = "support@example.org";
    let kept = mail::sealing::Kept {
        network: b"net",
        program: email_contract::PROGRAM,
        address: ADDRESS,
        mail: [7; 32],
    };
    let to = mail::sealing::To::Mailbox {
        key: 3,
        public: &mail::sealing::public_of([2; 32]),
    };
    let envelope = Envelope {
        from: Person {
            name: "Mina Park".into(),
            address: "mina@example.com".into(),
        },
        sender: Sender::Confirmed,
        to: Vec::new(),
        subject: "Invoice for December".into(),
        first_words: first_words.into(),
        files: 0,
    };
    let random = [1; mail::sealing::RANDOM];
    let made = kept
        .mail(to, &envelope, b"the mail".to_vec(), &random)
        .unwrap();
    let noted = Noted {
        mailbox: 1,
        address: ADDRESS.into(),
        sealed: email_contract::Sealed {
            body: Vec::new(),
            ..made.sealed
        },
    };
    let words = Words {
        title: "New mail".into(),
        body: ADDRESS.into(),
        ..words()
    };
    let drawn = Drawn {
        by: None,
        room: None,
        text: "New mail".into(),
        picture: None,
        answer: None,
        sealed: Grown(Some(Sealed {
            form: Noted::FORM.into(),
            message: borsh::to_vec(&noted).unwrap(),
        })),
    };
    message(true, Some(words), Some(drawn))
}

/// What Email lends of mailbox 1.
async fn lends_its_key(items: &dyn Items) {
    let keys = borsh::to_vec(&vec![Keyring {
        mailbox: 1,
        secrets: [(3, [2; 32])].into(),
    }]);
    let lent_as = mls_keys::keys_of(email_contract::PROGRAM);
    let lent = lend(items, CHAIN, 18, &lent_as, keys.ok()).await;
    lent.unwrap();
}

const LEDGER: &str = "org/ledger";
const ENCRYPTION: &str = "org/encryption";
const BOOKS_KEY: [u8; 32] = [4; 32];

fn entered(text: &str) -> Open<Answered> {
    let at = At {
        network: b"net",
        bound_to: LEDGER,
        kind: "book",
        id: "7",
        version: 2,
    };
    let said = thing_keys::Words {
        by: None,
        text: text.into(),
    };
    let key = ThingKey::new(BOOKS_KEY);
    let bytes = key.encrypt(&at, &notice_of("entry/12"), &said.to_plain(), [1; 24]);
    let entered = Entered {
        by: ENCRYPTION.into(),
        kind: "book".into(),
        id: "7".into(),
        item: "entry/12".into(),
        sealed: encryption_role::Sealed {
            version: 2,
            bytes: bytes.unwrap(),
        },
    };
    let sealed = Sealed {
        form: Entered::FORM.into(),
        message: borsh::to_vec(&entered).unwrap(),
    };
    let words = Words {
        body: "ada: Added an entry".into(),
        ..words()
    };
    let drawn = Drawn {
        by: Some(5),
        room: None,
        text: "Added an entry".into(),
        picture: None,
        answer: None,
        sealed: Grown(Some(sealed)),
    };
    message(true, Some(words), Some(drawn))
}

#[tokio::test]
async fn what_any_program_has_encrypted_shows_its_words_with_the_key_that_was_lent_for_it() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.says(43, entered("Paid the rent"));
    let push = carried(43, What::Notice);
    let unopened = woken(&items, &push, "en").await;
    assert_eq!(unopened.body.as_str(), "ada: Added an entry");

    let keys = borsh::to_vec(&vec![Lent {
        bound_to: LEDGER.into(),
        kind: "book".into(),
        id: "7".into(),
        version: 2,
        key: BOOKS_KEY,
    }]);
    let lent_as = mls_keys::keys_of(ENCRYPTION);
    let lent = lend(&items, CHAIN, 18, &lent_as, keys.ok()).await;
    lent.unwrap();
    let shown = woken(&items, &push, "en").await;
    assert_eq!(shown.body.as_str(), "ada: Paid the rent");
}

fn title_and_body(shown: &Woken) -> [&str; 2] {
    [shown.title.as_str(), shown.body.as_str()]
}

#[tokio::test]
async fn a_mail_shows_who_wrote_it_over_what_it_says_with_the_key_the_app_lent() {
    let node = Node::started().await;
    let items = enrolled_at(&node.url).await;
    node.says(43, mailed("Where do I find it?"));
    let push = carried(43, What::Notice);
    let unopened = woken(&items, &push, "en").await;
    assert_eq!(
        title_and_body(&unopened),
        ["New mail", "support@example.org"]
    );
    lends_its_key(&items).await;
    let shown = woken(&items, &push, "en").await;
    let mail = "Invoice for December\nWhere do I find it?";
    assert_eq!(title_and_body(&shown), ["Mina Park", mail]);
}

#[tokio::test]
async fn a_mail_too_large_for_its_letter_is_told_by_its_address_until_its_network_answers() {
    let node = Node::started().await;
    let items = enrolled_at("http://127.0.0.1:1").await;
    lends_its_key(&items).await;
    let first_words = "Where do I find it? ".repeat(200);
    let mail = mailed(&first_words);
    let push = saying(&mail, None);
    node.says(43, mail);
    let in_short = ["New mail", "support@example.org"];
    for shown in [
        opened(&items, &push, "en").await,
        woken(&items, &push, "en").await,
    ] {
        assert_eq!(
            (shown.kind, title_and_body(&shown)),
            (Kind::Notice, in_short)
        );
    }
    assert!(
        unread(&items, CHAIN).await.contains(&43),
        "it is still to be read"
    );
    let read = read_again(&items, &row(&node.url), Tongue::ENGLISH).await;
    assert_eq!(read[0].title.as_str(), "Mina Park");
    kept(&items, &row(&node.url)).await;
    let shown = woken(&items, &push, "en").await;
    assert_eq!(shown.title.as_str(), "Mina Park");
}

#[tokio::test]
async fn a_reader_lent_before_the_device_enrolled_opens_what_comes_once_it_has() {
    let node = Node::started().await;
    let items = Kept::default();
    let (mut ada, reader) = talking();
    let room = group_id(b"net", ROOM);
    lend(&items, CHAIN, 18, &room, Some(reader)).await.unwrap();
    kept(&items, &row(&node.url)).await;
    node.says(43, said_sealed(&mut ada, "is this ready?"));
    let shown = woken(&items, &carried(43, What::Notice), "en").await;
    assert_eq!(shown.body.as_str(), "ada: is this ready?");
}

/// A store that refuses one write, once it took as many as it is told.
#[derive(Default)]
struct RefusesOnce {
    shelf: Shelf,
    after: Mutex<Option<usize>>,
}

impl Store for RefusesOnce {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, Phrase> {
        self.shelf.get(name)
    }

    fn set(&self, name: &str, value: &[u8]) -> Result<(), Phrase> {
        let left = self.after.lock().unwrap().take();
        if left == Some(0) {
            return Err(Phrase::as_is("not unlocked yet"));
        }
        *self.after.lock().unwrap() = left.map(|left| left - 1);
        self.shelf.set(name, value)
    }
}

const READER: &[u8] = b"a reader";

fn lent_to(shelf: &Shelf, account: u64) -> bool {
    let held = shelf.get(&format!("push-lent:{CHAIN}:{account}:07"));
    held.unwrap().as_deref() == Some(READER)
}

#[tokio::test]
async fn what_was_lent_goes_with_its_account_whichever_write_the_store_refused() {
    for refused in 0..4 {
        let items = OneByOne::<RefusesOnce>::default();
        let lent = async |account| lend(&items, CHAIN, account, &[7], Some(READER.into())).await;
        let left = async || take_back(&items, |_, account| account == 18).await;
        lent(19).await.unwrap();
        *items.store.after.lock().unwrap() = Some(refused);
        let done = [lent(18).await, left().await];
        assert_eq!(done.iter().filter(|done| done.is_err()).count(), 1);
        left().await.unwrap();
        let shelf = &items.store.shelf;
        assert_eq!(
            [18, 19].map(|account| lent_to(shelf, account)),
            [false, true]
        );
        let listed = shelf.get("push-lent").unwrap().unwrap();
        let listed: Vec<serde_json::Value> = serde_json::from_slice(&listed).unwrap();
        assert_eq!(listed.len(), 1, "write {refused}");
    }
}

#[tokio::test]
async fn a_reader_lent_while_the_one_before_it_is_taken_back_is_still_found() {
    let items = Later::default();
    let lent = async || lend(&items, CHAIN, 18, &[7], Some(READER.into())).await;
    let left = async || take_back(&items, |_, account| account == 18).await;
    lent().await.unwrap();
    let (taken, again) = tokio::join!(left(), lent());
    taken.unwrap();
    again.unwrap();
    left().await.unwrap();
    assert!(!lent_to(&items.shelf, 18));
}

#[tokio::test]
async fn a_row_this_app_does_not_read_hides_no_other() {
    let items = enrolled_at("http://a.invalid").await;
    let bytes = items.store.get("push-networks").unwrap().unwrap();
    let mut rows: Vec<serde_json::Value> = serde_json::from_slice(&bytes).unwrap();
    let mut later = rows[0].clone();
    later["letters"] = "another spelling".into();
    rows.insert(0, later);
    rows[1].as_object_mut().unwrap().remove("sealed");
    let rows = serde_json::to_vec(&rows).unwrap();
    items.store.set("push-networks", &rows).unwrap();
    assert_eq!(enrolled(&items).await.unwrap(), [row("http://a.invalid")]);
    let (network, change) = item_of(&items, "net#00000001/43").await.unwrap();
    assert_eq!((network.chain.as_str(), change), (CHAIN, 43));
    without(&items, CHAIN).await.unwrap();
    assert_eq!(enrolled(&items).await.unwrap(), []);
}

/// A store whose every answer comes later, as a browser's does.
#[derive(Default)]
struct Later {
    shelf: Shelf,
    turn: tokio::sync::Mutex<()>,
}

impl Items for Later {
    fn get<'a>(&'a self, name: &'a str) -> rt::Fut<'a, Result<Option<Vec<u8>>, Phrase>> {
        Box::pin(async move {
            tokio::task::yield_now().await;
            self.shelf.get(name)
        })
    }

    fn change<'a>(
        &'a self,
        name: &'a str,
        change: super::Change<'a>,
    ) -> rt::Fut<'a, Result<(), Phrase>> {
        Box::pin(async move {
            let _turn = self.turn.lock().await;
            let next = change(self.get(name).await?)?;
            tokio::task::yield_now().await;
            next.map_or(Ok(()), |next| self.shelf.set(name, &next))
        })
    }
}

#[tokio::test]
async fn two_pushes_heard_at_once_are_both_marked() {
    let node = Node::started().await;
    let items = Later::default();
    kept(&items, &row(&node.url)).await;
    for change in [43, 45] {
        node.says(change, told(true, Some(words())));
    }
    let heard = async |change| {
        let push = carried(change, What::Notice);
        woken(&items, &push, "en").await.kind
    };
    let both = futures::join!(heard(43), heard(45));
    assert_eq!(both, (Kind::Notice, Kind::Notice));
    assert_eq!(unread(&items, CHAIN).await.len(), 0);
    assert_eq!(received(&items, CHAIN).await, 45);
}

#[tokio::test]
async fn two_tabs_enrolling_at_once_go_on_with_one_tab_s_seeds() {
    let items = Later::default();
    let enrolls = |letters: u8| {
        keep(&items, CHAIN, move |kept| {
            kept.unwrap_or_else(|| Network {
                letters: [letters; 32],
                ..row("http://a.invalid")
            })
        })
    };
    let (first, second) = futures::join!(enrolls(1), enrolls(2));
    assert_eq!(first, second);
    assert_eq!(enrolled(&items).await.unwrap(), [first.unwrap()]);
}

#[tokio::test]
async fn a_notice_another_tab_read_stays_read_until_the_handler_took_it_in() {
    let items = Kept::default();
    for change in [43, 45] {
        arrived(&items, CHAIN, change).await.unwrap();
        read_later(&items, CHAIN, change).await.unwrap();
    }
    assert_eq!(received(&items, CHAIN).await, 45);
    arrived(&items, CHAIN, 46).await.unwrap();
    assert_eq!(received(&items, CHAIN).await, 45);
    read_later(&items, CHAIN, 46).await.unwrap();
    let read = items.store.get("push-read:net#00000001").unwrap();
    assert_eq!(read.as_deref(), Some(&b"[46]"[..]));
    assert_eq!(received(&items, CHAIN).await, 46);
}

#[tokio::test]
async fn a_push_speaks_the_language_the_app_does_and_the_readers_until_it_spoke() {
    let items = enrolled_at("http://127.0.0.1:1").await;
    let notice = carried(43, What::Notice);
    let says = async |languages: &str| {
        let alone = opened(&items, &notice, languages).await.body;
        [alone, woken(&items, &notice, languages).await.body]
    };
    let (english, korean) = (says("en").await, says("ko").await);
    for (english, korean) in english.iter().zip(&korean) {
        assert_ne!(english, korean);
    }
    assert_eq!(says("fr-FR,ko-KR,en").await, korean);
    for (tongue, spoken) in [
        (Tongue::brought("ko"), &korean),
        (Tongue::ENGLISH, &english),
    ] {
        speaks(&items, tongue).await.unwrap();
        for languages in ["en", "ko-KR", ""] {
            assert_eq!(&says(languages).await, spoken, "{languages}");
        }
    }
}
