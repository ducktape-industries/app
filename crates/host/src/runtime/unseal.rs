//! `blob.unseal`: the files a view names with the key each is sealed under, opened for that view's program alone wherever
//! a view of it names one of their blobs. What opens them is held in memory while a view of the program stands on that
//! network, by all its views at once, as the pictures decoded for them are; the disk keeps each blob as the network does,
//! sealed. The other way, a segment of a picked file is sealed under the view's key as it is put (`BlobBody::Sealed`), so
//! none of its bytes leaves the device open.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, RwLock, Weak};

use abi::BlobId;
use seal::segments;

use super::picker;
use super::wire::{self, methods};
use crate::backend::RpcClient;
use crate::backend::blobs::{Blob, Fetch, kept_bytes, kept_bytes_each};
use crate::contract::Picked;

const TAG: usize = 16;

type Key = [u8; 32];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Segment {
    key: Key,
    index: u64,
    last: bool,
}

type Named = RwLock<HashMap<BlobId, Vec<Segment>>>;

/// What opens each blob a program's views named, by the blob: every key it was named with, since whoever writes a
/// message may name another's blob with a key that opens nothing.
#[derive(Clone, Default)]
pub struct Unsealing(Arc<Named>);

/// Each program's [`Unsealing`] on one network, while a view of it stands.
#[derive(Default)]
pub(super) struct ByProgram(Mutex<HashMap<&'static str, Weak<Named>>>);

impl ByProgram {
    pub(super) fn of(&self, program: &'static str) -> Unsealing {
        let mut standing = super::lock(&self.0);
        let held = standing.get(program).and_then(Weak::upgrade);
        let named = held.unwrap_or_default();
        standing.insert(program, Arc::downgrade(&named));
        Unsealing(named)
    }
}

impl Unsealing {
    pub(super) fn takes(&self, file: methods::Unseal) {
        let methods::Unseal { key, blobs } = file;
        let count = blobs.len() as u64;
        let mut named = self.0.write().expect("what opens a view's blobs");
        for (index, blob) in (0..).zip(blobs) {
            let last = index + 1 == count;
            let segment = Segment { key, index, last };
            let segments = named.entry(BlobId::Sha256(blob)).or_default();
            if !segments.contains(&segment) {
                segments.push(segment);
            }
        }
    }

    /// How many keys `blobs` were named with in all, none for blobs every view reads alike. It only grows, so blobs that
    /// did not open may once it has.
    pub fn keys_of(&self, blobs: impl Iterator<Item = BlobId>) -> usize {
        let named = self.0.read().expect("what opens a view's blobs");
        match named.is_empty() {
            true => 0,
            false => blobs
                .filter_map(|blob| named.get(&blob))
                .map(Vec::len)
                .sum(),
        }
    }

    fn opened(&self, id: &BlobId, body: Blob) -> Result<Blob, Fetch> {
        let named = self.0.read().expect("what opens a view's blobs");
        let segments = named.get(id).cloned();
        drop(named);
        let Some(segments) = segments else {
            return Ok(body);
        };
        let opens = |segment: &Segment| {
            segments::open(&segment.key, segment.index, segment.last, &body).ok()
        };
        let opened = segments.iter().find_map(opens);
        opened.map(Blob::from).ok_or_else(|| {
            Fetch::Unreadable("it does not open under the key it was named with".into())
        })
    }

    pub async fn read(&self, client: &RpcClient, id: &BlobId) -> Result<Blob, Fetch> {
        let (body, _) = kept_bytes(client, id).await?;
        self.opened(id, body)
    }

    pub async fn read_each(
        &self,
        client: &RpcClient,
        ids: &[BlobId],
        mut each: impl FnMut(BlobId, Result<Blob, Fetch>),
    ) {
        let opened = |id, read: Result<(Blob, &'static str), Fetch>| {
            each(id, read.and_then(|(body, _)| self.opened(&id, body)));
        };
        kept_bytes_each(client, ids, |_, _| {}, opened).await;
    }
}

/// A segment of a picked file as it is put: sealed anew at each read, and refused once the file holds other bytes than
/// at the first, which one key would else seal in one place.
#[derive(Clone)]
pub(super) struct ToSeal {
    file: Arc<dyn Picked>,
    segment: Segment,
    sealed_first: Arc<OnceLock<[u8; TAG]>>,
}

impl ToSeal {
    /// Segment `index` of `file`, none where the file has no such segment.
    pub(super) fn of(file: Arc<dyn Picked>, index: u64, key: Key) -> Option<Self> {
        let count = segments::count(file.len());
        let last = index.checked_add(1)? == count;
        (index < count).then(|| Self {
            file,
            segment: Segment { key, index, last },
            sealed_first: Arc::default(),
        })
    }

    pub(super) fn len(&self) -> u64 {
        segments::sealed_size(self.open_len())
    }

    fn open_len(&self) -> u64 {
        segments::length(self.file.len(), self.segment.index)
    }

    pub(super) async fn sealed(&self) -> Result<Vec<u8>, wire::Error> {
        let Segment { key, index, last } = self.segment;
        let from = index * segments::SEGMENT;
        let open = picker::read_whole(&*self.file, from, self.open_len()).await?;
        let unsealed = |_| picker::fault("The file could not be sealed.".into());
        let sealed = segments::seal(&key, index, last, &open).map_err(unsealed)?;
        let tag = *sealed
            .last_chunk()
            .expect("a sealed segment ends in its tag");
        match *self.sealed_first.get_or_init(|| tag) == tag {
            true => Ok(sealed),
            false => {
                let changed = format!("{} changed since it was picked", self.file.name());
                Err(picker::fault(changed))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::Parts;

    const KEY: Key = [7; 32];

    struct Film(RwLock<Vec<u8>>);

    impl Picked for Film {
        fn name(&self) -> &str {
            "film.mov"
        }

        fn len(&self) -> u64 {
            self.0.read().unwrap().len() as u64
        }

        fn read(&self, offset: u64, len: u64) -> Parts {
            let part = self.0.read().unwrap()[offset as usize..(offset + len) as usize].to_vec();
            Box::pin(futures::stream::once(async move { Ok(part) }))
        }
    }

    fn film() -> Arc<Film> {
        let bytes = (0..segments::SEGMENT + 3).map(|at| at as u8);
        Arc::new(Film(RwLock::new(bytes.collect())))
    }

    fn unseal(key: Key) -> methods::Unseal {
        methods::Unseal {
            key,
            blobs: vec![[0; 32], [1; 32]],
        }
    }

    async fn sealed(film: &Arc<Film>) -> Vec<Vec<u8>> {
        let mut sealed = Vec::new();
        for index in 0..2 {
            let segment = ToSeal::of(film.clone(), index, KEY).unwrap();
            sealed.push(segment.sealed().await.unwrap());
            assert_eq!(sealed.last().unwrap().len() as u64, segment.len());
        }
        assert!(ToSeal::of(film.clone(), 2, KEY).is_none());
        sealed
    }

    fn opened(unsealing: &Unsealing, blobs: &[Vec<u8>]) -> Vec<Result<Vec<u8>, Fetch>> {
        let blobs = (0..).zip(blobs).map(|(blob, sealed)| {
            let opened = unsealing.opened(&BlobId::Sha256([blob; 32]), sealed.clone().into());
            opened.map(|body| body.to_vec())
        });
        blobs.collect()
    }

    fn whole(opened: Vec<Result<Vec<u8>, Fetch>>) -> Vec<u8> {
        opened.into_iter().flat_map(Result::unwrap).collect()
    }

    #[tokio::test]
    async fn a_file_put_sealed_is_opened_for_the_view_that_names_its_key_and_for_no_other() {
        let film = film();
        let sealed = sealed(&film).await;
        let unsealing = Unsealing::default();
        unsealing.takes(unseal(KEY));
        assert!(whole(opened(&unsealing, &sealed)) == *film.0.read().unwrap());
        assert!(whole(opened(&Unsealing::default(), &sealed)) == sealed.concat());
    }

    #[tokio::test]
    async fn a_key_that_opens_nothing_takes_no_blob_from_the_one_that_does() {
        let film = film();
        let sealed = sealed(&film).await;
        let unsealing = Unsealing::default();
        unsealing.takes(unseal([8; 32]));
        let unread = opened(&unsealing, &sealed);
        assert!(
            unread
                .iter()
                .all(|read| matches!(read, Err(Fetch::Unreadable(_))))
        );
        unsealing.takes(unseal(KEY));
        unsealing.takes(unseal([9; 32]));
        assert!(whole(opened(&unsealing, &sealed)) == *film.0.read().unwrap());
    }

    #[tokio::test]
    async fn the_views_of_one_program_open_with_each_others_keys_while_one_stands() {
        let sealed = sealed(&film()).await;
        let by_program = ByProgram::default();
        let (one, other) = (by_program.of("chat"), by_program.of("chat"));
        one.takes(unseal(KEY));
        assert!(whole(opened(&other, &sealed)) != sealed.concat());
        assert!(whole(opened(&by_program.of("mail"), &sealed)) == sealed.concat());
        drop((one, other));
        assert!(whole(opened(&by_program.of("chat"), &sealed)) == sealed.concat());
    }

    #[tokio::test]
    async fn a_file_changed_since_it_was_sealed_is_not_sealed_again_under_its_key() {
        let film = film();
        let segment = ToSeal::of(film.clone(), 0, KEY).unwrap();
        let first = segment.sealed().await.unwrap();
        assert!(segment.clone().sealed().await.unwrap() == first);
        film.0.write().unwrap()[5] ^= 1;
        assert!(segment.sealed().await.is_err());
    }
}
