//! Artifacts on this host: what a page's `duck://` address answers (`read`, a range `range`),
//! read-only from the connected node, a folder's entries a page at a time (`list`),
//! and the follower that tells a page its file changed (`follow`).
use super::*;
use ducktape_locale::{Phrase, phrase};
use futures::channel::mpsc;
use noded_client::Asked;

pub struct Read {
    pub status: u16,
    pub mime: String,
    pub body: Vec<u8>,
    pub location: Option<String>,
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
    File(String),
    Member { zip_path: String, member: String },
    Blob(abi::BlobId),
}

type Archive = zip::ZipArchive<std::io::Cursor<std::sync::Arc<[u8]>>>;

#[derive(Default)]
struct Shown {
    pages: usize,
    unpacked: Option<(abi::BlobId, Archive)>,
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
        source: Source::Member { zip_path, .. },
        ..
    } = source(address)?
    else {
        return None;
    };
    Some(showing((chain.to_string(), zip_path)))
}

fn unpacked(key: &ShownKey, file: &abi::BlobId) -> Option<Archive> {
    let shown = shown();
    let (at, archive) = shown.get(key)?.unpacked.as_ref()?;
    (at == file).then(|| archive.clone())
}

fn keep(key: &ShownKey, file: abi::BlobId, archive: &Archive) {
    if let Some(entry) = shown().get_mut(key) {
        entry.unpacked = Some((file, archive.clone()));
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
    let program = roster.current(&link.program);
    let read = reads_as(roster, &program);
    let source = match (read, link.tail.as_slice()) {
        (Some(ArtifactKind::File), tail) if !tail.is_empty() => in_files(tail, folder.is_some())?,
        (Some(ArtifactKind::Blob), [hex]) if folder.is_none() => {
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

fn in_files(tail: &[String], folder: bool) -> Option<Source> {
    let path = |segments: &[String]| format!("/{}", segments.join("/"));
    let zipped = tail
        .iter()
        .position(|segment| segment.to_ascii_lowercase().ends_with(".zip"));
    let Some(at) = zipped else {
        return (!folder).then(|| Source::File(path(tail)));
    };
    let (zip_path, inside) = tail.split_at(at + 1);
    let named = inside.join("/");
    let member = match (folder, inside.is_empty()) {
        (false, true) => return Some(Source::File(path(tail))),
        (false, false) => named,
        (true, true) => "index.html".to_owned(),
        (true, false) => format!("{named}/index.html"),
    };
    Some(Source::Member {
        zip_path: path(zip_path),
        member,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArtifactKind {
    File,
    Blob,
}

fn roster_on(chain: &ducklink::ChainId) -> crate::runtime::Roster {
    let chain = chain.to_string();
    crate::runtime::networks()
        .into_iter()
        .find(|network| network.connection.lock().expect("views rpc").chain == chain)
        .map(|network| network.roster.clone())
        .unwrap_or_default()
}

fn reads_as(roster: &crate::runtime::Roster, program: &str) -> Option<ArtifactKind> {
    let program = roster.current(program);
    let blobs = roster
        .roles()
        .and_then(|roles| roles.bound(abi::role::BLOBS).ok().cloned())
        .unwrap_or_else(|| "blobs".to_owned());
    let files = roster.serves_files(&program);
    let blobs = program == roster.current(&blobs);
    match (files, blobs) {
        (true, _) => Some(ArtifactKind::File),
        (_, true) => Some(ArtifactKind::Blob),
        _ => None,
    }
}

const FILES_ASKED: &[&str] = &["Stat", "List"];

const FILES_ANSWERED: &[&str] = &["Stat", "Listing"];

pub fn reads_files(section: &[u8]) -> bool {
    use program::schema::diff::{Change, Direction, agrees};
    let Ok(declared) = abi::decode::<borsh::schema::BorshSchemaContainer>(section) else {
        return false;
    };
    let Some(roots) = program::schema::roots(&declared) else {
        return false;
    };
    let asked = borsh::schema::BorshSchemaContainer::for_type::<files::Query>();
    let answered = borsh::schema::BorshSchemaContainer::for_type::<files::Reply>();
    let sent = agrees(
        &asked,
        asked.declaration(),
        &declared,
        roots.query,
        FILES_ASKED,
        Direction::Sends,
    );
    let read = agrees(
        &answered,
        answered.declaration(),
        &declared,
        roots.reply,
        FILES_ANSWERED,
        Direction::Reads,
    );
    sent.iter()
        .chain(&read)
        .all(|difference| difference.change != Change::Breaking)
}

#[cfg(any(test, feature = "test-support"))]
pub fn files_declared_for_test() -> Vec<u8> {
    abi::encode(&borsh::schema::BorshSchemaContainer::for_type::<
        program::schema::Interface<u8, files::Query, files::Reply, ()>,
    >())
}

pub fn serves(address: &str) -> bool {
    source(address).is_some()
}

fn said(status: u16, words: Phrase) -> Read {
    let words = words.of(crate::contract::os().tongue());
    Read {
        status,
        mime: "text/plain; charset=utf-8".to_owned(),
        body: words.as_bytes().to_vec(),
        location: None,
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

fn on_network(chain: &ducklink::ChainId) -> Result<Node, (u16, Phrase)> {
    let chain = chain.to_string();
    let mut on = Vec::new();
    for network in crate::runtime::networks() {
        let connection = network.connection.lock().expect("views rpc").clone();
        let Some(client) = connection.client else {
            continue;
        };
        if connection.chain == chain {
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
        true => Err((
            502,
            phrase(
                "The app is on no network.",
                "앱이 접속한 네트워크가 없습니다.",
            ),
        )),
        false => {
            let on = on.join(", ");
            Err((
                404,
                phrase(
                    format!("The app is on {on}, not {chain}."),
                    format!("앱은 {chain}이(가) 아니라 {on}에 있습니다."),
                ),
            ))
        }
    }
}

async fn ask(node: &Node, program: &str, query: files::Query) -> Result<files::Reply, Asked> {
    let answer = (node.client)
        .query(
            crate::backend::Layer::Confirmed,
            &*node.signer(),
            node.network.as_bytes(),
            program,
            abi::encode(&query),
        )
        .await?;
    abi::decode(&answer).map_err(|refusal| Asked::Node(noded_client::Error::Decode(refusal)))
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
        false => said(502, asked.said()),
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

fn misanswered(node_said: &str) -> Phrase {
    phrase(
        format!("Files answered {node_said} in a shape this app does not read."),
        format!("Files가 {node_said}에 이 앱이 읽지 못하는 형태로 답했습니다."),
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

async fn object_of<Asking>(
    ask: &impl Fn(files::Query) -> Asking,
    path: &str,
) -> Result<abi::BlobId, Read>
where
    Asking: std::future::Future<Output = Result<files::Reply, Asked>>,
{
    let stat = files::Query::Stat {
        path: path.to_owned(),
        at: None,
    };
    match ask(stat).await {
        Ok(files::Reply::Stat { entry, .. }) => match entry.map(|entry| entry.node) {
            Some(files::Node::File { file, .. }) => Ok(file),
            Some(_) => Err(said(
                404,
                phrase(
                    format!("{path} is a folder."),
                    format!("{path}은(는) 폴더입니다."),
                ),
            )),
            None => Err(no_file(path)),
        },
        Ok(_) => Err(said(502, misanswered("Stat"))),
        Err(asked) => Err(failed(asked)),
    }
}

struct Piece {
    chunk: abi::BlobId,
    within: u64,
    take: u64,
}

fn pieces(object: &files::FileObj, offset: u64, len: u64) -> Result<Vec<Piece>, Read> {
    let end = offset.saturating_add(len).min(object.size);
    let mut pieces = Vec::new();
    let mut at = offset;
    while at < end {
        let index = at / files::CHUNK_SIZE;
        let within = at % files::CHUNK_SIZE;
        let take = (end - at).min(files::CHUNK_SIZE - within);
        let held = usize::try_from(index).ok();
        let Some(chunk) = held.and_then(|index| object.chunks.get(index).copied()) else {
            let lacks = phrase(
                format!("The file lacks chunk {index}."),
                format!("파일에 조각 {index}이(가) 없습니다."),
            );
            return Err(said(502, lacks));
        };
        pieces.push(Piece {
            chunk,
            within,
            take,
        });
        at += take;
    }
    Ok(pieces)
}

async fn object_bytes<Kepting>(
    blobs: &impl Fn(Vec<abi::BlobId>) -> Kepting,
    file: abi::BlobId,
    offset: u64,
    len: u64,
) -> Result<(u64, Vec<u8>), Read>
where
    Kepting: std::future::Future<Output = Vec<(abi::BlobId, Kept)>>,
{
    let object = one(blobs, file).await?;
    let object: files::FileObj = abi::decode(&object[..]).map_err(|refusal| {
        let id = abi::hex(file.digest());
        said(
            502,
            phrase(
                format!("File object {id} does not read: {}", refusal.sentence),
                format!("파일 객체 {id}을(를) 읽지 못했습니다: {}", refusal.sentence),
            ),
        )
    })?;
    let pieces = pieces(&object, offset, len)?;
    let spanned: std::collections::BTreeSet<_> = pieces.iter().map(|piece| piece.chunk).collect();
    let chunks: std::collections::BTreeMap<_, _> =
        (blobs(spanned.into_iter().collect()).await.into_iter()).collect();
    let mut body = Vec::new();
    for piece in pieces {
        let chunk = match chunks.get(&piece.chunk) {
            Some(Ok(chunk)) => chunk,
            Some(Err(fetch)) => return Err(unread(&piece.chunk, fetch)),
            None => return Err(not_read(&piece.chunk)),
        };
        let span = usize::try_from(piece.within)
            .ok()
            .zip(usize::try_from(piece.within + piece.take).ok());
        let Some(bytes) = span.and_then(|(from, to)| chunk.get(from..to)) else {
            let id = abi::hex(piece.chunk.digest());
            return Err(said(
                502,
                phrase(
                    format!("Blob {id} is shorter than its file says."),
                    format!("블롭 {id}이(가) 파일에 적힌 길이보다 짧습니다."),
                ),
            ));
        };
        body.extend_from_slice(bytes);
    }
    Ok((object.size, body))
}

async fn file_read<Asking, Kepting>(
    ask: &impl Fn(files::Query) -> Asking,
    blobs: &impl Fn(Vec<abi::BlobId>) -> Kepting,
    path: &str,
) -> Read
where
    Asking: std::future::Future<Output = Result<files::Reply, Asked>>,
    Kepting: std::future::Future<Output = Vec<(abi::BlobId, Kept)>>,
{
    let read = match object_of(ask, path).await {
        Ok(file) => object_bytes(blobs, file, 0, u64::MAX).await,
        Err(read) => Err(read),
    };
    match read {
        Ok((_, body)) => Read {
            status: 200,
            mime: mime(path).to_owned(),
            body,
            location: None,
        },
        Err(read) => read,
    }
}

async fn member_read<Asking, Kepting>(
    ask: &impl Fn(files::Query) -> Asking,
    blobs: &impl Fn(Vec<abi::BlobId>) -> Kepting,
    key: ShownKey,
    member: &str,
    most: u64,
) -> Read
where
    Asking: std::future::Future<Output = Result<files::Reply, Asked>>,
    Kepting: std::future::Future<Output = Vec<(abi::BlobId, Kept)>>,
{
    let zip_path = key.1.clone();
    let stat = files::Query::Stat {
        path: zip_path.clone(),
        at: None,
    };
    let entry = match ask(stat).await {
        Ok(files::Reply::Stat { entry, .. }) => entry,
        Ok(_) => return said(502, misanswered("Stat")),
        Err(asked) => return failed(asked),
    };
    let file = match entry.map(|entry| entry.node) {
        Some(files::Node::File { file, .. }) => file,
        Some(_) => return file_read(ask, blobs, &format!("{zip_path}/{member}")).await,
        None => return no_file(&zip_path),
    };
    let archive = match unpacked(&key, &file) {
        Some(archive) => archive,
        None => {
            let unpacking = match object_bytes(blobs, file, 0, u64::MAX).await {
                Ok((_, bytes)) => unpack(bytes, &zip_path),
                Err(read) => return read,
            };
            match unpacking {
                Ok(archive) => {
                    keep(&key, file, &archive);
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

pub async fn read(address: String) -> Read {
    let Some(Located {
        chain,
        program,
        source,
    }) = source(&address)
    else {
        let names_none = phrase(
            format!("{address} names no file or blob."),
            format!("{address}은(는) 파일이나 블롭의 주소가 아닙니다."),
        );
        return said(404, names_none);
    };
    let node = match on_network(&chain) {
        Ok(node) => node,
        Err((status, words)) => return said(status, words),
    };
    let (node, program) = (&node, program.as_str());
    let asking = move |query: files::Query| ask(node, program, query);
    let blobs = move |ids: Vec<abi::BlobId>| kept(node, ids);
    match source {
        Source::File(path) => file_read(&asking, &blobs, &path).await,
        Source::Member { zip_path, member } => {
            let most = crate::backend::view_bytes();
            let key = (chain.to_string(), zip_path);
            member_read(&asking, &blobs, key, &member, most).await
        }
        Source::Blob(id) => match one(&blobs, id).await {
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
        Err((status, words)) => return sliced(said(status, words), 0, u64::MAX),
    };
    let (node, program) = (&node, program.as_str());
    let asking = move |query: files::Query| ask(node, program, query);
    let blobs = move |ids: Vec<abi::BlobId>| kept(node, ids);
    ranged(&asking, &blobs, &path, offset, limit).await
}

async fn ranged<Asking, Kepting>(
    ask: &impl Fn(files::Query) -> Asking,
    blobs: &impl Fn(Vec<abi::BlobId>) -> Kepting,
    path: &str,
    offset: u64,
    limit: u64,
) -> Ranged
where
    Asking: std::future::Future<Output = Result<files::Reply, Asked>>,
    Kepting: std::future::Future<Output = Vec<(abi::BlobId, Kept)>>,
{
    let read = match object_of(ask, path).await {
        Ok(file) => object_bytes(blobs, file, offset, limit).await,
        Err(read) => Err(read),
    };
    match read {
        Ok((size, body)) => {
            let end = offset.min(size) + body.len() as u64;
            Ranged {
                status: 200,
                mime: mime(path).to_owned(),
                total: Some(size),
                body,
                next: (end < size).then_some(end),
            }
        }
        Err(read) => sliced(read, 0, u64::MAX),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub link: String,
    pub name: String,
    pub folder: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listed {
    pub entries: Vec<Entry>,
    pub next: Option<Vec<u8>>,
}

pub async fn list(folder: String, after: Option<Vec<u8>>) -> Result<Listed, Phrase> {
    let Ok(link) = ducklink::Link::parse(&folder) else {
        return Err(phrase(
            format!("{folder} is not a ducktape link."),
            format!("{folder}은(는) ducktape 링크가 아닙니다."),
        ));
    };
    let roster = roster_on(&link.chain);
    let program = roster.current(&link.program);
    let in_files = reads_as(&roster, &program) == Some(ArtifactKind::File);
    if !in_files {
        return Err(phrase(
            format!("{folder} names no folder of files."),
            format!("{folder}은(는) 파일 폴더의 주소가 아닙니다."),
        ));
    }
    let node = on_network(&link.chain).map_err(|(_, words)| words)?;
    let query = files::Query::List {
        path: format!("/{}", link.tail.join("/")),
        at: None,
        page: files::PageRequest { after, limit: None },
    };
    match ask(&node, &program, query).await {
        Ok(files::Reply::Listing { entries, .. }) => Ok(Listed {
            entries: entries
                .items
                .into_iter()
                .filter_map(|entry| entry_in(&link, entry))
                .collect(),
            next: entries.next,
        }),
        Ok(_) => Err(misanswered("List")),
        Err(asked) => Err(asked.said()),
    }
}

fn entry_in(folder: &ducklink::Link, entry: files::EntryInfo) -> Option<Entry> {
    let tail: Vec<String> = entry
        .path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect();
    let name = tail.last()?.clone();
    let link = ducklink::Link::new(folder.chain.clone(), &folder.program, tail).ok()?;
    Some(Entry {
        link: link.to_string(),
        name,
        folder: matches!(entry.node, files::Node::Dir { .. }),
    })
}

pub fn folder(address: &str) -> Option<String> {
    let Located { chain, source, .. } = source(address)?;
    let path = match source {
        Source::File(path) => path,
        Source::Member { zip_path, .. } => zip_path,
        Source::Blob(_) => return None,
    };
    let written = address.split(['?', '#']).next().unwrap_or_default();
    let link = ducklink::Link::parse(written.trim_end_matches('/')).ok()?;
    let mut tail: Vec<String> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect();
    tail.pop()?;
    ducklink::Link::new(chain, &link.program, tail)
        .ok()
        .map(|folder| folder.to_string())
}

pub fn spawn_list(
    folder: String,
    after: Option<Vec<u8>>,
    answer: impl FnOnce(Result<Listed, Phrase>) + Send + 'static,
) {
    rt::task::spawn(async move { answer(list(folder, after).await) });
}

async fn file_at(node: &Node, program: &str, path: &str) -> Option<abi::BlobId> {
    let query = files::Query::Stat {
        path: path.to_owned(),
        at: None,
    };
    match ask(node, program, query).await {
        Ok(files::Reply::Stat {
            entry: Some(entry), ..
        }) => match entry.node {
            files::Node::File { file, .. } => Some(file),
            _ => None,
        },
        _ => None,
    }
}

pub fn follow(address: &str) -> Option<(Following, mpsc::UnboundedReceiver<()>)> {
    let Located {
        chain,
        program,
        source,
    } = source(address)?;
    let path = match source {
        Source::File(path) => path,
        Source::Member { zip_path, .. } => zip_path,
        Source::Blob(_) => return None,
    };
    let node = on_network(&chain).ok()?;
    let (changed, heard) = mpsc::unbounded();
    let joined = node.clone();
    let feed = program.clone();
    let join = move || {
        Box::pin(futures::stream::unfold(
            changes_feed(&joined.client, &feed, Hears::Every),
            |(feed, slot)| async move {
                let _ = slot.take().await;
                Some(((), (feed, slot)))
            },
        ))
    };
    let stat = move || {
        let (node, program, path) = (node.clone(), program.clone(), path.clone());
        async move { file_at(&node, &program, &path).await }
    };
    let task = rt::task::spawn(watched(super::super::in_front(), join, stat, changed));
    Some((Following(task), heard))
}

async fn watched<Writes, Stat>(
    mut front: tokio::sync::watch::Receiver<bool>,
    mut join: impl FnMut() -> Writes,
    mut stat: impl FnMut() -> Stat,
    changed: mpsc::UnboundedSender<()>,
) where
    Writes: futures::Stream<Item = ()> + Unpin,
    Stat: std::future::Future<Output = Option<abi::BlobId>>,
{
    use futures::StreamExt as _;
    let mut shown = stat().await;
    let mut back = false;
    loop {
        while !*front.borrow() {
            back = true;
            if front.changed().await.is_err() {
                return;
            }
        }
        let mut writes = join();
        loop {
            if !std::mem::take(&mut back) {
                tokio::select! {
                    written = writes.next() => if written.is_none() {
                        return;
                    },
                    moved = front.changed() => match moved {
                        Ok(()) if !*front.borrow() => break,
                        Ok(()) => continue,
                        Err(_) => return,
                    },
                }
            }
            let now = stat().await;
            if now != shown {
                shown = now;
                if changed.unbounded_send(()).is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::StreamExt as _;
    use std::sync::atomic::{AtomicU8, Ordering};

    #[tokio::test]
    async fn a_file_written_in_front_or_while_away_reloads_its_page() {
        let (front, in_front) = tokio::sync::watch::channel(true);
        let version = std::sync::Arc::new(AtomicU8::new(1));
        let (joins, mut joined) = mpsc::unbounded();
        let join = move || {
            let (write, mut writes) = tokio::sync::mpsc::unbounded_channel::<()>();
            joins
                .unbounded_send(write)
                .expect("the test hears each join");
            Box::pin(futures::stream::poll_fn(move |cx| writes.poll_recv(cx)))
        };
        let stat = {
            let version = version.clone();
            move || {
                let now = version.load(Ordering::SeqCst);
                async move { Some(abi::BlobId::Sha256([now; 32])) }
            }
        };
        let (changed, mut heard) = mpsc::unbounded();
        let watching = tokio::spawn(watched(in_front, join, stat, changed));
        let first = joined.next().await.expect("it joins the feed in front");
        version.store(2, Ordering::SeqCst);
        first.send(()).expect("the follower holds the feed");
        assert_eq!(heard.next().await, Some(()), "a write in front reloads it");
        front.send(false).expect("the follower watches the front");
        first.closed().await;
        version.store(3, Ordering::SeqCst);
        front.send(true).expect("the follower watches the front");
        drop(joined.next().await.expect("it joins again in front"));
        assert_eq!(
            heard.next().await,
            Some(()),
            "a file written while away reloads it on coming back"
        );
        assert_eq!(heard.next().await, None);
        watching.await.expect("the follower ends");
    }

    #[tokio::test]
    async fn a_removed_file_reloads_its_page() {
        let (_front, in_front) = tokio::sync::watch::channel(true);
        let there = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (joins, mut joined) = mpsc::unbounded();
        let join = move || {
            let (write, mut writes) = tokio::sync::mpsc::unbounded_channel::<()>();
            joins
                .unbounded_send(write)
                .expect("the test hears each join");
            Box::pin(futures::stream::poll_fn(move |cx| writes.poll_recv(cx)))
        };
        let stat = {
            let there = there.clone();
            move || {
                let file = there
                    .load(Ordering::SeqCst)
                    .then_some(abi::BlobId::Sha256([1; 32]));
                async move { file }
            }
        };
        let (changed, mut heard) = mpsc::unbounded();
        let watching = tokio::spawn(watched(in_front, join, stat, changed));
        let feed = joined.next().await.expect("it joins the feed in front");
        there.store(false, Ordering::SeqCst);
        feed.send(()).expect("the follower holds the feed");
        assert_eq!(
            heard.next().await,
            Some(()),
            "a removed file reloads its page, which its read then answers 404"
        );
        drop(feed);
        assert_eq!(heard.next().await, None);
        watching.await.expect("the follower ends");
    }
}

#[cfg(test)]
mod list_tests {
    use super::*;

    fn info(path: &str, node: files::Node) -> files::EntryInfo {
        files::EntryInfo {
            path: path.to_owned(),
            node,
            meta: Default::default(),
        }
    }

    #[test]
    fn an_entry_is_named_and_linked_on_its_folders_chain_and_program() {
        let folder = ducklink::Link::parse("duck://duckpond-725bcad1/files/shared/design").unwrap();
        let dir = files::Node::Dir {
            entries: 3,
            tree: abi::BlobId::Sha256([0; 32]),
        };
        let file = files::Node::File {
            exec: false,
            file: abi::BlobId::Sha256([0; 32]),
            size: 10,
        };
        assert_eq!(
            entry_in(&folder, info("/shared/design/app", dir)),
            Some(Entry {
                link: "duck://duckpond-725bcad1/files/shared/design/app".into(),
                name: "app".into(),
                folder: true,
            })
        );
        assert_eq!(
            entry_in(&folder, info("/shared/design/chat.html", file)),
            Some(Entry {
                link: "duck://duckpond-725bcad1/files/shared/design/chat.html".into(),
                name: "chat.html".into(),
                folder: false,
            })
        );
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

    const OBJECT: abi::BlobId = abi::BlobId::Sha256([6; 32]);

    fn stat_of(
        size: u64,
    ) -> impl Fn(files::Query) -> std::future::Ready<Result<files::Reply, Asked>> {
        move |query: files::Query| {
            std::future::ready(match query {
                files::Query::Stat { path, .. } => Ok(files::Reply::Stat {
                    snapshot: Some(abi::BlobId::Sha256([5; 32])),
                    entry: Some(files::EntryInfo {
                        path,
                        node: files::Node::File {
                            file: OBJECT,
                            size,
                            exec: false,
                        },
                        meta: Default::default(),
                    }),
                }),
                query => {
                    panic!("a file's bytes are read by their blobs, never by files: {query:?}")
                }
            })
        }
    }

    fn blobs_of(
        chunks: Vec<Vec<u8>>,
        reads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) -> impl Fn(Vec<abi::BlobId>) -> std::future::Ready<Vec<(abi::BlobId, Kept)>> {
        let ids: Vec<_> = (0..chunks.len())
            .map(|at| abi::BlobId::Sha256([7 + at as u8; 32]))
            .collect();
        let object = files::FileObj {
            size: chunks.iter().map(|chunk| chunk.len() as u64).sum(),
            chunks: ids.clone(),
            meta: Default::default(),
        };
        let held: std::collections::BTreeMap<_, _> = (ids.into_iter().zip(chunks))
            .chain([(OBJECT, abi::encode(&object))])
            .collect();
        move |asked: Vec<abi::BlobId>| {
            if asked.contains(&OBJECT) {
                reads.fetch_add(1, Ordering::SeqCst);
            }
            let read = asked.into_iter().map(|id| {
                let kept = held.get(&id).cloned().map(Into::into);
                (id, kept.ok_or(crate::backend::blobs::Fetch::NotHeld))
            });
            std::future::ready(read.collect())
        }
    }

    #[tokio::test]
    async fn a_file_is_read_by_its_blobs_and_a_range_is_sliced_across_its_chunks() {
        let chunk = files::CHUNK_SIZE;
        let size = chunk + 10;
        let chunks = vec![vec![1; chunk as usize], vec![2; 10]];
        let (ask, blobs) = (stat_of(size), blobs_of(chunks, std::sync::Arc::default()));
        let read = ranged(&ask, &blobs, "/shared/plan.png", chunk - 3, 6).await;
        assert_eq!(
            (read.status, read.body, read.total, read.next),
            (200, vec![1, 1, 1, 2, 2, 2], Some(size), Some(chunk + 3))
        );
        let last = ranged(&ask, &blobs, "/shared/plan.png", size - 4, 100).await;
        assert_eq!((last.body, last.next), (vec![2; 4], None));
        let whole = file_read(&ask, &blobs, "/shared/plan.png").await;
        assert_eq!((whole.status, whole.body.len() as u64), (200, size));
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
        let zip = site();
        let ask = stat_of(zip.len() as u64);
        let blobs = blobs_of(vec![zip], std::sync::Arc::clone(&reads));
        let _shown = showing(key.clone());
        for member in ["index.html", "assets/app.js", "docs/index.html"] {
            let read = member_read(&ask, &blobs, key.clone(), member, u64::MAX).await;
            assert_eq!(read.status, 200, "{member}");
        }
        assert_eq!(
            reads.load(Ordering::SeqCst),
            1,
            "one whole read serves every member while a page shows the zip"
        );
    }

    #[tokio::test]
    async fn a_removed_zip_or_file_answers_404() {
        let ask = |query: files::Query| {
            std::future::ready(match query {
                files::Query::Stat { .. } => Ok(files::Reply::Stat {
                    snapshot: Some(abi::BlobId::Sha256([5; 32])),
                    entry: None,
                }),
                query => panic!("unexpected files query: {query:?}"),
            })
        };
        let blobs = |ids: Vec<abi::BlobId>| -> std::future::Ready<Vec<(abi::BlobId, Kept)>> {
            panic!("no file is there to read: {ids:?}")
        };
        let key = ("zip-removed".to_owned(), "/shared/site.zip".to_owned());
        assert_eq!(
            member_read(&ask, &blobs, key, "index.html", u64::MAX)
                .await
                .status,
            404
        );
        assert_eq!(
            file_read(&ask, &blobs, "/shared/plan.html").await.status,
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
        let member = |zip_path: &str, member: &str| {
            Some(Source::Member {
                zip_path: zip_path.into(),
                member: member.into(),
            })
        };
        let file = |path: &str| Some(Source::File(path.into()));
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
        let first = || abi::BlobId::Sha256([1; 32]);
        let second = || abi::BlobId::Sha256([2; 32]);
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
    use borsh::schema::BorshSchemaContainer;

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
        abi::encode(&BorshSchemaContainer::for_type::<
            program::schema::Interface<u8, Q, R, ()>,
        >())
    }

    fn files() -> Vec<u8> {
        files_declared_for_test()
    }

    pub(super) fn duckpond() -> crate::runtime::Roster {
        let roster = crate::runtime::Roster::default();
        roster.renamed(vec![
            ("files".into(), "ducktape-industries/files".into()),
            ("chat".into(), "ducktape-industries/chat".into()),
        ]);
        roster.declares_for_test("ducktape-industries/files", &files());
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
        Some((program.to_owned(), Source::File(path.to_owned())))
    }

    fn read(address: &str, roster: &crate::runtime::Roster) -> Option<(String, Source)> {
        located(address, roster).map(|located| (located.program, located.source))
    }

    #[test]
    fn a_program_serves_files_when_its_code_declares_what_a_file_link_asks_and_reads() {
        assert!(reads_files(&files()));
        assert!(reads_files(DACHSHUND_FILES));
        assert!(!reads_files(&declared::<Rooms, Answers>()));
        assert!(!reads_files(&declared::<files::Query, Answers>()));
        assert!(!reads_files(&declared::<Rooms, files::Reply>()));
        assert!(!reads_files(b"no schema"));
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
    fn a_program_named_files_whose_code_declares_no_files_reads_no_file_links() {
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
