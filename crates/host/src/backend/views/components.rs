//! Connection-owned program-section sources and their separately namespaced raw section cache. An
//! answer is kept in hand until the list is read again; a failure is its caller's alone, and the next read asks the node.
use super::{RpcClient, VIEW_SECTION};
use crate::backend::blobs::{self, Arrived, Blob, Fetch, Incoming};
use abi::BlobId;
use programs::{CodeSection, PageRequest, Query, Reply, SectionLayout};
use std::collections::{BTreeMap, BTreeSet};
use std::{path::PathBuf, sync::Mutex};
use view_wire::manifest::{MANIFEST_SECTION, Manifest, NOTIFIER_MANIFEST_SECTION, read_manifest};

pub struct Components {
    client: RpcClient,
    root: PathBuf,
    verified: bool,
    layouts: Mutex<BTreeMap<BlobId, SectionLayout>>,
    answers: Mutex<BTreeMap<(BlobId, bool, Component), Answer>>,
}

impl Components {
    pub fn new(client: RpcClient, chain: &str, verified: bool) -> Self {
        let root = super::unused::root_of(chain, client.endpoint());
        Self {
            client,
            root,
            verified,
            layouts: Mutex::new(BTreeMap::new()),
            answers: Mutex::new(BTreeMap::new()),
        }
    }

    /// Made ready for a list just read: the section index holds each program's code, read now where one is new to it.
    pub async fn refresh(
        &self,
        listed: &[super::Program],
        network: &str,
        signer: &dyn noded_client::Signer,
    ) -> Result<(), Fetch> {
        self.answers
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clear();
        match self.verified || self.holds_each(listed) {
            true => Ok(()),
            false => self.read_index(network, signer).await,
        }
    }

    fn holds_each(&self, listed: &[super::Program]) -> bool {
        let known = self.layouts.lock().unwrap_or_else(|p| p.into_inner());
        let mut codes = listed.iter().filter(|program| !program.bare);
        codes.all(|program| match known.get(&program.code) {
            None | Some(SectionLayout::Unread(_)) => false,
            Some(SectionLayout::Module(_) | SectionLayout::NoModule) => true,
        })
    }

    async fn read_index(
        &self,
        network: &str,
        signer: &dyn noded_client::Signer,
    ) -> Result<(), Fetch> {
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

    /// Where a code's sections lie is a fact about that code, whatever the node lists now: an index read adds to what is
    /// known, and a list taken up lets go of the rest (`only_layouts_of`).
    pub(super) fn take_layouts(&self, layouts: impl IntoIterator<Item = (BlobId, SectionLayout)>) {
        let mut known = self.layouts.lock().unwrap_or_else(|p| p.into_inner());
        known.extend(layouts);
    }

    pub(super) fn only_layouts_of(
        &self,
        listed: &[super::Program],
    ) -> Vec<(BlobId, SectionLayout)> {
        let listed: BTreeSet<BlobId> = listed.iter().map(|program| program.code).collect();
        let mut known = self.layouts.lock().unwrap_or_else(|p| p.into_inner());
        known.retain(|code, _| listed.contains(code));
        (known.iter())
            .map(|(code, layout)| (*code, layout.clone()))
            .collect()
    }

    /// The section index holds `code`, read now where it does not: a connection just made has none until its roster is
    /// read, and a view can hear of a program's new code before the roster does.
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
        if self.verified || held {
            return Ok(());
        }
        self.read_index(network, signer).await
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Component {
    View,
    Schema,
    Describe,
    Warning,
    Face,
    Requires,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lifted {
    pub notifies: bool,
}

impl Component {
    fn name(self) -> &'static str {
        match self {
            Self::View => VIEW_SECTION,
            Self::Schema => program::schema::SECTION,
            Self::Describe => describe::SECTION,
            Self::Warning => describe::WARNING_SECTION,
            Self::Face => MANIFEST_SECTION,
            Self::Requires => program::requires::SECTION,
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

pub type Read = Result<Answer, Fetch>;

/// A part of a code and where it was read from, or that the code has none.
type Answer = Option<(Blob, &'static str)>;

/// How large a code is, and the view it carries: the one in its view section, or itself where it is a view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outline {
    pub size: u64,
    pub view: Option<OutlinedView>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlinedView {
    pub size: u64,
    /// None where this host cannot read it.
    pub manifest: Option<Manifest>,
}

impl Outline {
    pub fn of(code: &[u8]) -> Self {
        let itself = || super::section(code, MANIFEST_SECTION).map(|_| code);
        let view = super::section(code, VIEW_SECTION).or_else(itself);
        Self {
            size: code.len() as u64,
            view: view.map(|view| OutlinedView {
                size: view.len() as u64,
                manifest: read_manifest(view),
            }),
        }
    }
}

impl Components {
    /// `code`'s outline read without the code, none where only the code says it: the index does not place its sections,
    /// its view's manifest was not lifted beside the view, or the node says no sizes.
    pub async fn outline(&self, code: &BlobId) -> Result<Option<Outline>, Fetch> {
        let Some(sections) = self.sections(code) else {
            return Ok(None);
        };
        let named = |name| sections.iter().find(|section| section.name == name);
        let view = named(VIEW_SECTION);
        let manifest = match (view, named(MANIFEST_SECTION)) {
            (Some(_), None) => return Ok(None),
            (_, manifest) => manifest,
        };
        let Some(size) = self.size(code).await? else {
            return Ok(None);
        };
        let Some(manifest) = manifest else {
            return Ok(Some(Outline { size, view: None }));
        };
        let manifest = self.placed(*code, manifest).await?;
        let view = OutlinedView {
            size: view.map_or(size, |view| view.len),
            manifest: (std::str::from_utf8(&manifest).ok()).and_then(Manifest::parse),
        };
        Ok(Some(Outline {
            size,
            view: Some(view),
        }))
    }

    /// `code`'s section of this name read without the rest of it, or that it has none; no answer where only the code
    /// says it, since the index does not place its sections.
    pub async fn section(&self, code: &BlobId, name: &str) -> Result<Option<Option<Blob>>, Fetch> {
        let Some(sections) = self.sections(code) else {
            return Ok(None);
        };
        match sections.iter().find(|section| section.name == name) {
            Some(section) => self
                .placed(*code, section)
                .await
                .map(|read| Some(Some(read))),
            None => Ok(Some(None)),
        }
    }

    fn sections(&self, code: &BlobId) -> Option<Vec<CodeSection>> {
        if self.verified {
            return None;
        }
        let layouts = self.layouts.lock().unwrap_or_else(|p| p.into_inner());
        match layouts.get(code)? {
            SectionLayout::Module(sections) => Some(sections.clone()),
            SectionLayout::NoModule | SectionLayout::Unread(_) => None,
        }
    }

    async fn placed(&self, code: BlobId, section: &CodeSection) -> Result<Blob, Fetch> {
        let mut read = Err(Fetch::NotHeld);
        let range = self.range(code, section);
        read_ranges(&self.client, vec![range], |_, _| {}, |_, came| read = came).await;
        let (section, _) = read?.ok_or(Fetch::NotHeld)?;
        Ok(section)
    }

    /// How many bytes `code` is, asked of the node once and kept beside its sections; none from a node that says no
    /// sizes.
    async fn size(&self, code: &BlobId) -> Result<Option<u64>, Fetch> {
        let path = self.folder(code).join("size");
        let kept = blobs::store().read(&path).await;
        let kept = kept.and_then(|kept| <[u8; 8]>::try_from(&kept[..]).ok());
        if let Some(kept) = kept {
            return Ok(Some(u64::from_le_bytes(kept)));
        }
        let sizes = self.client.blob_sizes(&[*code]).await;
        let Some(sizes) = sizes.map_err(blobs::fetch_error)? else {
            return Ok(None);
        };
        let size = sizes[0].ok_or(Fetch::NotHeld)?;
        let bytes = size.to_le_bytes();
        let (so_far, landing) = blobs::store().resume(&path, bytes.len() as u64).await;
        let rest = bytes::Bytes::copy_from_slice(&bytes[so_far as usize..]);
        let landing = landing.write(rest).await.map_err(unread)?;
        landing.land().await.map_err(unread)?;
        Ok(Some(size))
    }

    fn folder(&self, code: &BlobId) -> PathBuf {
        self.root.join(abi::hex(code.digest()))
    }

    fn range(&self, code: BlobId, section: &CodeSection) -> Range {
        let CodeSection { name, offset, len } = section;
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        let name = match name.chars().all(plain) {
            true => name.clone(),
            false => abi::hex(name.as_bytes()),
        };
        Range {
            code,
            offset: *offset,
            len: *len,
            path: self.folder(&code).join(format!("{name}-{offset}-{len}")),
        }
    }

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

    pub async fn prefetch(
        &self,
        codes: &[(BlobId, bool)],
        kind: Component,
    ) -> BTreeMap<(BlobId, bool), Read> {
        let mut reads = BTreeMap::new();
        self.read(
            codes,
            kind,
            |_, _| {},
            |code, read| {
                if let Ok(answer) = &read {
                    self.keep_answer((code.0, code.1, kind), answer.clone());
                }
                reads.insert(code, read);
            },
        )
        .await;
        reads
    }

    fn kept_answer(&self, of: &(BlobId, bool, Component)) -> Option<Answer> {
        let answers = self.answers.lock().unwrap_or_else(|p| p.into_inner());
        answers.get(of).cloned()
    }

    fn keep_answer(&self, of: (BlobId, bool, Component), answer: Answer) {
        let mut answers = self.answers.lock().unwrap_or_else(|p| p.into_inner());
        answers.insert(of, answer);
    }

    pub async fn one(
        &self,
        code: BlobId,
        bare: bool,
        kind: Component,
        arriving: impl Fn(BlobId, Arrived) + Clone + rt::MaybeSend + 'static,
    ) -> Read {
        if let Some(answer) = self.kept_answer(&(code, bare, kind)) {
            return Ok(answer);
        }
        let mut read = Err(Fetch::NotHeld);
        self.read(&[(code, bare)], kind, arriving, |_, result| read = result)
            .await;
        if let Ok(Some(part)) = &read {
            self.keep_answer((code, bare, kind), Some(part.clone()));
        }
        read
    }

    fn source(&self, code: BlobId, bare: bool, kind: Component) -> Source {
        if let Some(answer) = self.kept_answer(&(code, bare, kind)) {
            return Source::Answered(Ok(answer));
        }
        let bare_entry_holds_none = bare && kind != Component::View;
        if bare_entry_holds_none {
            return Source::Answered(Ok(None));
        }
        let full_blob = self.verified || bare;
        if full_blob {
            return Source::Whole;
        }
        let layouts = self.layouts.lock().unwrap_or_else(|p| p.into_inner());
        match layouts.get(&code) {
            Some(SectionLayout::Module(sections)) => {
                match sections.iter().find(|s| s.name == kind.name()) {
                    Some(section) => Source::Part(self.range(code, section)),
                    None => Source::Answered(Ok(None)),
                }
            }
            Some(SectionLayout::NoModule) => Source::Answered(Ok(None)),
            Some(SectionLayout::Unread(reason)) => {
                Source::Answered(Err(Fetch::Unreadable(reason.clone())))
            }
            None => Source::Answered(Err(Fetch::NotHeld)),
        }
    }

    pub async fn is_here(&self, code: BlobId, bare: bool, kind: Component) -> bool {
        let kept = match self.source(code, bare, kind) {
            Source::Answered(_) => return true,
            Source::Whole => {
                let blob = blobs::already_kept(&code).await.ok();
                blob.map(|blob| kind.of(blob, bare))
            }
            Source::Part(range) => cached(&range).await.map(Some),
        };
        let is_here = kept.is_some();
        if let Some(part) = kept {
            self.keep_answer((code, bare, kind), part.map(|part| (part, "disk")));
        }
        is_here
    }

    /// `kind`'s part of each of `codes`, in the order they come: the whole blobs and the parts of others are read side
    /// by side, so none waits for one it has nothing to do with. `arriving` hears of what the node is asked for.
    pub async fn read(
        &self,
        codes: &[(BlobId, bool)],
        kind: Component,
        arriving: impl Fn(BlobId, Arrived) + Clone + rt::MaybeSend + 'static,
        each: impl FnMut((BlobId, bool), Read),
    ) {
        let mut whole = Vec::new();
        let mut ranges = Vec::new();
        let each = Mutex::new(each);
        let done = |code, result| (each.lock().unwrap_or_else(|p| p.into_inner()))(code, result);
        for &(code, bare) in codes {
            match self.source(code, bare, kind) {
                Source::Answered(read) => done((code, bare), read),
                Source::Whole => whole.push((code, bare)),
                Source::Part(range) => ranges.push(range),
            }
        }
        let mut ids = Vec::new();
        for (code, _) in &whole {
            if !ids.contains(code) {
                ids.push(*code);
            }
        }
        let whole_blobs =
            blobs::kept_bytes_each(&self.client, &ids, arriving.clone(), |code, result| {
                for (_, bare) in whole.iter().filter(|(id, _)| *id == code) {
                    done(
                        (code, *bare),
                        result
                            .clone()
                            .map(|(blob, from)| kind.of(blob, *bare).map(|blob| (blob, from))),
                    );
                }
            });
        let parts = read_ranges(&self.client, ranges, arriving, |code, read| {
            done((code, false), read)
        });
        futures::join!(whole_blobs, parts);
    }
}

/// Where a read of a part of a code finds it.
enum Source {
    /// Known with nothing read.
    Answered(Read),
    /// In the whole blob, which is read and checked for it.
    Whole,
    Part(Range),
}

struct Range {
    code: BlobId,
    offset: u64,
    len: u64,
    path: PathBuf,
}

fn unread(error: std::io::Error) -> Fetch {
    Fetch::Unreadable(format!("the component bytes were lost: {error}"))
}

async fn cached(range: &Range) -> Option<Blob> {
    let blob = blobs::store().read(&range.path).await?;
    (blob.len() as u64 == range.len).then_some(blob)
}

async fn read_ranges(
    client: &RpcClient,
    ranges: Vec<Range>,
    arriving: impl Fn(BlobId, Arrived) + Clone + rt::MaybeSend + 'static,
    mut each: impl FnMut(BlobId, Read),
) {
    let mut wanted = ranges;
    while !wanted.is_empty() {
        wanted = kept_or_brought(client, wanted, &arriving, &mut each).await;
    }
}

/// Answers those whose bringer, another read, stopped before they came.
async fn kept_or_brought(
    client: &RpcClient,
    wanted: Vec<Range>,
    arriving: &(impl Fn(BlobId, Arrived) + Clone + rt::MaybeSend + 'static),
    each: &mut impl FnMut(BlobId, Read),
) -> Vec<Range> {
    let mut streamed = Vec::new();
    let mut sharing = Vec::new();
    for range in wanted {
        let (mut brings, fetch) = blobs::brought_or_joined(&range.path);
        if let Some(blob) = cached(&range).await {
            if let Some(tell) = brings.take() {
                let _ = tell.send(Ok(blob.clone()));
            }
            each(range.code, Ok(Some((blob, "disk"))));
            continue;
        }
        fetch.heard_by(range.code, arriving);
        match brings {
            Some(tell) => streamed.push((range, tell, fetch)),
            None => sharing.push((range, fetch)),
        }
    }
    let mut planned = Vec::new();
    for (range, tell, fetch) in streamed {
        if range.offset.checked_add(range.len).is_none() {
            let error = Fetch::Unreadable("the section range overflows its body offset".into());
            let _ = tell.send(Err(error.clone()));
            each(range.code, Err(error));
            continue;
        }
        let (so_far, landing) = blobs::store().resume(&range.path, range.len).await;
        planned.push((range, so_far, landing, tell, fetch));
    }
    if !planned.is_empty() {
        let requests = planned
            .iter()
            .map(|(range, so_far, ..)| (range.code, range.offset + so_far, range.len - so_far))
            .collect::<Vec<_>>();
        let mut answer = client
            .blob_ranges_stream(&requests)
            .await
            .map_err(blobs::fetch_error);
        for (range, so_far, landing, tell, fetch) in planned {
            let arrived = match &mut answer {
                Ok(stream) => arrived(stream, &range, so_far, landing, &fetch.coming).await,
                Err(cut) => Err(cut.clone()),
            };
            let read = arrived.unwrap_or_else(|cut| {
                answer = Err(cut.clone());
                Err(cut)
            });
            let _ = tell.send(read.clone());
            each(range.code, read.map(|blob| Some((blob, "node"))));
        }
    }
    let mut stopped = Vec::new();
    for (range, fetch) in sharing {
        match fetch.landed().await {
            Some(read) => each(range.code, read.map(|blob| Some((blob, "node")))),
            None => stopped.push(range),
        }
    }
    stopped
}

async fn arrived(
    stream: &mut noded_client::BlobsStream,
    range: &Range,
    so_far: u64,
    mut landing: Box<dyn Incoming>,
    coming: &blobs::Coming,
) -> Result<blobs::Outcome, Fetch> {
    match stream.next_blob().await.map_err(blobs::fetch_error)? {
        Some(true) => {}
        Some(false) => return Ok(Err(Fetch::NotHeld)),
        None => {
            return Err(Fetch::Unreadable(
                "the component stream ended before its requested records".into(),
            ));
        }
    }
    let mut received = so_far;
    let total = Some(range.len);
    while let Some(piece) = stream.piece().await.map_err(blobs::fetch_error)? {
        received += piece.len() as u64;
        landing = match landing.write(piece).await {
            Ok(landing) => landing,
            Err(lost) => return Ok(Err(unread(lost))),
        };
        coming.is_at(Arrived { received, total });
    }
    if received != range.len {
        return Ok(Err(Fetch::Unreadable(
            "the component length differs from its section index".into(),
        )));
    }
    Ok(landing.land().await.map_err(unread))
}

#[cfg(test)]
mod tests;
