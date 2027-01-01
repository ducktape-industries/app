//! A seat's view pictures. A frame brings a picture's bytes once and
//! later frames name it by hash, so the bytes outlive the frame and the
//! native tree that drew them. The store holds each picture's bytes once
//! (an `Arc`), takes them out of the tree it receives, and hands every tree
//! the seat draws the same bytes to resolve hashes through
//! (`render::PictureBytes`).
//!
//! The store is bounded by the device's picture memory setting
//! (`backend::memory_bounds`), each picture charged its bytes and its entry.
//! Past it the store keeps what the current tree names, in tree order, while
//! it fits, and evicts the rest. The view names a picture by hash alone once it has
//! sent it, so an evicted picture could never come back unasked: an
//! eviction owes the view `Event::Resync`, which makes it forget what it
//! sent and send every picture it draws again.

use ducktape_locale::Phrase;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use view_wire as wire;

use super::unseal::Unsealing;
use crate::backend::blobs::{Blob, Fetch};

/// A seat's picture bytes by content hash, each held once: the seat's
/// store (this module) owns and evicts them, and hands every tree it draws
/// this map to resolve the hashes it names (`render::pictures`).
#[derive(Clone, Default)]
pub struct PictureBytes {
    pub raster: HashMap<u64, Arc<wire::ImageData>>,
    pub vector: HashMap<u64, Vector>,
}

pub type Checked = Result<(), Phrase>;

pub type Read = futures::future::BoxFuture<'static, Result<Vec<u8>, Phrase>>;

/// Each blob's body a stream read hands over, in order, as it lands.
pub type Each = Box<dyn FnMut(Vec<u8>) + Send>;

/// How a stream read ended: every blob handed over, or why not.
pub type Ended = Box<dyn FnOnce(Result<(), Phrase>) + Send>;

/// A stream read's task, stopped when dropped.
pub struct Streaming(rt::task::Task);

impl Drop for Streaming {
    fn drop(&mut self) {
        self.0.abort();
    }
}

type Stream = dyn Fn(Vec<abi::BlobId>, Each, Ended) -> Streaming + Send + Sync;

/// Whose pictures a reader reads: the network the app holds, and the program whose view names them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Origin {
    pub network: u64,
    pub program: &'static str,
}

pub(crate) fn kept_picture(digest: [u8; 32]) -> Read {
    answered(async move {
        let id = abi::BlobId::Sha256(digest);
        picture_within(crate::backend::blobs::already_kept(&id).await)
    })
}

pub(crate) fn picture_of(network: &Arc<super::Network>, digest: [u8; 32]) -> Read {
    use crate::backend::blobs::{already_kept, kept_bytes};
    let on = super::roster::On::of(network);
    answered(async move {
        let id = abi::BlobId::Sha256(digest);
        let read = on.asked(|client| async move {
            match client {
                Some(client) => kept_bytes(&client, &id).await.map(|(body, _)| body),
                None => already_kept(&id).await.map_err(|fetch| match fetch {
                    Fetch::NotHeld => Fetch::Unreachable(noded_client::words::no_node()),
                    fetch => fetch,
                }),
            }
        });
        picture_within(read.await)
    })
}

fn picture_within(read: Result<Blob, Fetch>) -> Result<Vec<u8>, Phrase> {
    let bytes = read.map_err(|fetch| fetch.said())?;
    joined_within(&[bytes], crate::backend::memory_bounds().picture_bytes)
}

#[derive(Clone)]
pub struct PictureReader {
    read: Arc<dyn Fn(Vec<abi::BlobId>) -> Read + Send + Sync>,
    stream: Arc<Stream>,
    origin: Origin,
    unsealing: Unsealing,
}

impl PictureReader {
    pub fn on(network: &Arc<super::Network>, program: &'static str, unsealing: Unsealing) -> Self {
        let on = super::roster::On::of(network);
        let streaming = (on.clone(), unsealing.clone());
        let reading = (on, unsealing.clone());
        Self {
            read: Arc::new(move |ids| {
                let (on, unsealing) = reading.clone();
                answered(async move { read_blobs(on, unsealing, ids).await })
            }),
            stream: Arc::new(move |ids, each, end| {
                let (on, unsealing) = streaming.clone();
                Streaming(rt::task::spawn(async move {
                    end(stream_blobs(on, unsealing, ids, each).await)
                }))
            }),
            origin: Origin {
                network: network.id,
                program,
            },
            unsealing,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn of(read: impl Fn(Vec<abi::BlobId>) -> Read + Send + Sync + 'static) -> Self {
        let read: Arc<dyn Fn(Vec<abi::BlobId>) -> Read + Send + Sync> = Arc::new(read);
        let reads = read.clone();
        Self {
            read,
            origin: Origin::default(),
            unsealing: Unsealing::default(),
            stream: Arc::new(move |ids, mut each, end| {
                let reads = reads.clone();
                Streaming(rt::task::spawn(async move {
                    let streamed: Result<(), Phrase> = async {
                        for id in ids {
                            each(reads(vec![id]).await?);
                        }
                        Ok(())
                    }
                    .await;
                    end(streamed)
                }))
            }),
        }
    }

    #[cfg(test)]
    pub fn opening(self, file: wire::methods::Unseal) -> Self {
        self.unsealing.takes(file);
        self
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    /// The program a picture of these blobs is opened for (`blob.unseal`), no other's to see, and how many keys its
    /// views named them with. None for one every view reads alike.
    pub fn opened_for(&self, ids: &[String]) -> Option<(&'static str, usize)> {
        let keys = self
            .unsealing
            .keys_of(ids.iter().filter_map(|id| blob_id(id)));
        (keys > 0).then_some((self.origin.program, keys))
    }

    pub fn read(&self, ids: Vec<abi::BlobId>) -> Read {
        (self.read)(ids)
    }

    /// The blobs `ids` read in one stream, each body handed to `each` as it lands, then `end`;
    /// dropping the answer stops it.
    pub fn stream(&self, ids: Vec<abi::BlobId>, each: Each, end: Ended) -> Streaming {
        (self.stream)(ids, each, end)
    }
}

pub(super) fn answered<T: Send + 'static>(
    work: impl std::future::Future<Output = Result<T, Phrase>> + rt::MaybeSend + 'static,
) -> futures::future::BoxFuture<'static, Result<T, Phrase>> {
    let (mut tell, heard) = futures::channel::oneshot::channel();
    rt::task::spawn(async move {
        let answer = tokio::select! {
            answer = work => answer,
            () = tell.cancellation() => return,
        };
        let _ = tell.send(answer);
    });
    Box::pin(async move {
        heard
            .await
            .unwrap_or(Err(phrase!(read_stopped_before_it_answered)))
    })
}

pub fn blob_id(id: &str) -> Option<abi::BlobId> {
    let digest = noded_client::hex::hex_decode(id.strip_prefix("sha256:")?).ok()?;
    Some(abi::BlobId::Sha256(digest.try_into().ok()?))
}

/// One asked blob's place in a read, in the order it was asked.
enum Slot {
    /// Not answered yet.
    Waiting,
    /// Answered, not handed on yet.
    Landed(Result<Blob, Fetch>),
    /// Handed on.
    Handed,
}

fn land(ids: &[abi::BlobId], slots: &mut [Slot], id: abi::BlobId, answer: Result<Blob, Fetch>) {
    let waiting = (ids.iter().zip(slots.iter_mut()))
        .find(|(asked, slot)| **asked == id && matches!(slot, Slot::Waiting))
        .map(|(_, slot)| slot);
    if let Some(slot) = waiting {
        *slot = Slot::Landed(answer);
    }
}

fn next_landed(slots: &mut [Slot], at: usize) -> Option<Result<Blob, Fetch>> {
    let slot = slots.get_mut(at)?;
    match std::mem::replace(slot, Slot::Handed) {
        Slot::Landed(answer) => Some(answer),
        unlanded => {
            *slot = unlanded;
            None
        }
    }
}

async fn read_blobs(
    on: super::roster::On,
    unsealing: Unsealing,
    ids: Vec<abi::BlobId>,
) -> Result<Vec<u8>, Phrase> {
    let bodies = on.asked(|client| bodies_of(client, &unsealing, &ids)).await;
    let bodies = bodies.map_err(|fetch| fetch.said())?;
    joined_within(&bodies, crate::backend::memory_bounds().picture_bytes)
}

async fn bodies_of(
    client: Option<crate::backend::RpcClient>,
    unsealing: &Unsealing,
    ids: &[abi::BlobId],
) -> Result<Vec<Blob>, Fetch> {
    let client = client.ok_or_else(|| Fetch::Unreachable(noded_client::words::no_node()))?;
    let mut slots: Vec<Slot> = ids.iter().map(|_| Slot::Waiting).collect();
    (unsealing.read_each(&client, ids, |id, answer| {
        land(ids, &mut slots, id, answer);
    }))
    .await;
    (slots.into_iter())
        .map(|slot| match slot {
            Slot::Landed(answer) => answer,
            Slot::Waiting | Slot::Handed => Err(Fetch::NotHeld),
        })
        .collect()
}

fn joined_within<B: std::ops::Deref<Target = [u8]>>(
    bodies: &[B],
    budget: u64,
) -> Result<Vec<u8>, Phrase> {
    let whole: u64 = bodies.iter().map(|body| body.len() as u64).sum();
    if whole > budget {
        return Err(phrase!(it_is_larger_than_picture));
    }
    Ok(bodies
        .iter()
        .flat_map(|body| body.iter().copied())
        .collect())
}

/// What a stream read has handed on, and to whom the next goes.
struct Handing {
    handed: usize,
    each: Each,
}

/// The blobs `ids`, each handed on in its place as it lands. As a picture is, they are asked for again each time the
/// network is reached after its node could not be: a film is read for as long as it plays, on a phone that goes from
/// one connection to another meanwhile. What was handed on is not asked for twice.
async fn stream_blobs(
    on: super::roster::On,
    unsealing: Unsealing,
    ids: Vec<abi::BlobId>,
    each: Each,
) -> Result<(), Phrase> {
    if ids.is_empty() {
        return Ok(());
    }
    let handing = Mutex::new(Handing { handed: 0, each });
    let streamed = on.asked(|client| stream_the_rest(client, &unsealing, &ids, &handing));
    streamed.await.map_err(|fetch| fetch.said())
}

async fn stream_the_rest(
    client: Option<crate::backend::RpcClient>,
    unsealing: &Unsealing,
    ids: &[abi::BlobId],
    handing: &Mutex<Handing>,
) -> Result<(), Fetch> {
    let client = client.ok_or_else(|| Fetch::Unreachable(noded_client::words::no_node()))?;
    let lock = || handing.lock().expect("a stream read");
    let rest = &ids[lock().handed..];
    let mut slots: Vec<Slot> = rest.iter().map(|_| Slot::Waiting).collect();
    let (mut landed, mut failed) = (0, None);
    (unsealing.read_each(&client, rest, |id, answer| {
        land(rest, &mut slots, id, answer);
        while let Some(answer) = next_landed(&mut slots, landed) {
            landed += 1;
            match (answer, &failed) {
                (Ok(body), None) => {
                    let mut handing = lock();
                    (handing.each)(body.to_vec());
                    handing.handed += 1;
                }
                (Err(fetch), None) => failed = Some(fetch),
                (_, Some(_)) => {}
            }
        }
    }))
    .await;
    match failed {
        Some(fetch) => Err(fetch),
        None if landed == rest.len() => Ok(()),
        None => Err(Fetch::NotHeld),
    }
}

#[derive(Clone)]
pub struct Vector {
    pub bytes: Arc<[u8]>,
    pub checked: Arc<OnceLock<Checked>>,
}

impl Vector {
    pub fn new(bytes: Arc<[u8]>) -> Self {
        Self {
            bytes,
            checked: Arc::default(),
        }
    }
}

const ENTRY_BYTES: u64 = std::mem::size_of::<(u64, Arc<wire::ImageData>)>() as u64;

pub(super) fn charge(bytes: u64, pictures: usize) -> u64 {
    bytes.saturating_add((pictures as u64).saturating_mul(ENTRY_BYTES))
}

#[derive(Default)]
pub struct Pictures {
    held: Arc<PictureBytes>,
    bytes: u64,
    evicted: bool,
}

impl Pictures {
    /// The bytes every tree the seat draws resolves its hashes through.
    pub fn held(&self) -> Arc<PictureBytes> {
        self.held.clone()
    }

    /// Every byte held.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Takes a frame's bytes out of the node it brought, which names them by hash from here on.
    pub fn take(&mut self, arriving: &mut wire::Node) {
        self.join(bytes_of(arriving));
    }

    pub(super) fn carry(&mut self, fresh: Pictures) {
        self.join(Arc::unwrap_or_clone(fresh.held));
    }

    fn join(&mut self, fresh: PictureBytes) {
        let held = &self.held;
        let raster: Vec<_> = (fresh.raster.into_iter())
            .filter(|(hash, _)| !held.raster.contains_key(hash))
            .collect();
        let vector: Vec<_> = (fresh.vector.into_iter())
            .filter(|(hash, _)| !held.vector.contains_key(hash))
            .collect();
        if raster.is_empty() && vector.is_empty() {
            return;
        }
        let held = Arc::make_mut(&mut self.held);
        for (hash, data) in raster {
            self.bytes += data.byte_len() as u64;
            held.raster.insert(hash, data);
        }
        for (hash, bytes) in vector {
            self.bytes += bytes.bytes.len() as u64;
            held.vector.insert(hash, bytes);
        }
    }

    /// Past the budget, keeps what `tree` names, as far as it fits; says whether it evicted.
    pub(super) fn hold(&mut self, tree: Option<&Arc<wire::Held>>, program: &str) -> bool {
        let budget = crate::backend::memory_bounds().picture_bytes;
        let count = self.held.raster.len() + self.held.vector.len();
        let within = charge(self.bytes, count) <= budget;
        if within {
            return false;
        }
        let held = &self.held;
        let mut kept = PictureBytes::default();
        let mut bytes = 0;
        let mut keep = |picture| {
            let count = kept.raster.len() + kept.vector.len();
            let fits = |len: usize| charge(bytes + len as u64, count + 1) <= budget;
            match picture {
                Picture::Raster(hash) => {
                    if let Some(data) = held.raster.get(&hash)
                        && !kept.raster.contains_key(&hash)
                        && fits(data.byte_len())
                    {
                        bytes += data.byte_len() as u64;
                        kept.raster.insert(hash, data.clone());
                    }
                }
                Picture::Vector(hash) => {
                    if let Some(data) = held.vector.get(&hash)
                        && !kept.vector.contains_key(&hash)
                        && fits(data.bytes.len())
                    {
                        bytes += data.bytes.len() as u64;
                        kept.vector.insert(hash, data.clone());
                    }
                }
            }
        };
        if let Some(tree) = tree {
            tree.each(&mut |_, node| picture(node).into_iter().for_each(&mut keep));
        }
        if !self.evicted {
            self.evicted = true;
            tracing::warn!(
                target: "ducktape::app",
                program,
                reason = "program_view_pictures_evicted",
                held = self.bytes,
                kept = bytes,
                budget,
                "program view pictures past the seat's budget; evicted, view asked to resend"
            );
        }
        self.held = Arc::new(kept);
        self.bytes = bytes;
        true
    }
}

enum Picture {
    Raster(u64),
    Vector(u64),
}

/// The picture a node names by its hash.
fn picture(node: &wire::Node) -> Option<Picture> {
    match node {
        wire::Node::Image { hash, .. } => Some(Picture::Raster(*hash)),
        wire::Node::Svg {
            source: wire::SvgSource::Data { hash, .. },
            ..
        } => Some(Picture::Vector(*hash)),
        _ => None,
    }
}

fn bytes_of(arriving: &mut wire::Node) -> PictureBytes {
    let mut raster = Vec::new();
    let mut vector = Vec::new();
    arriving.for_each_mut(&mut |node| match node {
        wire::Node::Image { hash, data, .. } => {
            raster.extend(data.take().map(|data| (*hash, data)));
        }
        wire::Node::Svg {
            source: wire::SvgSource::Data { hash, bytes },
            ..
        } => vector.extend(bytes.take().map(|bytes| (*hash, bytes))),
        _ => {}
    });
    PictureBytes {
        raster: (raster.into_iter())
            .map(|(hash, data)| (hash, Arc::new(data)))
            .collect(),
        vector: (vector.into_iter())
            .map(|(hash, bytes)| (hash, Vector::new(Arc::from(bytes))))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::Tongue;

    #[test]
    fn a_picture_no_node_answered_for_is_read_off_the_next_node_the_app_is_on() {
        use crate::runtime::roster::{asked, hanging_up};
        let network = super::super::Network::new();
        let seat = crate::backend::KeySeats::default().of("pictures#1", "pictures");
        let reader = PictureReader::on(&network, "pictures-again", Unsealing::default());
        let reads: [&dyn Fn() -> Read; 2] = [
            &|| reader.read(vec![abi::BlobId::Sha256([0x5b; 32])]),
            &|| picture_of(&network, [0x5c; 32]),
        ];
        for read in reads {
            let (gone, gone_asked) = hanging_up();
            rt::task::handle().block_on(async { network.take(&gone, &seat, false) });
            let reading = read();
            asked(&gone_asked, "the node it is on");
            let (next, next_asked) = hanging_up();
            rt::task::handle().block_on(async { network.take(&next, &seat, false) });
            asked(&next_asked, "the node it moved to");
            drop(reading);
        }
    }

    #[test]
    fn a_logo_asked_for_on_no_node_is_read_off_the_first_the_app_is_on() {
        use crate::runtime::roster::{asked, hanging_up};
        let network = super::super::Network::new();
        let seat = crate::backend::KeySeats::default().of("pictures#1", "pictures");
        let reading = picture_of(&network, [0x5e; 32]);
        let (node, node_asked) = hanging_up();
        rt::task::handle().block_on(async { network.take(&node, &seat, false) });
        asked(&node_asked, "the first node it is on");
        drop(reading);
    }

    /// A node whose answer to a read of blobs breaks off after the first `whole` of them, and the ids it was asked for.
    fn breaking_off(
        blobs: Vec<(abi::BlobId, Vec<u8>)>,
        whole: usize,
    ) -> (
        crate::backend::RpcClient,
        std::sync::mpsc::Receiver<Vec<abi::BlobId>>,
    ) {
        use std::io::{BufRead as _, Read as _, Write as _};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let node = format!("http://{}", listener.local_addr().unwrap());
        let (tell, asked) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut reader = std::io::BufReader::new(&mut stream);
                let (mut asks, mut length) = (String::new(), 0);
                reader.read_line(&mut asks).unwrap();
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    match header.trim_end().split_once(':') {
                        Some((name, value)) if name.eq_ignore_ascii_case("content-length") => {
                            length = value.trim().parse().unwrap();
                        }
                        Some(_) => {}
                        None => break,
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                if asks.split(' ').nth(1) != Some(noded_client::wire::route::BLOBS) {
                    continue;
                }
                let ids: Vec<abi::BlobId> = abi::decode(&body).unwrap();
                let mut answer = (ids.len() as u32).to_le_bytes().to_vec();
                for id in ids.iter().take(whole) {
                    let held = blobs.iter().find(|(blob, _)| blob == id);
                    answer.extend(abi::encode(&held.map(|(_, framed)| framed.clone())));
                }
                let chunk = format!("{:x}\r\n", answer.len()).into_bytes();
                let head = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
                let end: &[u8] = match ids.len() > whole {
                    true => b"\r\n",
                    false => b"\r\n0\r\n\r\n",
                };
                let said = [&head[..], &chunk, &answer, end].concat();
                stream.write_all(&said).unwrap();
                let _ = tell.send(ids);
            }
        });
        (crate::backend::RpcClient::new(node), asked)
    }

    /// A part of a film as it comes, or how the film ended.
    type Told = Result<Vec<u8>, Result<(), Phrase>>;

    fn film(
        reader: &PictureReader,
        ids: Vec<abi::BlobId>,
    ) -> (Streaming, std::sync::mpsc::Receiver<Told>) {
        let (tell, told) = std::sync::mpsc::channel();
        let ends = tell.clone();
        let film = reader.stream(
            ids,
            Box::new(move |body| tell.send(Ok(body)).unwrap()),
            Box::new(move |end| ends.send(Err(end)).unwrap()),
        );
        (film, told)
    }

    #[test]
    fn a_film_asked_for_on_no_node_begins_on_the_first_the_app_is_on() {
        let whole = crate::backend::blobs::tests::framed("a film\n");
        let network = super::super::Network::new();
        let seat = crate::backend::KeySeats::default().of("pictures#1", "pictures");
        let reader = PictureReader::on(&network, "films-on-no-node", Unsealing::default());
        let (_film, told) = film(&reader, vec![whole.0]);
        let (node, _asked) = breaking_off(vec![whole], 1);
        rt::task::handle().block_on(async { network.take(&node, &seat, false) });
        assert_eq!(told.recv().unwrap(), Ok(b"a film\n".to_vec()));
        assert_eq!(told.recv().unwrap(), Err(Ok(())));
    }

    #[test]
    fn a_film_whose_node_went_goes_on_with_the_rest_on_the_next_node_the_app_is_on() {
        use crate::backend::blobs::tests::framed;
        let (start, rest) = (framed("a film's first part\n"), framed("its other part\n"));
        let (ids, blobs) = (vec![start.0, rest.0], vec![start.clone(), rest.clone()]);
        let network = super::super::Network::new();
        let seat = crate::backend::KeySeats::default().of("pictures#1", "pictures");
        let reader = PictureReader::on(&network, "films", Unsealing::default());
        let (goes, goes_asked) = breaking_off(blobs.clone(), 1);
        rt::task::handle().block_on(async { network.take(&goes, &seat, false) });
        let (_film, told) = film(&reader, ids.clone());
        assert_eq!(told.recv().unwrap(), Ok(b"a film's first part\n".to_vec()));
        let (next, next_asked) = breaking_off(blobs, 2);
        rt::task::handle().block_on(async { network.take(&next, &seat, false) });
        assert_eq!(told.recv().unwrap(), Ok(b"its other part\n".to_vec()));
        assert_eq!(told.recv().unwrap(), Err(Ok(())));
        assert_eq!(goes_asked.recv().unwrap(), ids);
        assert_eq!(next_asked.recv().unwrap(), [rest.0]);
    }

    fn vector(hash: u64, bytes: Option<Vec<u8>>) -> wire::Node {
        wire::Node::Svg {
            id: None,
            source: wire::SvgSource::Data { hash, bytes },
            transformation: wire::SvgTransformation {
                scale: [1., 1.],
                translate: [0., 0.],
                rotate: 0.,
            },
            label: None,
            style: crate::render::plain_style(),
            interactivity: Default::default(),
        }
    }

    fn adopt(pictures: &mut Pictures, root: &mut wire::Node) -> bool {
        pictures.take(root);
        pictures.hold(Some(&Arc::new(wire::Held::new(root.clone()))), "test")
    }

    fn held_vector(pictures: &Pictures, hash: u64) -> Option<Vec<u8>> {
        pictures
            .held()
            .vector
            .get(&hash)
            .map(|held| held.bytes.to_vec())
    }

    #[test]
    fn blobs_landing_out_of_order_are_handed_in_order_and_a_repeated_id_fills_each_place() {
        let (one, two) = (abi::BlobId::Sha256([1; 32]), abi::BlobId::Sha256([2; 32]));
        let ids = [one, two, one];
        let mut slots: Vec<Slot> = ids.iter().map(|_| Slot::Waiting).collect();
        let body = |bytes: &[u8]| Ok(Blob::from(bytes.to_vec()));
        land(&ids, &mut slots, two, body(b"b"));
        assert!(
            next_landed(&mut slots, 0).is_none(),
            "the first has not landed"
        );
        land(&ids, &mut slots, one, body(b"a"));
        land(&ids, &mut slots, one, body(b"c"));
        let handed: Vec<Vec<u8>> = (0..3)
            .map(|at| next_landed(&mut slots, at).unwrap().unwrap().to_vec())
            .collect();
        assert_eq!(handed, [b"a".to_vec(), b"b".to_vec(), b"c".to_vec()]);
    }

    #[test]
    fn bodies_within_the_picture_budget_join_in_order_and_one_past_it_is_refused() {
        let bodies = [b"abc".to_vec(), b"de".to_vec()];
        assert_eq!(joined_within(&bodies, 5).unwrap(), b"abcde");
        let refused = joined_within(&bodies, 4).unwrap_err();
        assert!(refused.english().contains("picture memory"));
        assert!(refused.said(Tongue::brought("ko")).contains("메모리"));
    }

    #[test]
    fn hidden_pictures_survive_remount_and_the_first_hash_value_wins() {
        let mut pictures = Pictures::default();
        adopt(&mut pictures, &mut vector(7, Some(b"first".to_vec())));
        adopt(&mut pictures, &mut wire::Node::empty());
        let mut conflicting = vector(7, Some(b"conflicting".to_vec()));
        adopt(&mut pictures, &mut conflicting);
        assert_eq!(
            conflicting,
            vector(7, None),
            "the tree keeps the hash alone"
        );
        assert_eq!(held_vector(&pictures, 7).as_deref(), Some(&b"first"[..]));
        assert_eq!(pictures.bytes(), 5);
    }

    #[test]
    fn a_tooltips_pictures_are_held_and_named() {
        let mut content = vector(9, Some(b"tip".to_vec()));
        let mut pictures = Pictures::default();
        pictures.take(&mut content);
        assert_eq!(held_vector(&pictures, 9).as_deref(), Some(&b"tip"[..]));
        assert_eq!(content, vector(9, None), "named by hash alone");
    }

    #[test]
    fn a_swap_carries_the_drawn_views_pictures_and_the_first_bytes_win() {
        let mut old = Pictures::default();
        adopt(&mut old, &mut vector(7, Some(b"first".to_vec())));
        let mut fresh = Pictures::default();
        let mut first_tree = wire::Node::Container(view_wire::ContainerNode {
            id: None,
            style: crate::render::plain_style(),
            interactivity: Default::default(),
            children: vec![
                vector(7, Some(b"conflicting".to_vec())),
                vector(9, Some(b"new".to_vec())),
            ],
        });
        adopt(&mut fresh, &mut first_tree);
        old.carry(fresh);
        assert!(
            !old.hold(Some(&Arc::new(wire::Held::new(first_tree))), "test"),
            "under the budget"
        );
        assert_eq!(held_vector(&old, 7).as_deref(), Some(&b"first"[..]));
        assert_eq!(held_vector(&old, 9).as_deref(), Some(&b"new"[..]));
        assert_eq!(old.bytes(), 8);
    }

    #[test]
    fn host_image_resource_survives_a_patch_and_remount() {
        let mut pictures = Pictures::default();
        let mut image = wire::Node::Image {
            id: None,
            hash: 11,
            data: Some(wire::ImageData::Resource("image:7".into())),
            label: None,
            image_style: wire::ImageStyle {
                grayscale: false,
                object_fit: wire::ImageObjectFit::Contain,
            },
            loading: false,
            fallback: false,
            state_children: vec![],
            style: crate::render::plain_style(),
            interactivity: Default::default(),
            plays: None,
        };
        adopt(&mut pictures, &mut image);
        assert!(matches!(image, wire::Node::Image { data: None, .. }));
        adopt(&mut pictures, &mut image);
        assert!(matches!(
            pictures.held().raster.get(&11).map(|data| &**data),
            Some(wire::ImageData::Resource(key)) if key == "image:7"
        ));
    }
}
