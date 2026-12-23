//! Files written whole or not at all, and the device's kept files as one seat (`Disk`), which other instances of the app
//! on the device (a process, a browser's tab) keep too: a change is made from the bytes kept as it lands, never from bytes
//! an instance read before, and answers once the device keeps it. `Native` is the file system's; a browser has its own.

use std::path::Path;
use std::sync::Arc;

use ducktape_locale::phrase;

use crate::words::Told;

pub type Bytes = Option<Vec<u8>>;

/// The bytes a path is to hold (none: no file), made from the bytes kept there as the change lands; run once more for
/// each read of the path while it is on its way, and again over its own work, which leaves it as it is. Bytes it answers
/// it cannot read (`InvalidData`) are set aside as `<name>.bad` as it lands, and it is made from none.
pub type Change = Arc<dyn Fn(Option<&[u8]>) -> std::io::Result<Bytes> + Send + Sync>;

/// What a change makes of the bytes kept: the ones to keep now, and why it could not read those, where it could not.
pub struct Made {
    pub next: Bytes,
    pub unread: Option<String>,
}

pub fn made(change: &Change, kept: Option<&[u8]>) -> std::io::Result<Made> {
    let unread = match change(kept) {
        Ok(next) => return Ok(Made { next, unread: None }),
        Err(error) if kept.is_none() => return Err(error),
        Err(error) if error.kind() != std::io::ErrorKind::InvalidData => return Err(error),
        Err(error) => error.to_string(),
    };
    Ok(Made {
        next: change(None)?,
        unread: Some(unread),
    })
}

/// An answer to come from the device; what was asked goes on where it is dropped.
pub type Answer<T> = rt::Fut<'static, std::io::Result<T>>;

pub trait Disk: Send + Sync {
    /// What is kept at `path` as this instance knows it, its own changes on their way included.
    fn read(&self, path: &Path) -> std::io::Result<Bytes>;
    /// What the device keeps at `path`, whichever instance kept it.
    fn latest(&self, path: &Path) -> Answer<Bytes>;
    /// `change` kept at `path`, no other instance's change between what it reads and what it keeps; whether it moved
    /// anything. `private`: only this user reads the file.
    fn change(&self, path: &Path, private: bool, change: Change) -> Answer<bool>;
    /// `bytes` after what `path` holds, all of them or none.
    fn append(&self, path: &Path, bytes: Vec<u8>) -> Answer<bool>;
    fn rename(&self, from: &Path, to: &Path) -> Answer<bool>;
    /// `path` held against every other instance until the answer is dropped.
    fn hold(&self, path: &Path) -> Answer<Box<dyn Send>>;
}

pub struct Native;

impl Native {
    fn changed(path: &Path, private: bool, change: &Change) -> std::io::Result<bool> {
        let _alone = locked(&beside(path, "lock"))?;
        let mut kept = Self.read(path)?;
        let Made { next, unread } = made(change, kept.as_deref())?;
        if let Some(why) = &unread {
            tracing::warn!(target: "ducktape::app", path = %path.display(), why, "unreadable file set aside as .bad, starting empty");
            std::fs::rename(path, beside(path, "bad"))?;
            kept = None;
        }
        if next == kept {
            return Ok(unread.is_some());
        }
        match next {
            Some(bytes) => atomic_write(path, &bytes, private)?,
            None => std::fs::remove_file(path)?,
        }
        Ok(true)
    }

    fn appended(path: &Path, bytes: &[u8]) -> std::io::Result<bool> {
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
        written.map(|()| !bytes.is_empty())
    }
}

impl Disk for Native {
    fn read(&self, path: &Path) -> std::io::Result<Bytes> {
        match std::fs::read(path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn latest(&self, path: &Path) -> Answer<Bytes> {
        at_once(self.read(path))
    }

    fn change(&self, path: &Path, private: bool, change: Change) -> Answer<bool> {
        at_once(Self::changed(path, private, &change))
    }

    fn append(&self, path: &Path, bytes: Vec<u8>) -> Answer<bool> {
        at_once(Self::appended(path, &bytes))
    }

    fn rename(&self, from: &Path, to: &Path) -> Answer<bool> {
        at_once(
            folder_of(to)
                .and_then(|()| std::fs::rename(from, to))
                .map(|()| true),
        )
    }

    fn hold(&self, path: &Path) -> Answer<Box<dyn Send>> {
        at_once(locked(path).map(|held| Box::new(held) as Box<dyn Send>))
    }
}

fn at_once<T: Send + 'static>(answer: std::io::Result<T>) -> Answer<T> {
    Box::pin(std::future::ready(answer))
}

fn locked(path: &Path) -> std::io::Result<Held> {
    folder_of(path)?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    lock(&file)?;
    Ok(Held(file))
}

struct Held(std::fs::File);

impl Drop for Held {
    fn drop(&mut self) {
        let _ = unlock(&self.0);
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

/// The file `suffix` names beside `path`.
pub fn beside(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut named = path.as_os_str().to_owned();
    named.push(".");
    named.push(suffix);
    named.into()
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
        .ok_or_else(|| std::io::Error::other(Told(phrase("no file name", "파일 이름이 없습니다"))))?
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
    use futures::executor::block_on;

    #[test]
    fn a_held_path_is_held_against_every_other_open_of_it_until_its_hold_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("kept.turn");
        let held = block_on(Native.hold(&path)).unwrap();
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
        assert!(block_on(Native.change(&path, false, whole(b"one"))).unwrap());
        assert_eq!(Native.read(&path).unwrap().as_deref(), Some(&b"one"[..]));
        let moved = dir.path().join("c").join("kept.json");
        block_on(Native.rename(&path, &moved)).unwrap();
        assert_eq!(Native.read(&path).unwrap(), None);
        assert_eq!(Native.read(&moved).unwrap().as_deref(), Some(&b"one"[..]));
        assert!(Native.read(dir.path()).is_err(), "a folder read as a file");
    }

    fn whole(bytes: &'static [u8]) -> Change {
        Arc::new(move |_| Ok(Some(bytes.to_vec())))
    }

    #[test]
    fn an_append_lands_after_what_the_file_held_and_taking_nothing_out_moves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("journal");
        block_on(Native.append(&path, b"one\n".to_vec())).unwrap();
        block_on(Native.append(&path, b"two\n".to_vec())).unwrap();
        assert_eq!(
            block_on(Native.latest(&path)).unwrap().as_deref(),
            Some(&b"one\ntwo\n"[..])
        );
        let out: Change = Arc::new(|_| Ok(None));
        assert!(block_on(Native.change(&path, false, out.clone())).unwrap());
        assert_eq!(Native.read(&path).unwrap(), None);
        assert!(!block_on(Native.change(&path, false, out)).unwrap());
    }

    #[test]
    fn instances_changing_one_file_at_once_each_change_what_the_other_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs");
        let instances: Vec<_> = (1..=4u8)
            .map(|instance| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        let more: Change = Arc::new(move |kept| {
                            Ok(Some([kept.unwrap_or_default(), &[instance]].concat()))
                        });
                        block_on(Native.change(&path, false, more)).unwrap();
                    }
                })
            })
            .collect();
        for instance in instances {
            instance.join().unwrap();
        }
        assert_eq!(Native.read(&path).unwrap().unwrap().len(), 200);
    }

    #[test]
    fn a_change_that_refuses_what_is_kept_leaves_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prefs");
        block_on(Native.change(&path, false, whole(b"kept"))).unwrap();
        let refuses: Change = Arc::new(|_| Err(std::io::Error::other("unreadable")));
        assert!(block_on(Native.change(&path, false, refuses)).is_err());
        assert_eq!(Native.read(&path).unwrap().as_deref(), Some(&b"kept"[..]));
    }

    #[test]
    fn bytes_a_change_cannot_read_are_set_aside_as_they_stand_when_it_lands() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("records");
        let line: Change = Arc::new(|kept| match kept {
            Some(kept) if !kept.starts_with(b"line") => Err(std::io::ErrorKind::InvalidData.into()),
            kept => Ok(Some([kept.unwrap_or_default(), b"line\n"].concat())),
        });
        std::fs::write(&path, b"torn").unwrap();
        assert!(block_on(Native.change(&path, false, line.clone())).unwrap());
        assert_eq!(Native.read(&path).unwrap().as_deref(), Some(&b"line\n"[..]));
        let bad = beside(&path, "bad");
        assert_eq!(std::fs::read(&bad).unwrap(), b"torn");
        assert!(block_on(Native.change(&path, false, line)).unwrap());
        assert_eq!(
            Native.read(&path).unwrap().as_deref(),
            Some(&b"line\nline\n"[..]),
            "what reads was set aside"
        );
        assert_eq!(std::fs::read(&bad).unwrap(), b"torn");
        let never: Change = Arc::new(|_| Err(std::io::ErrorKind::InvalidData.into()));
        assert!(block_on(Native.change(&path, false, never)).is_err());
        assert!(
            path.exists(),
            "set aside for a change that makes nothing of none"
        );
    }

    #[cfg(unix)]
    const CUT: &str = "DUCKTAPE_TEST_CUT_WRITE";

    /// Runs `test` again in a process whose files hold `blocks` blocks at most, its path in [`CUT`].
    #[cfg(unix)]
    fn cut_short(test: &str, blocks: u32, path: &Path) {
        let module = module_path!().split_once("::").unwrap().1;
        let child = std::process::Command::new("sh")
            .args([
                "-c",
                r#"trap "" XFSZ; ulimit -f "$2" && exec "$0" --exact "$1" --test-threads=1"#,
            ])
            .arg(std::env::current_exe().unwrap())
            .arg(format!("{module}::{test}"))
            .arg(blocks.to_string())
            .env(CUT, path)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && said.contains("1 passed"),
            "{}: {said}",
            child.status
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_append_cut_short_leaves_nothing_of_itself() {
        if let Some(path) = std::env::var_os(CUT) {
            let cut = block_on(Native.append(Path::new(&path), vec![1u8; 4096]));
            assert!(cut.is_err(), "the append was not cut short");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("journal");
        std::fs::write(&path, b"whole\n").unwrap();
        cut_short("an_append_cut_short_leaves_nothing_of_itself", 1, &path);
        assert_eq!(std::fs::read(&path).unwrap(), b"whole\n", "torn");
    }

    #[cfg(unix)]
    #[test]
    fn a_write_cut_short_leaves_the_old_file_whole() {
        if let Some(path) = std::env::var_os(CUT) {
            let cut = atomic_write(Path::new(&path), &[1u8; 32], true);
            assert!(cut.is_err(), "the write was not cut short");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("device.key");
        std::fs::write(&path, [7u8; 32]).unwrap();
        cut_short("a_write_cut_short_leaves_the_old_file_whole", 0, &path);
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
