//! Where this device keeps the code it read from nodes, so that none is fetched twice: files in the cache folder on a
//! desktop and a phone ([`CacheFolder`]), the browser's own store on a page. An entry is there whole or not at all, and its
//! bytes never change. Any of them may go at any time, since a node gives it again, so the bytes of one that could not
//! be kept are still its reader's.

use super::{Blob, PROGRAM};
use bytes::Bytes;
use ducktape_locale::{Told, phrase};
use std::fs::File;
use std::io::{Error, Result, Write as _};
use std::path::{Path, PathBuf};

const PROGRAMS: &str = "program";
const EVERY_PROGRAM_IS_LISTED: &str = "program.listed";

pub trait CodeStore: Send + Sync {
    /// What is kept at `path`, none where nothing is or it does not read.
    fn read(&self, path: &Path) -> rt::Fut<'static, Option<Blob>>;
    /// A blob on its way to `path`. One given up before it landed leaves nothing.
    fn begin(&self, path: &Path) -> rt::Fut<'static, Box<dyn Incoming>>;
    /// A section of `len` bytes on its way to `path`, and how many of them an earlier read that was cut off left here.
    fn resume(&self, path: &Path, len: u64) -> rt::Fut<'static, (u64, Box<dyn Incoming>)>;
    /// The blobs kept in `folder` that are a program's code.
    fn programs(&self, folder: &Path) -> rt::Fut<'static, Vec<PathBuf>>;
    fn folders(&self, folder: &Path) -> rt::Fut<'static, Vec<PathBuf>>;
    /// Lets go of the blob or the folder at `path`: a read that begins after this finds none of it.
    fn remove(&self, path: &Path) -> bool;
}

/// Bytes on their way into the store, handed over in the order they come. It fails only where bytes it took are lost.
pub trait Incoming: rt::MaybeSend {
    fn write(self: Box<Self>, piece: Bytes) -> rt::Fut<'static, Result<Box<dyn Incoming>>>;
    /// Whether the store keeps what came so far, rather than only holds it in memory for whoever reads it.
    fn is_kept(&self) -> bool;
    fn land(self: Box<Self>) -> rt::Fut<'static, Result<Blob>>;
}

pub(in crate::backend) fn store() -> &'static dyn CodeStore {
    crate::contract::os().code()
}

/// A file each, mapped where it is read. A blob that is a program's code is written down as it lands (an empty file of
/// its name under `program`), so nobody looks through the blobs for them; what an app older than that kept is looked
/// through once.
pub struct CacheFolder;

struct FileLanding {
    to: PathBuf,
    written: u64,
    coming: Coming,
}

enum Coming {
    Blob(tempfile::NamedTempFile),
    Section(File, PathBuf),
    /// The disk took no more.
    Held(Vec<u8>),
}

impl CodeStore for CacheFolder {
    fn read(&self, path: &Path) -> rt::Fut<'static, Option<Blob>> {
        let path = path.to_owned();
        let read = rt::task::blocking(move || Blob::mapped(&path).ok());
        Box::pin(async move { read.await.ok().flatten() })
    }

    fn begin(&self, path: &Path) -> rt::Fut<'static, Box<dyn Incoming>> {
        let to = path.to_owned();
        let begun = rt::task::blocking(move || FileLanding::begun(to));
        Box::pin(async move { Box::new(unless_lost(begun.await)) as Box<dyn Incoming> })
    }

    fn resume(&self, path: &Path, len: u64) -> rt::Fut<'static, (u64, Box<dyn Incoming>)> {
        let to = path.to_owned();
        let resumed = rt::task::blocking(move || FileLanding::resumed(to, len));
        Box::pin(async move {
            let landing = unless_lost(resumed.await);
            (landing.written, Box::new(landing) as Box<dyn Incoming>)
        })
    }

    fn programs(&self, folder: &Path) -> rt::Fut<'static, Vec<PathBuf>> {
        let folder = folder.to_owned();
        let kept = rt::task::blocking(move || {
            list_the_programs_an_older_app_kept(&folder);
            let names = names_in(&folder.join(PROGRAMS));
            names.map(|name| folder.join(name)).collect()
        });
        Box::pin(async move { kept.await.unwrap_or_default() })
    }

    fn folders(&self, folder: &Path) -> rt::Fut<'static, Vec<PathBuf>> {
        let folder = folder.to_owned();
        let found = rt::task::blocking(move || {
            let entries = names_in(&folder).map(|name| folder.join(name));
            entries.filter(|path| path.is_dir()).collect()
        });
        Box::pin(async move { found.await.unwrap_or_default() })
    }

    fn remove(&self, path: &Path) -> bool {
        let gone = match path.is_dir() {
            true => std::fs::remove_dir_all(path),
            false => std::fs::remove_file(path),
        };
        if !path.exists() {
            let _ = std::fs::remove_file(listed_as_a_program(path));
        }
        gone.is_ok()
    }
}

impl Incoming for FileLanding {
    fn write(self: Box<Self>, piece: Bytes) -> rt::Fut<'static, Result<Box<dyn Incoming>>> {
        let written = rt::task::blocking(move || self.took(&piece));
        Box::pin(async move {
            let landing = written.await.map_err(Error::other)??;
            Ok(Box::new(landing) as Box<dyn Incoming>)
        })
    }

    fn is_kept(&self) -> bool {
        !matches!(self.coming, Coming::Held(_))
    }

    fn land(self: Box<Self>) -> rt::Fut<'static, Result<Blob>> {
        let landed = rt::task::blocking(move || self.landed());
        Box::pin(async move { landed.await.map_err(Error::other)? })
    }
}

fn unless_lost(begun: std::result::Result<FileLanding, rt::task::Lost>) -> FileLanding {
    begun.unwrap_or_else(|lost| FileLanding::held(PathBuf::new(), &Error::other(lost)))
}

impl FileLanding {
    fn begun(to: PathBuf) -> Self {
        match landing(&to) {
            Ok(file) => Self {
                to,
                written: 0,
                coming: Coming::Blob(file),
            },
            Err(error) => Self::held(to, &error),
        }
    }

    /// Another Ducktape on this device may be bringing the same section: the one that holds the file goes on with it.
    fn resumed(to: PathBuf, len: u64) -> Self {
        let mut partial = to.clone().into_os_string();
        partial.push(".partial");
        let partial = PathBuf::from(partial);
        let opened = || {
            std::fs::create_dir_all(to.parent().unwrap_or(&to))?;
            let mut options = File::options();
            let file = options.create(true).append(true).open(&partial)?;
            if let Err(std::fs::TryLockError::WouldBlock) = file.try_lock() {
                return Ok(None);
            }
            let left = file.metadata()?.len();
            if left > len {
                file.set_len(0)?;
            }
            Ok(Some((file, if left > len { 0 } else { left })))
        };
        match opened() {
            Ok(Some((file, written))) => Self {
                to,
                written,
                coming: Coming::Section(file, partial),
            },
            Ok(None) => Self::begun(to),
            Err(error) => Self::held(to, &error),
        }
    }

    fn held(to: PathBuf, error: &Error) -> Self {
        not_kept(error);
        Self {
            to,
            written: 0,
            coming: Coming::Held(Vec::new()),
        }
    }

    fn took(mut self, piece: &[u8]) -> Result<Self> {
        let (wrote, at) = match &mut self.coming {
            Coming::Blob(file) => (file.write_all(piece), file.path().to_owned()),
            Coming::Section(file, partial) => (file.write_all(piece), partial.clone()),
            Coming::Held(bytes) => {
                bytes.extend_from_slice(piece);
                return Ok(self);
            }
        };
        if let Err(error) = wrote {
            not_kept(&error);
            let mut bytes = std::fs::read(at)?;
            bytes.truncate(self.written as usize);
            bytes.extend_from_slice(piece);
            self.coming = Coming::Held(bytes);
            return Ok(self);
        }
        self.written += piece.len() as u64;
        Ok(self)
    }

    fn landed(self) -> Result<Blob> {
        let to = self.to;
        let placed = match self.coming {
            Coming::Held(bytes) => return Ok(bytes.into()),
            Coming::Blob(file) => placed(file, &to),
            Coming::Section(file, partial) => {
                let whole = file.metadata()?.len();
                if whole != self.written {
                    return Err(Error::other(Told(phrase(
                        "the code was written over while it came",
                        "코드를 받는 동안 그 파일이 바뀌었습니다",
                    ))));
                }
                let moved = std::fs::rename(&partial, &to);
                let held = || std::fs::read(&partial).or_else(|_| std::fs::read(&to));
                moved.map_err(|error| (error, held()))
            }
        };
        match placed {
            Ok(()) => Blob::mapped(&to),
            Err((error, bytes)) => {
                not_kept(&error);
                Ok(bytes?.into())
            }
        }
    }
}

/// `file` moved to `to`, or why it was not and what it holds.
fn placed(
    file: tempfile::NamedTempFile,
    to: &Path,
) -> std::result::Result<(), (Error, Result<Vec<u8>>)> {
    let listed = match is_a_program(file.path()) {
        true => list_as_a_program(to),
        false => Ok(()),
    };
    if let Err(error) = listed {
        return Err((error, std::fs::read(file.path())));
    }
    let moved = file.persist(to).map(drop);
    moved.map_err(|held| (held.error, std::fs::read(held.file.path())))
}

fn not_kept(error: &Error) {
    tracing::warn!(
        target: "ducktape::app",
        reason = "blob_unkept",
        %error,
        "the store could not keep a blob; what a node gave of it is held in memory"
    );
}

/// A file to write beside `path` and move there once it is whole: it goes with whoever writes it, so a fetch given up
/// half way leaves nothing.
pub(crate) fn landing(path: &Path) -> Result<tempfile::NamedTempFile> {
    let folder = path.parent().unwrap_or(path);
    std::fs::create_dir_all(folder)?;
    tempfile::Builder::new()
        .prefix(path.file_name().unwrap_or_default())
        .suffix(".partial")
        .tempfile_in(folder)
}

fn is_a_program(blob: &Path) -> bool {
    Blob::mapped(blob).is_ok_and(|blob| blob.kind() == PROGRAM)
}

fn list_as_a_program(place: &Path) -> Result<()> {
    let listed = listed_as_a_program(place);
    std::fs::create_dir_all(listed.parent().unwrap_or(&listed))?;
    File::create(listed).map(drop)
}

fn listed_as_a_program(place: &Path) -> PathBuf {
    let name = place.file_name().unwrap_or_default();
    place.with_file_name(PROGRAMS).join(name)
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
        .and_then(|()| File::create(every_program_is_listed));
    if let Err(error) = listed {
        tracing::warn!(target: "ducktape::app", reason = "programs_not_listed", %error);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn wrote(landing: Box<dyn Incoming>, piece: &'static [u8]) -> Box<dyn Incoming> {
        landing.write(Bytes::from_static(piece)).await.unwrap()
    }

    #[tokio::test]
    async fn a_section_goes_on_from_where_it_was_cut_and_starts_over_where_that_is_too_long() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("network/program/view");
        let (left, landing) = CacheFolder.resume(&path, 6).await;
        assert_eq!(left, 0);
        drop(wrote(landing, b"abc").await);
        assert!(CacheFolder.read(&path).await.is_none());
        let (left, landing) = CacheFolder.resume(&path, 6).await;
        assert_eq!(left, 3);
        let kept = wrote(landing, b"def").await.land().await.unwrap();
        assert_eq!(&*kept, b"abcdef");
        assert_eq!(&*CacheFolder.read(&path).await.unwrap(), b"abcdef");

        let (_, landing) = CacheFolder.resume(&path, 6).await;
        drop(wrote(landing, b"longer than it").await);
        assert_eq!(CacheFolder.resume(&path, 6).await.0, 0);
    }

    #[tokio::test]
    async fn two_that_bring_one_section_at_once_never_write_into_one_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("view");
        let (_, first) = CacheFolder.resume(&path, 4).await;
        let first = wrote(first, b"VI").await;
        let (left, second) = CacheFolder.resume(&path, 4).await;
        assert_eq!(left, 0, "the first holds what it wrote");
        let second = wrote(second, b"VIEW").await.land().await.unwrap();
        let first = wrote(first, b"EW").await.land().await.unwrap();
        assert_eq!((&*first, &*second), (&b"VIEW"[..], &b"VIEW"[..]));
        assert_eq!(&*CacheFolder.read(&path).await.unwrap(), b"VIEW");
    }

    #[tokio::test]
    async fn a_folder_goes_with_all_that_is_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let network = dir.path().join("network");
        let program = network.join("program");
        let landing = CacheFolder.begin(&program.join("view")).await;
        wrote(landing, b"VIEW").await.land().await.unwrap();
        let folders = CacheFolder.folders(&network).await;
        assert_eq!(folders, std::slice::from_ref(&program));
        assert!(CacheFolder.remove(&program));
        assert!(CacheFolder.read(&program.join("view")).await.is_none());
        assert!(CacheFolder.folders(&network).await.is_empty());
    }
}
