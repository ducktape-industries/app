//! The host's one reader of blobs, by blob id: a blob read once from the node, or put to a network from here
//! ([`keep_put`]), is kept on this device under its id (`blobs/store.rs`) and read there after. A blob's bytes never
//! change, so none is read from the node twice, and one put from here not at all. A program's code goes once no network
//! known here lists it (`views/unused.rs`), unless a read has it in hand; no other blob does.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use abi::BlobId;
use futures::channel::oneshot;
use futures::future::{FutureExt as _, Shared, WeakShared};
use futures::stream::{FuturesUnordered, StreamExt as _, select};

pub(crate) mod store;

pub(crate) use store::landing;
pub(in crate::backend) use store::{Incoming, store};

use super::RpcClient;
use crate::contract::Code;
use ducktape_locale::Phrase;
use noded_client::wire::unframe;
use noded_client::words;

const PROGRAM: &[u8] = b"program";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fetch {
    /// The node could not be asked.
    Unreachable(Phrase),
    /// The node does not hold the bytes (yet).
    NotHeld,
    /// The bytes came, and do not hash to the id asked for.
    Corrupt,
    Collision(BlobId),
    Refused(String),
    /// The key that signs the question did not sign it, or isn't open and the node refused what stood in for it.
    Unsigned(Phrase),
    Unreadable(String),
}

impl Fetch {
    /// Why nothing was read, to the person.
    pub fn said(&self) -> Phrase {
        match self {
            Fetch::Unreachable(why) => words::unreached(why),
            Fetch::Refused(why) => words::refused(why),
            Fetch::Unsigned(why) => why.clone(),
            Fetch::Unreadable(why) => words::unread(why),
            Fetch::NotHeld => phrase!(node_does_not_hold_these),
            Fetch::Corrupt | Fetch::Collision(_) => phrase!(bytes_node_gave_are_not),
        }
    }
}

impl std::fmt::Display for Fetch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fetch::Refused(reason) | Fetch::Unreadable(reason) => f.write_str(reason),
            Fetch::Unreachable(why) | Fetch::Unsigned(why) => f.write_str(&why.english()),
            Fetch::NotHeld => f.write_str("the node does not hold the blob yet"),
            Fetch::Corrupt => f.write_str("the blob's bytes do not hash to its id"),
            Fetch::Collision(code) => {
                write!(f, "the bytes named {code:?} carry a SHA-1 collision attack")
            }
        }
    }
}

/// How much of a blob the node was asked for, or of a part of one, is here, of its whole size once the answer said it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrived {
    pub received: u64,
    pub total: Option<u64>,
}

/// How far one fetch has come, heard by every read that waits for it: whoever joins it late hears at once where it is.
#[derive(Default)]
pub(in crate::backend) struct Coming(Mutex<(Arrived, Vec<rt::Hears<Arrived>>)>);

impl Coming {
    fn lock(&self) -> std::sync::MutexGuard<'_, (Arrived, Vec<rt::Hears<Arrived>>)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn heard_by(&self, hears: rt::Hears<Arrived>) {
        let mut held = self.lock();
        hears(held.0);
        held.1.push(hears);
    }

    pub(in crate::backend) fn is_at(&self, now: Arrived) {
        let mut held = self.lock();
        held.0 = now;
        held.1.iter().for_each(|hears| hears(now));
    }
}

/// Each of `codes`, from the store or else the node, as it comes; `arriving` hears of those the node is asked for. One
/// that another read was bringing is asked for here once that read stops before it came.
pub async fn kept_bytes_each(
    client: &RpcClient,
    codes: &[BlobId],
    arriving: impl Fn(BlobId, Arrived) + Clone + rt::MaybeSend + 'static,
    mut each: impl FnMut(BlobId, Result<(Blob, &'static str), Fetch>),
) {
    let mut wanted = codes.to_vec();
    while !wanted.is_empty() {
        wanted = kept_or_brought_each(client, wanted, &arriving, &mut each).await;
    }
}

/// Answers those whose bringer stopped.
async fn kept_or_brought_each(
    client: &RpcClient,
    wanted: Vec<BlobId>,
    arriving: &(impl Fn(BlobId, Arrived) + Clone + rt::MaybeSend + 'static),
    each: &mut impl FnMut(BlobId, Result<(Blob, &'static str), Fetch>),
) -> Vec<BlobId> {
    let mut asked = Vec::new();
    for code in wanted {
        match kept(kept_path(&code), &code).await {
            Ok(Some(body)) => each(code, Ok((body, "disk"))),
            Ok(None) => asked.push(code),
            Err(error) => each(code, Err(error)),
        }
    }
    let (mut streamed, sharing) = (Vec::new(), FuturesUnordered::new());
    for code in asked {
        let (brings, fetch) = brought_or_joined(&kept_path(&code));
        fetch.heard_by(code, arriving);
        match brings {
            Some(tell) => streamed.push((code, tell, fetch)),
            None => sharing.push(async move { (code, fetch.landed().await) }),
        }
    }
    let mut landing = pin!(select(streaming(client, streamed), sharing));
    let mut stopped = Vec::new();
    while let Some((code, brought)) = landing.next().await {
        match brought {
            Some(body) => each(code, body.map(|body| (body, "node"))),
            None => stopped.push(code),
        }
    }
    stopped
}

/// A blob of a stream, where what came of it is told, and the fetch of it that others join.
type Streamed = (BlobId, oneshot::Sender<Outcome>, Joined);

/// The blobs of `streamed` as one answer of the node brings them, each told to whoever joined it.
fn streaming(
    client: &RpcClient,
    streamed: Vec<Streamed>,
) -> impl futures::Stream<Item = (BlobId, Option<Outcome>)> {
    let codes: Vec<BlobId> = streamed.iter().map(|(code, ..)| *code).collect();
    let none_asked = (None, streamed.into_iter());
    futures::stream::unfold(none_asked, move |(asked, mut streamed)| {
        let codes = codes.clone();
        async move {
            let (code, tell, joined) = streamed.next()?;
            let mut blobs = match asked {
                Some(blobs) => blobs,
                None => client.blobs_stream(&codes).await.map_err(fetch_error),
            };
            let arrived = match &mut blobs {
                Ok(stream) => arrived(stream, &code, &joined.coming).await,
                Err(cut) => Err(cut.clone()),
            };
            let body = arrived.unwrap_or_else(|cut| {
                blobs = Err(cut.clone());
                Err(cut)
            });
            let _ = tell.send(body.clone());
            Some(((code, Some(body)), (Some(blobs), streamed)))
        }
    })
}

/// The next blob of `blobs`, or why it is none; an error where the answer was cut, and nothing after it comes.
async fn arrived(
    blobs: &mut noded_client::BlobsStream,
    code: &BlobId,
    coming: &Coming,
) -> Result<Outcome, Fetch> {
    match blobs.next_blob().await.map_err(fetch_error)? {
        Some(true) => {}
        Some(false) => return Ok(Err(Fetch::NotHeld)),
        None => {
            return Err(Fetch::Unreadable(
                "the node's answer ended before every blob it was asked for".into(),
            ));
        }
    }
    let total = Some(blobs.left() as u64);
    let mut received = 0;
    let mut landing = Landing::begun(code).await;
    while let Some(piece) = blobs.piece().await.map_err(fetch_error)? {
        received += piece.len() as u64;
        landing = landing.took(piece).await;
        coming.is_at(Arrived { received, total });
    }
    Ok(landing.landed().await)
}

/// A blob on its way to the store, from the node or from where this device put it, hashed as it goes.
struct Landing {
    code: BlobId,
    hasher: blob::Hasher,
    landing: std::io::Result<Box<dyn Incoming>>,
}

impl Landing {
    async fn begun(code: &BlobId) -> Self {
        Self {
            code: *code,
            hasher: blob::Hasher::new(code.kind()),
            landing: Ok(store().begin(&kept_path(code)).await),
        }
    }

    async fn took(mut self, piece: bytes::Bytes) -> Self {
        self.hasher.update(&piece);
        self.landing = match self.landing {
            Ok(landing) => landing.write(piece).await,
            lost => lost,
        };
        self
    }

    fn is_kept(&self) -> bool {
        (self.landing.as_ref()).is_ok_and(|landing| landing.is_kept())
    }

    async fn landed(self) -> Outcome {
        match self.hasher.finish() {
            Ok(landed) if landed == self.code => {}
            Ok(_) => return Err(Fetch::Corrupt),
            Err(_) => return Err(Fetch::Collision(self.code)),
        }
        let framed = match self.landing {
            Ok(landing) => landing.land().await,
            Err(lost) => Err(lost),
        };
        let framed = framed
            .map_err(|error| Fetch::Unreadable(format!("what the node gave was lost: {error}")))?;
        framed.part(unframe).ok_or_else(headless)
    }
}

/// A blob, or a part of it, as this process holds it: the
/// store's file mapped, or bytes in memory (the node's, when the cache
/// cannot keep them; a bundle's). A blob is megabytes. Read into the heap
/// it is a block glibc keeps in a thread's arena once freed, and the free
/// of a block that size raises glibc's thresholds for giving memory back
/// (mmap's to the block's size, trim's to twice that) for the whole
/// process, for good. A map is the file's own pages, given back whole when
/// it goes.
#[derive(Clone)]
pub struct Blob {
    held: Arc<Held>,
    range: std::ops::Range<usize>,
    sha256: Arc<OnceLock<[u8; 32]>>,
}

enum Held {
    Mapped(memmap2::Mmap, PathBuf),
    Read(Vec<u8>),
}

impl Blob {
    pub(in crate::backend) fn mapped(path: &Path) -> std::io::Result<Self> {
        Self::of_file(&std::fs::File::open(path)?, path)
    }

    fn of_file(file: &std::fs::File, path: &Path) -> std::io::Result<Self> {
        if file.metadata()?.len() == 0 {
            return Ok(Vec::new().into());
        }
        // SAFETY: a map's bytes change under it only when its file is
        // written in place, and the cache's files never are: the store
        // (`blobs/store.rs`) writes each one whole under a name of its own
        // and renames it into place, and nothing writes it after. A rename
        // over it or a removal leaves the map whole.
        let map = unsafe { memmap2::Mmap::map(file) }?;
        Ok(Self {
            range: 0..map.len(),
            held: Arc::new(Held::Mapped(map, path.to_owned())),
            sha256: Arc::default(),
        })
    }

    pub fn kind(&self) -> &[u8] {
        let framed: &[u8] = match &*self.held {
            Held::Mapped(map, _) => map,
            Held::Read(bytes) => bytes,
        };
        framed
            .split(|byte| *byte == b' ')
            .next()
            .unwrap_or_default()
    }

    /// The part of these bytes `part` reads out of them, as a blob of its
    /// own: nothing is copied. `None` when it reads none, or answers bytes
    /// that are not these.
    pub fn part(self, part: impl FnOnce(&[u8]) -> Option<&[u8]>) -> Option<Self> {
        let within = {
            let bytes: &[u8] = &self;
            let part = part(bytes)?;
            let start = (part.as_ptr() as usize).wrapping_sub(bytes.as_ptr() as usize);
            let end = start.checked_add(part.len())?;
            (end <= bytes.len()).then_some(start..end)?
        };
        Some(Self {
            range: self.range.start + within.start..self.range.start + within.end,
            held: self.held,
            sha256: Arc::default(),
        })
    }

    /// What a runner knows these bytes by. It takes long over a view's megabytes, and longest on a page, so whoever
    /// holds this blob has it from the first who asked.
    pub fn sha256(&self) -> [u8; 32] {
        use sha2::Digest as _;
        *(self.sha256).get_or_init(|| sha2::Sha256::digest(&**self).into())
    }

    /// The bytes as a runner takes them: with where they lie in the
    /// cache's file when they are its, for a compile apart to read there.
    pub fn code(&self) -> Code<'_> {
        Code {
            bytes: self,
            file: match &*self.held {
                Held::Mapped(_, path) => Some((path, self.range.start as u64)),
                Held::Read(_) => None,
            },
        }
    }
}

impl From<Vec<u8>> for Blob {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            range: 0..bytes.len(),
            held: Arc::new(Held::Read(bytes)),
            sha256: Arc::default(),
        }
    }
}

impl std::ops::Deref for Blob {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &*self.held {
            Held::Mapped(map, _) => &map[self.range.clone()],
            Held::Read(bytes) => &bytes[self.range.clone()],
        }
    }
}

/// A blob, its body what derefs: the store's copy, else the node's, streamed into the store.
pub async fn kept_bytes(client: &RpcClient, code: &BlobId) -> Result<(Blob, &'static str), Fetch> {
    read_kept(client, code, || {}).await
}

pub(crate) async fn read_kept(
    client: &RpcClient,
    code: &BlobId,
    asking: impl FnOnce(),
) -> Result<(Blob, &'static str), Fetch> {
    let (client, asked) = (client.clone(), *code);
    let fetch = move || {
        let client = client.clone();
        async move { fetched(&client, &asked).await }
    };
    cached_at(code, kept_path(code), asking, fetch).await
}

/// What a fetch brought: a blob's body, or a section.
pub(in crate::backend) type Outcome = Result<Blob, Fetch>;
/// None where the read that was to bring it stopped first, as one does whose reader let go. That says nothing of the
/// bytes, so whoever waited for it asks for them itself.
type Pending = rt::Fut<'static, Option<Outcome>>;

/// The one fetch of a file under way, whichever reads wait for it. Each holds it whole until the bytes are here
/// ([`Self::landed`]): a read that let go of a part would leave the next one nothing to join.
pub(in crate::backend) struct Joined {
    bytes: Shared<Pending>,
    pub(in crate::backend) coming: Arc<Coming>,
}

impl Joined {
    pub(in crate::backend) async fn landed(self) -> Option<Outcome> {
        self.bytes.await
    }

    fn has_stopped(&self) -> bool {
        matches!(self.bytes.peek(), Some(None))
    }

    pub(in crate::backend) fn heard_by(
        &self,
        code: BlobId,
        arriving: &(impl Fn(BlobId, Arrived) + Clone + rt::MaybeSend + 'static),
    ) {
        let arriving = arriving.clone();
        self.coming
            .heard_by(Box::new(move |now| arriving(code, now)));
    }
}

struct UnderWay {
    bytes: WeakShared<Pending>,
    coming: Weak<Coming>,
}

impl UnderWay {
    fn joined(&self) -> Option<Joined> {
        Some(Joined {
            bytes: self.bytes.upgrade()?,
            coming: self.coming.upgrade()?,
        })
    }
}

rt::process_wide!(
    fn fetches() -> std::collections::BTreeMap<PathBuf, UnderWay> =
        std::collections::BTreeMap::new();
);

fn joined(path: &Path, start: impl FnOnce() -> Pending) -> Joined {
    fetches(|fetches| {
        fetches.retain(|_, fetch| fetch.joined().is_some());
        let under_way = fetches.get(path).and_then(UnderWay::joined);
        if let Some(fetch) = under_way.filter(|fetch| !fetch.has_stopped()) {
            return fetch;
        }
        let bytes = start().shared();
        let coming = Arc::<Coming>::default();
        let under_way = UnderWay {
            bytes: bytes.downgrade().expect("an unpolled fetch"),
            coming: Arc::downgrade(&coming),
        };
        fetches.insert(path.to_owned(), under_way);
        Joined { bytes, coming }
    })
}

/// The fetch of the file at `path`, and where the caller tells what came of it if none was under way.
pub(in crate::backend) fn brought_or_joined(
    path: &Path,
) -> (Option<oneshot::Sender<Outcome>>, Joined) {
    let mut brings = None;
    let fetch = joined(path, || {
        let (tell, heard) = oneshot::channel();
        brings = Some(tell);
        Box::pin(async move { heard.await.ok() }) as Pending
    });
    (brings, fetch)
}

async fn cached_at<F: Future<Output = Outcome> + rt::MaybeSend + 'static>(
    code: &BlobId,
    path: PathBuf,
    asking: impl FnOnce(),
    fetch: impl Fn() -> F + Clone + rt::MaybeSend + 'static,
) -> Result<(Blob, &'static str), Fetch> {
    let mut asking = Some(asking);
    loop {
        // Join before the disk lookup: a miss that finishes after another
        // caller's fetch must still share that fetch, including its error.
        // Weak entries keep neither completed reads nor failures cached.
        let fetch = fetch.clone();
        let begins = || Box::pin(async move { Some(fetch().await) }) as Pending;
        let under_way = joined(&path, begins);
        if let Some(body) = kept(path.clone(), code).await? {
            return Ok((body, "disk"));
        }
        if let Some(asking) = asking.take() {
            asking();
        }
        if let Some(brought) = under_way.landed().await {
            return brought.map(|body| (body, "node"));
        }
    }
}

/// Keeps a blob this device put, once the network holds it: `framed` is its bytes, read again from where they are. Bytes
/// that are not `code`'s any more are not kept, and a store that does not keep the blob has no more of it read.
pub(crate) async fn keep_put(
    code: &BlobId,
    framed: impl futures::Stream<Item = Result<Vec<u8>, Fetch>>,
) -> Result<(), Fetch> {
    let mut framed = pin!(framed);
    let mut landing = Landing::begun(code).await;
    while let Some(piece) = framed.next().await {
        landing = landing.took(piece?.into()).await;
        if !landing.is_kept() {
            return Ok(());
        }
    }
    landing.landed().await.map(drop)
}

pub(crate) async fn is_kept(code: &BlobId) -> bool {
    store().read(&kept_path(code)).await.is_some()
}

pub(crate) async fn already_kept(code: &BlobId) -> Result<Blob, Fetch> {
    kept(kept_path(code), code).await?.ok_or(Fetch::NotHeld)
}

async fn kept(path: PathBuf, code: &BlobId) -> Result<Option<Blob>, Fetch> {
    let Some(blob) = store().read(&path).await else {
        return Ok(None);
    };
    let code = *code;
    let blob = blocking(move || Ok(framed_blob_hash_matches(&blob, &code)?.then_some(blob)));
    let blob = blob.await?;
    blob.map(|blob| blob.part(unframe).ok_or_else(headless))
        .transpose()
}

pub(in crate::backend) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fetch> + Send + 'static,
) -> Result<T, Fetch> {
    rt::task::blocking(work)
        .await
        .map_err(|error| Fetch::Unreadable(error.to_string()))?
}

fn headless() -> Fetch {
    Fetch::Unreadable("the blob carries no git header".into())
}

async fn fetched(client: &RpcClient, code: &BlobId) -> Outcome {
    let mut landing = Landing::begun(code).await;
    let answer = client.blob_stream(*code).await.map_err(fetch_error)?;
    let mut blob = answer.ok_or(Fetch::NotHeld)?;
    while let Some(piece) = blob.next().await.map_err(fetch_error)? {
        landing = landing.took(piece).await;
    }
    landing.landed().await
}

pub(in crate::backend) async fn programs_kept() -> Vec<PathBuf> {
    store().programs(&kept_folder()).await
}

pub(in crate::backend) fn let_go_of_programs(
    programs: Vec<PathBuf>,
    used: &BTreeSet<String>,
) -> usize {
    let used: BTreeSet<PathBuf> = used.iter().map(|code| kept_folder().join(code)).collect();
    let unused = programs.into_iter().filter(|path| !used.contains(path));
    unused
        .filter(|path| {
            fetches(|fetches| {
                let in_hand = (fetches.get(path)).is_some_and(|fetch| fetch.joined().is_some());
                !in_hand && store().remove(path)
            })
        })
        .count()
}

pub(in crate::backend) fn let_go(names: impl Iterator<Item = String>) {
    for name in names {
        store().remove(&kept_folder().join(name));
    }
}

pub(in crate::backend) fn named(code: &BlobId) -> String {
    abi::hex(code.digest())
}

pub(crate) fn kept_path(code: &BlobId) -> PathBuf {
    kept_folder().join(named(code))
}

fn kept_folder() -> PathBuf {
    let cache = &super::dirs().cache;
    let folder = cache.join("blobs");
    move_the_programs_folder_the_store_kept_before(&cache.join("programs"), &folder);
    folder
}

fn move_the_programs_folder_the_store_kept_before(programs: &Path, blobs: &Path) {
    let is_kept_already = blobs.exists();
    if !is_kept_already {
        let _ = std::fs::rename(programs, blobs);
    }
}

fn framed_blob_hash_matches(framed: &[u8], code: &BlobId) -> Result<bool, Fetch> {
    let hashed = blob::id_of(code.kind(), framed).map_err(|_| Fetch::Collision(*code))?;
    Ok(hashed == *code)
}

pub(crate) fn fetch_error(error: noded_client::Error) -> Fetch {
    match error {
        noded_client::Error::Refused(refusal) => Fetch::Refused(refusal.sentence),
        noded_client::Error::Decode(refusal) => Fetch::Unreadable(refusal.sentence),
        noded_client::Error::StandIn(why) => Fetch::Unsigned(why.0),
        noded_client::Error::Unreachable(why)
        | noded_client::Error::Offline(why)
        | noded_client::Error::Transport(why) => Fetch::Unreachable(why),
        other => Fetch::Unreachable(other.said()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::{Arc, atomic::AtomicUsize, atomic::Ordering};

    use crate::backend::views::{VIEW_SECTION, section};

    struct BlobNode {
        requests: AtomicUsize,
        started: tokio::sync::Notify,
        release: tokio::sync::Semaphore,
        answer: Result<Vec<u8>, Fetch>,
    }

    impl BlobNode {
        fn new(answer: Result<Vec<u8>, Fetch>) -> Arc<Self> {
            Arc::new(Self {
                requests: AtomicUsize::new(0),
                started: tokio::sync::Notify::new(),
                release: tokio::sync::Semaphore::new(0),
                answer,
            })
        }

        async fn fetch(&self, code: BlobId, path: PathBuf) -> Outcome {
            self.requests.fetch_add(1, Ordering::SeqCst);
            self.started.notify_one();
            self.release.acquire().await.unwrap().forget();
            let framed = self.answer.clone()?;
            assert!(framed_blob_hash_matches(&framed, &code).unwrap());
            let landing = store().begin(&path).await;
            let landing = landing.write(framed.into()).await.unwrap();
            Ok(landing.land().await.unwrap().part(unframe).unwrap())
        }
    }

    async fn read_from(
        node: Arc<BlobNode>,
        code: BlobId,
        path: PathBuf,
    ) -> Result<(Blob, &'static str), Fetch> {
        let to = path.clone();
        let fetch = move || {
            let (node, to) = (node.clone(), to.clone());
            async move { node.fetch(code, to).await }
        };
        cached_at(&code, path, || {}, fetch).await
    }

    async fn read_together(
        node: &Arc<BlobNode>,
        code: BlobId,
        path: &Path,
    ) -> [Result<(Blob, &'static str), Fetch>; 2] {
        let mut first = Box::pin(read_from(node.clone(), code, path.to_owned()));
        let mut second = Box::pin(read_from(node.clone(), code, path.to_owned()));
        assert!(futures::poll!(&mut first).is_pending());
        assert!(futures::poll!(&mut second).is_pending());
        let release = async {
            node.started.notified().await;
            // Let duplicate requests finish too, so a regression fails
            // the count instead of hanging the test.
            node.release.add_permits(2);
        };
        let (first, second, ()) = tokio::join!(first, second, release);
        [first, second]
    }

    #[tokio::test]
    async fn concurrent_cache_reads_fetch_once_and_later_reads_use_disk() {
        let framed = b"blob 6\0hello\n";
        let code = blob::id_of(abi::HashKind::Sha256, framed).unwrap();
        let node = BlobNode::new(Ok(framed.to_vec()));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob");
        for read in read_together(&node, code, &path).await {
            let (bytes, _) = read.unwrap();
            assert_eq!(&*bytes, b"hello\n");
            assert!(bytes.code().file.is_some());
        }
        assert_eq!(node.requests.load(Ordering::SeqCst), 1);
        let (bytes, source) = read_from(node.clone(), code, path).await.unwrap();
        assert_eq!(&*bytes, b"hello\n");
        assert_eq!(source, "disk");
        assert_eq!(node.requests.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn concurrent_cache_reads_share_fetch_errors_but_later_reads_retry() {
        let code = BlobId::Sha256([18; 32]);
        for error in [
            Fetch::NotHeld,
            Fetch::Unreachable(words::own("the connection broke")),
            Fetch::Corrupt,
        ] {
            let node = BlobNode::new(Err(error.clone()));
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("blob");
            for read in read_together(&node, code, &path).await {
                assert_eq!(read.err().unwrap(), error);
            }
            assert_eq!(node.requests.load(Ordering::SeqCst), 1);
            let read = read_from(node.clone(), code, path).await;
            assert_eq!(read.err().unwrap(), error);
            assert_eq!(node.requests.load(Ordering::SeqCst), 2);
        }
    }

    #[tokio::test]
    async fn a_blob_the_store_cannot_keep_is_fetched_once_for_every_reader() {
        let framed = b"blob 6\0hello\n";
        let code = blob::id_of(abi::HashKind::Sha256, framed).unwrap();
        let node = BlobNode::new(Ok(framed.to_vec()));
        let dir = tempfile::tempdir().unwrap();
        // A directory cannot be the published blob file.
        for read in read_together(&node, code, dir.path()).await {
            let (bytes, _) = read.unwrap();
            assert_eq!(&*bytes, b"hello\n");
            assert!(bytes.code().file.is_none());
        }
        assert_eq!(node.requests.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_put_blob_that_changed_or_finds_no_room_is_not_kept() {
        let (code, whole) = framed("a photograph\n");
        let keep = async |bytes: &[u8]| {
            let mut read = 0;
            let pieces = bytes.chunks(4).map(|piece| {
                read += 1;
                Ok(piece.to_vec())
            });
            let kept = keep_put(&code, futures::stream::iter(pieces)).await;
            (kept, read)
        };
        let (_, changed) = framed("another photograph\n");
        assert_eq!(keep(&changed).await.0, Err(Fetch::Corrupt));
        assert_eq!(already_kept(&code).await.err(), Some(Fetch::NotHeld));

        std::fs::remove_dir_all(kept_folder()).unwrap();
        std::fs::write(kept_folder(), b"no folder").unwrap();
        assert_eq!(keep(&whole).await, (Ok(()), 1));
    }

    #[tokio::test]
    async fn cancelling_the_first_cache_reader_keeps_the_fetch_for_its_waiter() {
        let framed = b"blob 6\0hello\n";
        let code = blob::id_of(abi::HashKind::Sha256, framed).unwrap();
        let node = BlobNode::new(Ok(framed.to_vec()));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob");
        let mut first = Box::pin(read_from(node.clone(), code, path.clone()));
        tokio::select! {
            _ = &mut first => panic!("the fake node has not answered"),
            () = node.started.notified() => {}
        }
        let mut second = Box::pin(read_from(node.clone(), code, path));
        assert!(futures::poll!(&mut second).is_pending());
        drop(first);
        node.release.add_permits(1);
        let (bytes, _) = second.await.unwrap();
        assert_eq!(&*bytes, b"hello\n");
        assert_eq!(node.requests.load(Ordering::SeqCst), 1);
    }

    pub(in crate::backend) struct Served {
        blobs: Vec<(BlobId, Vec<u8>)>,
        hold: (&'static str, BlobId),
        cut: bool,
        holding: tokio::sync::Notify,
        streamed: tokio::sync::Notify,
        pub(in crate::backend) release: tokio::sync::Semaphore,
        pub(in crate::backend) asked: std::sync::Mutex<Vec<(&'static str, Vec<BlobId>)>>,
        pub(in crate::backend) ranges: std::sync::Mutex<Vec<Vec<(BlobId, u64, u64)>>>,
    }

    impl Served {
        pub(in crate::backend) async fn serving(
            blobs: &[(BlobId, Vec<u8>)],
            hold: (&'static str, BlobId),
            cut: bool,
        ) -> (Arc<Self>, RpcClient) {
            let served = Arc::new(Self {
                blobs: blobs.to_vec(),
                hold,
                cut,
                holding: tokio::sync::Notify::new(),
                streamed: tokio::sync::Notify::new(),
                release: tokio::sync::Semaphore::new(0),
                asked: std::sync::Mutex::new(Vec::new()),
                ranges: std::sync::Mutex::new(Vec::new()),
            });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let client = RpcClient::new(format!("http://{}", listener.local_addr().unwrap()));
            client.heard_capabilities(noded_client::capabilities::Capabilities::default());
            let answering = served.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(answering.clone().answer(stream));
                }
            });
            (served, client)
        }

        async fn answer(self: Arc<Self>, mut stream: tokio::net::TcpStream) {
            use noded_client::wire::route;
            use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
            let (mut line, mut body) = (String::new(), Vec::new());
            {
                let mut reader = tokio::io::BufReader::new(&mut stream);
                reader.read_line(&mut line).await.unwrap();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).await.unwrap();
                    if header == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = header.split_once(':')
                        && name.eq_ignore_ascii_case("content-length")
                    {
                        body.resize(value.trim().parse().unwrap(), 0);
                    }
                }
                reader.read_exact(&mut body).await.unwrap();
            }
            if line.split(' ').nth(1) == Some("/v1/blobs/ranges") {
                let ranges: Vec<(BlobId, u64, u64)> = abi::decode(&body).unwrap();
                self.ranges.lock().unwrap().push(ranges.clone());
                let mut reply = (ranges.len() as u32).to_le_bytes().to_vec();
                for (code, offset, len) in ranges {
                    let Some((_, framed)) = self.blobs.iter().find(|(id, _)| *id == code) else {
                        reply.push(0);
                        continue;
                    };
                    let start = framed.iter().position(|byte| *byte == 0).unwrap() + 1;
                    let bytes = &framed[start..];
                    reply.push(1);
                    reply.extend_from_slice(&bytes[offset as usize..(offset + len) as usize]);
                }
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
                if let (true, 1) = (self.cut, self.ranges.lock().unwrap().len()) {
                    reply.truncate(reply.len().saturating_sub(2));
                }
                stream.write_all(&reply).await.unwrap();
                return;
            }
            let streams = line.split(' ').nth(1) == Some(route::BLOBS);
            let (route, ids): (&'static str, Vec<BlobId>) = match streams {
                true => (route::BLOBS, abi::decode(&body).unwrap()),
                false => (route::BLOB_GET, vec![abi::decode(&body).unwrap()]),
            };
            self.asked.lock().unwrap().push((route, ids.clone()));
            let items: Vec<Vec<u8>> = ids
                .iter()
                .map(|id| {
                    let held = self.blobs.iter().find(|(blob, _)| blob == id);
                    abi::encode(&held.map(|(_, framed)| framed.clone()))
                })
                .collect();
            let head = match streams {
                true => {
                    self.streamed.notify_one();
                    let count = (ids.len() as u32).to_le_bytes();
                    [&b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n"[..], &count].concat()
                }
                false => format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    items[0].len()
                )
                .into_bytes(),
            };
            if stream.write_all(&head).await.is_err() {
                return;
            }
            for (id, item) in ids.into_iter().zip(items) {
                if (route, id) == self.hold {
                    self.holding.notify_one();
                    self.release.acquire().await.unwrap().forget();
                    if self.cut {
                        return;
                    }
                }
                if stream.write_all(&item).await.is_err() {
                    return;
                }
            }
        }
    }

    pub(crate) fn framed(body: &str) -> (BlobId, Vec<u8>) {
        let framed = format!("blob {}\0{body}", body.len()).into_bytes();
        (blob::id_of(abi::HashKind::Sha256, &framed).unwrap(), framed)
    }

    async fn read_stream(
        client: &RpcClient,
        codes: &[BlobId],
    ) -> Vec<(BlobId, Result<Vec<u8>, Fetch>)> {
        let mut read = Vec::new();
        kept_bytes_each(
            client,
            codes,
            |_, _| {},
            |code, bytes| {
                read.push((code, bytes.map(|(blob, _)| blob.to_vec())));
            },
        )
        .await;
        read
    }

    type Told = (Vec<(BlobId, Arrived)>, Vec<&'static str>);

    async fn told(client: &RpcClient, codes: &[BlobId]) -> Told {
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hears = heard.clone();
        let mut from = Vec::new();
        kept_bytes_each(
            client,
            codes,
            move |code, now| hears.lock().unwrap().push((code, now)),
            |_, bytes| from.push(bytes.unwrap().1),
        )
        .await;
        let heard = std::mem::take(&mut *heard.lock().unwrap());
        (heard, from)
    }

    #[tokio::test]
    async fn a_programs_code_is_listed_as_it_lands_and_the_store_is_looked_through_once() {
        let of = |kind: &str, body: &str| {
            let framed = format!("{kind} {}\0{body}", body.len()).into_bytes();
            (blob::id_of(abi::HashKind::Sha256, &framed).unwrap(), framed)
        };
        let programs = |bodies: &[&str]| -> BTreeSet<PathBuf> {
            let ids = bodies.iter().map(|body| of("program", body).0);
            ids.map(|id| kept_path(&id)).collect()
        };
        let listed = async || programs_kept().await.into_iter().collect::<BTreeSet<_>>();
        let write = |(id, framed): (BlobId, Vec<u8>)| std::fs::write(kept_path(&id), framed);
        std::fs::create_dir_all(kept_folder()).unwrap();
        write(of("program", "an older app's")).unwrap();
        write(of("picture", "an older app's")).unwrap();
        assert_eq!(listed().await, programs(&["an older app's"]));
        write(of("program", "written past the store")).unwrap();
        assert_eq!(listed().await, programs(&["an older app's"]));

        let landing = [
            of("program", "streamed"),
            of("picture", "streamed"),
            of("program", "asked alone"),
        ];
        let (_node, client) = Served::serving(&landing, ("unused", landing[0].0), false).await;
        read_stream(&client, &[landing[0].0, landing[1].0]).await;
        assert!(kept_bytes(&client, &landing[2].0).await.is_ok());
        let every = programs(&["an older app's", "streamed", "asked alone"]);
        assert_eq!(listed().await, every);

        let used = BTreeSet::from([named(&of("program", "an older app's").0)]);
        assert_eq!(let_go_of_programs(programs_kept().await, &used), 2);
        assert_eq!(listed().await, programs(&["an older app's"]));
        assert!(kept_path(&landing[1].0).exists());
        assert!(!kept_path(&landing[0].0).exists() && !kept_path(&landing[2].0).exists());
    }

    #[tokio::test]
    async fn a_fetch_given_up_half_way_leaves_nothing_in_the_store() {
        use noded_client::wire::route;
        let code = framed("given up half way\n");
        let served = std::slice::from_ref(&code);
        let (node, client) = Served::serving(served, (route::BLOB_GET, code.0), false).await;
        let written = || {
            let entries = std::fs::read_dir(kept_folder()).unwrap().flatten();
            let names = entries.filter_map(|entry| entry.file_name().into_string().ok());
            names
                .filter(|name| name.starts_with(&named(&code.0)))
                .count()
        };
        let mut pane = Box::pin(kept_bytes(&client, &code.0));
        tokio::select! {
            _ = &mut pane => panic!("the fake node holds the blob"),
            () = node.holding.notified() => {}
        }
        assert_eq!(written(), 1, "the file the blob is written to");
        drop(pane);
        assert_eq!(written(), 0);
    }

    #[tokio::test]
    async fn only_code_the_disk_lacks_is_told_as_asked_of_the_node() {
        let code = framed("told only when the node is asked\n");
        let _ = std::fs::remove_file(kept_path(&code.0));
        let served = std::slice::from_ref(&code);
        let (_node, client) = Served::serving(served, ("unused", code.0), false).await;
        let first = told(&client, &[code.0]).await;
        let again = told(&client, &[code.0]).await;
        let _ = std::fs::remove_file(kept_path(&code.0));
        let size = code.1.len() as u64;
        let all_of_it = Arrived {
            received: size,
            total: Some(size),
        };
        let heard = [Arrived::default(), all_of_it].map(|now| (code.0, now));
        assert_eq!(first, (heard.to_vec(), vec!["node"]));
        assert_eq!(
            again,
            (Vec::new(), vec!["disk"]),
            "a disk read was told as a fetch"
        );
    }

    #[test]
    fn a_read_that_joins_a_fetch_hears_how_far_it_is_and_then_the_rest() {
        let path = Path::new("a-fetch-joined-half-way");
        let code = BlobId::Sha256([3; 32]);
        let fetch = joined(path, || Box::pin(futures::future::pending()));
        let half = Arrived {
            received: 5,
            total: Some(10),
        };
        fetch.coming.is_at(half);
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hears = heard.clone();
        let late = joined(path, || unreachable!("one is under way"));
        late.heard_by(code, &move |_, now| hears.lock().unwrap().push(now));
        let whole = Arrived {
            received: 10,
            ..half
        };
        fetch.coming.is_at(whole);
        assert_eq!(*heard.lock().unwrap(), [half, whole]);
    }

    #[tokio::test]
    async fn a_read_joins_a_fetch_that_only_a_sharer_waits_for_by_now() {
        use noded_client::wire::route;
        let code = framed("shared past the read that began it\n");
        let served = std::slice::from_ref(&code);
        let (node, client) = Served::serving(served, (route::BLOB_GET, code.0), false).await;
        let mut began = Box::pin(kept_bytes(&client, &code.0));
        tokio::select! {
            _ = &mut began => panic!("the fake node holds the blob"),
            () = node.holding.notified() => {}
        }
        let shares = Arc::new(tokio::sync::Notify::new());
        let told = shares.clone();
        let codes = [code.0];
        let mut sharing = Box::pin(kept_bytes_each(
            &client,
            &codes,
            move |_, _| told.notify_one(),
            |_, read| assert!(read.is_ok()),
        ));
        tokio::select! {
            () = &mut sharing => panic!("the fake node holds the blob"),
            () = shares.notified() => {}
        }
        drop(began);
        node.release.add_permits(2);
        let ((), late) = tokio::join!(sharing, kept_bytes(&client, &code.0));
        assert_eq!(&*late.unwrap().0, b"shared past the read that began it\n");
        assert_eq!(
            *node.asked.lock().unwrap(),
            [(route::BLOB_GET, vec![code.0])]
        );
    }

    #[tokio::test]
    async fn a_pane_opened_while_the_stream_brings_its_code_joins_that_fetch() {
        use noded_client::wire::route;
        let (first, second) = (framed("first\n"), framed("second\n"));
        let blobs = [first.clone(), second.clone()];
        let (node, client) = Served::serving(&blobs, (route::BLOBS, second.0), false).await;
        let codes = [first.0, second.0];
        let mut stream = Box::pin(read_stream(&client, &codes));
        tokio::select! {
            _ = &mut stream => panic!("the fake node holds the second blob"),
            () = node.holding.notified() => {}
        }
        let mut pane = Box::pin(kept_bytes(&client, &second.0));
        assert!(futures::poll!(&mut pane).is_pending());
        node.release.add_permits(1);
        let (read, pane) = tokio::join!(stream, pane);
        assert_eq!(
            read,
            [
                (first.0, Ok(b"first\n".to_vec())),
                (second.0, Ok(b"second\n".to_vec()))
            ]
        );
        assert_eq!(&*pane.unwrap().0, b"second\n");
        assert_eq!(
            *node.asked.lock().unwrap(),
            [(route::BLOBS, codes.to_vec())]
        );
    }

    #[tokio::test]
    async fn a_cut_stream_fails_the_pane_that_joined_it_and_never_a_blob_that_came() {
        use noded_client::wire::route;
        let (first, second) = (framed("first\n"), framed("second\n"));
        let blobs = [first.clone(), second.clone()];
        let (node, client) = Served::serving(&blobs, (route::BLOBS, second.0), true).await;
        let codes = [first.0, second.0];
        let mut stream = Box::pin(read_stream(&client, &codes));
        tokio::select! {
            _ = &mut stream => panic!("the fake node holds the second blob"),
            () = node.holding.notified() => {}
        }
        let mut pane = Box::pin(kept_bytes(&client, &second.0));
        assert!(futures::poll!(&mut pane).is_pending());
        node.release.add_permits(1);
        let (read, pane) = tokio::join!(stream, pane);
        assert_eq!(read[0], (first.0, Ok(b"first\n".to_vec())));
        let cut = read[1].1.clone().unwrap_err();
        assert!(matches!(cut, Fetch::Unreadable(_)), "{cut:?}");
        assert_eq!(pane.err(), Some(cut));
        assert_eq!(
            *node.asked.lock().unwrap(),
            [(route::BLOBS, codes.to_vec())]
        );
    }

    #[tokio::test]
    async fn a_fetch_already_on_its_way_is_left_out_of_the_stream_and_shared() {
        use noded_client::wire::route;
        let (first, second) = (framed("first\n"), framed("second\n"));
        let blobs = [first.clone(), second.clone()];
        let (node, client) = Served::serving(&blobs, (route::BLOB_GET, second.0), false).await;
        let mut pane = Box::pin(kept_bytes(&client, &second.0));
        tokio::select! {
            _ = &mut pane => panic!("the fake node holds the second blob"),
            () = node.holding.notified() => {}
        }
        let release = async {
            node.streamed.notified().await;
            node.release.add_permits(1);
        };
        let codes = [first.0, second.0];
        let (mut read, pane, ()) = tokio::join!(read_stream(&client, &codes), pane, release);
        read.sort_by_key(|(code, _)| *code != first.0);
        assert_eq!(
            read,
            [
                (first.0, Ok(b"first\n".to_vec())),
                (second.0, Ok(b"second\n".to_vec()))
            ]
        );
        assert_eq!(&*pane.unwrap().0, b"second\n");
        assert_eq!(
            *node.asked.lock().unwrap(),
            [
                (route::BLOB_GET, vec![second.0]),
                (route::BLOBS, vec![first.0])
            ]
        );
    }

    #[tokio::test]
    async fn what_another_read_brings_is_handed_on_while_the_rest_is_on_its_way() {
        use noded_client::wire::route;
        let (first, second) = (framed("a film's start\n"), framed("a film's middle\n"));
        let blobs = [first.clone(), second.clone()];
        let (node, client) = Served::serving(&blobs, (route::BLOBS, first.0), false).await;
        let (brings, _fetch) = brought_or_joined(&kept_path(&second.0));
        let codes = [first.0, second.0];
        let mut read = Vec::new();
        let landed = |code, _| read.push(code);
        let mut film = Box::pin(kept_bytes_each(&client, &codes, |_, _| {}, landed));
        tokio::select! {
            () = &mut film => panic!("the fake node holds the first blob"),
            () = node.holding.notified() => {}
        }
        let middle = Blob::from(b"a film's middle\n".to_vec());
        assert!(brings.expect("no other read").send(Ok(middle)).is_ok());
        assert!(futures::poll!(&mut film).is_pending());
        node.release.add_permits(1);
        film.await;
        assert_eq!(read, [second.0, first.0]);
    }

    #[tokio::test]
    async fn a_read_asks_for_what_it_waited_for_once_the_read_that_brought_it_is_let_go() {
        use noded_client::wire::route;
        let (first, second) = (framed("a poster\n"), framed("the film of that poster\n"));
        let blobs = [first.clone(), second.clone()];
        let (node, client) = Served::serving(&blobs, (route::BLOBS, second.0), false).await;
        let codes = [first.0, second.0];
        let mut poster = Box::pin(read_stream(&client, &codes));
        tokio::select! {
            _ = &mut poster => panic!("the fake node holds the second blob"),
            () = node.holding.notified() => {}
        }
        let waits = Arc::new(tokio::sync::Notify::new());
        let (told, mut came) = (waits.clone(), None);
        let rest = [second.0];
        let hears = move |_, _| told.notify_one();
        let mut film = Box::pin(kept_bytes_each(&client, &rest, hears, |_, read| {
            came = Some(read.map(|(blob, _)| blob.to_vec()));
        }));
        tokio::select! {
            () = &mut film => panic!("the fake node holds the second blob"),
            () = waits.notified() => {}
        }
        let mut alone = Box::pin(kept_bytes(&client, &second.0));
        assert!(futures::poll!(&mut alone).is_pending());
        drop(poster);
        node.release.add_permits(3);
        let ((), alone) = tokio::join!(film, alone);
        let whole = b"the film of that poster\n";
        assert_eq!(came, Some(Ok(whole.to_vec())));
        assert_eq!(&*alone.unwrap().0, whole);
        assert!(
            node.asked.lock().unwrap().len() > 1,
            "the node was asked again"
        );
    }

    #[test]
    fn a_section_of_a_mapped_blob_names_where_it_lies_in_the_file() {
        fn leb(mut n: usize) -> Vec<u8> {
            let mut bytes = Vec::new();
            loop {
                let byte = (n & 0x7f) as u8;
                n >>= 7;
                if n == 0 {
                    bytes.push(byte);
                    return bytes;
                }
                bytes.push(byte | 0x80);
            }
        }
        let custom = |name: &str, data: &[u8]| {
            let mut content = leb(name.len());
            content.extend_from_slice(name.as_bytes());
            content.extend_from_slice(data);
            [vec![0], leb(content.len()), content].concat()
        };
        let body = [
            b"\0asm\x01\0\0\0".to_vec(),
            vec![1, 4, 1, 0x60, 0, 0],
            custom("ducktape.schema", &[7; 300]),
            custom(VIEW_SECTION, b"the view"),
        ]
        .concat();
        let framed = [format!("program {}\0", body.len()).as_bytes(), &body].concat();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("blob");
        std::fs::write(&path, &framed).unwrap();
        let view = Blob::mapped(&path)
            .unwrap()
            .part(unframe)
            .unwrap()
            .part(|body| section(body, VIEW_SECTION))
            .unwrap();
        assert_eq!(&*view, b"the view");
        let at = (framed.len() - b"the view".len()) as u64;
        let code = view.code();
        assert_eq!(code.bytes, b"the view");
        assert_eq!(code.file, Some((path.as_path(), at)));
        let read = Blob::from(framed.clone()).part(unframe).unwrap();
        assert_eq!(&*read, &body[..]);
        assert_eq!(read.code().file, None);
        assert!(read.part(|_| Some(&b"elsewhere"[..])).is_none());
    }

    #[test]
    fn a_blob_and_each_part_of_it_name_the_kind_its_frame_carries() {
        let body = Blob::from(b"artifact 5\0hello".to_vec())
            .part(unframe)
            .unwrap();
        assert_eq!(&*body, b"hello");
        assert_eq!(body.kind(), b"artifact");
    }

    #[test]
    fn whoever_holds_a_blob_has_the_sha256_that_was_taken_of_it() {
        use sha2::Digest as _;
        let whole = Blob::from(b"artifact 5\0hello".to_vec());
        let another_reader = whole.clone();
        let taken = whole.sha256();
        assert_eq!(another_reader.sha256.get(), Some(&taken));
        let part = whole.part(unframe).unwrap();
        assert_eq!(part.sha256.get(), None);
        assert_eq!(
            part.sha256(),
            <[u8; 32]>::from(sha2::Sha256::digest(b"hello"))
        );
    }

    #[test]
    fn the_programs_folder_moves_into_the_store_once_and_never_over_it() {
        let dir = tempfile::tempdir().unwrap();
        let (programs, blobs) = (dir.path().join("programs"), dir.path().join("blobs"));
        std::fs::create_dir(&programs).unwrap();
        std::fs::write(programs.join("kept"), b"code").unwrap();
        move_the_programs_folder_the_store_kept_before(&programs, &blobs);
        assert_eq!(std::fs::read(blobs.join("kept")).unwrap(), b"code");
        assert!(!programs.exists());
        std::fs::create_dir(&programs).unwrap();
        std::fs::write(programs.join("later"), b"other").unwrap();
        move_the_programs_folder_the_store_kept_before(&programs, &blobs);
        assert!(
            programs.join("later").exists(),
            "a store already there is never replaced"
        );
        assert!(!blobs.join("later").exists());
    }

    #[test]
    fn a_sha1_code_hashes_as_git_does_and_a_shattered_half_is_refused_by_its_id() {
        let hello =
            noded_client::hex::hex_decode("ce013625030ba8dba906f756967f9e9ca394464a").unwrap();
        let hello = BlobId::Sha1(hello.try_into().unwrap());
        assert!(framed_blob_hash_matches(b"blob 6\0hello\n", &hello).unwrap());
        assert!(!framed_blob_hash_matches(b"blob 6\0hullo\n", &hello).unwrap());
        let shared =
            noded_client::hex::hex_decode("f92d74e3874587aaf443d1db961d4e26dde13e9c").unwrap();
        let code = BlobId::Sha1(shared.try_into().unwrap());
        for half in [
            &include_bytes!("fixtures/shattered-1.bin")[..],
            &include_bytes!("fixtures/shattered-2.bin")[..],
        ] {
            let refused = framed_blob_hash_matches(half, &code).unwrap_err();
            assert!(matches!(refused, Fetch::Collision(named) if named == code));
            assert!(
                refused
                    .to_string()
                    .contains("f92d74e3874587aaf443d1db961d4e26dde13e9c")
            );
        }
    }
}
