//! Staging a downloaded release: the archive out of `releases/<sha>.partial` into `releases/<sha>/`, its final directory,
//! the bundle check and the self-check ([`qualify`]) that make it trusted, and the collector of what no phase names.
//! Extraction refuses whatever would land or point outside that directory; a refusal is a stable token Settings reads.

use std::io::Read as _;
use std::os::fd::AsRawFd as _;
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;

use ducktape_updater::{Event, Sha};
use tracing::{info, warn};

use super::{APP_EXE, BUNDLE, Layout, PARTIAL_SUFFIX, TARGET};

pub(super) async fn qualify(layout: &Layout, sha: Sha) -> Event {
    let answered = match super::require_release(layout, sha) {
        Ok(()) => answers_version(&layout.release_exe(sha)).await,
        Err(refusal) => Err(refusal.reason.to_string()),
    };
    match answered {
        Ok(()) => Event::QualifyPassed(sha),
        Err(reason) => Event::QualifyFailed { sha, reason },
    }
}

pub(super) async fn answers_version(exe: &Path) -> Result<(), String> {
    let (mut said, says) = std::io::pipe().map_err(|_| "qualify_spawn_failed")?;
    let status = tokio::process::Command::new(exe)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(says)
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "qualify_spawn_failed")?
        .wait()
        .await
        .map_err(|_| "qualify_wait_failed")?;
    // SAFETY: an open descriptor and flag constants.
    unsafe { libc::fcntl(said.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) };
    let mut head = [0u8; 64];
    let read = said.read(&mut head).unwrap_or(0);
    match (status.code(), head[..read].starts_with(b"ducktape-app ")) {
        (Some(0), true) => Ok(()),
        (Some(0), false) => Err("qualify_unrecognized".into()),
        (Some(code), _) => Err(format!("qualify_exit_{code}")),
        (None, _) => Err("qualify_killed".into()),
    }
}

pub(super) fn stage(archive: &Path, sha: Sha, release_dir: &Path) -> Result<(), String> {
    let landed = super::digest_file(archive).map_err(|refusal| refusal.reason.to_string())?;
    if landed != sha {
        return Err("sha256_mismatch".into());
    }
    clear_release_dir(release_dir)?;
    extract(archive, release_dir)?;
    let exe = match cfg!(target_os = "macos") {
        true => super::bundle_exe(&release_dir.join(BUNDLE)),
        false => release_dir.join(APP_EXE),
    };
    if !exe.is_file() {
        return Err("release_incomplete".into());
    }
    if cfg!(target_os = "macos") {
        super::macos::verify_bundle(&release_dir.join(BUNDLE)).map_err(|refusal| refusal.reason)?;
    }
    Ok(())
}

fn clear_release_dir(release_dir: &Path) -> Result<(), String> {
    let Ok(meta) = std::fs::symlink_metadata(release_dir) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() {
        return Err("release_dir_is_a_link".into());
    }
    std::fs::remove_dir_all(release_dir).map_err(|_| "io".to_string())
}

fn extract(archive: &Path, release_dir: &Path) -> Result<(), String> {
    let file = std::fs::File::open(archive).map_err(|_| "io")?;
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
    tar.set_preserve_permissions(false);
    tar.set_preserve_ownerships(false);
    std::fs::create_dir_all(release_dir).map_err(|_| "io")?;
    let root = release_dir.canonicalize().map_err(|_| "io")?;
    let mut links = Vec::new();
    let entries = tar.entries().map_err(|_| "archive_unreadable")?;
    for entry in entries {
        let mut entry = entry.map_err(|_| "archive_unreadable")?;
        let entry_path = entry.path().map_err(|_| "archive_unreadable")?.into_owned();
        let destination = entry_destination(release_dir, &entry_path)?;
        let kind = entry.header().entry_type();
        admit(kind)?;
        let Some(parent) = destination.parent().filter(|_| destination != release_dir) else {
            continue;
        };
        let parent = parent.canonicalize().map_err(|_| "extract_failed")?;
        if !parent.starts_with(&root) {
            return Err("path_escapes".into());
        }
        entry.unpack(&destination).map_err(|_| "extract_failed")?;
        if kind == tar::EntryType::Symlink {
            links.push(destination);
        }
    }
    for link in links {
        let inside = link
            .canonicalize()
            .is_ok_and(|target| target.starts_with(&root));
        if !inside {
            return Err("symlink_escapes".into());
        }
    }
    Ok(())
}

fn admit(kind: tar::EntryType) -> Result<(), String> {
    match kind {
        tar::EntryType::Regular | tar::EntryType::Directory | tar::EntryType::Symlink => Ok(()),
        tar::EntryType::Link => Err("hard_link".into()),
        _ => Err("unsupported_entry".into()),
    }
}

fn entry_destination(root: &Path, entry_path: &Path) -> Result<PathBuf, String> {
    let mut destination = root.to_path_buf();
    for component in entry_path.components() {
        match component {
            Component::Normal(part) => destination.push(part),
            Component::CurDir => {}
            Component::ParentDir => return Err("path_escapes".into()),
            Component::RootDir | Component::Prefix(_) => return Err("path_absolute".into()),
        }
    }
    Ok(destination)
}

pub(super) fn collect(releases_dir: &Path, keep: &[Sha]) {
    let Ok(entries) = std::fs::read_dir(releases_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let (name, path) = (
            entry.file_name().to_string_lossy().into_owned(),
            entry.path(),
        );
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let partial = name
            .strip_suffix(PARTIAL_SUFFIX)
            .and_then(|stem| stem.parse::<Sha>().ok())
            .filter(|_| meta.is_file());
        let release = name
            .parse::<Sha>()
            .ok()
            .filter(|sha| meta.is_dir() && !keep.contains(sha));
        let Some(sha) = partial.or(release) else {
            continue;
        };
        let kind = if meta.is_dir() { "release" } else { "partial" };
        match super::remove_leftover(&path) {
            Ok(()) => info!(target: TARGET, event = "app_update_gc", %sha, kind),
            Err(refusal) => {
                warn!(target: TARGET, event = "app_update_gc_failed", %sha, kind, detail = %refusal.detail)
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    #[cfg(target_os = "linux")]
    use std::os::unix::fs::PermissionsExt as _;

    pub(in crate::update) enum Item {
        File(&'static str, Vec<u8>, u32),
        Dir(&'static str),
        Symlink(&'static str, &'static str),
        HardLink(&'static str, &'static str),
    }

    pub(in crate::update) fn archive_of(items: &[Item]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for item in items {
            let mut header = tar::Header::new_gnu();
            match item {
                Item::File(path, bytes, mode) => {
                    header.set_size(bytes.len() as u64);
                    header.set_mode(*mode);
                    header.set_entry_type(tar::EntryType::Regular);
                    header.set_cksum();
                    builder
                        .append_data(&mut header, path, bytes.as_slice())
                        .unwrap();
                }
                Item::Dir(path) => {
                    header.set_size(0);
                    header.set_mode(0o755);
                    header.set_entry_type(tar::EntryType::Directory);
                    header.set_cksum();
                    builder
                        .append_data(&mut header, path, std::io::empty())
                        .unwrap();
                }
                Item::Symlink(path, target) => {
                    header.set_size(0);
                    header.set_mode(0o777);
                    header.set_entry_type(tar::EntryType::Symlink);
                    builder.append_link(&mut header, path, target).unwrap();
                }
                Item::HardLink(path, target) => {
                    header.set_size(0);
                    header.set_mode(0o644);
                    header.set_entry_type(tar::EntryType::Link);
                    builder.append_link(&mut header, path, target).unwrap();
                }
            }
        }
        gzip(&builder.into_inner().unwrap())
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write as _;
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    pub(in crate::update) fn whole_release(app: &[u8]) -> Vec<Item> {
        vec![
            Item::File(APP_EXE, app.to_vec(), 0o755),
            Item::Dir("res"),
            Item::File("res/icon.svg", b"svg".to_vec(), 0o644),
            Item::Symlink("res-alias", "res"),
            Item::Symlink("res/back", "../res/icon.svg"),
        ]
    }

    fn raw_entry_with_unchecked_header_name(name: &[u8]) -> Vec<u8> {
        let mut header = tar::Header::new_gnu();
        header.set_size(1);
        header.set_mode(0o644);
        header.set_entry_type(tar::EntryType::Regular);
        header.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name);
        header.set_cksum();
        let mut builder = tar::Builder::new(Vec::new());
        builder.append(&header, &b"x"[..]).unwrap();
        gzip(&builder.into_inner().unwrap())
    }

    fn staged_raw(name: &[u8]) -> Result<(), String> {
        let bytes = raw_entry_with_unchecked_header_name(name);
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("raw.partial");
        std::fs::write(&archive, &bytes).unwrap();
        stage(&archive, Sha::digest(&bytes), &root.path().join("release"))
    }

    fn staged(items: &[Item]) -> (tempfile::TempDir, Result<(), String>) {
        let root = tempfile::tempdir().unwrap();
        let bytes = archive_of(items);
        let sha = Sha::digest(&bytes);
        let archive = root.path().join(format!("{sha}.partial"));
        std::fs::write(&archive, &bytes).unwrap();
        let outcome = stage(&archive, sha, &root.path().join("release"));
        (root, outcome)
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_whole_archive_extracts_with_its_modes_and_inside_links() {
        let (root, outcome) = staged(&whole_release(b"app"));
        assert_eq!(outcome, Ok(()));
        let release = root.path().join("release");
        let app_mode = std::fs::metadata(release.join(APP_EXE))
            .unwrap()
            .permissions()
            .mode()
            & 0o111;
        assert_eq!(app_mode, 0o111, "the executable bit survives");
        assert_eq!(std::fs::read(release.join("res/icon.svg")).unwrap(), b"svg");
        assert_eq!(
            std::fs::read_link(release.join("res-alias")).unwrap(),
            PathBuf::from("res")
        );
        assert_eq!(std::fs::read(release.join("res/back")).unwrap(), b"svg");
    }

    #[test]
    fn the_archive_hash_is_checked_again_before_anything_lands() {
        let root = tempfile::tempdir().unwrap();
        let bytes = archive_of(&whole_release(b"app"));
        let archive = root.path().join("x.partial");
        std::fs::write(&archive, &bytes).unwrap();
        let outcome = stage(
            &archive,
            Sha::digest(b"other"),
            &root.path().join("release"),
        );
        assert_eq!(outcome, Err("sha256_mismatch".into()));
        assert!(!root.path().join("release").exists());
    }

    #[test]
    fn a_parent_component_is_refused() {
        assert_eq!(staged_raw(b"../escape"), Err("path_escapes".into()));
        assert_eq!(staged_raw(b"res/../../escape"), Err("path_escapes".into()));
    }

    #[test]
    fn an_absolute_path_is_refused() {
        assert_eq!(staged_raw(b"/etc/passwd"), Err("path_absolute".into()));
    }

    #[test]
    fn a_symlink_leaving_the_release_dir_is_refused() {
        let mut items = whole_release(b"app");
        items.push(Item::Symlink("res/out", "../../secret"));
        let (_root, outcome) = staged(&items);
        assert_eq!(outcome, Err("symlink_escapes".into()));

        let mut items = whole_release(b"app");
        items.push(Item::Symlink("abs", "/etc"));
        let (_root, outcome) = staged(&items);
        assert_eq!(outcome, Err("symlink_escapes".into()));
    }

    #[test]
    fn a_path_through_an_earlier_link_never_lands_outside() {
        let chain = |last: Option<Item>| {
            let mut items = vec![
                Item::File(APP_EXE, b"app".to_vec(), 0o755),
                Item::Dir("a"),
                Item::Symlink("a/b", ".."),
                Item::Symlink("a/b/c", ".."),
            ];
            items.extend(last);
            staged(&items)
        };
        let (root, outcome) = chain(Some(Item::File("a/b/c/escaped", b"x".to_vec(), 0o644)));
        assert_eq!(outcome, Err("path_escapes".into()));
        assert!(!root.path().join("escaped").exists(), "written outside");
        let (_root, outcome) = chain(None);
        assert_eq!(outcome, Err("symlink_escapes".into()));
    }

    #[test]
    fn a_hard_link_is_refused() {
        let mut items = whole_release(b"app");
        items.push(Item::HardLink("twin", APP_EXE));
        let (_root, outcome) = staged(&items);
        assert_eq!(outcome, Err("hard_link".into()));
    }

    #[test]
    fn an_archive_without_the_app_is_incomplete() {
        let (_root, outcome) = staged(&[Item::File("readme", b"x".to_vec(), 0o644)]);
        assert_eq!(outcome, Err("release_incomplete".into()));
    }

    #[test]
    fn bytes_that_are_not_a_gzip_tar_are_unreadable() {
        let root = tempfile::tempdir().unwrap();
        let archive = root.path().join("x.partial");
        std::fs::write(&archive, b"not a release").unwrap();
        let outcome = stage(
            &archive,
            Sha::digest(b"not a release"),
            &root.path().join("release"),
        );
        assert_eq!(outcome, Err("archive_unreadable".into()));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_leftover_dir_is_replaced_and_a_link_at_its_path_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let bytes = archive_of(&whole_release(b"app"));
        let sha = Sha::digest(&bytes);
        let archive = root.path().join(format!("{sha}.partial"));
        std::fs::write(&archive, &bytes).unwrap();
        let release = root.path().join("release");
        std::fs::create_dir_all(release.join("stale")).unwrap();
        std::fs::write(release.join("stale/old"), b"old").unwrap();
        assert_eq!(stage(&archive, sha, &release), Ok(()));
        assert!(!release.join("stale").exists(), "the leftover went");

        let linked = root.path().join("linked");
        std::os::unix::fs::symlink(&release, &linked).unwrap();
        assert_eq!(
            stage(&archive, sha, &linked),
            Err("release_dir_is_a_link".into())
        );
    }

    #[test]
    fn collect_removes_only_unkept_shas_and_every_partial() {
        let root = tempfile::tempdir().unwrap();
        let releases = root.path().join("releases");
        let keep = Sha::digest(b"keep");
        let drop = Sha::digest(b"drop");
        for sha in [keep, drop] {
            let dir = releases.join(sha.to_string());
            std::fs::create_dir_all(dir.join("res")).unwrap();
            std::fs::write(dir.join(APP_EXE), b"app").unwrap();
        }
        std::fs::create_dir_all(releases.join("not-a-sha")).unwrap();
        std::fs::write(releases.join(format!("{keep}.partial")), b"p").unwrap();
        std::fs::write(releases.join(format!("{drop}.partial")), b"p").unwrap();
        std::fs::write(releases.join("state.json"), b"{}").unwrap();

        collect(&releases, &[keep]);

        assert!(releases.join(keep.to_string()).join(APP_EXE).is_file());
        assert!(
            !releases.join(drop.to_string()).exists(),
            "the unkept release went"
        );
        assert!(
            releases.join("not-a-sha").is_dir(),
            "a stranger dir is untouched"
        );
        assert!(!releases.join(format!("{keep}.partial")).exists());
        assert!(!releases.join(format!("{drop}.partial")).exists());
        assert!(
            releases.join("state.json").is_file(),
            "a stranger file is untouched"
        );
    }
}
