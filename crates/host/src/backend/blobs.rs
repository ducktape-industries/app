//! The host's one store of blob bytes, by blob id: a blob read once from the node is kept on disk
//! under its id and mapped from there after. A blob's bytes never change, so none is read from the
//! node twice. A program's code goes once no network known here lists it (`views/unused.rs`), unless
//! a read has it in hand; no other blob does. Which blobs are programs' code is written down as each
//! lands (an empty file of its name under `program`), so nobody looks through the store for them; what
//! an app older than that kept is looked through once.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use abi::BlobId;
use futures::FutureExt as _;
use futures::future::{Shared, WeakShared};

use super::RpcClient;
use crate::contract::Code;
use ducktape_locale::{Phrase, Tongue, phrase};
use noded_client::wire::unframe;
use noded_client::words;

const PROGRAM: &[u8] = b"program";
const PROGRAMS: &str = "program";
const EVERY_PROGRAM_IS_LISTED: &str = "program.listed";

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
    /// The key that signs the question did not sign it.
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
            Fetch::NotHeld => phrase(
                "The node does not hold these bytes yet.",
                "노드가 이 데이터를 아직 갖고 있지 않습니다.",
            ),
            Fetch::Corrupt | Fetch::Collision(_) => phrase(
                "The bytes the node gave are not the ones asked for.",
                "노드가 준 데이터가 요청한 것이 아닙니다.",
            ),
        }
    }
}

impl std::fmt::Display for Fetch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fetch::Refused(reason) | Fetch::Unreadable(reason) => f.write_str(reason),
            Fetch::Unreachable(why) | Fetch::Unsigned(why) => f.write_str(why.of(Tongue::English)),
            Fetch::NotHeld => f.write_str("the node does not hold the blob yet"),
            Fetch::Corrupt => f.write_str("the blob's bytes do not hash to its id"),
            Fetch::Collision(code) => {
                write!(f, "the bytes named {code:?} carry a SHA-1 collision attack")
            }
        }
    }
}

pub async fn kept_bytes_each(
    client: &RpcClient,
    codes: &[BlobId],
    mut asking: impl FnMut(BlobId),
    mut each: impl FnMut(BlobId, Result<(Blob, &'static str), Fetch>),
) {
    let mut asked = Vec::new();
    for code in codes {
        match kept(kept_path(code), code).await {
            Ok(Some(body)) => each(*code, Ok((body, "disk"))),
            Ok(None) => {
                asking(*code);
                asked.push(*code)
            }
            Err(error) => each(*code, Err(error)),
        }
    }
    let (mut streamed, mut sharing) = (Vec::new(), Vec::new());
    for code in asked {
        let mut told = None;
        let fetch = joined(&kept_path(&code), || {
            let (tell, heard) = futures::channel::oneshot::channel();
            told = Some(tell);
            Box::pin(async move {
                heard.await.unwrap_or_else(|_| {
                    Ok(Err(Fetch::Unreachable(phrase(
                        "the read bringing the blob stopped before it came",
                        "데이터를 가져오던 요청이 도착하기 전에 멈췄습니다",
                    ))))
                })
            }) as Pending
        });
        match told {
            Some(tell) => streamed.push((code, tell, fetch)),
            None => sharing.push(async move {
                let _joined = fetch;
                (code, kept_bytes(client, &code).await)
            }),
        }
    }
    let ((), shared) = futures::join!(
        stream_into(client, streamed, &mut each),
        futures::future::join_all(sharing),
    );
    for (code, bytes) in shared {
        each(code, bytes);
    }
}

async fn stream_into(
    client: &RpcClient,
    streamed: Vec<(
        BlobId,
        futures::channel::oneshot::Sender<Outcome>,
        Shared<Pending>,
    )>,
    each: &mut impl FnMut(BlobId, Result<(Blob, &'static str), Fetch>),
) {
    if streamed.is_empty() {
        return;
    }
    let codes: Vec<BlobId> = streamed.iter().map(|(code, ..)| *code).collect();
    let mut blobs = client.blobs_stream(&codes).await.map_err(fetch_error);
    for (code, tell, _joined) in streamed {
        let landed = match &mut blobs {
            Ok(stream) => arrived(stream, &code).await,
            Err(cut) => Err(cut.clone()),
        };
        let (outcome, bytes) = match landed {
            Ok(Arrived::Kept(path)) => (Ok(Ok(Ready::Kept)), mapped_kept(path).await),
            Ok(Arrived::Unkept(whole, error)) => {
                let body = Blob::from(whole).part(unframe).ok_or_else(headless);
                (
                    Err(std::sync::Arc::new(error)),
                    body.map(|body| (body, "node")),
                )
            }
            Ok(Arrived::Failed(failure)) => (Ok(Err(failure.clone())), Err(failure)),
            Err(cut) => {
                blobs = Err(cut.clone());
                (Ok(Err(cut.clone())), Err(cut))
            }
        };
        let _ = tell.send(outcome);
        each(code, bytes);
    }
}

enum Arrived {
    Kept(PathBuf),
    Unkept(Vec<u8>, std::io::Error),
    Failed(Fetch),
}

async fn arrived(blobs: &mut noded_client::BlobsStream, code: &BlobId) -> Result<Arrived, Fetch> {
    match blobs.next_blob().await.map_err(fetch_error)? {
        Some(true) => {}
        Some(false) => return Ok(Arrived::Failed(Fetch::NotHeld)),
        None => {
            return Err(Fetch::Unreadable(
                "the node's answer ended before every blob it was asked for".into(),
            ));
        }
    }
    let path = kept_path(code);
    let mut landing = opened(&path).await;
    let mut whole = landing.is_err().then(Vec::new);
    if let Err(error) = &landing {
        tracing::warn!(
            target: "ducktape::app",
            reason = "blob_unkept",
            %error,
            "the store could not keep a blob; it is read whole from the node"
        );
    }
    let mut hasher = blob::Hasher::new(code.kind());
    while let Some(piece) = blobs.piece().await.map_err(fetch_error)? {
        hasher.update(&piece);
        if let Some(whole) = &mut whole {
            whole.extend_from_slice(&piece);
        }
        landing = match landing {
            Ok(so_far) => written(so_far, piece).await,
            unkept => unkept,
        };
    }
    match hasher.finish() {
        Ok(landed) if landed == *code => {}
        Ok(_) => return Ok(Arrived::Failed(Fetch::Corrupt)),
        Err(_) => return Ok(Arrived::Failed(Fetch::Collision(*code))),
    }
    let kept = match landing {
        Ok(landing) => landed(landing, &path).await,
        Err(error) => Err(error),
    };
    Ok(match (kept, whole) {
        (Ok(()), _) => Arrived::Kept(path),
        (Err(error), Some(whole)) => Arrived::Unkept(whole, error),
        (Err(error), None) => {
            let why = format!("the blob was not kept: {error}");
            Arrived::Failed(Fetch::Unreadable(why))
        }
    })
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
    held: std::sync::Arc<Held>,
    range: std::ops::Range<usize>,
}

enum Held {
    Mapped(memmap2::Mmap, PathBuf),
    Read(Vec<u8>),
}

impl Blob {
    pub(in crate::backend) fn mapped(path: &Path) -> std::io::Result<Self> {
        let file = std::fs::File::open(path)?;
        // SAFETY: a map's bytes change under it only when its file is
        // written in place, and the cache's files never are: `fetched`
        // writes each one whole under a name of its own and renames it
        // into place, and nothing writes it after. A rename over it or a
        // removal leaves the map whole.
        let map = unsafe { memmap2::Mmap::map(&file) }?;
        Ok(Self {
            range: 0..map.len(),
            held: std::sync::Arc::new(Held::Mapped(map, path.to_owned())),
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
        })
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
            held: std::sync::Arc::new(Held::Read(bytes)),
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

/// A blob, its body what derefs: the store's copy, else the node's,
/// streamed into the store ([`fetched`]) and mapped there, or read whole
/// off the node when the store cannot keep it (a full disk).
pub async fn kept_bytes(client: &RpcClient, code: &BlobId) -> Result<(Blob, &'static str), Fetch> {
    read_kept(client, code, || {}).await
}

pub(crate) async fn read_kept(
    client: &RpcClient,
    code: &BlobId,
    asking: impl FnOnce(),
) -> Result<(Blob, &'static str), Fetch> {
    match kept_on_disk(client, code, asking).await {
        Ok(cached) => cached,
        Err(error) => {
            tracing::warn!(
                target: "ducktape::app",
                reason = "blob_unkept",
                %error,
                "the store could not keep a blob; it is read whole from the node"
            );
            let framed = client
                .blob(*code)
                .await
                .map_err(fetch_error)?
                .ok_or(Fetch::NotHeld)?;
            if !framed_blob_hash_matches(&framed, code)? {
                return Err(Fetch::Corrupt);
            }
            let body = Blob::from(framed).part(unframe).ok_or_else(headless)?;
            Ok((body, "node"))
        }
    }
}

async fn kept_on_disk(
    client: &RpcClient,
    code: &BlobId,
    asking: impl FnOnce(),
) -> std::io::Result<Result<(Blob, &'static str), Fetch>> {
    let (client, code) = (client.clone(), *code);
    cached_at(&code, kept_path(&code), asking, move |path| async move {
        fetched(&client, &code, &path).await
    })
    .await
}

#[derive(Clone)]
pub(in crate::backend) enum Ready {
    Kept,
    Bytes(Blob),
}

pub(in crate::backend) type Outcome = Result<Result<Ready, Fetch>, std::sync::Arc<std::io::Error>>;
pub(in crate::backend) type Pending = rt::Fut<'static, Outcome>;

rt::process_wide!(
    fn fetches() -> std::collections::BTreeMap<PathBuf, WeakShared<Pending>> =
        std::collections::BTreeMap::new();
);

pub(in crate::backend) fn joined(path: &Path, start: impl FnOnce() -> Pending) -> Shared<Pending> {
    fetches(|fetches| {
        fetches.retain(|_, fetch| fetch.upgrade().is_some());
        if let Some(fetch) = fetches.get(path).and_then(WeakShared::upgrade) {
            return fetch;
        }
        let fetch = start().shared();
        fetches.insert(
            path.to_owned(),
            fetch.downgrade().expect("an unpolled fetch"),
        );
        fetch
    })
}

async fn cached_at<
    F: Future<Output = std::io::Result<Result<(), Fetch>>> + rt::MaybeSend + 'static,
>(
    code: &BlobId,
    path: PathBuf,
    asking: impl FnOnce(),
    fetch: impl FnOnce(PathBuf) -> F + rt::MaybeSend + 'static,
) -> std::io::Result<Result<(Blob, &'static str), Fetch>> {
    // Join before the disk lookup: a miss that finishes after another
    // caller's fetch must still share that fetch, including its error.
    // Weak entries keep neither completed reads nor failures cached.
    let fetch = joined(&path, || {
        let landing = path.clone();
        Box::pin(async move {
            fetch(landing)
                .await
                .map(|read| read.map(|()| Ready::Kept))
                .map_err(std::sync::Arc::new)
        }) as Pending
    });
    match kept(path.clone(), code).await {
        Ok(Some(body)) => return Ok(Ok((body, "disk"))),
        Ok(None) => asking(),
        Err(error) => return Ok(Err(error)),
    }
    match (fetch.clone().await).map_err(|error| std::io::Error::new(error.kind(), error))? {
        Ok(Ready::Kept) => Ok(mapped_kept(path).await),
        Ok(Ready::Bytes(body)) => Ok(Ok((body, "node"))),
        Err(error) => Ok(Err(error)),
    }
}

async fn mapped_kept(path: PathBuf) -> Result<(Blob, &'static str), Fetch> {
    let landed = blocking(move || {
        Blob::mapped(&path)
            .map_err(|error| Fetch::Unreadable(format!("the blob was not kept: {error}")))
    })
    .await;
    landed
        .and_then(|blob| blob.part(unframe).ok_or_else(headless))
        .map(|body| (body, "node"))
}

pub(crate) async fn already_kept(code: &BlobId) -> Result<Blob, Fetch> {
    kept(kept_path(code), code).await?.ok_or(Fetch::NotHeld)
}

async fn kept(path: PathBuf, code: &BlobId) -> Result<Option<Blob>, Fetch> {
    let code = *code;
    let blob = blocking(move || match Blob::mapped(&path) {
        Ok(blob) => Ok(framed_blob_hash_matches(&blob, &code)?.then_some(blob)),
        Err(_) => Ok(None),
    })
    .await?;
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

async fn fetched(
    client: &RpcClient,
    code: &BlobId,
    path: &Path,
) -> std::io::Result<Result<(), Fetch>> {
    match streamed(client, code, opened(path).await?).await? {
        Ok(landing) => landed(landing, path).await.map(Ok),
        Err(error) => Ok(Err(error)),
    }
}

/// A file to write beside `path` and move there once it is whole: it goes with whoever writes it, so a fetch given up
/// half way leaves nothing.
pub(crate) fn landing(path: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    let folder = path.parent().unwrap_or(path);
    std::fs::create_dir_all(folder)?;
    tempfile::Builder::new()
        .prefix(path.file_name().unwrap_or_default())
        .suffix(".partial")
        .tempfile_in(folder)
}

async fn opened(path: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    let path = path.to_path_buf();
    rt::task::blocking(move || landing(&path))
        .await
        .map_err(std::io::Error::other)?
}

async fn written(
    mut landing: tempfile::NamedTempFile,
    piece: impl AsRef<[u8]> + rt::MaybeSend + 'static,
) -> std::io::Result<tempfile::NamedTempFile> {
    use std::io::Write as _;
    rt::task::blocking(move || landing.write_all(piece.as_ref()).map(|()| landing))
        .await
        .map_err(std::io::Error::other)?
}

pub(in crate::backend) async fn rename_landing(landing: &Path, path: &Path) -> std::io::Result<()> {
    let (landing, path) = (landing.to_path_buf(), path.to_path_buf());
    rt::task::blocking(move || std::fs::rename(landing, path))
        .await
        .map_err(std::io::Error::other)?
}

async fn landed(landing: tempfile::NamedTempFile, path: &Path) -> std::io::Result<()> {
    let place = path.to_path_buf();
    let moved = rt::task::blocking(move || {
        if is_a_program(landing.path()) {
            list_as_a_program(&place)?;
        }
        landing.persist(&place).map(drop).map_err(|held| held.error)
    });
    moved.await.map_err(std::io::Error::other)?
}

fn is_a_program(blob: &Path) -> bool {
    Blob::mapped(blob).is_ok_and(|blob| blob.kind() == PROGRAM)
}

fn list_as_a_program(place: &Path) -> std::io::Result<()> {
    let listed = listed_as_a_program(place);
    std::fs::create_dir_all(listed.parent().unwrap_or(&listed))?;
    std::fs::File::create(listed).map(drop)
}

fn listed_as_a_program(place: &Path) -> PathBuf {
    let name = place.file_name().unwrap_or_default();
    place.with_file_name(PROGRAMS).join(name)
}

async fn streamed(
    client: &RpcClient,
    code: &BlobId,
    mut landing: tempfile::NamedTempFile,
) -> std::io::Result<Result<tempfile::NamedTempFile, Fetch>> {
    let mut blob = match client.blob_stream(*code).await {
        Ok(Some(blob)) => blob,
        Ok(None) => return Ok(Err(Fetch::NotHeld)),
        Err(error) => return Ok(Err(fetch_error(error))),
    };
    let mut hasher = blob::Hasher::new(code.kind());
    loop {
        let piece = match blob.next().await {
            Ok(Some(piece)) => piece,
            Ok(None) => break,
            Err(error) => return Ok(Err(fetch_error(error))),
        };
        hasher.update(&piece);
        landing = written(landing, piece).await?;
    }
    Ok(match hasher.finish() {
        Ok(landed) if landed == *code => Ok(landing),
        Ok(_) => Err(Fetch::Corrupt),
        Err(_) => Err(Fetch::Collision(*code)),
    })
}

pub(in crate::backend) fn programs_kept() -> Vec<PathBuf> {
    let store = kept_folder();
    list_the_programs_an_older_app_kept(&store);
    (names_in(&store.join(PROGRAMS)))
        .map(|name| store.join(name))
        .collect()
}

fn names_in(folder: &Path) -> impl Iterator<Item = std::ffi::OsString> + use<> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries.map(|entry| entry.file_name())
}

fn list_the_programs_an_older_app_kept(store: &Path) {
    static LISTING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _listing = LISTING.lock().unwrap_or_else(|p| p.into_inner());
    let every_program_is_listed = store.join(EVERY_PROGRAM_IS_LISTED);
    if every_program_is_listed.exists() {
        return;
    }
    let mut programs = names_in(store)
        .map(|name| store.join(name))
        .filter(|path| path.extension().is_none() && path.is_file() && is_a_program(path));
    let listed = programs
        .try_for_each(|program| list_as_a_program(&program))
        .and_then(|()| std::fs::create_dir_all(store))
        .and_then(|()| std::fs::File::create(every_program_is_listed));
    if let Err(error) = listed {
        tracing::warn!(target: "ducktape::app", reason = "programs_not_listed", %error);
    }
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
                let in_hand = (fetches.get(path)).is_some_and(|fetch| fetch.upgrade().is_some());
                let gone = !in_hand && std::fs::remove_file(path).is_ok();
                if !in_hand && !path.exists() {
                    let _ = std::fs::remove_file(listed_as_a_program(path));
                }
                gone
            })
        })
        .count()
}

pub(in crate::backend) fn let_go(names: impl Iterator<Item = String>) {
    for name in names {
        let _ = std::fs::remove_file(kept_folder().join(name));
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
        noded_client::Error::Unreachable(why)
        | noded_client::Error::Offline(why)
        | noded_client::Error::Transport(why) => Fetch::Unreachable(why),
        other => Fetch::Unreachable(other.said()),
    }
}

#[cfg(test)]
pub(in crate::backend) mod tests {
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

        async fn fetch(&self, code: BlobId, path: PathBuf) -> std::io::Result<Result<(), Fetch>> {
            self.requests.fetch_add(1, Ordering::SeqCst);
            self.started.notify_one();
            self.release.acquire().await.unwrap().forget();
            let framed = match &self.answer {
                Ok(framed) => framed,
                Err(error) => return Ok(Err(error.clone())),
            };
            if !framed_blob_hash_matches(framed, &code).unwrap() {
                return Ok(Err(Fetch::Corrupt));
            }
            let mut landing = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
            std::io::Write::write_all(&mut landing, framed)?;
            landing.persist(path).map_err(|error| error.error)?;
            Ok(Ok(()))
        }
    }

    async fn read_from(
        node: Arc<BlobNode>,
        code: BlobId,
        path: PathBuf,
    ) -> std::io::Result<Result<(Blob, &'static str), Fetch>> {
        cached_at(
            &code,
            path,
            || {},
            move |path| async move { node.fetch(code, path).await },
        )
        .await
    }

    async fn read_together(
        node: &Arc<BlobNode>,
        code: BlobId,
        path: &Path,
    ) -> [std::io::Result<Result<(Blob, &'static str), Fetch>>; 2] {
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
            let (bytes, _) = read.unwrap().unwrap();
            assert_eq!(&*bytes, b"hello\n");
            assert!(bytes.code().file.is_some());
        }
        assert_eq!(node.requests.load(Ordering::SeqCst), 1);
        let (bytes, source) = read_from(node.clone(), code, path).await.unwrap().unwrap();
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
                assert_eq!(read.unwrap().err().unwrap(), error);
            }
            assert_eq!(node.requests.load(Ordering::SeqCst), 1);
            let read = read_from(node.clone(), code, path).await;
            assert_eq!(read.unwrap().err().unwrap(), error);
            assert_eq!(node.requests.load(Ordering::SeqCst), 2);
        }
    }

    #[tokio::test]
    async fn concurrent_cache_reads_share_cache_io_errors() {
        let framed = b"blob 6\0hello\n";
        let code = blob::id_of(abi::HashKind::Sha256, framed).unwrap();
        let node = BlobNode::new(Ok(framed.to_vec()));
        let dir = tempfile::tempdir().unwrap();
        // A directory cannot be the published blob file.
        let [first, second] = read_together(&node, code, dir.path()).await;
        let first = first.err().unwrap();
        let second = second.err().unwrap();
        assert_eq!(first.kind(), second.kind());
        assert_eq!(first.to_string(), second.to_string());
        assert_eq!(node.requests.load(Ordering::SeqCst), 1);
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
        let (bytes, _) = second.await.unwrap().unwrap();
        assert_eq!(&*bytes, b"hello\n");
        assert_eq!(node.requests.load(Ordering::SeqCst), 1);
    }

    pub(in crate::backend) struct Served {
        blobs: Vec<(BlobId, Vec<u8>)>,
        hold: (&'static str, BlobId),
        cut: bool,
        holding: tokio::sync::Notify,
        streamed: tokio::sync::Notify,
        release: tokio::sync::Semaphore,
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

    pub(in crate::backend) fn framed(body: &str) -> (BlobId, Vec<u8>) {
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
            |_| {},
            |code, bytes| {
                read.push((code, bytes.map(|(blob, _)| blob.to_vec())));
            },
        )
        .await;
        read
    }

    async fn told(client: &RpcClient, codes: &[BlobId]) -> (Vec<BlobId>, Vec<&'static str>) {
        let (mut asked, mut from) = (Vec::new(), Vec::new());
        kept_bytes_each(
            client,
            codes,
            |code| asked.push(code),
            |_, bytes| {
                from.push(bytes.unwrap().1);
            },
        )
        .await;
        (asked, from)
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
        let listed = || programs_kept().into_iter().collect::<BTreeSet<_>>();
        let write = |(id, framed): (BlobId, Vec<u8>)| std::fs::write(kept_path(&id), framed);
        std::fs::create_dir_all(kept_folder()).unwrap();
        write(of("program", "an older app's")).unwrap();
        write(of("picture", "an older app's")).unwrap();
        assert_eq!(listed(), programs(&["an older app's"]));
        write(of("program", "written past the store")).unwrap();
        assert_eq!(listed(), programs(&["an older app's"]));

        let landing = [
            of("program", "streamed"),
            of("picture", "streamed"),
            of("program", "asked alone"),
        ];
        let (_node, client) = Served::serving(&landing, ("unused", landing[0].0), false).await;
        read_stream(&client, &[landing[0].0, landing[1].0]).await;
        assert!(kept_bytes(&client, &landing[2].0).await.is_ok());
        let every = programs(&["an older app's", "streamed", "asked alone"]);
        assert_eq!(listed(), every);

        let used = BTreeSet::from([named(&of("program", "an older app's").0)]);
        assert_eq!(let_go_of_programs(programs_kept(), &used), 2);
        assert_eq!(listed(), programs(&["an older app's"]));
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
            let names = names_in(&kept_folder()).filter_map(|name| name.into_string().ok());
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
        assert_eq!(first, (vec![code.0], vec!["node"]));
        assert_eq!(
            again,
            (Vec::new(), vec!["disk"]),
            "a disk read was told as a fetch"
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
        let (read, pane, ()) = tokio::join!(read_stream(&client, &codes), pane, release);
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
