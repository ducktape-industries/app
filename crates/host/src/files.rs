//! The native side of the host's file contract: files opened by path and read a slice at a time, the phones'
//! picked copies opened and then removed, and a keep written into the cache before the OS shows it.
use crate::contract::{KeepDone, Parts, PickDone, Picked, Unkeep};
use ducktape_locale::{Phrase, Tongue, phrase};
use futures::{FutureExt as _, StreamExt as _};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// A file opened where it lies, read in place.
#[derive(Clone)]
pub struct Opened {
    name: String,
    size: u64,
    file: Arc<Mutex<File>>,
}

/// What a phone's picker answers before its copies are opened: their paths, `None` when cancelled.
pub type CopiesDone = Box<dyn FnOnce(Result<Option<Vec<PathBuf>>, String>) + Send>;

impl Opened {
    pub fn bytes(name: String, bytes: &[u8]) -> Result<Self, String> {
        let named = |error: std::io::Error| format!("{name}: {error}");
        let mut file = tempfile::tempfile().map_err(named)?;
        file.write_all(bytes).map_err(named)?;
        Ok(Self {
            size: bytes.len() as u64,
            file: Arc::new(Mutex::new(file)),
            name,
        })
    }

    pub fn read_parts(
        &self,
        offset: u64,
        len: u64,
        mut part: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), String> {
        let named = |error: std::io::Error| format!("{}: {error}", self.name);
        let file = &mut *self.file.lock().expect("an opened file");
        if file.metadata().map_err(named)?.len() != self.size {
            return Err(format!("{} changed since it was picked", self.name));
        }
        file.seek(SeekFrom::Start(offset)).map_err(named)?;
        let mut reader = BufReader::new(file.take(len));
        let mut left = len;
        while left > 0 {
            let bytes = reader.fill_buf().map_err(named)?;
            if bytes.is_empty() {
                return Err(named(std::io::ErrorKind::UnexpectedEof.into()));
            }
            let taken = bytes.len();
            if !part(bytes) {
                return Ok(());
            }
            reader.consume(taken);
            left -= taken as u64;
        }
        Ok(())
    }
}

impl Picked for Opened {
    fn name(&self) -> &str {
        &self.name
    }

    fn len(&self) -> u64 {
        self.size
    }

    fn read(&self, offset: u64, len: u64) -> Parts {
        let opened = self.clone();
        let (parts, taken) = tokio::sync::mpsc::channel(1);
        rt::task::spawn(async move {
            let _ = rt::task::blocking(move || {
                let read = opened.read_parts(offset, len, |part| {
                    parts.blocking_send(Ok(part.to_vec())).is_ok()
                });
                if let Err(error) = read {
                    let _ = parts.blocking_send(Err(error));
                }
            })
            .await;
        });
        Box::pin(futures::stream::unfold(taken, |mut taken| async move {
            taken.recv().await.map(|part| (part, taken))
        }))
    }
}

#[cfg(feature = "av")]
pub struct InMemory {
    pub name: String,
    pub bytes: Arc<Vec<u8>>,
}

#[cfg(feature = "av")]
impl Picked for InMemory {
    fn name(&self) -> &str {
        &self.name
    }

    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read(&self, offset: u64, len: u64) -> Parts {
        let bytes = self.bytes.clone();
        Box::pin(futures::stream::once(async move {
            let end = offset.saturating_add(len) as usize;
            let part = bytes.get(offset as usize..end);
            part.map(<[u8]>::to_vec)
                .ok_or_else(|| "The recording holds no such bytes.".to_owned())
        }))
    }
}

pub fn downloads() -> PathBuf {
    let home = std::env::home_dir().unwrap_or_default();
    let downloads = home.join("Downloads");
    match downloads.is_dir() {
        true => downloads,
        false => home,
    }
}

pub fn open_paths(paths: Vec<PathBuf>) -> Result<Vec<Opened>, Phrase> {
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let unopened = |error: std::io::Error| {
            phrase(
                format!("{name} could not be opened: {error}"),
                format!("{name}을(를) 열지 못했습니다: {error}"),
            )
        };
        let a_file = |metadata: &std::fs::Metadata| match (metadata.is_file(), metadata.is_dir()) {
            (true, _) => Ok(()),
            (false, true) => Err(phrase(
                format!("{name} is a folder. Only files can be added."),
                format!("{name}은(는) 폴더입니다. 파일만 넣을 수 있습니다."),
            )),
            (false, false) => Err(phrase(
                format!("{name} is not a file"),
                format!("{name}은(는) 파일이 아닙니다"),
            )),
        };
        a_file(&std::fs::metadata(&path).map_err(unopened)?)?;
        let file = File::open(&path).map_err(unopened)?;
        let metadata = file.metadata().map_err(unopened)?;
        a_file(&metadata)?;
        files.push(Opened {
            name,
            size: metadata.len(),
            file: Arc::new(Mutex::new(file)),
        });
    }
    Ok(files)
}

pub fn handles(opened: Vec<Opened>) -> Vec<Box<dyn Picked>> {
    opened
        .into_iter()
        .map(|opened| Box::new(opened) as Box<dyn Picked>)
        .collect()
}

pub fn opening_copies(done: PickDone) -> CopiesDone {
    Box::new(move |copies| match copies {
        Ok(Some(paths)) => {
            drop(rt::task::blocking(move || {
                done(open_copies(paths).map(|opened| Some(handles(opened))))
            }));
        }
        Ok(None) => done(Ok(None)),
        Err(error) => done(Err(error)),
    })
}

fn open_copies(paths: Vec<PathBuf>) -> Result<Vec<Opened>, String> {
    let opened = open_paths(paths.clone());
    for path in &paths {
        let _ = std::fs::remove_file(path);
        if let Some(folder) = path.parent() {
            let _ = std::fs::remove_dir(folder);
        }
    }
    opened.map_err(|why| why.of(Tongue::English).to_string())
}

pub fn keeping_path(cache: &Path, name: &str) -> PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let name = Path::new(name)
        .file_name()
        .map_or_else(|| "file".into(), |name| name.to_string_lossy().into_owned());
    let folder = format!(
        "{}-{}",
        rt::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    cache.join("kept").join(folder).join(name)
}

enum Keeping {
    Writing(tokio::sync::oneshot::Sender<()>),
    Unkept,
    Shown(Unkeep),
}

enum Written {
    Whole,
    Unkept,
}

pub fn keep_in_cache(
    cache: &Path,
    name: &str,
    parts: Parts,
    done: KeepDone,
    show: impl FnOnce(&Path, KeepDone) -> Unkeep + Send + 'static,
) -> Unkeep {
    keep_many_in_cache(
        cache,
        vec![(name.to_owned(), parts)],
        done,
        move |paths, done| show(&paths[0], done),
    )
}

pub fn keep_many_in_cache(
    cache: &Path,
    files: Vec<(String, Parts)>,
    done: KeepDone,
    show: impl FnOnce(&[PathBuf], KeepDone) -> Unkeep + Send + 'static,
) -> Unkeep {
    let paths: Vec<_> = files
        .iter()
        .map(|(name, _)| keeping_path(cache, name))
        .collect();
    let folders: Vec<_> = paths
        .iter()
        .filter_map(|path| path.parent().map(Path::to_path_buf))
        .collect();
    let (unkept, heard) = tokio::sync::oneshot::channel();
    let keeping = Arc::new(Mutex::new(Keeping::Writing(unkept)));
    let writing = keeping.clone();
    rt::task::spawn(async move {
        let unkeep_heard = async move {
            if heard.await.is_err() {
                std::future::pending::<()>().await;
            }
        }
        .shared();
        let written = async {
            for (path, (_, parts)) in paths.iter().zip(files) {
                match write_parts(path, parts, Box::pin(unkeep_heard.clone())).await? {
                    Written::Whole => {}
                    Written::Unkept => return Ok(Written::Unkept),
                }
            }
            Ok::<_, String>(Written::Whole)
        }
        .await;
        let mut state = writing.lock().expect("a keep");
        let is_unkept = matches!(*state, Keeping::Unkept);
        match (written, is_unkept) {
            (_, true) | (Ok(Written::Unkept), false) => {
                drop(state);
                finish_keep(folders, done, Ok(false));
            }
            (Err(error), false) => {
                drop(state);
                finish_keep(folders, done, Err(error));
            }
            (Ok(Written::Whole), false) => {
                let shown = show(
                    &paths,
                    Box::new(move |answer| {
                        finish_keep(folders, done, answer);
                    }),
                );
                *state = Keeping::Shown(shown);
            }
        }
    });
    Box::new(move || {
        let was = std::mem::replace(&mut *keeping.lock().expect("a keep"), Keeping::Unkept);
        match was {
            Keeping::Writing(unkept) => {
                let _ = unkept.send(());
            }
            Keeping::Shown(unkeep) => unkeep(),
            Keeping::Unkept => {}
        }
    })
}

async fn write_parts(
    path: &Path,
    mut parts: Parts,
    mut unkeep_heard: std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>,
) -> Result<Written, String> {
    use futures::future::Either;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let named = |error: std::io::Error| format!("{name}: {error}");
    let made = path.to_path_buf();
    let mut file = rt::task::blocking(move || {
        if let Some(folder) = made.parent() {
            std::fs::create_dir_all(folder)?;
        }
        File::create(&made)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(named)?;
    loop {
        let part = match futures::future::select(&mut unkeep_heard, parts.next()).await {
            Either::Left(_) => return Ok(Written::Unkept),
            Either::Right((Some(part), _)) => part?,
            Either::Right((None, _)) => return Ok(Written::Whole),
        };
        file = rt::task::blocking(move || file.write_all(&part).map(|()| file))
            .await
            .map_err(|error| error.to_string())?
            .map_err(named)?;
    }
}

fn finish_keep(folders: Vec<PathBuf>, done: KeepDone, answer: Result<bool, String>) {
    rt::task::spawn(async move {
        let _ = rt::task::blocking(move || {
            for folder in folders {
                removed(&folder);
            }
        })
        .await;
        done(answer);
    });
}

fn removed(folder: &Path) {
    let _ = std::fs::remove_dir_all(folder);
}

#[cfg(test)]
mod tests;
