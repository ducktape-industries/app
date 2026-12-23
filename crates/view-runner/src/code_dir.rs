//! The folder a runner keeps prepared code in across launches: under a size, the file used longest ago dropped first.
//! A runner names each file by everything its content depends on, so code another build prepared is never looked for and goes as unused.
//! A file is written beside its place and locked until it is moved there, so what is neither code nor locked was left by a process that ended.

use std::collections::{BTreeMap, HashMap};
use std::fs::TryLockError;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

const LIMIT: u64 = 512 << 20;

pub struct CodeDir {
    path: PathBuf,
    ledger: Mutex<Ledger>,
}

impl CodeDir {
    /// The folder `path`, whose code files end in `suffix`.
    pub fn open(path: PathBuf, suffix: &str) -> Self {
        let mut ledger = Ledger::new(LIMIT);
        let gone = scanned(&path, suffix, &mut ledger);
        let _upkeep = std::thread::Builder::new()
            .name("view-cache-upkeep".into())
            .spawn(move || removed(gone));
        Self {
            path,
            ledger: Mutex::new(ledger),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write(file: &Path, code: &[u8]) -> std::io::Result<()> {
        static WRITES: AtomicU64 = AtomicU64::new(0);
        let n = WRITES.fetch_add(1, Ordering::Relaxed);
        let partial = file.with_extension(format!("{}-{n}.partial", std::process::id()));
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let written = std::fs::File::create(&partial).and_then(|mut kept| {
            let _ = kept.lock();
            kept.write_all(code)?;
            kept.sync_all()?;
            std::fs::rename(&partial, file)
        });
        if written.is_err() {
            let _ = std::fs::remove_file(&partial);
        }
        written
    }

    pub fn used(&self, file: &Path) {
        self.ledger().used(file);
        let _touched = std::fs::File::options()
            .write(true)
            .open(file)
            .and_then(|file| file.set_modified(SystemTime::now()));
    }

    pub fn kept(&self, file: &Path) {
        let Ok(meta) = std::fs::metadata(file) else {
            return;
        };
        let gone = self.ledger().kept(file.to_owned(), meta.len());
        removed(gone);
    }

    #[cfg(feature = "test-support")]
    pub fn limit_for_test(&self, bytes: u64) {
        self.ledger().limit = bytes;
    }

    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The cache dir's code files in the order they were last used, each with its bytes.
struct Ledger {
    limit: u64,
    bytes: u64,
    turns: u64,
    by_use: BTreeMap<u64, (PathBuf, u64)>,
    turn_of: HashMap<PathBuf, u64>,
}

impl Ledger {
    fn new(limit: u64) -> Self {
        Self {
            limit,
            bytes: 0,
            turns: 0,
            by_use: BTreeMap::new(),
            turn_of: HashMap::new(),
        }
    }

    fn used(&mut self, file: &Path) {
        let Some(turn) = self.turn_of.get(file).copied() else {
            return;
        };
        if let Some(entry) = self.by_use.remove(&turn) {
            self.turns += 1;
            self.turn_of.insert(file.to_owned(), self.turns);
            self.by_use.insert(self.turns, entry);
        }
    }

    fn kept(&mut self, file: PathBuf, bytes: u64) -> Vec<PathBuf> {
        let before = self.turn_of.remove(&file);
        if let Some((_, was)) = before.and_then(|turn| self.by_use.remove(&turn)) {
            self.bytes -= was;
        }
        self.turns += 1;
        self.turn_of.insert(file.clone(), self.turns);
        self.by_use.insert(self.turns, (file, bytes));
        self.bytes += bytes;
        let mut gone = Vec::new();
        while self.bytes > self.limit {
            let newest_alone = self.by_use.len() <= 1;
            if newest_alone {
                break;
            }
            let Some((_, (file, bytes))) = self.by_use.pop_first() else {
                break;
            };
            self.turn_of.remove(&file);
            self.bytes -= bytes;
            gone.push(file);
        }
        gone
    }
}

fn being_written(path: &Path) -> bool {
    std::fs::File::open(path)
        .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

fn scanned(dir: &Path, suffix: &str, ledger: &mut Ledger) -> Vec<PathBuf> {
    let (mut code, mut gone) = (Vec::new(), Vec::new());
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, Ok(meta)) = (entry.path(), entry.metadata()) else {
            continue;
        };
        let ours = path.to_string_lossy().ends_with(suffix);
        if ours && meta.is_file() {
            code.push((meta.modified().ok(), meta.len(), path));
        } else if !being_written(&path) {
            gone.push(path);
        }
    }
    code.sort_by_key(|(used, ..)| *used);
    for (_, bytes, path) in code {
        gone.extend(ledger.kept(path, bytes));
    }
    gone
}

fn removed(paths: Vec<PathBuf>) {
    for path in paths {
        let _ = match path.is_dir() {
            true => std::fs::remove_dir_all(&path),
            false => std::fs::remove_file(&path),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn upkeep_drops_the_least_used_code_and_what_nobody_writes_any_more() {
        let dir = tempfile::tempdir().expect("tempdir");
        let hours_ago = |hours: u64| SystemTime::now() - Duration::from_secs(hours * 3600);
        let file = |path: &Path, bytes: usize, at: SystemTime| {
            std::fs::write(path, vec![0; bytes]).expect("write");
            std::fs::File::options()
                .write(true)
                .open(path)
                .and_then(|file| file.set_modified(at))
                .expect("touch");
        };
        let at = |name: &str| dir.path().join(name);
        file(&at("old.cwasm"), 10, hours_ago(9));
        file(&at("new.cwasm"), 10, hours_ago(1));
        let (left, live) = (at("new.1-0.partial"), at("now.1-0.partial"));
        file(&left, 1, SystemTime::now());
        file(&live, 1, hours_ago(9));
        let writer = std::fs::File::open(&live).expect("the write in hand");
        writer.lock().expect("held");
        let modules = at("modules").join("wasmtime-46.0.3");
        std::fs::create_dir_all(&modules).expect("dirs");
        file(&modules.join("code"), 1, hours_ago(9));
        std::fs::File::open(at("modules"))
            .and_then(|dir| dir.set_modified(hours_ago(9)))
            .expect("touch");
        removed(scanned(dir.path(), ".cwasm", &mut Ledger::new(15)));
        assert!(!at("old.cwasm").exists());
        assert!(at("new.cwasm").exists());
        assert!(!left.exists());
        assert!(live.exists());
        assert!(!at("modules").exists());
    }

    #[test]
    fn a_write_lands_whole_or_leaves_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let names = || -> Vec<_> {
            let entries = std::fs::read_dir(dir.path()).expect("dir");
            entries
                .map(|entry| entry.expect("entry").file_name())
                .collect()
        };
        let file = dir.path().join("a.cwasm");
        CodeDir::write(&file, b"code").expect("written");
        assert_eq!(std::fs::read(&file).expect("read"), b"code");
        assert_eq!(names(), ["a.cwasm"]);
        std::fs::remove_file(&file).expect("removed");
        std::fs::create_dir_all(file.join("taken")).expect("a folder in its place");
        CodeDir::write(&file, b"code").expect_err("its place is a folder");
        assert_eq!(names(), ["a.cwasm"]);
    }
}
