//! The folder a runner keeps prepared code in across launches: one file per code, its name the code's sha256 and everything else its content depends on.
//! Nothing goes by size or by age. The host says which code nothing on this device asks for any more (`forget`), and what another build prepared goes as the folder opens.
//! A file is written beside its place and locked until it is moved there, so what is neither code nor locked was left by a process that ended.

use std::collections::BTreeSet;
use std::fs::TryLockError;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub struct CodeDir {
    path: PathBuf,
    suffix: String,
}

impl CodeDir {
    pub fn open(path: PathBuf, suffix: String) -> Self {
        let gone = left_behind(&path, &suffix);
        let _upkeep = std::thread::Builder::new()
            .name("view-cache-upkeep".into())
            .spawn(move || removed(gone));
        Self { path, suffix }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write(file: &Path, code: &[u8]) -> std::io::Result<()> {
        static WRITES: AtomicU64 = AtomicU64::new(0);
        let n = WRITES.fetch_add(1, Ordering::Relaxed);
        let partial = partial(file, std::process::id(), n);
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

    pub fn discard_first_write(file: &Path, exited_pid: u32) {
        let _ = std::fs::remove_file(partial(file, exited_pid, 0));
    }

    pub fn kept(&self) -> BTreeSet<[u8; 32]> {
        (self.files()).map(|(hash, _)| hash).collect()
    }

    pub fn forget(&self, codes: &BTreeSet<[u8; 32]>) {
        let forgotten = self.files().filter(|(hash, _)| codes.contains(hash));
        removed(forgotten.map(|(_, file)| file));
    }

    fn files(&self) -> impl Iterator<Item = ([u8; 32], PathBuf)> {
        entries(&self.path).filter_map(|path| Some((code_of(&path, &self.suffix)?, path)))
    }
}

fn partial(file: &Path, pid: u32, write_number: u64) -> PathBuf {
    file.with_extension(format!("{pid}-{write_number}.partial"))
}

fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|entry| entry.path())
}

fn code_of(path: &Path, suffix: &str) -> Option<[u8; 32]> {
    let named = path.file_name()?.to_str()?.strip_suffix(suffix)?;
    let mut hash = [0; 32];
    for (at, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(named.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    Some(hash)
}

fn being_written(path: &Path) -> bool {
    std::fs::File::open(path)
        .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

fn left_behind(dir: &Path, suffix: &str) -> Vec<PathBuf> {
    entries(dir)
        .filter(|path| {
            let ours = code_of(path, suffix).is_some() && path.is_file();
            !ours && !being_written(path)
        })
        .collect()
}

fn removed(paths: impl IntoIterator<Item = PathBuf>) {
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

    const SUFFIX: &str = "-7.cwasm";

    fn named(code: u8, suffix: &str) -> String {
        format!("{}{suffix}", format!("{code:02x}").repeat(32))
    }

    #[test]
    fn what_another_build_prepared_and_what_nobody_writes_any_more_goes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let at = |name: &str| dir.path().join(name);
        let (ours, theirs) = (at(&named(1, SUFFIX)), at(&named(1, "-6.cwasm")));
        let (left, live) = (at("new.1-0.partial"), at("now.1-0.partial"));
        for file in [&ours, &theirs, &left, &live] {
            std::fs::write(file, b"code").expect("write");
        }
        let writer = std::fs::File::open(&live).expect("the write in hand");
        writer.lock().expect("held");
        let modules = at("modules").join("wasmtime-46.0.3");
        std::fs::create_dir_all(&modules).expect("dirs");
        std::fs::write(modules.join("code"), b"code").expect("write");
        removed(left_behind(dir.path(), SUFFIX));
        assert!(ours.exists());
        assert!(live.exists());
        for gone in [theirs, left, at("modules")] {
            assert!(!gone.exists(), "{} was kept", gone.display());
        }
    }

    #[test]
    fn code_goes_when_it_is_forgotten_and_never_by_its_size() {
        let dir = tempfile::tempdir().expect("tempdir");
        let kept = CodeDir::open(dir.path().into(), SUFFIX.into());
        let file = |code: u8| dir.path().join(named(code, SUFFIX));
        for code in 1..=3 {
            CodeDir::write(&file(code), b"code").expect("written");
            let large = std::fs::File::options().write(true).open(file(code));
            large.and_then(|file| file.set_len(1 << 30)).expect("grown");
        }
        assert_eq!(kept.kept(), BTreeSet::from([[1; 32], [2; 32], [3; 32]]));
        kept.forget(&BTreeSet::from([[2; 32], [9; 32]]));
        assert_eq!(kept.kept(), BTreeSet::from([[1; 32], [3; 32]]));
        assert!(!file(2).exists());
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
