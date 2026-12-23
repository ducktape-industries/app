//! Connection-owned view/notifier sources and their separately namespaced raw section cache.
use super::{NOTIFY_SECTION, RpcClient, VIEW_SECTION};
use crate::backend::blobs::{self, Blob, Fetch};
use abi::BlobId;
use ducktape_locale::phrase;
use programs::{PageRequest, Query, Reply, SectionLayout};
use std::{collections::BTreeMap, path::PathBuf, sync::Mutex};
use view_wire::manifest::{MANIFEST_SECTION, NOTIFIER_MANIFEST_SECTION};

pub struct Components {
    client: RpcClient,
    root: PathBuf,
    verified: bool,
    layouts: Mutex<BTreeMap<BlobId, SectionLayout>>,
    reads: Mutex<BTreeMap<(BlobId, bool, Component), Read>>,
}

impl Components {
    pub fn new(client: RpcClient, chain: &str, verified: bool) -> Self {
        use sha2::Digest as _;
        let authority = abi::encode(&(chain, client.endpoint()));
        let namespace = abi::hex(&sha2::Sha256::digest(authority));
        Self {
            client,
            root: super::super::dirs().cache.join("sections").join(namespace),
            verified,
            layouts: Mutex::new(BTreeMap::new()),
            reads: Mutex::new(BTreeMap::new()),
        }
    }

    pub async fn refresh(
        &self,
        network: &str,
        signer: &dyn noded_client::Signer,
    ) -> Result<(), Fetch> {
        self.reads.lock().unwrap_or_else(|p| p.into_inner()).clear();
        if self.verified {
            return Ok(());
        }
        let query = Query::Sections {
            page: PageRequest::every(),
        };
        let Reply::Sections(page) = super::ask(&self.client, network, signer, query).await? else {
            return Err(Fetch::Unreadable(
                "the programs role answered no section index".into(),
            ));
        };
        let layouts = page.items.into_iter();
        self.take_layouts(layouts.map(|entry| (entry.code, entry.layout)));
        Ok(())
    }

    pub(super) fn root(&self) -> &std::path::Path {
        &self.root
    }

    pub(super) fn layouts_now(&self) -> Vec<(BlobId, SectionLayout)> {
        let layouts = self.layouts.lock().unwrap_or_else(|p| p.into_inner());
        (layouts.iter())
            .map(|(code, layout)| (*code, layout.clone()))
            .collect()
    }

    pub(super) fn take_layouts(&self, layouts: impl IntoIterator<Item = (BlobId, SectionLayout)>) {
        *self.layouts.lock().unwrap_or_else(|p| p.into_inner()) = layouts.into_iter().collect();
    }

    /// The section index holds `code`, read now where it does not: a connection just made has none
    /// until its roster is read.
    pub async fn indexed(
        &self,
        code: &BlobId,
        network: &str,
        signer: &dyn noded_client::Signer,
    ) -> Result<(), Fetch> {
        let held = self
            .layouts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .contains_key(code);
        match self.verified || held {
            true => Ok(()),
            false => self.refresh(network, signer).await,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Component {
    View,
    Notifier,
    Schema,
    Describe,
    Warning,
    Face,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lifted {
    pub notifies: bool,
}

impl Component {
    fn name(self) -> &'static str {
        match self {
            Self::View => VIEW_SECTION,
            Self::Notifier => NOTIFY_SECTION,
            Self::Schema => program::schema::SECTION,
            Self::Describe => describe::SECTION,
            Self::Warning => describe::WARNING_SECTION,
            Self::Face => MANIFEST_SECTION,
        }
    }

    fn of(self, blob: Blob, bare: bool) -> Option<Blob> {
        match (self, bare) {
            (Self::View, true) => Some(blob),
            (_, true) => None,
            _ => blob.part(|body| super::section(body, self.name())),
        }
    }
}

pub type Read = Result<Option<(Blob, &'static str)>, Fetch>;

impl Components {
    pub fn lifted(&self, code: &BlobId) -> Option<Lifted> {
        let layouts = self
            .layouts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let SectionLayout::Module(sections) = layouts.get(code)? else {
            return None;
        };
        let named = |name| sections.iter().any(|section| section.name == name);
        named(MANIFEST_SECTION).then(|| Lifted {
            notifies: named(NOTIFIER_MANIFEST_SECTION),
        })
    }

    pub async fn prefetch(&self, codes: &[(BlobId, bool)], kind: Component) {
        self.read(
            codes,
            kind,
            |_| {},
            |code, result| {
                self.reads
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .insert((code.0, code.1, kind), result);
            },
        )
        .await;
    }

    pub async fn one(
        &self,
        code: BlobId,
        bare: bool,
        kind: Component,
        asking: impl FnMut(BlobId),
    ) -> Read {
        let ready = self
            .reads
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&(code, bare, kind))
            .cloned();
        if let Some(read) = ready {
            return read;
        }
        let mut read = Err(Fetch::NotHeld);
        self.read(&[(code, bare)], kind, asking, |_, result| read = result)
            .await;
        if matches!(&read, Ok(Some(_))) {
            self.reads
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert((code, bare, kind), read.clone());
        }
        read
    }

    pub async fn read(
        &self,
        codes: &[(BlobId, bool)],
        kind: Component,
        mut asking: impl FnMut(BlobId),
        mut each: impl FnMut((BlobId, bool), Read),
    ) {
        let mut whole = Vec::new();
        let mut ranges = Vec::new();
        let mut done = |code, result| each(code, result);
        for &(code, bare) in codes {
            let ready = self
                .reads
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&(code, bare, kind))
                .cloned()
                .filter(Result::is_ok);
            if let Some(read) = ready {
                done((code, bare), read);
                continue;
            }
            let bare_entry_holds_none = bare && kind != Component::View;
            if bare_entry_holds_none {
                done((code, bare), Ok(None));
                continue;
            }
            let full_blob = self.verified || bare;
            if full_blob {
                whole.push((code, bare));
                continue;
            }
            let layout = self
                .layouts
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(&code)
                .cloned();
            match layout {
                Some(SectionLayout::Module(sections)) => {
                    match sections.into_iter().find(|s| s.name == kind.name()) {
                        Some(section) => ranges.push(Range {
                            code,
                            offset: section.offset,
                            len: section.len,
                            path: self.root.join(abi::hex(code.digest())).join(format!(
                                "{}-{}-{}",
                                kind.name(),
                                section.offset,
                                section.len
                            )),
                        }),
                        None => done((code, bare), Ok(None)),
                    }
                }
                Some(SectionLayout::NoModule) => done((code, bare), Ok(None)),
                Some(SectionLayout::Unread(reason)) => {
                    done((code, bare), Err(Fetch::Unreadable(reason)))
                }
                None => done(
                    (code, bare),
                    Err(Fetch::Unreadable(
                        "the section index omitted this program's code".into(),
                    )),
                ),
            }
        }
        let mut ids = Vec::new();
        for (code, _) in &whole {
            if !ids.contains(code) {
                ids.push(*code);
            }
        }
        blobs::kept_bytes_each(&self.client, &ids, &mut asking, |code, result| {
            for (_, bare) in whole.iter().filter(|(id, _)| *id == code) {
                done(
                    (code, *bare),
                    result
                        .clone()
                        .map(|(blob, from)| kind.of(blob, *bare).map(|blob| (blob, from))),
                );
            }
        })
        .await;
        read_ranges(&self.client, ranges, &mut asking, &mut |code, read| {
            done((code, false), read)
        })
        .await;
    }
}

struct Range {
    code: BlobId,
    offset: u64,
    len: u64,
    path: PathBuf,
}

impl Range {
    fn partial(&self) -> PathBuf {
        let mut path = self.path.as_os_str().to_os_string();
        path.push(".partial");
        path.into()
    }
}

fn unread(error: std::io::Error) -> Fetch {
    Fetch::Unreadable(format!("the component bytes could not be kept: {error}"))
}

async fn cached(range: &Range) -> Result<Option<Blob>, Fetch> {
    let (path, len) = (range.path.clone(), range.len);
    blobs::blocking(move || {
        let metadata = match std::fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(unread(error)),
        };
        if metadata.len() != len {
            return Ok(None);
        }
        if len == 0 {
            return Ok(Some(Vec::new().into()));
        }
        Blob::mapped(&path).map(Some).map_err(unread)
    })
    .await
}

async fn read_ranges(
    client: &RpcClient,
    ranges: Vec<Range>,
    asking: &mut impl FnMut(BlobId),
    each: &mut impl FnMut(BlobId, Read),
) {
    let mut streamed = Vec::new();
    let mut sharing = Vec::new();
    for range in ranges {
        let mut told = None;
        let fetch = blobs::joined(&range.path, || {
            let (tell, heard) = futures::channel::oneshot::channel();
            told = Some(tell);
            Box::pin(async move {
                heard.await.unwrap_or_else(|_| {
                    Ok(Err(Fetch::Unreachable(phrase(
                        "the component stream stopped",
                        "구성 요소를 받던 연결이 멈췄습니다",
                    ))))
                })
            }) as blobs::Pending
        });
        if let Ok(Some(blob)) = cached(&range).await {
            if let Some(tell) = told.take() {
                let _ = tell.send(Ok(Ok(blobs::Ready::Bytes(blob.clone()))));
            }
            each(range.code, Ok(Some((blob, "disk"))));
            continue;
        }
        asking(range.code);
        match told {
            Some(tell) => streamed.push((range, tell, fetch)),
            None => sharing.push((range, fetch)),
        }
    }
    let mut planned = Vec::new();
    for (range, tell, fetch) in streamed {
        if range.offset.checked_add(range.len).is_none() {
            let error = Fetch::Unreadable("the section range overflows its body offset".into());
            let _ = tell.send(Ok(Err(error.clone())));
            each(range.code, Err(error));
            continue;
        }
        let (partial, len) = (range.partial(), range.len);
        let prefix = blobs::blocking(move || {
            let readable = std::fs::metadata(&partial)
                .is_ok_and(|metadata| metadata.is_file() && metadata.len() <= len);
            let bytes = if readable {
                std::fs::read(partial).unwrap_or_default()
            } else {
                Vec::new()
            };
            Ok(if bytes.len() as u64 <= len {
                bytes
            } else {
                Vec::new()
            })
        })
        .await
        .unwrap_or_default();
        planned.push((range, prefix, tell, fetch));
    }
    if !planned.is_empty() {
        let requests = planned
            .iter()
            .map(|(r, prefix, ..)| {
                (
                    r.code,
                    r.offset + prefix.len() as u64,
                    r.len - prefix.len() as u64,
                )
            })
            .collect::<Vec<_>>();
        let mut answer = client
            .blob_ranges_stream(&requests)
            .await
            .map_err(blobs::fetch_error);
        for (range, prefix, tell, _fetch) in planned {
            let read = match &mut answer {
                Ok(stream) => arrived(stream, &range, prefix).await,
                Err(error) => Err(error.clone()),
            };
            match &read {
                Err(error) if *error != Fetch::NotHeld => answer = Err(error.clone()),
                _ => {}
            }
            let outcome = read
                .as_ref()
                .map(|blob| blobs::Ready::Bytes(blob.clone()))
                .map_err(Clone::clone);
            let _ = tell.send(Ok(outcome));
            each(range.code, read.map(|blob| Some((blob, "node"))));
        }
    }
    for (range, fetch) in sharing {
        let read = match fetch.await {
            Ok(Ok(blobs::Ready::Bytes(blob))) => Ok(Some((blob, "node"))),
            Ok(Err(error)) => Err(error),
            Err(error) => Err(Fetch::Unreadable(error.to_string())),
            Ok(Ok(blobs::Ready::Kept)) => Err(Fetch::Unreadable(
                "the component stream supplied no bytes".into(),
            )),
        };
        each(range.code, read);
    }
}

async fn arrived(
    stream: &mut noded_client::BlobsStream,
    range: &Range,
    prefix: Vec<u8>,
) -> Result<Blob, Fetch> {
    use std::io::Write as _;
    match stream.next_blob().await.map_err(blobs::fetch_error)? {
        Some(true) => {}
        Some(false) => return Err(Fetch::NotHeld),
        None => {
            return Err(Fetch::Unreadable(
                "the component stream ended before its requested records".into(),
            ));
        }
    }
    let offset = prefix.len() as u64;
    let partial = range.partial();
    let path = partial.clone();
    let mut file = blobs::blocking(move || {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(unread)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .append(offset != 0)
            .open(path)
            .map_err(unread)?;
        if file.metadata().map_err(unread)?.len() != offset {
            return Err(Fetch::Unreadable(
                "the partial component changed before resumption".into(),
            ));
        }
        Ok(std::sync::Arc::new(file))
    })
    .await
    .ok();
    let mut whole = prefix;
    while let Some(piece) = stream.piece().await.map_err(blobs::fetch_error)? {
        whole.extend_from_slice(&piece);
        if let Some(writer) = file.clone() {
            let written =
                blobs::blocking(move || (&*writer).write_all(&piece).map_err(unread)).await;
            if written.is_err() {
                file = None;
            }
        }
    }
    if whole.len() as u64 != range.len {
        return Err(Fetch::Unreadable(
            "the component length differs from its section index".into(),
        ));
    }
    let kept = match file {
        Some(file) => {
            drop(file);
            match blobs::rename_landing(&partial, &range.path).await {
                Ok(()) => cached(range).await.ok().flatten(),
                Err(_) => None,
            }
        }
        None => None,
    };
    Ok(kept.unwrap_or_else(|| whole.into()))
}

#[cfg(test)]
mod tests;
