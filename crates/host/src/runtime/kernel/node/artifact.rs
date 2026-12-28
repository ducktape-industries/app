//! Artifacts on this host: what a page's `duck://` address answers (`read`, a range `range`), read-only from the
//! connected node by whichever program the address names (`contents`), and the follower that tells a page its file
//! changed (`follow`).
use super::*;
use crate::runtime::roster::{Reached, reconnected};
use ducktape_locale::{Both, Phrase, Tongue, phrase};
use futures::channel::mpsc;
use noded_client::Asked;

mod contents;
mod older;
use contents::Held;

pub struct Read {
    pub status: u16,
    pub mime: String,
    pub body: Vec<u8>,
    pub location: Option<String>,
    unreached: bool,
}

pub struct Following(rt::task::Task);

impl Drop for Following {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct Located {
    chain: ducklink::ChainId,
    program: String,
    source: Source,
}

#[derive(Debug, PartialEq, Eq)]
enum Source {
    File(Vec<String>),
    Member { zip: Vec<String>, member: String },
    Blob(abi::BlobId),
}

type Archive = zip::ZipArchive<std::io::Cursor<std::sync::Arc<[u8]>>>;

impl Source {
    fn name(&self) -> String {
        match self {
            Source::File(path) | Source::Member { zip: path, .. } => spelled(path),
            Source::Blob(id) => abi::hex(id.digest()),
        }
    }
}

fn spelled(path: &[String]) -> String {
    format!("/{}", path.join("/"))
}

/// `unread` moves when a read of the file its pages show reached no node, for the followers of those pages.
#[derive(Default)]
struct Shown {
    pages: usize,
    unpacked: Option<(Vec<u8>, Archive)>,
    unread: tokio::sync::watch::Sender<()>,
}

type ShownKey = (String, String);

type ShownPages = std::collections::HashMap<ShownKey, Shown>;

static SHOWN: std::sync::LazyLock<std::sync::Mutex<ShownPages>> =
    std::sync::LazyLock::new(Default::default);

fn shown() -> std::sync::MutexGuard<'static, ShownPages> {
    SHOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct Showing(ShownKey);

impl Drop for Showing {
    fn drop(&mut self) {
        let mut shown = shown();
        let last = shown.get_mut(&self.0).is_some_and(|entry| {
            entry.pages -= 1;
            entry.pages == 0
        });
        if last {
            shown.remove(&self.0);
        }
    }
}

fn showing(key: ShownKey) -> Showing {
    shown().entry(key.clone()).or_default().pages += 1;
    Showing(key)
}

pub fn hold(address: &str) -> Option<Showing> {
    let Located {
        chain,
        source: Source::Member { zip, .. },
        ..
    } = source(address)?
    else {
        return None;
    };
    Some(showing((chain.to_string(), spelled(&zip))))
}

fn unread_of(key: ShownKey) -> (Showing, tokio::sync::watch::Receiver<()>) {
    let showing = showing(key);
    let unread = shown()
        .entry(showing.0.clone())
        .or_default()
        .unread
        .subscribe();
    (showing, unread)
}

/// Whether a page follows the file: its follower loads the page again.
fn tell_followers(key: &ShownKey) -> bool {
    (shown().get(key)).is_some_and(|page| page.unread.send(()).is_ok())
}

fn unpacked(key: &ShownKey, version: &[u8]) -> Option<Archive> {
    let shown = shown();
    let (at, archive) = shown.get(key)?.unpacked.as_ref()?;
    (at == version).then(|| archive.clone())
}

fn keep(key: &ShownKey, version: Vec<u8>, archive: &Archive) {
    if let Some(entry) = shown().get_mut(key) {
        entry.unpacked = Some((version, archive.clone()));
    }
}

fn source(address: &str) -> Option<Located> {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    let chain = ducklink::Link::parse(address.trim_end_matches('/'))
        .ok()?
        .chain;
    located(address, &roster_on(&chain))
}

fn located(address: &str, roster: &crate::runtime::Roster) -> Option<Located> {
    let address = address.split(['?', '#']).next().unwrap_or_default();
    let folder = address.strip_suffix('/');
    let link = ducklink::Link::parse(folder.unwrap_or(address)).ok()?;
    let program = roster.named(&link.program);
    let read = reads_as(roster, &program);
    let source = match (read, link.tail.as_slice()) {
        (Some(Reads::ByLink), tail) if !tail.is_empty() => at_link(tail, folder.is_some())?,
        (Some(Reads::Blob), [hex]) if folder.is_none() => {
            let digest = noded_client::hex::hex_decode(hex).ok()?;
            Source::Blob(abi::BlobId::Sha256(digest.try_into().ok()?))
        }
        _ => return None,
    };
    Some(Located {
        chain: link.chain,
        program,
        source,
    })
}

fn at_link(tail: &[String], folder: bool) -> Option<Source> {
    let zipped = tail
        .iter()
        .position(|segment| segment.to_ascii_lowercase().ends_with(".zip"));
    let Some(at) = zipped else {
        return (!folder).then(|| Source::File(tail.to_vec()));
    };
    let (zip, inside) = tail.split_at(at + 1);
    let named = inside.join("/");
    let member = match (folder, inside.is_empty()) {
        (false, true) => return Some(Source::File(tail.to_vec())),
        (false, false) => named,
        (true, true) => "index.html".to_owned(),
        (true, false) => format!("{named}/index.html"),
    };
    Some(Source::Member {
        zip: zip.to_vec(),
        member,
    })
}

/// How what stands at a program's links is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    ByLink,
    Blob,
}

fn network_of(chain: &ducklink::ChainId) -> Option<std::sync::Arc<crate::runtime::Network>> {
    let chain = chain.to_string();
    crate::runtime::networks()
        .into_iter()
        .find(|network| network.connection.lock().expect("views rpc").chain == chain)
}

fn roster_on(chain: &ducklink::ChainId) -> crate::runtime::Roster {
    network_of(chain)
        .map(|network| network.roster.clone())
        .unwrap_or_default()
}

fn reads_as(roster: &crate::runtime::Roster, program: &str) -> Option<Reads> {
    let program = roster.current(program);
    let blobs = roster
        .roles()
        .and_then(|roles| roles.bound(abi::role::BLOBS).ok().cloned())
        .unwrap_or_else(|| "blobs".to_owned());
    let by_link = roster.gives_contents(&program);
    let blobs = program == roster.current(&blobs);
    match (by_link, blobs) {
        (true, _) => Some(Reads::ByLink),
        (_, true) => Some(Reads::Blob),
        _ => None,
    }
}

/// Whether the program whose interface is `section` gives what stands at its own links.
pub fn gives_contents(section: &[u8]) -> bool {
    borsh_json::Interface::read(section).is_ok_and(|interface| contents::is_given_by(&interface))
}

/// The interface of a program that gives what stands at its links, and nothing else.
#[cfg(any(test, feature = "test-support"))]
pub fn contents_declared_for_test() -> Vec<u8> {
    #[allow(dead_code)]
    #[derive(borsh::BorshSchema)]
    enum Query {
        LinkContents(store::contents::LinkContents),
    }
    #[allow(dead_code)]
    #[derive(borsh::BorshSchema)]
    enum Reply {
        LinkContents(Option<store::contents::LinkedContents>),
    }
    abi::encode(&abi::section::schema::interface::<u8, Query, Reply>(
        "contents",
        &[],
        &[],
    ))
}

pub fn serves(address: &str) -> bool {
    source(address).is_some()
}

/// Whether what stands at `address` is a blob. No view opens one: its address says neither what it is nor whose.
pub fn is_a_blob(address: &str) -> bool {
    source(address).is_some_and(|located| matches!(located.source, Source::Blob(_)))
}

fn said(status: u16, words: Phrase) -> Read {
    let words = words.of(crate::contract::os().tongue());
    Read {
        status,
        mime: "text/plain; charset=utf-8".to_owned(),
        body: words.as_bytes().to_vec(),
        location: None,
        unreached: false,
    }
}

const UNREACHED: Both<&str> = Both::new(
    "The node could not be reached. This page opens by itself when the node answers.",
    "노드에 연결하지 못했습니다. 노드가 답하면 이 페이지는 저절로 열립니다.",
);

fn unreached(why: String) -> Read {
    tracing::warn!(target: "ducktape::app", reason = "page_unreached", error = %why, "a page's file was not read");
    Read {
        unreached: true,
        ..said(502, UNREACHED.into())
    }
}

fn mime(path: &str) -> &'static str {
    let extension = path
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase());
    match extension.as_deref() {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("json") => "application/json",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("wasm") => "application/wasm",
        Some("txt" | "md") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Why the app has no node to read a page of a network from.
enum NoNode {
    /// It is on the network, and no node is in hand.
    Unreached(String),
    /// It is not on the network: the status and why.
    NotOn(u16, Phrase),
}

impl NoNode {
    fn read(self) -> Read {
        match self {
            NoNode::Unreached(why) => unreached(why),
            NoNode::NotOn(status, why) => said(status, why),
        }
    }
}

fn on_network(chain: &ducklink::ChainId) -> Result<Node, NoNode> {
    let chain = chain.to_string();
    let mut on = Vec::new();
    for network in crate::runtime::networks() {
        let connection = network.connection.lock().expect("views rpc").clone();
        let its_chain = connection.chain == chain;
        let Some(client) = connection.client else {
            match its_chain {
                true => {
                    let why = format!("the app is not connected to {chain}");
                    return Err(NoNode::Unreached(why));
                }
                false => continue,
            }
        };
        if its_chain {
            return Ok(Node {
                client,
                network: connection.network,
                seat: connection.seat,
                on: connection.on,
            });
        }
        on.push(connection.chain);
    }
    match on.is_empty() {
        true => Err(NoNode::NotOn(
            502,
            phrase(
                "The app is on no network.",
                "앱이 접속한 네트워크가 없습니다.",
            ),
        )),
        false => {
            let on = on.join(", ");
            Err(NoNode::NotOn(
                404,
                phrase(
                    format!("The app is on {on}, not {chain}."),
                    format!("앱은 {chain}이(가) 아니라 {on}에 있습니다."),
                ),
            ))
        }
    }
}

fn failed(asked: Asked) -> Read {
    let refused = match &asked {
        Asked::Unsigned(_) => true,
        Asked::Node(error) => matches!(
            error,
            noded_client::Error::Refused(_) | noded_client::Error::Decode(_)
        ),
    };
    match refused {
        true => said(404, asked.said()),
        false => unreached(asked.logged()),
    }
}

type Kept = Result<crate::backend::blobs::Blob, crate::backend::blobs::Fetch>;

async fn kept(node: &Node, ids: Vec<abi::BlobId>) -> Vec<(abi::BlobId, Kept)> {
    let mut read = Vec::new();
    crate::backend::blobs::kept_bytes_each(
        &node.client,
        &ids,
        |_| {},
        |id, got| read.push((id, got.map(|(blob, _)| blob))),
    )
    .await;
    read
}

fn unread(id: &abi::BlobId, fetch: &crate::backend::blobs::Fetch) -> Read {
    let id = abi::hex(id.digest());
    match fetch {
        crate::backend::blobs::Fetch::NotHeld => {
            let held = phrase(
                format!("The network holds no blob {id}."),
                format!("네트워크에 블롭 {id}이(가) 없습니다."),
            );
            said(404, held)
        }
        crate::backend::blobs::Fetch::Unreachable(why) => unreached(format!(
            "blob {id} did not read: {}",
            why.of(Tongue::English)
        )),
        fetch => said(
            502,
            phrase(
                format!("Blob {id} did not read: {fetch}"),
                format!("블롭 {id}을(를) 읽지 못했습니다: {fetch}"),
            ),
        ),
    }
}

fn no_file(path: &str) -> Read {
    said(
        404,
        phrase(
            format!("No file is at {path}."),
            format!("{path}에 파일이 없습니다."),
        ),
    )
}

fn not_read(id: &abi::BlobId) -> Read {
    let id = abi::hex(id.digest());
    said(
        502,
        phrase(
            format!("Blob {id} was not read."),
            format!("블롭 {id}을(를) 읽지 못했습니다."),
        ),
    )
}

async fn one<Kepting>(
    blobs: &impl Fn(Vec<abi::BlobId>) -> Kepting,
    id: abi::BlobId,
) -> Result<crate::backend::blobs::Blob, Read>
where
    Kepting: std::future::Future<Output = Vec<(abi::BlobId, Kept)>>,
{
    match blobs(vec![id]).await.into_iter().next() {
        Some((_, Ok(blob))) => Ok(blob),
        Some((id, Err(fetch))) => Err(unread(&id, &fetch)),
        None => Err(not_read(&id)),
    }
}

/// What stands at `path`, whole: `held` answers a range of what its program keeps there.
async fn file_read<Holding>(
    held: &impl Fn(Vec<String>, u64, u64) -> Holding,
    path: &[String],
) -> Read
where
    Holding: std::future::Future<Output = Result<Option<Held>, Read>>,
{
    let at = spelled(path);
    match held(path.to_vec(), 0, u64::MAX).await {
        Ok(Some(held)) => Read {
            status: 200,
            mime: mime(&at).to_owned(),
            body: held.bytes,
            location: None,
            unreached: false,
        },
        Ok(None) => no_file(&at),
        Err(read) => read,
    }
}

async fn member_read<Holding>(
    held: &impl Fn(Vec<String>, u64, u64) -> Holding,
    key: ShownKey,
    zip: &[String],
    member: &str,
    most: u64,
) -> Read
where
    Holding: std::future::Future<Output = Result<Option<Held>, Read>>,
{
    let zip_path = spelled(zip);
    let version = match held(zip.to_vec(), 0, 0).await {
        Ok(Some(there)) => there.version,
        Ok(None) => {
            let inside = member.split('/').map(str::to_owned);
            let in_a_folder_so_named = Vec::from_iter(zip.iter().cloned().chain(inside));
            return file_read(held, &in_a_folder_so_named).await;
        }
        Err(read) => return read,
    };
    let archive = match unpacked(&key, &version) {
        Some(archive) => archive,
        None => {
            let there = match held(zip.to_vec(), 0, u64::MAX).await {
                Ok(Some(there)) => there,
                Ok(None) => return no_file(&zip_path),
                Err(read) => return read,
            };
            match unpack(there.bytes, &zip_path) {
                Ok(archive) => {
                    keep(&key, there.version, &archive);
                    archive
                }
                Err(read) => return read,
            }
        }
    };
    let (zip, named) = (zip_path.clone(), member.to_owned());
    match rt::task::blocking(move || member_of(archive, &zip, &named, most)).await {
        Ok(read) => read,
        Err(_) => said(
            502,
            phrase(
                format!("Unpacking {zip_path} stopped before it was done."),
                format!("{zip_path}의 압축을 푸는 일이 도중에 멈췄습니다."),
            ),
        ),
    }
}

fn unpack(bytes: Vec<u8>, zip_path: &str) -> Result<Archive, Read> {
    let bytes: std::sync::Arc<[u8]> = bytes.into();
    zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|error| {
        let no_zip = phrase(
            format!("{zip_path} is no zip archive: {error}"),
            format!("{zip_path}은(는) zip 파일이 아닙니다: {error}"),
        );
        said(404, no_zip)
    })
}

fn member_of(mut archive: Archive, zip_path: &str, member: &str, most: u64) -> Read {
    use std::io::Read as _;
    let entry = match archive.by_name(member) {
        Ok(entry) if !entry.is_dir() => entry,
        Ok(_) | Err(zip::result::ZipError::FileNotFound) => {
            let holds_none = phrase(
                format!("{zip_path} holds no {member}."),
                format!("{zip_path}에 {member}이(가) 없습니다."),
            );
            return said(404, holds_none);
        }
        Err(error) => {
            let unread = phrase(
                format!("{zip_path} does not read: {error}"),
                format!("{zip_path}을(를) 읽지 못했습니다: {error}"),
            );
            return said(502, unread);
        }
    };
    let declared = entry.size();
    if declared > most {
        return said(
            413,
            phrase(
                format!(
                    "{zip_path}/{member} unpacks to {declared} bytes, past the {most} a view may hold here."
                ),
                format!(
                    "{zip_path}/{member}은(는) 풀면 {declared}바이트라, 여기서 뷰 하나가 쓸 수 있는 {most}바이트를 넘습니다."
                ),
            ),
        );
    }
    let mut body = Vec::new();
    let unpacked = entry
        .take(declared.saturating_add(1))
        .read_to_end(&mut body);
    let past_its_size = body.len() as u64 > declared;
    match unpacked {
        Ok(_) if past_its_size => said(
            502,
            phrase(
                format!("{zip_path}/{member} unpacks past the {declared} bytes it declares."),
                format!("{zip_path}/{member}을(를) 풀면 적힌 {declared}바이트를 넘습니다."),
            ),
        ),
        Ok(_) => Read {
            status: 200,
            mime: mime(member).to_owned(),
            body,
            location: None,
            unreached: false,
        },
        Err(error) => said(
            502,
            phrase(
                format!("{zip_path}/{member} does not unpack: {error}"),
                format!("{zip_path}/{member}의 압축을 풀지 못했습니다: {error}"),
            ),
        ),
    }
}

/// What a page asks for at `address`. The file a followed page shows answers that no node could be reached, and the
/// page's follower loads it again once one is; anything else in a page (a picture) waits for that itself.
pub async fn read(address: String) -> Read {
    let Some(located) = source(&address) else {
        let names_none = phrase(
            format!("{address} names no file or blob."),
            format!("{address}은(는) 파일이나 블롭의 주소가 아닙니다."),
        );
        return said(404, names_none);
    };
    let chain = &located.chain;
    let Some(network) = network_of(chain) else {
        let not_on = phrase(
            format!("The app is not on {chain}."),
            format!("앱이 {chain}에 있지 않습니다."),
        );
        return said(404, not_on);
    };
    let on = crate::runtime::roster::On::of(&network);
    drop(network);
    let key = (chain.to_string(), located.source.name());
    answered(&on, &key, || read_now(&located)).await
}

async fn answered<Reading>(
    on: &crate::runtime::roster::On,
    key: &ShownKey,
    mut read: impl FnMut() -> Reading,
) -> Read
where
    Reading: std::future::Future<Output = Read>,
{
    use crate::backend::blobs::Fetch;
    let asked = on.asked(|_| {
        let reading = read();
        async move {
            let read = reading.await;
            let waits = read.unreached && !tell_followers(key);
            match waits {
                true => Err(Fetch::Unreachable(UNREACHED.into())),
                false => Ok(read),
            }
        }
    });
    asked.await.unwrap_or_else(|went| said(502, went.said()))
}

async fn read_now(
    Located {
        chain,
        program,
        source,
    }: &Located,
) -> Read {
    let node = match on_network(chain) {
        Ok(node) => node,
        Err(none) => return none.read(),
    };
    let (node, program) = (&node, program.as_str());
    let held = move |path: Vec<String>, offset, len| async move {
        contents::held(node, program, &path, offset, len).await
    };
    let blobs = move |ids: Vec<abi::BlobId>| kept(node, ids);
    match source {
        Source::File(path) => file_read(&held, path).await,
        Source::Member { zip, member } => {
            let most = crate::backend::view_bytes();
            let key = (chain.to_string(), spelled(zip));
            member_read(&held, key, zip, member, most).await
        }
        Source::Blob(id) => match one(&blobs, *id).await {
            Ok(body) => {
                let mime = match body.kind() == b"artifact" {
                    true => "text/html; charset=utf-8",
                    false => "application/octet-stream",
                };
                Read {
                    status: 200,
                    mime: mime.to_owned(),
                    body: body.to_vec(),
                    location: None,
                    unreached: false,
                }
            }
            Err(read) => read,
        },
    }
}

pub fn spawn_read(address: String, answer: impl FnOnce(Read) + Send + 'static) {
    rt::task::spawn(async move { answer(read(address).await) });
}

pub struct Ranged {
    pub status: u16,
    pub mime: String,
    pub total: Option<u64>,
    pub body: Vec<u8>,
    pub next: Option<u64>,
}

fn sliced(read: Read, offset: u64, limit: u64) -> Ranged {
    let total = read.body.len() as u64;
    let start = offset.min(total);
    let end = start.saturating_add(limit).min(total);
    Ranged {
        status: read.status,
        mime: read.mime,
        total: Some(total),
        body: read.body[start as usize..end as usize].to_vec(),
        next: (end < total).then_some(end),
    }
}

pub async fn range(address: String, offset: u64, limit: u64) -> Ranged {
    let Some(Located {
        chain,
        program,
        source: Source::File(path),
    }) = source(&address)
    else {
        return sliced(read(address).await, offset, limit);
    };
    let node = match on_network(&chain) {
        Ok(node) => node,
        Err(none) => return sliced(none.read(), 0, u64::MAX),
    };
    let read = contents::held(&node, &program, &path, offset, limit).await;
    ranged(read, &path, offset)
}

fn ranged(read: Result<Option<Held>, Read>, path: &[String], offset: u64) -> Ranged {
    let at = spelled(path);
    match read {
        Ok(Some(held)) => {
            let end = offset.min(held.size) + held.bytes.len() as u64;
            Ranged {
                status: 200,
                mime: mime(&at).to_owned(),
                total: Some(held.size),
                body: held.bytes,
                next: (end < held.size).then_some(end),
            }
        }
        Ok(None) => sliced(no_file(&at), 0, u64::MAX),
        Err(read) => sliced(read, 0, u64::MAX),
    }
}

pub fn follow(address: &str) -> Option<(Following, mpsc::UnboundedReceiver<()>)> {
    let Located {
        chain,
        program,
        source,
    } = source(address)?;
    let reached = network_of(&chain)?.reached.subscribe();
    let (shown, unread) = unread_of((chain.to_string(), source.name()));
    let (path, never_written) = match source {
        Source::Blob(id) => (Vec::new(), Some(id.digest().to_vec())),
        Source::File(path) | Source::Member { zip: path, .. } => (path, None),
    };
    let is_never_written = never_written.is_some();
    let (changed, heard) = mpsc::unbounded();
    let chain = std::sync::Arc::new(chain);
    let (joined, feed) = (chain.clone(), program.clone());
    let join = move || {
        if is_never_written {
            return None;
        }
        let node = on_network(&joined).ok()?;
        Some(Box::pin(futures::stream::unfold(
            changes_feed(&node.client, &feed, Hears::Every),
            |(feed, slot)| async move {
                let goes_on = !matches!(slot.take().await.change, Some(Err(_)));
                goes_on.then_some(((), (feed, slot)))
            },
        )))
    };
    let version = move || {
        let (chain, program, path) = (chain.clone(), program.clone(), path.clone());
        let never_written = never_written.clone();
        async move {
            if never_written.is_some() {
                return Some(never_written);
            }
            let node = on_network(&chain).ok()?;
            let there = contents::held(&node, &program, &path, 0, 0).await;
            Some(there.ok()?.map(|there| there.version))
        }
    };
    let front = super::super::in_front();
    let watching = watched(front, reached, unread, join, version, changed);
    let task = rt::task::spawn(async move {
        let _shown = shown;
        watching.await
    });
    Some((Following(task), heard))
}

/// Tells `changed` each time `version` answers another than the last one it answered, or the page's own read reached no
/// node (`unread`). A `version` that could not ask (`None`) says nothing; it asks again and joins its feed again once
/// that is [`askable`] or the app is in front.
async fn watched<Writes, Version>(
    mut front: tokio::sync::watch::Receiver<bool>,
    mut reached: tokio::sync::watch::Receiver<Reached>,
    mut unread: tokio::sync::watch::Receiver<()>,
    mut join: impl FnMut() -> Option<Writes>,
    mut version: impl FnMut() -> Version,
    changed: mpsc::UnboundedSender<()>,
) where
    Writes: futures::Stream<Item = ()> + Unpin,
    Version: std::future::Future<Output = Option<Option<Vec<u8>>>>,
{
    let mut shown = version().await;
    loop {
        while !*front.borrow_and_update() {
            if front.changed().await.is_err() {
                return;
            }
        }
        let at = *reached.borrow_and_update();
        let mut writes = join();
        loop {
            let answered = version().await;
            let is_unanswered = answered.is_none();
            if let Some(now) = answered {
                let another = shown.as_ref() != Some(&now);
                shown = Some(now);
                let its_read_failed = unread.has_changed().unwrap_or(false);
                unread.borrow_and_update();
                let loads_again = another || its_read_failed;
                if loads_again && changed.unbounded_send(()).is_err() {
                    return;
                }
            }
            tokio::select! {
                () = written(&mut writes) => {}
                there = askable(&mut reached, at, is_unanswered, unread.clone()) => match there {
                    true => break,
                    false => return,
                },
                moved = front.changed() => match moved {
                    Ok(()) if !*front.borrow() => break,
                    Ok(()) => {}
                    Err(_) => return,
                },
            }
        }
    }
}

/// Resolves once there is something to ask again: the network is on another connection than `at`'s or, where a read
/// reached no node (`unanswered`, or the page's own by `unread`), has its next block; `false` once it is gone.
async fn askable(
    reached: &mut tokio::sync::watch::Receiver<Reached>,
    at: Reached,
    unanswered: bool,
    mut unread: tokio::sync::watch::Receiver<()>,
) -> bool {
    if !unanswered {
        tokio::select! {
            biased;
            Ok(()) = unread.changed() => {}
            there = reconnected(reached, at) => return there,
        }
    }
    reached.changed().await.is_ok()
}

async fn written(writes: &mut Option<impl futures::Stream<Item = ()> + Unpin>) {
    use futures::StreamExt as _;
    if let Some(feed) = writes {
        match feed.next().await {
            Some(()) => return,
            None => *writes = None,
        }
    }
    std::future::pending().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt as _;
    use std::sync::Mutex;

    type Feeds = mpsc::UnboundedReceiver<tokio::sync::mpsc::UnboundedSender<()>>;

    /// A followed file: `file` is the version its program answers, `None` where the node can't be asked.
    struct Followed {
        front: tokio::sync::watch::Sender<bool>,
        reached: tokio::sync::watch::Sender<Reached>,
        unread: tokio::sync::watch::Sender<()>,
        file: std::sync::Arc<Mutex<Option<Option<Vec<u8>>>>>,
        joined: Feeds,
        heard: mpsc::UnboundedReceiver<()>,
        watching: tokio::task::JoinHandle<()>,
    }

    impl Followed {
        fn connects(&self) {
            self.reached.send_modify(|reached| reached.rev += 1);
        }

        fn hears_a_block(&self) {
            self.reached.send_modify(|reached| reached.head += 1);
        }
    }

    fn version(version: u8) -> Option<Option<Vec<u8>>> {
        Some(Some(vec![version]))
    }

    fn followed(file: Option<Option<Vec<u8>>>) -> Followed {
        let (front, in_front) = tokio::sync::watch::channel(true);
        let (reached, again) = tokio::sync::watch::channel(Reached::default());
        let (unread, failed) = tokio::sync::watch::channel(());
        let file = std::sync::Arc::new(Mutex::new(file));
        let (joins, joined) = mpsc::unbounded();
        let join = move || {
            let (write, mut writes) = tokio::sync::mpsc::unbounded_channel::<()>();
            joins
                .unbounded_send(write)
                .expect("the test hears each join");
            Some(Box::pin(futures::stream::poll_fn(move |cx| {
                writes.poll_recv(cx)
            })))
        };
        let read = file.clone();
        let version = move || std::future::ready(read.lock().unwrap().clone());
        let (changed, heard) = mpsc::unbounded();
        let watching = tokio::spawn(watched(in_front, again, failed, join, version, changed));
        Followed {
            front,
            reached,
            unread,
            file,
            joined,
            heard,
            watching,
        }
    }

    #[tokio::test]
    async fn a_file_written_in_front_or_while_away_reloads_its_page() {
        let mut page = followed(version(1));
        let first = page.joined.next().await.expect("it joins in front");
        *page.file.lock().unwrap() = version(2);
        first.send(()).expect("the follower holds the feed");
        assert_eq!(page.heard.next().await, Some(()), "a write in front");
        page.front.send(false).expect("the follower hears it");
        first.closed().await;
        *page.file.lock().unwrap() = version(3);
        page.front.send(true).expect("the follower hears it");
        let _again = page.joined.next().await.expect("it joins again in front");
        assert_eq!(page.heard.next().await, Some(()), "written while away");
        drop(page.reached);
        assert_eq!(page.heard.next().await, None, "its network went");
        page.watching.await.expect("the follower ends");
    }

    #[tokio::test]
    async fn a_removed_file_reloads_its_page() {
        let mut page = followed(version(1));
        let feed = page.joined.next().await.expect("it joins in front");
        *page.file.lock().unwrap() = Some(None);
        feed.send(()).expect("the follower holds the feed");
        assert_eq!(page.heard.next().await, Some(()), "its read answers 404");
    }

    #[tokio::test]
    async fn a_page_whose_node_went_keeps_its_file_and_follows_it_on_the_next_node() {
        let mut page = followed(version(1));
        let feed = page.joined.next().await.expect("it joins in front");
        *page.file.lock().unwrap() = None;
        feed.send(()).expect("the follower holds the feed");
        drop(feed);
        page.connects();
        let _unreached = page.joined.next().await.expect("it joins again");
        *page.file.lock().unwrap() = version(1);
        page.connects();
        let feed = page.joined.next().await.expect("it joins the new node");
        assert!(page.heard.try_recv().is_err(), "the same file is shown");
        *page.file.lock().unwrap() = version(2);
        feed.send(()).expect("the follower holds the feed");
        assert_eq!(page.heard.next().await, Some(()), "a write there reloads");
    }

    #[tokio::test]
    async fn a_page_whose_read_reached_no_node_loads_again_once_one_is_reached() {
        let mut page = followed(None);
        let _unreached = page.joined.next().await.expect("it joins in front");
        page.unread.send(()).expect("the page's first read failed");
        *page.file.lock().unwrap() = version(1);
        page.hears_a_block();
        assert_eq!(page.heard.next().await, Some(()), "opened while away");
        let feed = page.joined.next().await.expect("it joins the node");
        *page.file.lock().unwrap() = version(2);
        feed.send(()).expect("the follower holds the feed");
        assert_eq!(page.heard.next().await, Some(()), "a write reloads it");
        page.unread
            .send(())
            .expect("the read of that reload failed");
        page.hears_a_block();
        assert_eq!(page.heard.next().await, Some(()), "the same file, unread");
        let _joined = page.joined.next().await.expect("it joins again");
        page.connects();
        let _again = page.joined.next().await.expect("it joins once more");
        assert!(page.heard.try_recv().is_err(), "its read came this time");
    }

    #[tokio::test]
    async fn a_block_asks_again_only_what_no_node_answered() {
        let (reached, mut seen) = tokio::sync::watch::channel(Reached::default());
        let (failed, unread) = tokio::sync::watch::channel(());
        let block = || reached.send_modify(|reached| reached.head += 1);
        let at = Reached::default();
        let mut answered = Box::pin(askable(&mut seen, at, false, unread));
        block();
        let waits = futures::poll!(&mut answered).is_pending();
        assert!(waits, "a block woke who has nothing to ask");
        failed.send(()).expect("the follower hears its page");
        let waits = futures::poll!(&mut answered).is_pending();
        assert!(waits, "asked again before a node answered");
        block();
        assert!(answered.await, "the page's own read failed");
        let mut unanswered = Box::pin(askable(&mut seen, at, true, failed.subscribe()));
        assert!(futures::poll!(&mut unanswered).is_pending());
        block();
        assert!(unanswered.await, "its question reached no node");
        reached.send_modify(|reached| reached.rev += 1);
        assert!(askable(&mut seen, at, false, failed.subscribe()).await);
        drop(reached);
        let gone = Reached { rev: 1, ..at };
        assert!(!askable(&mut seen, gone, false, failed.subscribe()).await);
    }

    #[tokio::test]
    async fn a_read_no_node_answered_is_its_followers_to_ask_again_or_waits_for_the_network() {
        let network = crate::runtime::Network::new();
        let on = crate::runtime::roster::On::of(&network);
        let key = |path: &str| ("unread-net".to_owned(), path.to_owned());
        let (page, picture) = (key("/shared/plan.html"), key("/shared/plan.png"));
        let (_shown, unread) = unread_of(page.clone());
        let away = || super::unreached("no route".into());
        let read = answered(&on, &page, || std::future::ready(away())).await;
        let words = super::UNREACHED.said(crate::contract::os().tongue());
        let shown = words.as_bytes().to_vec();
        assert_eq!((read.status, read.body), (502, shown));
        assert!(unread.has_changed().unwrap(), "its follower was not told");
        let mut answers = vec![said(200, Phrase::as_is("a picture")), away()];
        let mut waiting = std::pin::pin!(answered(&on, &picture, || {
            std::future::ready(answers.pop().expect("asked once more than it should be"))
        }));
        assert!(futures::poll!(waiting.as_mut()).is_pending());
        network.take(
            &crate::backend::rpc_client("http://127.0.0.1:9"),
            &crate::backend::KeySeats::default().of("unread-net#1", "unread-net"),
            false,
        );
        assert_eq!(waiting.await.status, 200);
    }
}

#[cfg(test)]
mod zip_tests {
    use super::*;
    use std::io::Write as _;
    use std::sync::atomic::Ordering;

    fn one_member(body: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("index.html", deflated).expect("a member");
        zip.write_all(body).expect("its bytes");
        zip.finish().expect("the archive").into_inner()
    }

    fn declared_as(mut bytes: Vec<u8>, size: u32) -> Vec<u8> {
        for (signature, at) in [
            ([0x50, 0x4b, 0x03, 0x04], 22),
            ([0x50, 0x4b, 0x01, 0x02], 24),
        ] {
            let header = bytes
                .windows(4)
                .position(|window| window == signature)
                .expect("the member's header");
            bytes[header + at..header + at + 4].copy_from_slice(&size.to_le_bytes());
        }
        bytes
    }

    /// A program that keeps `bytes` at `path` and nothing beside, and how often it was read past its version.
    fn keeps(
        path: &str,
        bytes: Vec<u8>,
        reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) -> impl Fn(Vec<String>, u64, u64) -> std::future::Ready<Result<Option<Held>, Read>> {
        let kept = path.to_owned();
        move |path, offset, len| {
            if spelled(&path) != kept {
                return std::future::ready(Ok(None));
            }
            if len > 0 {
                reads.fetch_add(1, Ordering::SeqCst);
            }
            let rest = bytes.iter().skip(offset as usize);
            std::future::ready(Ok(Some(Held {
                version: vec![6],
                size: bytes.len() as u64,
                bytes: rest.take(len.min(1 << 20) as usize).copied().collect(),
            })))
        }
    }

    fn path(at: &str) -> Vec<String> {
        at.split('/').skip(1).map(str::to_owned).collect()
    }

    #[tokio::test]
    async fn a_file_is_read_whole_and_a_range_says_where_the_next_starts() {
        let plan = path("/shared/plan.png");
        let held = keeps("/shared/plan.png", vec![3; 10], std::sync::Arc::default());
        let read = ranged(held(plan.clone(), 2, 6).await, &plan, 2);
        assert_eq!(
            (read.status, read.body, read.total, read.next),
            (200, vec![3; 6], Some(10), Some(8))
        );
        let last = ranged(held(plan.clone(), 6, 100).await, &plan, 6);
        assert_eq!((last.body, last.next), (vec![3; 4], None));
        let whole = file_read(&held, &plan).await;
        assert_eq!((whole.status, whole.body.len()), (200, 10));
        assert_eq!(whole.mime, "image/png");
    }

    #[test]
    fn a_member_unpacks_to_no_more_than_it_declares_nor_past_what_a_view_may_hold() {
        let page = vec![b'a'; 1 << 16];
        let Ok(honest) = unpack(one_member(&page), "/shared/site.zip") else {
            panic!("the site did not read as a zip");
        };
        let read = member_of(honest.clone(), "/shared/site.zip", "index.html", 1 << 16);
        assert_eq!((read.status, read.body.len()), (200, 1 << 16));
        let read = member_of(honest, "/shared/site.zip", "index.html", (1 << 16) - 1);
        assert_eq!(read.status, 413, "past what a view may hold here");
        let Ok(bomb) = unpack(declared_as(one_member(&page), 16), "/shared/bomb.zip") else {
            panic!("the bomb did not read as a zip");
        };
        let read = member_of(bomb, "/shared/bomb.zip", "index.html", u64::MAX);
        assert_eq!(
            (read.status, read.mime.as_str()),
            (502, "text/plain; charset=utf-8"),
            "a member that unpacks past the size it declares is refused, its bytes unserved"
        );
    }

    #[tokio::test]
    async fn a_shown_zip_is_read_whole_once_for_every_member_it_serves() {
        let key = ("zip-reads".to_owned(), "/shared/site.zip".to_owned());
        let reads = std::sync::Arc::default();
        let held = keeps(&key.1, site(), std::sync::Arc::clone(&reads));
        let _shown = showing(key.clone());
        for member in ["index.html", "assets/app.js", "docs/index.html"] {
            let read = member_read(&held, key.clone(), &path(&key.1), member, u64::MAX).await;
            assert_eq!(read.status, 200, "{member}");
        }
        assert_eq!(
            reads.load(Ordering::SeqCst),
            1,
            "one whole read serves every member while a page shows the zip"
        );
    }

    #[tokio::test]
    async fn a_removed_zip_or_file_answers_404_and_a_folder_named_as_a_zip_its_file() {
        let key = ("zip-removed".to_owned(), "/shared/site.zip".to_owned());
        let inside = "/shared/site.zip/docs/index.html";
        let held = keeps(inside, b"docs".to_vec(), std::sync::Arc::default());
        let zip = path(&key.1);
        let there = member_read(&held, key.clone(), &zip, "docs/index.html", u64::MAX).await;
        assert_eq!((there.status, there.body), (200, b"docs".to_vec()));
        let gone = member_read(&held, key, &zip, "index.html", u64::MAX).await;
        assert_eq!(gone.status, 404);
        assert_eq!(
            file_read(&held, &path("/shared/plan.html")).await.status,
            404
        );
    }

    const FILES: &str = "duck://duckpond-725bcad1/@ducktape-industries/files";
    const SITE: &str = "duck://duckpond-725bcad1/@ducktape-industries/files/shared/site.zip";

    fn site() -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, options, body) in [
            ("index.html", deflated, "<!doctype html><title>site</title>"),
            ("assets/app.js", stored, "document.title = 'ran';"),
            (
                "docs/index.html",
                deflated,
                "<!doctype html><title>docs</title>",
            ),
        ] {
            zip.start_file(name, options).expect("a member");
            zip.write_all(body.as_bytes()).expect("its bytes");
        }
        zip.add_directory("empty/", stored).expect("a folder");
        zip.finish().expect("the archive").into_inner()
    }

    #[test]
    fn a_link_inside_a_zip_names_its_member_and_a_folder_its_index() {
        let member = |zip: &str, member: &str| {
            Some(Source::Member {
                zip: path(zip),
                member: member.into(),
            })
        };
        let file = |at: &str| Some(Source::File(path(at)));
        let on = |path: &str| format!("{FILES}/{path}");
        for (address, read) in [
            (
                format!("{SITE}/index.html"),
                member("/shared/site.zip", "index.html"),
            ),
            (
                format!("{SITE}/assets/app.js?v=2"),
                member("/shared/site.zip", "assets/app.js"),
            ),
            (format!("{SITE}/"), member("/shared/site.zip", "index.html")),
            (
                format!("{SITE}/docs/"),
                member("/shared/site.zip", "docs/index.html"),
            ),
            (
                on("shared/Site.ZIP/index.html"),
                member("/shared/Site.ZIP", "index.html"),
            ),
            (SITE.to_owned(), file("/shared/site.zip")),
            (on("shared/plan.html"), file("/shared/plan.html")),
            (on("shared/"), None),
            (on("shared/plan.html/"), None),
        ] {
            assert_eq!(
                located(&address, &files_tests::duckpond()).map(|located| located.source),
                read,
                "{address}"
            );
        }
    }

    #[test]
    fn a_zip_answers_each_member_with_its_type_and_nothing_else() {
        let Ok(archive) = unpack(site(), "/shared/site.zip") else {
            panic!("the site did not read as a zip");
        };
        let read = |member: &str| {
            let read = member_of(archive.clone(), "/shared/site.zip", member, u64::MAX);
            let body = String::from_utf8(read.body).unwrap_or_default();
            (read.status, read.mime, body)
        };
        assert_eq!(
            read("index.html"),
            (
                200,
                "text/html; charset=utf-8".to_owned(),
                "<!doctype html><title>site</title>".to_owned()
            )
        );
        assert_eq!(
            read("assets/app.js"),
            (
                200,
                "text/javascript; charset=utf-8".to_owned(),
                "document.title = 'ran';".to_owned()
            )
        );
        assert_eq!(read("docs/index.html").0, 200);
        for missing in ["missing.html", "empty/", "assets"] {
            assert_eq!(read(missing).0, 404, "{missing}");
        }
        let Err(refused) = unpack(b"<!doctype html>".to_vec(), "/shared/page.zip") else {
            panic!("a page read as a zip");
        };
        assert_eq!(refused.status, 404);
    }

    #[test]
    fn a_zip_stays_unpacked_while_a_page_shows_it_and_only_as_that_file() {
        let key = ("zip-tests".to_owned(), "/shared/site.zip".to_owned());
        let Ok(archive) = unpack(site(), &key.1) else {
            panic!("the site did not read as a zip");
        };
        let first = || vec![1];
        let second = || vec![2];
        keep(&key, first(), &archive);
        assert!(
            unpacked(&key, &first()).is_none(),
            "nothing is kept while no page shows it"
        );
        let shown = showing(key.clone());
        let again = showing(key.clone());
        keep(&key, first(), &archive);
        assert!(unpacked(&key, &first()).is_some());
        assert!(
            unpacked(&key, &second()).is_none(),
            "a new file is unpacked again"
        );
        drop(shown);
        assert!(
            unpacked(&key, &first()).is_some(),
            "kept while one page still shows it"
        );
        drop(again);
        assert!(
            unpacked(&key, &first()).is_none(),
            "let go with the last page"
        );
    }
}

#[cfg(test)]
mod network_tests {
    use super::*;

    #[test]
    fn an_address_is_read_on_the_network_its_chain_names() {
        let chain = ducklink::ChainId::of("artifact-tests", &[3; 32]).expect("a chain id");
        let network = crate::runtime::Network::new();
        let client = crate::backend::rpc_client("http://127.0.0.1:9");
        network.take(
            &client,
            &crate::backend::KeySeats::default().of(&chain.to_string(), "artifact-tests"),
            false,
        );
        let Ok(node) = on_network(&chain) else {
            panic!("an address on a network the app holds was refused");
        };
        assert_eq!(node.network, "artifact-tests");
    }
}

#[cfg(test)]
mod reads_tests {
    use super::*;

    #[test]
    fn a_range_is_the_asked_slice_of_a_read_and_says_where_the_next_starts() {
        let read = || Read {
            status: 200,
            mime: "image/png".into(),
            body: b"0123456789".to_vec(),
            location: None,
            unreached: false,
        };
        let first = sliced(read(), 0, 4);
        assert_eq!(
            (first.body, first.total, first.next),
            (b"0123".to_vec(), Some(10), Some(4))
        );
        let last = sliced(read(), 8, 4);
        assert_eq!((last.body, last.next), (b"89".to_vec(), None));
        let past = sliced(read(), 12, 4);
        assert_eq!((past.body, past.next), (Vec::new(), None));
        let refused = sliced(said(404, Phrase::as_is("gone")), 0, u64::MAX);
        assert_eq!((refused.status, refused.body), (404, b"gone".to_vec()));
    }
}

#[cfg(test)]
mod files_tests {
    use super::*;

    const DACHSHUND_FILES: &[u8] = include_bytes!("artifact/dachshund-files-c97a3069.schema");

    #[allow(dead_code)]
    #[derive(borsh::BorshSchema)]
    enum Rooms {
        Channel {
            id: String,
        },
        Stat {
            path: String,
            at: Option<abi::BlobId>,
        },
        Members {
            id: String,
        },
    }

    #[allow(dead_code)]
    #[derive(borsh::BorshSchema)]
    enum Answers {
        Channel { name: String },
        Stat { entry: Option<String> },
    }

    fn declared<Q: borsh::BorshSchema, R: borsh::BorshSchema>() -> Vec<u8> {
        abi::encode(&abi::section::schema::interface::<u8, Q, R>(
            "chat",
            &[],
            &[],
        ))
    }

    pub(super) fn duckpond() -> crate::runtime::Roster {
        let roster = crate::runtime::Roster::default();
        roster.renamed(vec![
            ("files".into(), "ducktape-industries/files".into()),
            ("chat".into(), "ducktape-industries/chat".into()),
        ]);
        let files = contents_declared_for_test();
        roster.declares_for_test("ducktape-industries/files", &files);
        roster.declares_for_test("ducktape-industries/chat", &declared::<Rooms, Answers>());
        roster.declares_for_test("blobs", b"no schema");
        roster.bind(Some(abi::Roles::from_iter([(abi::role::BLOBS, "blobs")])));
        roster
    }

    fn dachshund() -> crate::runtime::Roster {
        let roster = crate::runtime::Roster::default();
        roster.declares_for_test("files", DACHSHUND_FILES);
        roster.declares_for_test("chat", &declared::<Rooms, Answers>());
        roster.declares_for_test("blobs", b"no schema");
        roster.bind(Some(abi::Roles::from_iter([(abi::role::BLOBS, "blobs")])));
        roster
    }

    fn file(program: &str, path: &str) -> Option<(String, Source)> {
        let path = path.split('/').skip(1).map(str::to_owned);
        Some((program.to_owned(), Source::File(path.collect())))
    }

    fn read(address: &str, roster: &crate::runtime::Roster) -> Option<(String, Source)> {
        located(address, roster).map(|located| (located.program, located.source))
    }

    #[test]
    fn a_program_gives_contents_when_its_code_answers_what_stands_at_a_link_or_did_as_files() {
        assert!(gives_contents(&contents_declared_for_test()));
        assert!(gives_contents(DACHSHUND_FILES));
        assert!(!gives_contents(&declared::<Rooms, Answers>()));
        assert!(!gives_contents(b"no schema"));
    }

    #[test]
    fn a_network_whose_files_was_never_renamed_reads_its_file_links_through_files() {
        let roster = dachshund();
        let xmas = "duck://dachshund-032f9a94/files/shared/dash-xmas/live/index.html";
        assert_eq!(
            read(xmas, &roster),
            file("files", "/shared/dash-xmas/live/index.html")
        );
        assert_eq!(
            read("duck://dachshund-032f9a94/chat/general/7", &roster),
            None
        );
        let blob = format!("duck://dachshund-032f9a94/blobs/{}", "ab".repeat(32));
        assert!(matches!(read(&blob, &roster), Some((_, Source::Blob(_)))));
        let named = "duck://dachshund-032f9a94/@ducktape-industries/files/shared/plan.html";
        assert_eq!(read(named, &roster), None);
    }

    #[test]
    fn a_network_that_renamed_files_reads_links_written_before_and_after_the_rename() {
        let roster = duckpond();
        for address in [
            "duck://duckpond-725bcad1/files/shared/plan.html",
            "duck://duckpond-725bcad1/@ducktape-industries/files/shared/plan.html",
            "duck://duckpond-725bcad1/@ducktape-industries/files/shared/plan.html?v=2",
        ] {
            assert_eq!(
                read(address, &roster),
                file("ducktape-industries/files", "/shared/plan.html"),
                "{address}"
            );
        }
        let blob = format!("duck://duckpond-725bcad1/blobs/{}", "ab".repeat(32));
        assert!(matches!(read(&blob, &roster), Some((_, Source::Blob(_)))));
        for address in [
            "duck://duckpond-725bcad1/chat/general",
            "duck://duckpond-725bcad1/@ducktape-industries/chat/general",
            "duck://duckpond-725bcad1/@ducktape-industries/files",
            "duck://duckpond-725bcad1/blobs/ab",
            "duck://chat",
            "https://example.com/plan.html",
        ] {
            assert_eq!(read(address, &roster), None, "{address}");
        }
    }

    #[test]
    fn a_program_named_files_whose_code_gives_no_contents_reads_no_file_links() {
        let roster = crate::runtime::Roster::default();
        roster.declares_for_test("files", &declared::<Rooms, Answers>());
        assert_eq!(
            read("duck://dachshund-032f9a94/files/shared/plan.html", &roster),
            None
        );
        let unlisted = crate::runtime::Roster::default();
        assert_eq!(
            read(
                "duck://dachshund-032f9a94/files/shared/plan.html",
                &unlisted
            ),
            None
        );
    }
}
