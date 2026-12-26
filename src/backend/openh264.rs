//! Cisco's OpenH264 binary, the H.264 of a call and of a video file on Linux
//! (`ducktape_av::codec::cisco`). Cisco's AVC/H.264 patent licence covers
//! only the build Cisco made, fetched by the user's own machine: never
//! bundled, so it comes from ciscobinary.openh264.org the first time a
//! picture needs it, into the data dir, its sha256 checked against
//! the build this app knows before anything is written, its licence text
//! written beside it. Settings › About switches it off and on (`openh264`
//! in prefs.json; on until turned off), shows Cisco's line and where the
//! licence is. Off, not fetched, or offline: a call goes on by voice, and an
//! H.264 video file says why it does not play.
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use sha2::Digest as _;

const VERSION: &str = "2.7.0";
#[cfg(target_arch = "x86_64")]
const BUILD: (&str, &str) = (
    "libopenh264-2.7.0-linux64.8.so",
    "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3",
);
#[cfg(target_arch = "aarch64")]
const BUILD: (&str, &str) = (
    "libopenh264-2.7.0-linux-arm64.8.so",
    "9ac664b0154fd0868491c2a904397b8a05779874c0603b8b1f16ad15de1ffd82",
);
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const BUILD: (&str, &str) = ("", "");

pub(crate) const ATTRIBUTION: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";
const LICENSE: &str = include_str!("openh264-license.txt");
const LICENSE_FILE: &str = "LICENSE.txt";

pub(crate) fn supply() {
    ducktape_av::codec::cisco::supply(library);
}

pub(crate) fn license_path() -> String {
    super::data_dir()
        .map(|dir| {
            dir.join("openh264")
                .join(LICENSE_FILE)
                .display()
                .to_string()
        })
        .unwrap_or_default()
}

/// The one fetch at a time: how many ended, and why the last one failed.
#[derive(Default)]
struct Fetching {
    ended: AtomicU64,
    failure: Mutex<String>,
}

static FETCHING: Fetching = Fetching {
    ended: AtomicU64::new(0),
    failure: Mutex::new(String::new()),
};

impl Fetching {
    fn ended(&self) -> u64 {
        self.ended.load(Ordering::SeqCst)
    }
}

fn library() -> Result<PathBuf, String> {
    if !super::load_openh264() {
        return Err(crate::os::tongue()
            .says(
                "Cisco's H.264 is turned off in Settings",
                "설정에서 Cisco의 H.264가 꺼져 있습니다",
            )
            .into());
    }
    let (name, sha256) = BUILD;
    if name.is_empty() {
        let arch = std::env::consts::ARCH;
        return Err(crate::os::tongue()
            .says(
                format!("no Cisco build for {arch}"),
                format!("Cisco가 {arch}용으로 만든 것이 없습니다"),
            )
            .into());
    }
    let dir = super::data_dir()?.join("openh264");
    let path = fetched(&FETCHING, FETCHING.ended(), &dir, name, || {
        let packed = fetch(&format!("https://ciscobinary.openh264.org/{name}.bz2"))?;
        unpack_known_library_build(&packed, sha256)
    })?;
    Ok(path)
}

/// Where the library is, fetched if it is not there. A fetch that ended since this was `asked`, by how many had ended
/// then, answers it too: many who ask at once never wait for a server that is out of reach one after another.
fn fetched(
    fetching: &Fetching,
    asked: u64,
    dir: &Path,
    name: &str,
    fetch: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<PathBuf, String> {
    let path = dir.join(name);
    if path.exists() {
        return Ok(path);
    }
    let mut failure = (fetching.failure.lock()).unwrap_or_else(PoisonError::into_inner);
    if path.exists() {
        return Ok(path);
    }
    if fetching.ended() != asked {
        return Err(failure.clone());
    }
    let written = fetch().and_then(|library| {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let part = dir.join(format!("{name}.part"));
        std::fs::write(&part, library)
            .and_then(|()| std::fs::write(dir.join(LICENSE_FILE), LICENSE))
            .and_then(|()| std::fs::rename(&part, &path))
            .map_err(|e| format!("{}: {e}", path.display()))
    });
    fetching.ended.fetch_add(1, Ordering::SeqCst);
    match written {
        Ok(()) => {
            remove_other_builds(dir, name);
            tracing::info!(target: "ducktape::call", path = %path.display(), version = VERSION, "Cisco's OpenH264 fetched");
            Ok(path)
        }
        Err(error) => {
            tracing::warn!(target: "ducktape::call", %error, "Cisco's OpenH264 not fetched");
            failure.clone_from(&error);
            Err(error)
        }
    }
}

fn remove_other_builds(dir: &Path, name: &str) {
    let held = std::fs::read_dir(dir).into_iter().flatten().flatten();
    for file in held.filter(|file| file.file_name() != name && file.file_name() != LICENSE_FILE) {
        let _ = std::fs::remove_file(file.path());
    }
}

fn fetch(url: &str) -> Result<Vec<u8>, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async {
        reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| e.to_string())?
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|e| format!("{url}: {e}"))?
            .bytes()
            .await
            .map(|bytes| bytes.to_vec())
            .map_err(|e| format!("{url}: {e}"))
    })
}

fn unpack_known_library_build(packed: &[u8], sha256: &str) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let mut library = Vec::new();
    bzip2::read::BzDecoder::new(packed)
        .read_to_end(&mut library)
        .map_err(|e| format!("not a bzip2 file: {e}"))?;
    let digest = sha2::Sha256::digest(&library);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    match hex == sha256 {
        true => Ok(library),
        false => Err(format!("a file with sha256 {hex}, not Cisco's {sha256}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_ciscos_known_build_unpacks() {
        let mut packed = Vec::new();
        {
            use std::io::Write as _;
            let mut encoder = bzip2::write::BzEncoder::new(&mut packed, bzip2::Compression::fast());
            encoder.write_all(b"not a library").unwrap();
            encoder.finish().unwrap();
        }
        let refused = unpack_known_library_build(&packed, BUILD.1).unwrap_err();
        assert!(refused.contains("not Cisco's"), "{refused}");
        assert!(
            unpack_known_library_build(b"garbage", BUILD.1)
                .unwrap_err()
                .contains("bzip2")
        );
        let sha = {
            let digest = sha2::Sha256::digest(b"not a library");
            digest
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        };
        assert_eq!(
            unpack_known_library_build(&packed, &sha).unwrap(),
            b"not a library"
        );
    }

    #[test]
    fn a_first_fetch_happens_once_for_every_thread_asking() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir =
            std::env::temp_dir().join(format!("ducktape-openh264-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let fetching = Fetching::default();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("older.so"), b"an older build").unwrap();
        let fetches = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let path = fetched(&fetching, fetching.ended(), &dir, "lib.so", || {
                        fetches.fetch_add(1, Ordering::SeqCst);
                        Ok(b"library".to_vec())
                    })
                    .unwrap();
                    assert_eq!(std::fs::read(path).unwrap(), b"library");
                });
            }
        });
        assert_eq!(fetches.load(Ordering::SeqCst), 1);
        assert!(dir.join("LICENSE.txt").exists());
        assert!(!dir.join("older.so").exists());

        let failing = Fetching::default();
        let tries = AtomicUsize::new(0);
        let attempt = || {
            fetched(&failing, failing.ended(), &dir, "missing.so", || {
                tries.fetch_add(1, Ordering::SeqCst);
                Err("offline".to_string())
            })
        };
        assert_eq!(attempt().unwrap_err(), "offline");
        assert_eq!(attempt().unwrap_err(), "offline");
        assert_eq!(tries.load(Ordering::SeqCst), 2, "the next ask tries again");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn whoever_waited_for_a_fetch_takes_its_failure() {
        let dir = std::env::temp_dir().join("ducktape-openh264-never-made");
        let fetching = Fetching::default();
        let tries = AtomicU64::new(0);
        let ask = |asked| {
            fetched(&fetching, asked, &dir, "missing.so", || {
                tries.fetch_add(1, Ordering::SeqCst);
                Err("offline".to_string())
            })
        };
        let together = fetching.ended();
        assert_eq!(ask(together).unwrap_err(), "offline");
        assert_eq!(ask(together).unwrap_err(), "offline");
        assert_eq!(tries.load(Ordering::SeqCst), 1);
        assert_eq!(ask(fetching.ended()).unwrap_err(), "offline");
        assert_eq!(tries.load(Ordering::SeqCst), 2);
    }
}
