//! The file system's kept files. What this instance asks of a path stands in that path's line, which one thread of the
//! blocking pool lands in the order asked: what waited there together lands as one write. A read is the file as it
//! stands under the whole line, so what was asked reads as kept from the moment it was asked.

use std::collections::{HashMap, VecDeque};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use futures::channel::oneshot;

use super::{Answer, Bytes, Change, Disk, Made, atomic_write, beside, locked, made};
use crate::words::{Told, why};

pub struct Native;

#[derive(Clone)]
enum Work {
    Change(Change, bool),
    Append(Arc<[u8]>),
}

struct Step {
    work: Work,
    tell: oneshot::Sender<Result<bool>>,
    heard: Vec<oneshot::Sender<()>>,
}

#[derive(Default)]
struct Line {
    steps: VecDeque<Step>,
    landing: bool,
    reads: Option<Bytes>,
}

type Lines = HashMap<PathBuf, Arc<Mutex<Line>>>;

fn lines() -> MutexGuard<'static, Lines> {
    static LINES: OnceLock<Mutex<Lines>> = OnceLock::new();
    lock(LINES.get_or_init(Mutex::default))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn line_of(path: &Path) -> Option<Arc<Mutex<Line>>> {
    lines().get(path).cloned()
}

/// Waits until all this instance asked of the file system so far has ended, for a process about to end itself.
pub fn settled() {
    let lines: Vec<_> = lines().values().cloned().collect();
    let ending: Vec<_> = lines
        .iter()
        .filter_map(|line| lock(line).ending())
        .collect();
    for ended in ending {
        let _ = futures::executor::block_on(ended);
    }
}

impl Work {
    fn made(&self, kept: Option<&[u8]>) -> Result<Made> {
        match self {
            Self::Change(change, _) => made(change, kept),
            Self::Append(bytes) => Ok(Made {
                next: Some([kept.unwrap_or_default(), &bytes[..]].concat()),
                unread: None,
            }),
        }
    }

    fn over(&self, kept: Bytes) -> Bytes {
        self.made(kept.as_deref()).map_or(kept, |made| made.next)
    }

    fn is_private(&self) -> bool {
        matches!(self, Self::Change(_, true))
    }
}

impl Line {
    fn ending(&mut self) -> Option<oneshot::Receiver<()>> {
        let (tell, ended) = oneshot::channel();
        self.steps.back_mut()?.heard.push(tell);
        Some(ended)
    }

    fn next(&mut self) -> Option<Vec<Work>> {
        self.landing = !self.steps.is_empty();
        let works = self.steps.iter().map(|step| step.work.clone());
        self.landing.then(|| works.collect())
    }

    fn ended(&mut self, first: usize) -> Vec<Step> {
        self.reads = None;
        self.steps.drain(..first).collect()
    }
}

struct Lands<'a>(&'a Mutex<Line>);

impl Drop for Lands<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            *lock(self.0) = Line::default();
        }
    }
}

fn ask(path: &Path, work: Work) -> Answer<bool> {
    let (tell, told) = oneshot::channel();
    let line = lines().entry(path.to_owned()).or_default().clone();
    let mut on = lock(&line);
    on.reads = on.reads.take().map(|reads| work.over(reads));
    on.steps.push_back(Step {
        work,
        tell,
        heard: Vec::new(),
    });
    let is_landing = std::mem::replace(&mut on.landing, true);
    drop(on);
    if !is_landing {
        let path = path.to_owned();
        drop(rt::task::blocking(move || land(&path, &line)));
    }
    Box::pin(async move { told.await.unwrap_or_else(|_| Err(unanswered())) })
}

fn land(path: &Path, line: &Mutex<Line>) {
    let _lands = Lands(line);
    loop {
        let next = lock(line).next();
        let Some(works) = next else {
            return;
        };
        let ended = landed(path, &works)
            .unwrap_or_else(|error| works.iter().map(|_| Err(again(&error))).collect());
        let over = lock(line).ended(ended.len());
        for (step, ended) in over.into_iter().zip(ended) {
            let _ = step.tell.send(ended);
        }
    }
}

fn landed(path: &Path, works: &[Work]) -> Result<Vec<Result<bool>>> {
    let more: Option<Vec<&[u8]>> = (works.iter())
        .map(|work| match work {
            Work::Append(bytes) => Some(&**bytes),
            Work::Change(..) => None,
        })
        .collect();
    let Some(more) = more else {
        return written(path, works);
    };
    appended(path, &more.concat())?;
    Ok(more.iter().map(|bytes| Ok(!bytes.is_empty())).collect())
}

fn written(path: &Path, works: &[Work]) -> Result<Vec<Result<bool>>> {
    let _alone = locked(&beside(path, "lock"))?;
    let mut kept = file(path)?;
    let mut next = kept.clone();
    let mut ended = Vec::new();
    for work in works {
        let made = match work.made(next.as_deref()) {
            Ok(made) => made,
            Err(error) => {
                ended.push(Err(error));
                continue;
            }
        };
        if let Some(why) = &made.unread {
            if !ended.is_empty() {
                break;
            }
            tracing::warn!(target: "ducktape::app", path = %path.display(), why, "unreadable file set aside as .bad, starting empty");
            std::fs::rename(path, beside(path, "bad"))?;
            kept = None;
        }
        ended.push(Ok(made.unread.is_some() || made.next != next));
        next = made.next;
    }
    if next != kept {
        match next {
            Some(bytes) => atomic_write(path, &bytes, works.iter().any(Work::is_private))?,
            None => std::fs::remove_file(path)?,
        }
    }
    Ok(ended)
}

fn appended(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write as _;
    let _alone = locked(&beside(path, "lock"))?;
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    let held = file.metadata()?.len();
    let written = file.write_all(bytes).and_then(|()| file.sync_data());
    if written.is_err() {
        file.set_len(held)?;
    }
    written
}

fn file(path: &Path) -> Result<Bytes> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) => match error.kind() {
            ErrorKind::NotFound | ErrorKind::InvalidFilename => Ok(None),
            _ => Err(error),
        },
    }
}

fn again(error: &Error) -> Error {
    match error.raw_os_error() {
        Some(code) => Error::from_raw_os_error(code),
        None => Error::new(error.kind(), Told(why(error))),
    }
}

fn unanswered() -> Error {
    Error::other(Told(phrase!(disks_work_ended_unanswered)))
}

impl Disk for Native {
    fn read(&self, path: &Path) -> Result<Bytes> {
        let Some(line) = line_of(path) else {
            return file(path);
        };
        let mut on = lock(&line);
        if on.steps.is_empty() {
            drop(on);
            return file(path);
        }
        if on.reads.is_none() {
            let kept = file(path)?;
            on.reads = Some((on.steps.iter()).fold(kept, |kept, step| step.work.over(kept)));
        }
        Ok(on.reads.clone().flatten())
    }

    fn latest(&self, path: &Path) -> Answer<Bytes> {
        let ending = line_of(path).and_then(|line| lock(&line).ending());
        let path = path.to_owned();
        Box::pin(async move {
            if let Some(ended) = ending {
                let _ = ended.await;
            }
            let read = rt::task::blocking(move || file(&path)).await;
            read.unwrap_or_else(|_| Err(unanswered()))
        })
    }

    fn change(&self, path: &Path, private: bool, change: Change) -> Answer<bool> {
        ask(path, Work::Change(change, private))
    }

    fn append(&self, path: &Path, bytes: Vec<u8>) -> Answer<bool> {
        ask(path, Work::Append(bytes.into()))
    }

    fn hold(&self, path: &Path) -> Answer<Box<dyn Send>> {
        let path = path.to_owned();
        let held = rt::task::blocking(move || locked(&path));
        Box::pin(async move {
            let held = held.await.unwrap_or_else(|_| Err(unanswered()))?;
            Ok(Box::new(held) as Box<dyn Send>)
        })
    }

    fn hold_if_free(&self, path: &Path) -> Answer<Option<Box<dyn Send>>> {
        let path = path.to_owned();
        let held = rt::task::blocking(move || super::held_if_free(&path));
        Box::pin(async move { held.await.unwrap_or_else(|_| Err(unanswered())) })
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
