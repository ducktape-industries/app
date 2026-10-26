//! Connection-owned view/notifier sources and their separately namespaced raw section cache.
use super::{Blob, Fetch, NOTIFY_SECTION, RpcClient, VIEW_SECTION};
use abi::BlobId;
use programs::{PageRequest, Query, Reply, SectionLayout};
use std::{collections::BTreeMap, path::PathBuf, sync::Mutex};

pub struct Components {
    client: RpcClient,
    root: PathBuf,
    verified: bool,
    layouts: Mutex<BTreeMap<BlobId, SectionLayout>>,
    reading: tokio::sync::Mutex<()>,
    failed: Mutex<BTreeMap<(BlobId, bool, Component), Fetch>>,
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
            reading: tokio::sync::Mutex::new(()),
            failed: Mutex::new(BTreeMap::new()),
        }
    }

    pub async fn refresh(
        &self,
        network: &str,
        signer: &dyn noded_client::Signer,
    ) -> Result<(), Fetch> {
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
        let layouts = page
            .items
            .into_iter()
            .map(|entry| (entry.code, entry.layout))
            .collect();
        self.failed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        *self
            .layouts
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = layouts;
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Component {
    View,
    Notifier,
}

impl Component {
    fn name(self) -> &'static str {
        match self {
            Self::View => VIEW_SECTION,
            Self::Notifier => NOTIFY_SECTION,
        }
    }

    fn of(self, blob: Blob, bare: bool) -> Option<Blob> {
        match (self, bare) {
            (Self::View, true) => Some(blob),
            (Self::Notifier, true) => None,
            _ => blob.part(|body| super::section(body, self.name())),
        }
    }
}

pub type Read = Result<Option<(Blob, &'static str)>, Fetch>;

impl Components {
    pub async fn prefetch(&self, codes: &[(BlobId, bool)], kind: Component) {
        self.read(codes, kind, |code, result| {
            let mut failed = self.failed.lock().unwrap_or_else(|p| p.into_inner());
            let key = (code.0, code.1, kind);
            match result {
                Err(error) => {
                    failed.insert(key, error);
                }
                Ok(_) => {
                    failed.remove(&key);
                }
            }
        })
        .await;
    }

    pub async fn one(&self, code: BlobId, bare: bool, kind: Component) -> Read {
        let failed = self
            .failed
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&(code, bare, kind))
            .cloned();
        if let Some(error) = failed {
            return Err(error);
        }
        let mut read = Err(Fetch::NotHeld);
        self.read(&[(code, bare)], kind, |_, result| read = result)
            .await;
        read
    }

    pub async fn read(
        &self,
        codes: &[(BlobId, bool)],
        kind: Component,
        mut each: impl FnMut((BlobId, bool), Read),
    ) {
        let _reading = self.reading.lock().await;
        let mut whole = Vec::new();
        let mut ranges = Vec::new();
        let mut done = |code, result| each(code, result);
        for &(code, bare) in codes {
            let bare_notifier = kind == Component::Notifier && bare;
            if bare_notifier {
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
        super::programs_bytes(&self.client, &ids, |code, result| {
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
        read_ranges(&self.client, ranges, &mut |code, read| {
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
    super::blocking(move || {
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

async fn read_ranges(client: &RpcClient, ranges: Vec<Range>, each: &mut impl FnMut(BlobId, Read)) {
    let mut streamed = Vec::new();
    let mut sharing = Vec::new();
    for range in ranges {
        let mut told = None;
        let fetch = super::joined(&range.path, || {
            let (tell, heard) = futures::channel::oneshot::channel();
            told = Some(tell);
            Box::pin(async move {
                heard.await.unwrap_or_else(|_| {
                    Ok(Err(Fetch::Unreachable(
                        "the component stream stopped".into(),
                    )))
                })
            }) as super::Pending
        });
        match cached(&range).await {
            Ok(Some(blob)) => {
                each(range.code, Ok(Some((blob, "disk"))));
                continue;
            }
            Err(error) => {
                each(range.code, Err(error));
                continue;
            }
            Ok(None) => {}
        }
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
        let offset = super::blocking(move || match std::fs::metadata(partial) {
            Ok(metadata) => Ok(if metadata.len() <= len {
                metadata.len()
            } else {
                0
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
            Err(error) => Err(unread(error)),
        })
        .await;
        match offset {
            Ok(offset) => planned.push((range, offset, tell, fetch)),
            Err(error) => {
                let _ = tell.send(Ok(Err(error.clone())));
                each(range.code, Err(error));
            }
        }
    }
    if !planned.is_empty() {
        let requests = planned
            .iter()
            .map(|(r, offset, ..)| (r.code, r.offset + offset, r.len - offset))
            .collect::<Vec<_>>();
        let mut answer = client
            .blob_ranges_stream(&requests)
            .await
            .map_err(super::fetch_error);
        for (range, offset, tell, _fetch) in planned {
            let read = match &mut answer {
                Ok(stream) => arrived(stream, &range, offset).await,
                Err(error) => Err(error.clone()),
            };
            match &read {
                Err(error) if *error != Fetch::NotHeld => answer = Err(error.clone()),
                _ => {}
            }
            let outcome = read.as_ref().map(|_| ()).map_err(Clone::clone);
            let _ = tell.send(Ok(outcome));
            each(range.code, read);
        }
    }
    for (range, fetch) in sharing {
        let outcome = fetch.await;
        let read = match cached(&range).await {
            Ok(Some(blob)) => Ok(Some((blob, "disk"))),
            Ok(None) => match outcome {
                Ok(Err(error)) => Err(error),
                _ => Err(Fetch::Unreadable(
                    "the component stream kept no complete bytes".into(),
                )),
            },
            Err(error) => Err(error),
        };
        each(range.code, read);
    }
}

async fn arrived(stream: &mut noded_client::BlobsStream, range: &Range, offset: u64) -> Read {
    use std::io::Write as _;
    match stream.next_blob().await.map_err(super::fetch_error)? {
        Some(true) => {}
        Some(false) => return Err(Fetch::NotHeld),
        None => {
            return Err(Fetch::Unreadable(
                "the component stream ended before its requested records".into(),
            ));
        }
    }
    let partial = range.partial();
    let path = partial.clone();
    let file = super::blocking(move || {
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
    .await?;
    while let Some(piece) = stream.piece().await.map_err(super::fetch_error)? {
        let file = file.clone();
        super::blocking(move || (&*file).write_all(&piece).map_err(unread)).await?;
    }
    drop(file);
    super::rename_landing(&partial, &range.path)
        .await
        .map_err(unread)?;
    let blob = cached(range).await?.ok_or_else(|| {
        Fetch::Unreadable("the component length differs from its section index".into())
    })?;
    Ok(Some((blob, "node")))
}

#[cfg(test)]
mod tests;
