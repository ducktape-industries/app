//! Files written whole or not at all, and the device's kept files as one seat (`Disk`): read whole,
//! written whole, appended to, renamed, removed, and held against every other holder on the device. `Native` is the file system's; a browser keeps them in its own store.

use std::path::Path;

pub trait Disk: Send + Sync {
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>>;
    fn write(&self, path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()>;
    fn append(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()>;
    fn remove(&self, path: &Path) -> std::io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()>;
    fn hold(&self, path: &Path) -> std::io::Result<Option<Box<dyn Send>>>;
}

pub struct Native;

impl Disk for Native {
    fn read(&self, path: &Path) -> std::io::Result<Option<Vec<u8>>> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn write(&self, path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
        folder_of(path)?;
        atomic_write(path, bytes, private)
    }

    fn append(&self, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
        use std::io::Write as _;
        folder_of(path)?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        file.write_all(bytes)?;
        file.sync_data()
    }

    fn remove(&self, path: &Path) -> std::io::Result<()> {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            removed => removed,
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        folder_of(to)?;
        std::fs::rename(from, to)
    }

    fn hold(&self, path: &Path) -> std::io::Result<Option<Box<dyn Send>>> {
        folder_of(path)?;
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path)?;
        lock(&file)?;
        Ok(Some(Box::new(Held(file))))
    }
}

#[cfg(unix)]
fn lock(file: &std::fs::File) -> std::io::Result<()> {
    use rustix::fs::{FlockOperation, flock};
    rustix::io::retry_on_intr(|| flock(file, FlockOperation::LockExclusive))?;
    Ok(())
}

#[cfg(not(unix))]
fn lock(file: &std::fs::File) -> std::io::Result<()> {
    file.lock()
}

#[cfg(unix)]
fn unlock(file: &std::fs::File) -> std::io::Result<()> {
    use rustix::fs::{FlockOperation, flock};
    rustix::io::retry_on_intr(|| flock(file, FlockOperation::Unlock))?;
    Ok(())
}

#[cfg(not(unix))]
fn unlock(file: &std::fs::File) -> std::io::Result<()> {
    file.unlock()
}

struct Held(std::fs::File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = unlock(&self.0);
    }
}

fn folder_of(path: &Path) -> std::io::Result<()> {
    match path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        Some(dir) => std::fs::create_dir_all(dir),
        None => Ok(()),
    }
}

/// Writes `bytes` to `path` whole or not at all: into a temp file of its
/// own beside it, synced, renamed over it, then the directory synced. A
/// crash or a full disk mid-write leaves the old file (or none), never a
/// torn one; two writers racing each land whole, the last rename wins.
/// `private`: only this user can read it (unix).
pub fn atomic_write(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    use std::io::Write as _;
    let name = path
        .file_name()
        .ok_or_else(|| std::io::Error::other("no file name"))?
        .to_string_lossy();
    let pid = std::process::id().to_string();
    let temp = path.with_file_name(format!(".{name}.{}.tmp", crate::ids::fresh_id(&pid)));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let written = options
        .open(&temp)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| std::fs::rename(&temp, path));
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written?;
    #[cfg(unix)]
    std::fs::File::open(
        path.parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?
    .sync_all()?;
    Ok(())
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn a_held_path_is_held_against_every_other_open_of_it_until_its_hold_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("kept.turn");
        let held = Native.hold(&path).unwrap().expect("the native disk holds");
        let other = std::fs::File::open(&path).unwrap();
        assert!(
            matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)),
            "another open of a held path waits for it"
        );
        drop(held);
        other.try_lock().expect("a dropped hold lets the path go");
    }

    #[test]
    fn a_dropped_hold_lets_the_path_go_though_a_forked_process_still_has_its_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("kept.turn");
        let file = std::fs::File::create(&path).unwrap();
        lock(&file).unwrap();
        let forked = file.try_clone().unwrap();
        drop(Held(file));
        let other = std::fs::File::open(&path).unwrap();
        other.try_lock().expect("a dropped hold lets the path go");
        drop(forked);
    }

    #[test]
    fn the_native_disk_reads_nothing_where_nothing_is_and_makes_the_folders_it_writes_into() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("b").join("kept.json");
        assert_eq!(Native.read(&path).unwrap(), None);
        Native.write(&path, b"one", false).unwrap();
        assert_eq!(Native.read(&path).unwrap().as_deref(), Some(&b"one"[..]));
        let moved = dir.path().join("c").join("kept.json");
        Native.rename(&path, &moved).unwrap();
        assert_eq!(Native.read(&path).unwrap(), None);
        assert_eq!(Native.read(&moved).unwrap().as_deref(), Some(&b"one"[..]));
        assert!(Native.read(dir.path()).is_err(), "a folder read as a file");
    }

    #[test]
    fn an_append_lands_after_what_the_file_held_and_removing_nothing_is_no_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("journal");
        Native.append(&path, b"one\n").unwrap();
        Native.append(&path, b"two\n").unwrap();
        assert_eq!(
            Native.read(&path).unwrap().as_deref(),
            Some(&b"one\ntwo\n"[..])
        );
        Native.remove(&path).unwrap();
        assert_eq!(Native.read(&path).unwrap(), None);
        Native.remove(&path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_write_cut_short_leaves_the_old_file_whole() {
        const CUT: &str = "DUCKTAPE_TEST_CUT_WRITE";
        if let Some(path) = std::env::var_os(CUT) {
            let cut = atomic_write(Path::new(&path), &[1u8; 32], true);
            assert!(cut.is_err(), "the write was not cut short");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("device.key");
        std::fs::write(&path, [7u8; 32]).unwrap();
        let test = concat!(
            module_path!(),
            "::a_write_cut_short_leaves_the_old_file_whole"
        );
        let test = test.split_once("::").unwrap().1;
        let child = std::process::Command::new("sh")
            .args([
                "-c",
                r#"trap "" XFSZ; ulimit -f 0 && exec "$0" --exact "$1" --test-threads=1"#,
            ])
            .arg(std::env::current_exe().unwrap())
            .arg(test)
            .env(CUT, &path)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && said.contains("1 passed"),
            "{}: {said}",
            child.status
        );
        assert_eq!(std::fs::read(&path).unwrap(), [7u8; 32], "torn");
        assert_eq!(only_files(dir.path()), ["device.key"]);

        atomic_write(&path, &[1u8; 32], true).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), [1u8; 32]);
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "readable by others: {mode:o}");
        assert_eq!(only_files(dir.path()), ["device.key"]);
    }

    #[cfg(unix)]
    fn only_files(dir: &Path) -> Vec<String> {
        let names = std::fs::read_dir(dir).unwrap();
        let mut names: Vec<_> = names
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[cfg(unix)]
    #[test]
    fn writers_racing_on_one_file_each_land_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("device.key");
        let writers: Vec<_> = (1..=8u8)
            .map(|writer| {
                let path = path.clone();
                std::thread::spawn(move || {
                    (0..100)
                        .map(|_| atomic_write(&path, &[writer; 4096], true))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for writer in writers {
            for written in writer.join().unwrap() {
                written.unwrap();
            }
        }
        let kept = std::fs::read(&path).unwrap();
        assert_eq!(kept.len(), 4096, "torn");
        assert!(kept.iter().all(|byte| *byte == kept[0]), "mixed");
        assert_eq!(only_files(dir.path()), ["device.key"]);
    }
}
