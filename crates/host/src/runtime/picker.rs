//! `file.pick`: files the person picks on this device, in the system's own
//! picker, for one view to put on the network (`op.put`, a
//! `BlobBody::Picked` naming a slice of one). Only the person's press or
//! key opens the picker (`needs_gesture`), as with the clipboard; it opens
//! on the window thread after the tick. The files picked are opened on a
//! blocking thread and held for the view, by handle, until it lets go of
//! them (`file.release`) or goes away. Files pasted (`clipboard.files`)
//! or dropped on the view (`Event::FileDrop`) are held the same way, a
//! pasted picture in an unnamed file of its own; a voice a microphone piece
//! took is held as the recorder coded it. `op.put` reads each slice it names a
//! part at a time ([`read`]) and sends it to the node; `file.read` hands
//! the view the range it asks of one. A view gets each file's own name,
//! never its path.
//!
//! `file.save`: blobs kept on this device as one file. Only the person's
//! press or key opens the system's save dialog; the blobs go from the
//! node to the file chosen (`kernel::spawn_save`), never through the view.
//! `file.save_bytes` keeps bytes the view holds itself the same way, with no
//! node asked and nothing sent.
#[cfg(feature = "ui")]
use super::Seat;
use super::kernel;
use super::wire::methods::{self, Capability, refusal};
use super::{View, wire};
#[cfg(any(feature = "ui", test))]
use crate::contract::Files;
use crate::contract::Picked;
#[cfg(any(feature = "ui", test))]
use ducktape_locale::Tongue;
#[cfg(feature = "ui")]
use gpui_kit::{Context, PathPromptOptions};
use std::collections::HashMap;
#[cfg(any(feature = "ui", test))]
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
#[cfg(feature = "ui")]
use {ducktape_locale::Phrase, noded_client::words};

#[derive(Default)]
pub(super) struct Picker {
    pending: Vec<(u64, methods::Pick)>,
    saves: Vec<(u64, Saving)>,
    previews: Vec<(u64, methods::PreviewFiles)>,
    held: Held,
}

/// What a view asked to save: blobs of the node's, or bytes of its own.
enum Saving {
    Blobs(methods::SaveFile),
    Bytes(methods::SaveBytes),
}

#[derive(Clone, Default)]
pub(super) struct Held(Arc<Mutex<Open>>);

#[derive(Default)]
struct Open {
    next: u64,
    files: HashMap<u64, Arc<dyn Picked>>,
}

impl Held {
    #[cfg(any(feature = "ui", test))]
    pub(super) fn hold(&self, files: Vec<Box<dyn Picked>>) -> Vec<methods::Picked> {
        let open = &mut *self.0.lock().expect("held files");
        files
            .into_iter()
            .map(|picked| {
                open.next += 1;
                let told = methods::Picked {
                    name: picked.name().to_owned(),
                    size: picked.len(),
                    file: open.next,
                };
                open.files.insert(open.next, Arc::from(picked));
                told
            })
            .collect()
    }

    #[cfg(feature = "av")]
    pub(super) fn holder(self) -> crate::render::Holds {
        Arc::new(move |file| self.hold(vec![file]).remove(0))
    }

    fn get(&self, handle: u64) -> Option<Arc<dyn Picked>> {
        let open = self.0.lock().expect("held files");
        open.files.get(&handle).cloned()
    }

    fn release(&self, handles: &[u64]) {
        let open = &mut *self.0.lock().expect("held files");
        for handle in handles {
            open.files.remove(handle);
        }
    }
}

impl Picker {
    pub(super) fn is_in_use(&self) -> bool {
        let holds_files = !self.held.0.lock().expect("held files").files.is_empty();
        let asks = !self.pending.is_empty() || !self.saves.is_empty() || !self.previews.is_empty();
        holds_files || asks
    }

    pub(super) fn cancel(&mut self, id: u64) {
        self.pending.retain(|(pending, _)| *pending != id);
        self.saves.retain(|(pending, _)| *pending != id);
        self.previews.retain(|(pending, _)| *pending != id);
    }

    pub(super) fn picked(&self, handle: u64) -> Option<Arc<dyn Picked>> {
        self.held.get(handle)
    }

    #[cfg(feature = "ui")]
    pub(super) fn held(&self) -> Held {
        self.held.clone()
    }

    #[cfg(test)]
    pub(super) fn pick(&self, paths: Vec<PathBuf>) -> Vec<methods::Picked> {
        self.held.hold(open_paths(paths).expect("opened"))
    }
}

pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
) -> bool {
    match (capability, operation) {
        (Capability::File, "pick") => pick(view, id, payload),
        (Capability::File, "preview") => preview_request(view, id, payload),
        (Capability::File, "read") => read_file(view, id, payload),
        (Capability::File, "release") => release(view, id, payload),
        (Capability::File, "save") => save(view, id, payload, Saving::Blobs),
        (Capability::File, "save_bytes") => save(view, id, payload, Saving::Bytes),
        (Capability::File, "shrink") => shrink(view, id, payload),
        _ => return false,
    }
    true
}

fn pick(view: &mut View, id: u64, payload: &[u8]) {
    match wire::decode_asked::<methods::Pick>(payload) {
        Ok(_) if !view.take_activation() => view.refuse(
            id,
            refusal::NEEDS_GESTURE,
            "`file.pick` needs a press or key",
        ),
        Ok(pick) => view.picker.pending.push((id, pick)),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn read_file(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::ReadFile>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let Some(picked) = view.picker.picked(ask.file) else {
        let unheld = format!("file {} is not one the view holds", ask.file);
        return view.refuse(id, refusal::MALFORMED_REQUEST, unheld);
    };
    let end = ask.offset.checked_add(ask.len);
    if end.is_none_or(|end| end > picked.len()) {
        let past = format!(
            "{} bytes from {} are past the end of file {}, {} bytes",
            ask.len,
            ask.offset,
            ask.file,
            picked.len()
        );
        return view.refuse(id, refusal::MALFORMED_REQUEST, past);
    }
    kernel::spawn_reply(view, id, async move {
        let bytes = read_whole(&*picked, ask.offset, ask.len).await?;
        Ok(wire::encode(&bytes))
    });
}

async fn read_whole(picked: &dyn Picked, offset: u64, len: u64) -> Result<Vec<u8>, wire::Error> {
    use futures::StreamExt as _;
    let mut parts = picked.read(offset, len);
    let mut bytes = Vec::new();
    while let Some(part) = parts.next().await {
        bytes.extend_from_slice(&part.map_err(fault)?);
    }
    Ok(bytes)
}

fn release(view: &mut View, id: u64, payload: &[u8]) {
    match wire::decode_asked::<Vec<u64>>(payload) {
        Ok(handles) => {
            view.picker.held.release(&handles);
            view.done(id);
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn preview_request(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match wire::decode_asked::<methods::PreviewFiles>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if ask.selected as usize >= ask.files.len() {
        return view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "The selected preview file is absent.",
        );
    }
    if !view.take_activation() {
        return view.refuse(
            id,
            refusal::NEEDS_GESTURE,
            "`file.preview` needs a press or key",
        );
    }
    view.picker.previews.push((id, ask));
}

fn save<T: serde::de::DeserializeOwned>(
    view: &mut View,
    id: u64,
    payload: &[u8],
    saving: fn(T) -> Saving,
) {
    match wire::decode_asked::<T>(payload) {
        Ok(_) if !view.take_activation() => {
            view.refuse(id, refusal::NEEDS_GESTURE, "a save needs a press or key")
        }
        Ok(save) => view.picker.saves.push((id, saving(save))),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn shrink(view: &mut View, id: u64, payload: &[u8]) {
    match methods::decode::<methods::ShrinkPicture>(payload) {
        #[cfg(feature = "ui")]
        Ok(ask) => kernel::spawn_shrink(view, id, ask),
        #[cfg(not(feature = "ui"))]
        Ok(_) => view.refuse(id, refusal::UNKNOWN_REQUEST, "This host draws no pictures."),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

#[cfg(feature = "ui")]
pub(super) fn mount(view: &mut View, cx: &mut Context<Seat>) {
    for (id, ask) in std::mem::take(&mut view.picker.previews) {
        if !kernel::reaches_node(view, id) {
            continue;
        }
        match crate::contract::os().files() {
            Some(files) => kernel::spawn_preview(view, id, ask, files),
            None => view.refuse(
                id,
                refusal::UNKNOWN_REQUEST,
                "This device has no native file viewer.",
            ),
        }
    }

    for (id, pick) in std::mem::take(&mut view.picker.pending) {
        if let Some(files) = crate::contract::os().files() {
            let picked = shell_pick(files, pick.multiple);
            let held = view.picker.held.clone();
            kernel::spawn_reply(view, id, async move {
                let files = picked.await?;
                Ok(wire::encode(&held.hold(files)))
            });
            continue;
        }
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: pick.multiple,
            prompt: None,
        });
        let held = view.picker.held.clone();
        kernel::spawn_reply(view, id, async move {
            let paths = match prompt.await {
                Err(_) => Vec::new(),
                Ok(Err(error)) => return Err(fault(error.to_string())),
                Ok(Ok(paths)) => paths.unwrap_or_default(),
            };
            let files = rt::task::blocking(move || open_paths(paths))
                .await
                .unwrap_or_else(|error| Err(fault(error.to_string())))?;
            Ok(wire::encode(&held.hold(files)))
        });
    }
    for (id, saving) in std::mem::take(&mut view.picker.saves) {
        match saving {
            Saving::Blobs(save) if kernel::reaches_node(view, id) => {
                match crate::contract::os().files() {
                    Some(files) => kernel::spawn_keep(view, id, save, files),
                    None => {
                        let chosen = new_path(&save.name, cx);
                        kernel::spawn_save(view, id, save, chosen);
                    }
                }
            }
            Saving::Blobs(_) => {}
            Saving::Bytes(save) => save_bytes(view, id, save, cx),
        }
    }
}

#[cfg(feature = "ui")]
fn new_path(
    name: &str,
    cx: &mut Context<Seat>,
) -> impl std::future::Future<Output = Result<Option<PathBuf>, wire::Error>> + use<> {
    let prompt = cx.prompt_for_new_path(&crate::files::downloads(), Some(name));
    async move {
        match prompt.await {
            Err(_) => Ok(None),
            Ok(Err(error)) => Err(fault(error.to_string())),
            Ok(Ok(path)) => Ok(path),
        }
    }
}

#[cfg(feature = "ui")]
fn save_bytes(view: &mut View, id: u64, save: methods::SaveBytes, cx: &mut Context<Seat>) {
    let methods::SaveBytes { name, bytes } = save;
    let whole: crate::contract::Parts = Box::pin(futures::stream::iter([Ok(bytes)]));
    if let Some(files) = crate::contract::os().files() {
        return kernel::spawn_reply(view, id, async move {
            keep(files, &name, whole, Failed::default()).await
        });
    }
    let chosen = new_path(&name, cx);
    kernel::spawn_reply(view, id, async move {
        match chosen.await? {
            Some(path) => write(path, &name, whole, Failed::default()).await,
            None => Ok(wire::encode(&false)),
        }
    });
}

/// Writes `parts` on a blocking thread to a new file beside `path`, which
/// takes its place once every one is written (`true`). A write that fails or
/// is dropped leaves what was there as it was, and nothing beside it. A part
/// that could not be read is refused as `failed` says, a file that cannot be
/// written `host_fault`, naming it by its name alone.
#[cfg(feature = "ui")]
pub(in crate::runtime) async fn write(
    path: PathBuf,
    name: &str,
    mut parts: crate::contract::Parts,
    failed: Failed,
) -> Result<Vec<u8>, wire::Error> {
    use futures::StreamExt as _;
    use std::io::Write as _;
    let named = |error: std::io::Error| fault(format!("{name}: {error}"));
    let lost = |error: rt::task::Lost| fault(error.to_string());
    let folder = path
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(std::path::Path::new("."))
        .to_path_buf();
    let beside = rt::task::blocking(move || beside(&folder)).await;
    let mut file = beside.map_err(lost)?.map_err(named)?;
    while let Some(part) = parts.next().await {
        let part = part.map_err(|error| refused_by(&failed, error))?;
        let written = rt::task::blocking(move || file.write_all(&part).map(|()| file)).await;
        file = written.map_err(lost)?.map_err(named)?;
    }
    let kept = rt::task::blocking(move || file.persist(path)).await;
    kept.map_err(lost)?
        .map_err(|persisting| named(persisting.error))?;
    Ok(wire::encode(&true))
}

/// A new file in `folder` for a save to write, made as `File::create`
/// makes one (the umask applied, not a temporary file's 0600), and removed
/// if it is dropped before it takes the chosen file's place.
#[cfg(feature = "ui")]
fn beside(folder: &std::path::Path) -> std::io::Result<tempfile::NamedTempFile> {
    tempfile::Builder::new()
        .prefix(".ducktape-save-")
        .make_in(folder, |path| {
            std::fs::File::options()
                .write(true)
                .create_new(true)
                .open(path)
        })
}

#[cfg(feature = "ui")]
pub(super) fn dropped(
    view: &View,
    handler: u32,
    paths: Vec<PathBuf>,
) -> tokio::sync::oneshot::Receiver<Phrase> {
    let held = view.picker.held.clone();
    let opened = opened(crate::contract::os().files(), paths);
    let (tell, unopened) = tokio::sync::oneshot::channel();
    kernel::spawn_event(view, async move {
        match opened.await {
            Ok(files) => Some(wire::Event::FileDrop {
                handler,
                files: held.hold(files),
            }),
            Err(why) => {
                let _ = tell.send(why);
                None
            }
        }
    });
    unopened
}

/// The files a drop or a paste named by `paths`: the shell's own where it holds them, as a browser
/// gives a page a file and no path to it, else the disk's.
#[cfg(any(feature = "ui", test))]
pub(super) fn opened(
    shell: Option<&dyn Files>,
    paths: Vec<PathBuf>,
) -> impl std::future::Future<Output = Result<Vec<Box<dyn Picked>>, Phrase>> + use<> {
    let held = shell.and_then(|files| files.dropped(&paths));
    async move {
        if let Some(held) = held {
            return held;
        }
        rt::task::blocking(move || crate::files::open_paths(paths))
            .await
            .unwrap_or_else(|error| Err(words::own(error.to_string())))
            .map(crate::files::handles)
    }
}

/// A picture off the clipboard, held outside the app's memory for as long as a view keeps it: by the
/// shell where there is no disk, as in a browser's page, else in a file without a name.
#[cfg(any(feature = "ui", test))]
pub(super) fn copied(
    shell: Option<&dyn Files>,
    name: String,
    bytes: Vec<u8>,
) -> impl std::future::Future<Output = Result<Box<dyn Picked>, wire::Error>> + use<> {
    let held = shell.and_then(|files| files.hold(&name, &bytes));
    async move {
        if let Some(held) = held {
            return held.map_err(fault);
        }
        let written = rt::task::blocking(move || crate::files::Opened::bytes(name, &bytes)).await;
        let written = written.unwrap_or_else(|error| Err(error.to_string()));
        Ok(Box::new(written.map_err(fault)?))
    }
}

#[cfg(any(feature = "ui", test))]
pub(super) fn unopened(why: Phrase) -> wire::Error {
    fault(why.of(Tongue::English).to_string())
}

#[cfg(any(feature = "ui", test))]
fn open_paths(paths: Vec<PathBuf>) -> Result<Vec<Box<dyn Picked>>, wire::Error> {
    crate::files::open_paths(paths)
        .map(crate::files::handles)
        .map_err(unopened)
}

#[cfg(any(feature = "ui", test))]
fn shell_pick(
    files: &dyn Files,
    multiple: bool,
) -> impl std::future::Future<Output = Result<Vec<Box<dyn Picked>>, wire::Error>> + use<> {
    let (picked, answer) = tokio::sync::oneshot::channel();
    files.pick(
        multiple,
        Box::new(move |paths| {
            let _ = picked.send(paths);
        }),
    );
    async move {
        match answer.await {
            Err(_) | Ok(Ok(None)) => Ok(Vec::new()),
            Ok(Ok(Some(files))) => Ok(files),
            Ok(Err(error)) => Err(fault(error)),
        }
    }
}

#[cfg(any(feature = "ui", test))]
struct UnkeptOnDrop(Option<crate::contract::Unkeep>);

#[cfg(any(feature = "ui", test))]
impl Drop for UnkeptOnDrop {
    fn drop(&mut self) {
        if let Some(unkeep) = self.0.take() {
            unkeep();
        }
    }
}

#[cfg(any(feature = "ui", test))]
pub(in crate::runtime) async fn preview(
    files: &dyn Files,
    items: Vec<(String, crate::contract::Parts)>,
    selected: u32,
) -> Result<Vec<u8>, wire::Error> {
    let (kept, answer) = tokio::sync::oneshot::channel();
    let unkeep = files.preview(
        items,
        selected,
        Box::new(move |done| {
            let _ = kept.send(done);
        }),
    );
    let _unkept_on_drop = UnkeptOnDrop(Some(unkeep));
    match answer.await {
        Err(_) => Ok(wire::encode(&false)),
        Ok(Ok(done)) => Ok(wire::encode(&done)),
        Ok(Err(error)) => Err(fault(error)),
    }
}

#[cfg(any(feature = "ui", test))]
pub(in crate::runtime) async fn keep(
    files: &dyn Files,
    name: &str,
    parts: crate::contract::Parts,
    failed: Failed,
) -> Result<Vec<u8>, wire::Error> {
    let (kept, answer) = tokio::sync::oneshot::channel();
    let unkeep = files.keep(
        name,
        parts,
        Box::new(move |done| {
            let _ = kept.send(done);
        }),
    );
    let _unkept_on_drop = UnkeptOnDrop(Some(unkeep));
    match answer.await {
        Err(_) => Ok(wire::encode(&false)),
        Ok(Ok(done)) => Ok(wire::encode(&done)),
        Ok(Err(error)) => Err(refused_by(&failed, error)),
    }
}

/// Why the parts of a file stopped, where they were read from a node: what a
/// save of them is then refused with.
#[cfg(any(feature = "ui", test))]
pub(in crate::runtime) type Failed = Arc<Mutex<Option<wire::Error>>>;

#[cfg(any(feature = "ui", test))]
fn refused_by(failed: &Failed, error: String) -> wire::Error {
    let refusal = failed.lock().expect("a save's refusal").take();
    refusal.unwrap_or_else(|| fault(error))
}

pub(super) fn fault(message: String) -> wire::Error {
    wire::Error::new(refusal::HOST_FAULT, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{Parts, Picked};
    use futures::StreamExt as _;

    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        let runtime = tokio::runtime::Builder::new_current_thread().build();
        runtime.unwrap().block_on(future)
    }

    fn read(held: &Held, file: u64, offset: u64, len: u64) -> Vec<u8> {
        let picked = held.get(file).expect("held");
        run(read_whole(&*picked, offset, len)).expect("read")
    }

    #[cfg(feature = "ui")]
    #[test]
    fn a_folder_dropped_on_a_view_says_so_and_a_file_opens() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tape.txt");
        std::fs::write(&file, b"tape").unwrap();
        let view = kernel::tests::view();
        let folder = dropped(&view, 3, vec![dir.path().to_path_buf()]);
        let why = folder.blocking_recv().expect("nothing said");
        assert!(why.of(Tongue::English).contains(" is a folder. "));
        assert!(dropped(&view, 3, vec![file]).blocking_recv().is_err());
    }

    #[test]
    fn a_pasted_file_is_the_shells_where_it_holds_it_and_else_the_disks() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tape.txt");
        std::fs::write(&file, b"tape").unwrap();
        let name = |shell: Shell| {
            let files = run(opened(Some(&shell), vec![file.clone()])).ok().unwrap();
            files[0].name().to_owned()
        };
        let held: Box<dyn Picked> = Box::new(InParts {
            name: "budget.xlsx".into(),
            bytes: Vec::new(),
        });
        assert_eq!(name(shell(Some(Ok(Some(vec![held]))))), "budget.xlsx");
        assert_eq!(name(shell(None)), "tape.txt");
    }

    struct InParts {
        name: String,
        bytes: Vec<u8>,
    }

    impl Picked for InParts {
        fn name(&self) -> &str {
            &self.name
        }

        fn len(&self) -> u64 {
            self.bytes.len() as u64
        }

        fn read(&self, offset: u64, len: u64) -> Parts {
            let slice = &self.bytes[offset as usize..(offset + len) as usize];
            let parts: Vec<Result<Vec<u8>, String>> =
                slice.chunks(3).map(|part| Ok(part.to_vec())).collect();
            Box::pin(futures::stream::iter(parts))
        }
    }

    fn in_parts(name: &str, bytes: &[u8]) -> Box<dyn Picked> {
        Box::new(InParts {
            name: name.into(),
            bytes: bytes.to_vec(),
        })
    }

    type Picks = Result<Option<Vec<Box<dyn Picked>>>, String>;

    struct Shell {
        picked: Mutex<Option<Picks>>,
        kept: &'static [u8],
    }

    impl Files for Shell {
        fn pick(&self, _: bool, done: crate::contract::PickDone) {
            if let Some(picked) = self.picked.lock().unwrap().take() {
                done(picked);
            }
        }

        fn dropped(&self, _: &[PathBuf]) -> Option<Result<Vec<Box<dyn Picked>>, Phrase>> {
            let held = self.picked.lock().unwrap().take()?;
            Some(Ok(held.unwrap().unwrap_or_default()))
        }

        fn keep(
            &self,
            _: &str,
            parts: Parts,
            done: crate::contract::KeepDone,
        ) -> crate::contract::Unkeep {
            let parts: Vec<_> = futures::executor::block_on(parts.collect());
            let bytes: Result<Vec<Vec<u8>>, String> = parts.into_iter().collect();
            done(bytes.map(|bytes| bytes.concat() == self.kept));
            Box::new(|| {})
        }
    }

    fn shell(picked: Option<Picks>) -> Shell {
        Shell {
            picked: Mutex::new(picked),
            kept: b"",
        }
    }

    fn parts_of(pieces: Vec<Result<Vec<u8>, String>>) -> Parts {
        Box::pin(futures::stream::iter(pieces))
    }

    #[test]
    fn a_file_is_named_without_its_folder_and_read_a_slice_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("sub")).unwrap();
        let path = dir.path().join("sub").join("tape.txt");
        std::fs::write(&path, b"duck tape").unwrap();
        let held = Held::default();
        let picked = held.hold(open_paths(vec![path]).unwrap());
        assert_eq!(
            picked,
            [methods::Picked {
                name: "tape.txt".into(),
                size: 9,
                file: 1,
            }]
        );
        assert_eq!(read(&held, 1, 0, 4), b"duck");
        assert_eq!(read(&held, 1, 5, 4), b"tape");
    }

    #[test]
    fn a_second_pick_keeps_the_first_and_a_release_lets_go_of_its_files() {
        let held = Held::default();
        held.hold(vec![in_parts("a.txt", b"a")]);
        let again = held.hold(vec![in_parts("b.txt", b"b")]);
        assert_eq!(again[0].file, 2);
        assert_eq!(read(&held, 1, 0, 1), b"a", "the first pick stays");
        held.release(&[1, 7]);
        assert!(held.get(1).is_none(), "released");
        assert_eq!(read(&held, 2, 0, 1), b"b", "the other stays");
    }

    #[test]
    fn a_handle_of_another_kind_is_held_and_read_from_its_own_parts() {
        let held = Held::default();
        let picked = held.hold(vec![in_parts("tape.bin", b"0123456789")]);
        assert_eq!((picked[0].name.as_str(), picked[0].size), ("tape.bin", 10));
        assert_eq!(read(&held, 1, 2, 7), b"2345678");
    }

    #[test]
    fn a_pasted_picture_is_held_in_a_file_and_read_as_one() {
        let held = Held::default();
        let picture = run(copied(None, "image.png".into(), b"picture".to_vec()));
        let picked = held.hold(vec![picture.ok().unwrap()]);
        assert_eq!((picked[0].name.as_str(), picked[0].size), ("image.png", 7));
        assert_eq!(read(&held, 1, 2, 3), b"ctu");
    }

    #[test]
    fn a_shells_pick_answers_its_own_handles() {
        let picks = Ok(Some(vec![in_parts("tape.png", b"tape")]));
        let held = Held::default();
        let picked = held.hold(run(shell_pick(&shell(Some(picks)), true)).unwrap());
        assert_eq!((picked[0].name.as_str(), picked[0].size), ("tape.png", 4));
        assert_eq!(read(&held, 1, 0, 4), b"tape");
    }

    #[test]
    fn a_shell_pick_cancelled_or_unanswered_picks_nothing_and_a_failed_one_says_why() {
        assert!(
            run(shell_pick(&shell(Some(Ok(None))), false))
                .unwrap()
                .is_empty()
        );
        assert!(run(shell_pick(&shell(None), false)).unwrap().is_empty());
        let failed = run(shell_pick(&shell(Some(Err("no window".into()))), false));
        assert_eq!(failed.map(|_| ()).unwrap_err().message, "no window");
    }

    #[test]
    fn a_kept_file_answers_the_shells_word() {
        let keeping = |kept| Shell {
            picked: Mutex::new(None),
            kept,
        };
        let parts = || parts_of(vec![Ok(b"ke".to_vec()), Ok(b"pt".to_vec())]);
        let unfailed = || Arc::new(Mutex::new(None));
        let kept = run(keep(&keeping(b"kept"), "tape.txt", parts(), unfailed())).unwrap();
        assert_eq!(kept, wire::encode(&true));
        let other = run(keep(&keeping(b"other"), "tape.txt", parts(), unfailed())).unwrap();
        assert_eq!(other, wire::encode(&false));
    }

    #[test]
    fn a_keep_refused_for_a_failed_part_keeps_that_parts_own_refusal() {
        let missing = wire::Error::new(refusal::NODE_FAILED, "the node holds no blob");
        let failed = Arc::new(Mutex::new(Some(missing)));
        let parts = parts_of(vec![Err("the node holds no blob".into())]);
        let refused = run(keep(&shell(None), "tape.txt", parts, failed)).unwrap_err();
        assert_eq!(refused.code, refusal::NODE_FAILED);
        let parts = parts_of(vec![Err("the disk is full".into())]);
        let unfailed = Arc::new(Mutex::new(None));
        let refused = run(keep(&shell(None), "tape.txt", parts, unfailed)).unwrap_err();
        assert_eq!(refused.code, refusal::HOST_FAULT);
    }

    struct ShowsLater {
        done: Mutex<Option<crate::contract::KeepDone>>,
        unkept: Arc<std::sync::atomic::AtomicBool>,
    }

    impl Files for ShowsLater {
        fn pick(&self, _: bool, _: crate::contract::PickDone) {}

        fn preview(
            &self,
            files: Vec<(String, Parts)>,
            selected: u32,
            done: crate::contract::KeepDone,
        ) -> crate::contract::Unkeep {
            assert_eq!(selected, 1);
            assert_eq!(
                files
                    .iter()
                    .map(|(name, _)| name.as_str())
                    .collect::<Vec<_>>(),
                ["first.png", "next.png"]
            );
            self.keep("", parts_of(Vec::new()), done)
        }

        fn keep(
            &self,
            _: &str,
            _: Parts,
            done: crate::contract::KeepDone,
        ) -> crate::contract::Unkeep {
            *self.done.lock().unwrap() = Some(done);
            let unkept = self.unkept.clone();
            Box::new(move || unkept.store(true, std::sync::atomic::Ordering::SeqCst))
        }
    }

    #[test]
    fn a_keep_the_view_lets_go_of_after_the_hand_off_is_unkept() {
        let shell = ShowsLater {
            done: Mutex::new(None),
            unkept: Default::default(),
        };
        let unfailed = Arc::new(Mutex::new(None));
        let mut keeping = Box::pin(keep(&shell, "tape.txt", parts_of(Vec::new()), unfailed));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(
            keeping.as_mut().poll(&mut cx).is_pending(),
            "handed to the shell"
        );
        drop(keeping);
        assert!(
            shell.unkept.load(std::sync::atomic::Ordering::SeqCst),
            "the shell hears the host let go"
        );
        assert!(
            shell.done.lock().unwrap().is_some(),
            "the shell still holds the keep"
        );
    }
    #[cfg(feature = "ui")]
    #[test]
    fn a_write_takes_the_files_place_only_once_all_of_it_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("receipt.pdf");
        std::fs::write(&path, b"kept").unwrap();
        let alone = || std::fs::read_dir(dir.path()).unwrap().count() == 1;
        let written = |pieces| {
            let parts = parts_of(pieces);
            run(write(path.clone(), "receipt.pdf", parts, Failed::default()))
        };

        let cut_short = written(vec![Ok(b"ne".to_vec()), Err("cut short".into())]);
        assert_eq!(cut_short, Err(fault("cut short".into())));
        assert_eq!(std::fs::read(&path).unwrap(), b"kept");
        assert!(alone(), "nothing is left beside it");

        let whole = written(vec![Ok(b"ne".to_vec()), Ok(b"w".to_vec())]);
        assert_eq!(whole, Ok(wire::encode(&true)));
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert!(alone(), "the new file took the old one's place");
    }

    fn preview_items() -> Vec<(String, Parts)> {
        vec![
            ("first.png".into(), parts_of(Vec::new())),
            ("next.png".into(), parts_of(Vec::new())),
        ]
    }

    #[test]
    fn a_native_preview_waits_for_completion_and_passes_its_answer() {
        for answer in [Ok(true), Ok(false), Err("native viewer failed".into())] {
            let shell = ShowsLater {
                done: Mutex::new(None),
                unkept: Default::default(),
            };
            let mut shown = Box::pin(preview(&shell, preview_items(), 1));
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(shown.as_mut().poll(&mut cx).is_pending());
            shell.done.lock().unwrap().take().unwrap()(answer.clone());
            let result = run(shown);
            match answer {
                Ok(done) => assert_eq!(result.unwrap(), wire::encode(&done)),
                Err(error) => assert_eq!(result.unwrap_err().message, error),
            }
        }
    }

    #[test]
    fn a_native_preview_cancelled_by_the_view_releases_its_native_request() {
        let shell = ShowsLater {
            done: Mutex::new(None),
            unkept: Default::default(),
        };
        let mut shown = Box::pin(preview(&shell, preview_items(), 1));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(shown.as_mut().poll(&mut cx).is_pending());
        drop(shown);
        assert!(shell.unkept.load(std::sync::atomic::Ordering::SeqCst));
        shell.done.lock().unwrap().take().unwrap()(Ok(true));
    }

    #[cfg(feature = "ui")]
    #[test]
    fn native_preview_validation_precedes_activation_and_consumes_one_press() {
        let mut view = crate::runtime::kernel::tests::view();
        let request = methods::PreviewFiles::new(
            vec![methods::SaveFile {
                name: "photo.png".into(),
                blobs: Vec::new(),
            }],
            0,
        );
        let refusal_code = |view: &mut View| match view.pending.pop().unwrap() {
            wire::Event::Response {
                result: Err(error), ..
            } => error.code,
            other => panic!("{other:?}"),
        };
        preview_request(&mut view, 1, &wire::encode(&request));
        assert_eq!(refusal_code(&mut view), refusal::NEEDS_GESTURE);
        view.activation = Some(crate::runtime::view::Press::now());
        let invalid = methods::PreviewFiles::new(Vec::new(), 0);
        preview_request(&mut view, 2, &wire::encode(&invalid));
        assert_eq!(refusal_code(&mut view), refusal::MALFORMED_REQUEST);
        preview_request(&mut view, 3, &wire::encode(&request));
        assert_eq!(view.picker.previews, [(3, request.clone())]);
        preview_request(&mut view, 4, &wire::encode(&request));
        assert_eq!(refusal_code(&mut view), refusal::NEEDS_GESTURE);
        view.picker.cancel(3);
        assert!(view.picker.previews.is_empty());
    }
}
