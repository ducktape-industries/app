//! The macOS side: a release is the whole `Ducktape.app`, so a flip swaps bundles (`renamex_np(RENAME_SWAP)`), a copy
//! keeps a bundle whole, and a staged bundle's code signature is checked before it may run.
//! All of it compiles on every platform, so the Linux build type-checks it; only the swap call is macOS's.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};

use ducktape_updater::{Phase, Sha, SwapState};

use super::{BUNDLE, Layout, Refusal, TARGET};

pub(super) fn verify_bundle(bundle: &Path) -> Result<(), Refusal> {
    let status = Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| Refusal::io("codesign_unavailable", bundle, &error))?;
    match status.success() {
        true => Ok(()),
        false => Err(Refusal::new(
            "codesign_rejected",
            format!("{} failed codesign --verify ({status})", bundle.display()),
        )),
    }
}

pub(super) fn describes(layout: &Layout, phase: &Phase, own: Sha) -> bool {
    match phase {
        Phase::Swapping(swapping) => {
            runs(layout, swapping.from, own) || runs(layout, swapping.to, own)
        }
        phase => runs(layout, phase.current(), own),
    }
}

fn runs(layout: &Layout, release: Sha, executable: Sha) -> bool {
    executables(layout)
        .get(&release)
        .copied()
        .unwrap_or(release)
        == executable
}

pub(super) fn install_root(named: Option<OsString>, own: Option<&Path>) -> PathBuf {
    let runs_from = own
        .and_then(|own| own.ancestors().nth(3))
        .filter(|bundle| bundle.file_name() == Some(OsStr::new(BUNDLE)))
        .and_then(Path::parent)
        .filter(|root| super::require_writable(root).is_ok());
    match (named, runs_from) {
        (Some(named), _) => PathBuf::from(named),
        (None, Some(root)) => root.to_path_buf(),
        (None, None) => PathBuf::from("/Applications"),
    }
}

pub(super) fn record_executable(layout: &Layout, release: Sha) -> Result<(), Refusal> {
    let mut known = executables(layout);
    known.insert(release, super::digest_file(&layout.release_exe(release))?);
    keep_executables(layout, &known)
}

pub(super) fn forget_executables(layout: &Layout, keep: &[Sha]) -> Result<(), Refusal> {
    let mut known = executables(layout);
    let before = known.len();
    known.retain(|release, _| keep.contains(release));
    match known.len() == before {
        true => Ok(()),
        false => keep_executables(layout, &known),
    }
}

fn executables(layout: &Layout) -> BTreeMap<Sha, Sha> {
    std::fs::read_to_string(layout.executables_path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn keep_executables(layout: &Layout, known: &BTreeMap<Sha, Sha>) -> Result<(), Refusal> {
    let text = serde_json::to_string_pretty(known).expect("digests serialize");
    super::persist(&layout.executables_path(), text.as_bytes())
}

pub(super) fn copy_bundle(from: &Path, to: &Path) -> Result<(), Refusal> {
    if !cfg!(target_os = "macos") {
        return Err(Refusal::new(
            "bundle_copy_needs_macos",
            "a whole-bundle copy is a macOS operation",
        ));
    }
    let status = Command::new("/usr/bin/ditto")
        .arg(from)
        .arg(to)
        .status()
        .map_err(|error| Refusal::io("copy_failed", to, &error))?;
    if !status.success() {
        return Err(Refusal::new(
            "copy_failed",
            format!("ditto {} {} exited {status}", from.display(), to.display()),
        ));
    }
    let _ = Command::new("/usr/bin/xattr")
        .args(["-r", "-s", "-d", "com.apple.quarantine"])
        .arg(to)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

const LSREGISTER: &str = "/System/Library/Frameworks/CoreServices.framework/Versions/A/Frameworks/LaunchServices.framework/Versions/A/Support/lsregister";

#[cfg(test)]
thread_local! {
    pub(super) static LAUNCH_SERVICES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn launch_services(bundle: &Path, registered: bool) {
    #[cfg(test)]
    if !LAUNCH_SERVICES.with(std::cell::Cell::get) {
        return;
    }
    if !cfg!(target_os = "macos") {
        return;
    }
    let flag = match registered {
        true => "-f",
        false => "-u",
    };
    let output = Command::new(LSREGISTER)
        .arg(flag)
        .arg(bundle)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .output();
    let said = match &output {
        Ok(output) if output.status.success() => return,
        Ok(output) => format!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        Err(error) => error.to_string(),
    };
    match registered {
        true => {
            tracing::warn!(target: TARGET, event = "app_update_launch_services_failed", flag, bundle = %bundle.display(), said)
        }
        false => {
            tracing::debug!(target: TARGET, event = "app_update_launch_services_failed", flag, bundle = %bundle.display(), said)
        }
    }
}

pub(super) fn open_new(bundle: &Path, args: &[OsString]) -> Result<(), String> {
    let mut open = Command::new("/usr/bin/open");
    open.arg("-n").arg(bundle);
    if !args.is_empty() {
        open.arg("--args").args(args);
    }
    match open.stdin(Stdio::null()).output() {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(format!(
            "{}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )),
        Err(error) => Err(error.to_string()),
    }
}

#[derive(Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
struct Journal {
    #[serde(default)]
    from: Option<Sha>,
    to: Sha,
    app_digest: Sha,
    swapped_with: PathBuf,
}

pub(super) fn flip(layout: &Layout, from: Sha, to: Sha) -> Result<(), Refusal> {
    finish_standing_swap(layout, None);
    super::require_release(layout, to)?;
    verify_bundle(&layout.staged_bundle(to))?;
    swap_bundles(layout, from, to)
}

fn swap_bundles(layout: &Layout, from: Sha, to: Sha) -> Result<(), Refusal> {
    let installed = layout.installed_bundle();
    let staged = layout.staged_bundle(to);
    super::require_writable(&layout.install)?;
    super::remove_leftover(&layout.release_dir(from))?;
    let source = same_volume_copy(&staged, &layout.install, to)?;
    let journal = Journal {
        from: Some(from),
        to,
        app_digest: super::digest_file(&super::bundle_exe(&source))?,
        swapped_with: source.clone(),
    };
    let text = serde_json::to_string_pretty(&journal).expect("a Journal serializes");
    super::persist(&layout.journal_path(), text.as_bytes())?;
    if let Err(refusal) = rename_swap(&installed, &source) {
        clear_journal(layout);
        if source != staged {
            super::remove_leftover(&source)?;
        }
        return Err(refusal);
    }
    launch_services(&installed, true);
    finish_standing_swap(layout, None);
    Ok(())
}

pub(super) fn resolve_swap(layout: &Layout, from: Sha, to: Sha) -> Result<SwapState, Refusal> {
    let installed = super::digest_file(&super::bundle_exe(&layout.installed_bundle()))?;
    if runs(layout, to, installed) {
        launch_services(&layout.installed_bundle(), true);
        finish_standing_swap(layout, Some(from));
        return Ok(SwapState::Landed);
    }
    if runs(layout, from, installed) {
        clear_journal(layout);
        return Ok(SwapState::Untouched);
    }
    Err(Refusal::new(
        "install_path_unknown",
        format!(
            "{} is neither side of the swap",
            layout.installed_bundle().display()
        ),
    ))
}

fn finish_standing_swap(layout: &Layout, from: Option<Sha>) {
    let journal = match standing_journal(layout) {
        Ok(Some(journal)) => journal,
        Ok(None) => return,
        Err(refusal) => {
            warn_unparked(&refusal);
            clear_journal(layout);
            return;
        }
    };
    let parked = match journal.from.or(from) {
        Some(from) => park(layout, from, &journal),
        None => Ok(()),
    };
    match parked {
        Ok(()) => clear_journal(layout),
        Err(refusal) => warn_unparked(&refusal),
    }
}

fn standing_journal(layout: &Layout) -> Result<Option<Journal>, Refusal> {
    let path = layout.journal_path();
    super::refuse_symlink(&path)?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Refusal::io("journal_unreadable", &path, &error)),
    };
    serde_json::from_str(&text)
        .map(Some)
        .map_err(|error| Refusal::new("journal_invalid", format!("{}: {error}", path.display())))
}

fn park(layout: &Layout, from: Sha, journal: &Journal) -> Result<(), Refusal> {
    let old_still_at_swap_path = std::fs::symlink_metadata(&journal.swapped_with).is_ok();
    if old_still_at_swap_path {
        let parent = layout.release_dir(from);
        std::fs::create_dir_all(&parent)
            .map_err(|error| Refusal::io("park_failed", &parent, &error))?;
        super::move_tree(&journal.swapped_with, &layout.staged_bundle(from))?;
    }
    super::remove_leftover(&layout.release_dir(journal.to))?;
    super::replace_symlink(&layout.previous_link(), &Layout::link_target(from))
}

fn clear_journal(layout: &Layout) {
    if let Err(refusal) = super::remove_leftover(&layout.journal_path()) {
        warn_unparked(&refusal);
    }
}

fn warn_unparked(refusal: &Refusal) {
    tracing::warn!(target: TARGET, event = "app_update_swap_unfinished", reason = refusal.reason, detail = %refusal.detail);
}

fn same_volume_copy(staged: &Path, install: &Path, sha: Sha) -> Result<PathBuf, Refusal> {
    let device = |path: &Path, reason| {
        std::fs::metadata(path)
            .map(|meta| meta.dev())
            .map_err(|error| Refusal::io(reason, path, &error))
    };
    if device(staged, "release_missing")? == device(install, "install_root_missing")? {
        return Ok(staged.to_path_buf());
    }
    let copy = install.join(format!(".Ducktape.app.{sha}"));
    super::remove_leftover(&copy)?;
    copy_bundle(staged, &copy)?;
    Ok(copy)
}

#[cfg(target_os = "macos")]
fn rename_swap(a: &Path, b: &Path) -> Result<(), Refusal> {
    let c_path = |path: &Path| {
        std::ffi::CString::new(path.as_os_str().as_encoded_bytes())
            .map_err(|_| Refusal::new("bad_path", format!("{} holds a NUL", path.display())))
    };
    let (from, to) = (c_path(a)?, c_path(b)?);
    // SAFETY: two NUL-terminated paths and a flag constant.
    let rc = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_SWAP) };
    match rc {
        0 => Ok(()),
        _ => Err(Refusal::io(
            "swap_failed",
            a,
            &std::io::Error::last_os_error(),
        )),
    }
}

#[cfg(not(target_os = "macos"))]
fn rename_swap(_: &Path, _: &Path) -> Result<(), Refusal> {
    Err(Refusal::new(
        "bundle_swap_needs_macos",
        "a whole-bundle swap is a macOS operation",
    ))
}

#[cfg(test)]
mod resolve_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn layout(root: &Path) -> Layout {
        Layout {
            updates: root.join("updates"),
            install: root.join("apps"),
            data_home: root.join("data"),
        }
    }

    fn put(bundle: &Path, app: &[u8]) {
        let exe = super::super::bundle_exe(bundle);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, app).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_flip_parks_what_the_last_one_left_before_it_asks_for_the_release() {
        let root = tempfile::tempdir().unwrap();
        let layout = layout(root.path());
        let (a, b) = (Sha::digest(b"app-a"), Sha::digest(b"app-b"));
        put(&layout.installed_bundle(), b"app-b");
        put(&layout.staged_bundle(b), b"app-a");
        let journal = Journal {
            from: Some(a),
            to: b,
            app_digest: b,
            swapped_with: layout.staged_bundle(b),
        };
        let text = serde_json::to_string(&journal).unwrap();
        super::super::persist(&layout.journal_path(), text.as_bytes()).unwrap();
        assert!(flip(&layout, b, a).is_err(), "no bundle here is signed");
        let parked = super::super::digest_file(&super::super::bundle_exe(&layout.staged_bundle(a)));
        assert_eq!(parked, Ok(a));
        assert!(!layout.journal_path().exists());
    }

    #[test]
    fn a_swap_whose_journal_is_gone_is_told_by_the_program_installed() {
        let root = tempfile::tempdir().unwrap();
        let layout = layout(root.path());
        let (a, b) = (Sha::digest(b"app-a"), Sha::digest(b"b"));
        keep_executables(&layout, &BTreeMap::from([(b, Sha::digest(b"app-b"))])).unwrap();
        for (installed, told) in [
            (&b"app-b"[..], Ok(SwapState::Landed)),
            (b"app-a", Ok(SwapState::Untouched)),
            (b"neither", Err("install_path_unknown")),
        ] {
            put(&layout.installed_bundle(), installed);
            let resolved = resolve_swap(&layout, a, b).map_err(|refusal| refusal.reason);
            assert_eq!(resolved, told);
        }
    }

    #[test]
    fn a_swap_that_landed_unparked_is_landed_and_parked_by_the_next_start() {
        let root = tempfile::tempdir().unwrap();
        let layout = layout(root.path());
        let (a, b) = (Sha::digest(b"app-a"), Sha::digest(b"app-b"));
        put(&layout.installed_bundle(), b"app-b");
        put(&layout.staged_bundle(b), b"app-a");
        let journal = Journal {
            from: Some(a),
            to: b,
            app_digest: b,
            swapped_with: layout.staged_bundle(b),
        };
        let text = serde_json::to_string(&journal).unwrap();
        super::super::persist(&layout.journal_path(), text.as_bytes()).unwrap();
        std::fs::write(layout.release_dir(a), b"in the way").unwrap();
        assert_eq!(resolve_swap(&layout, a, b), Ok(SwapState::Landed));
        assert!(layout.journal_path().exists(), "still to be parked");

        std::fs::remove_file(layout.release_dir(a)).unwrap();
        assert_eq!(resolve_swap(&layout, a, b), Ok(SwapState::Landed));
        let parked = super::super::digest_file(&super::super::bundle_exe(&layout.staged_bundle(a)));
        assert_eq!(parked, Ok(a));
        assert!(!layout.journal_path().exists());
        assert!(!layout.release_dir(b).exists());
    }

    #[test]
    fn the_install_root_is_the_folder_the_bundle_runs_from_when_it_can_be_written() {
        let root = tempfile::tempdir().unwrap();
        let own = super::super::bundle_exe(&root.path().join(BUNDLE));
        let renamed = super::super::bundle_exe(&root.path().join("Ducktape 2.app"));
        let mounted = super::super::bundle_exe(Path::new("/nowhere/Ducktape.app"));
        let applications = PathBuf::from("/Applications");
        assert_eq!(install_root(None, Some(&own)), root.path());
        assert_eq!(install_root(None, Some(&renamed)), applications);
        assert_eq!(install_root(None, Some(&mounted)), applications);
        assert_eq!(install_root(None, None), applications);
        assert_eq!(
            install_root(Some("/named".into()), Some(&own)),
            PathBuf::from("/named")
        );
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn layout(root: &Path) -> Layout {
        Layout {
            updates: root.join("updates"),
            install: root.join("apps"),
            data_home: root.join("data"),
        }
    }

    fn bundle(dir: &Path, app: &[u8]) {
        let exe = super::super::bundle_exe(dir);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, app).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn bundles_swap_in_park_and_swap_back() {
        let root = tempfile::tempdir().unwrap();
        let layout = layout(root.path());
        let (a, b) = (Sha::digest(b"a"), Sha::digest(b"b"));
        bundle(&layout.installed_bundle(), b"app-a");
        bundle(&layout.staged_bundle(b), b"app-b");

        let flipped = swap_bundles(&layout, a, b);
        let rolled_back = flipped.clone().and_then(|()| swap_bundles(&layout, b, a));
        let parked_b =
            super::super::digest_file(&super::super::bundle_exe(&layout.staged_bundle(b)));
        let installed = super::super::digest_file(&layout.app_exe());
        assert_eq!(flipped, Ok(()));
        assert_eq!(rolled_back, Ok(()));
        assert_eq!(installed.unwrap(), Sha::digest(b"app-a"));
        assert_eq!(parked_b.unwrap(), Sha::digest(b"app-b"));
        assert_eq!(
            std::fs::read_link(layout.previous_link()).unwrap(),
            Layout::link_target(b)
        );
        assert!(!layout.journal_path().exists());
    }

    #[test]
    fn a_crashed_swap_finishes_from_the_side_the_installed_program_is_on() {
        let root = tempfile::tempdir().unwrap();
        let layout = layout(root.path());
        let (a, b) = (Sha::digest(b"app-a"), Sha::digest(b"app-b"));
        bundle(&layout.installed_bundle(), b"app-a");
        bundle(&layout.staged_bundle(b), b"app-b");
        let journal = Journal {
            from: None,
            to: b,
            app_digest: Sha::digest(b"app-b"),
            swapped_with: layout.staged_bundle(b),
        };
        let text = serde_json::to_string(&journal).unwrap();
        super::super::persist(&layout.journal_path(), text.as_bytes()).unwrap();
        assert_eq!(resolve_swap(&layout, a, b), Ok(SwapState::Untouched));
        assert!(!layout.journal_path().exists());

        super::super::persist(&layout.journal_path(), text.as_bytes()).unwrap();
        rename_swap(&layout.installed_bundle(), &layout.staged_bundle(b)).unwrap();
        assert_eq!(resolve_swap(&layout, a, b), Ok(SwapState::Landed));
        assert_eq!(
            super::super::digest_file(&super::super::bundle_exe(&layout.staged_bundle(a))).unwrap(),
            Sha::digest(b"app-a"),
            "the outgoing bundle is parked"
        );
        assert!(!layout.journal_path().exists());
    }
}
