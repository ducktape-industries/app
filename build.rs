//! Stamp this checkout's identity into the binary for `ducktape-app --version`, and its commit's
//! committer time for the self-update (`src/update.rs`): the sequence a release is published at, so
//! an installed build pins its own. The stamp is `<short sha>`, plus a digest of the working tree
//! when it is dirty.
//!
//! It only reads git. Cargo runs it again when the index moves, so a git call that refreshed the
//! index would have the next cargo call build the app again (`tests/build_stamp.rs`).
//!
//! Git absent (a source tarball, a vendored build) is not an error: the env var is left unset and
//! the app reports its build as `unknown`.

use std::path::Path;
use std::process::Command;

fn main() {
    let checkout = Path::new(".");
    for path in ["HEAD", "index"] {
        if let Some(resolved) = git_stdout(checkout, &["rev-parse", "--git-path", path]) {
            println!("cargo:rerun-if-changed={resolved}");
        }
    }

    println!("cargo:rerun-if-env-changed=DUCKTAPE_CHANNEL");
    if let Ok(channel) = std::env::var("DUCKTAPE_CHANNEL") {
        match node_release(checkout, &channel) {
            Ok(release) => println!("cargo:rustc-env=DUCKTAPE_NODE_RELEASE={release}"),
            Err(said) => {
                println!("cargo:warning=DUCKTAPE_CHANNEL={channel}: {said}");
                std::process::exit(1);
            }
        }
    }

    if let Some(build) = commit_with_worktree_digest(checkout) {
        println!("cargo:rustc-env=DUCKTAPE_APP_BUILD={build}");
    }
    if let Some(time) = git_stdout(checkout, &["log", "-1", "--format=%ct", "HEAD"]) {
        println!("cargo:rustc-env=DUCKTAPE_APP_COMMIT_TIME={time}");
    }

    if std::env::var_os("CARGO_FEATURE_WEB").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux")
    {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-link-arg-bins=-Wl,-weak_framework,ScreenCaptureKit");
    }

    if std::env::var_os("CARGO_FEATURE_AV").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
    {
        let plist = Path::new(env!("CARGO_MANIFEST_DIR")).join("packaging/dev-Info.plist");
        println!("cargo:rerun-if-changed={}", plist.display());
        println!(
            "cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}",
            plist.display()
        );
    }
}

fn node_release(checkout: &Path, channel: &str) -> Result<String, String> {
    let top = git_stdout(checkout, &["rev-parse", "--show-toplevel"]).ok_or("no git checkout")?;
    let script = Path::new(&top).join("ops/node-release.sh");
    println!("cargo:rerun-if-changed={}", script.display());
    println!("cargo:rerun-if-changed={top}/publisher.env");
    let named = Command::new("sh").arg(&script).arg(channel).output();
    let named = named.map_err(|error| format!("{}: {error}", script.display()))?;
    match named.status.success() {
        true => Ok(String::from_utf8_lossy(&named.stdout).trim().to_owned()),
        false => Err(String::from_utf8_lossy(&named.stderr).trim().to_owned()),
    }
}

pub(crate) fn commit_with_worktree_digest(checkout: &Path) -> Option<String> {
    let commit = git_stdout(checkout, &["rev-parse", "--short", "HEAD"])?;
    let status = [
        "--no-optional-locks",
        "status",
        "--porcelain",
        "--untracked-files=no",
    ];
    let changed_files = git_stdout(checkout, &status).unwrap_or_default();
    if changed_files.is_empty() {
        return Some(commit);
    }
    let diff = ["-c", "diff.autoRefreshIndex=false", "diff", "HEAD"];
    let tracked_worktree_diff = git_stdout(checkout, &diff).unwrap_or_default();
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    tracked_worktree_diff.hash(&mut hasher);
    Some(format!("{commit}-{:x}", hasher.finish()))
}

fn git_stdout(checkout: &Path, args: &[&str]) -> Option<String> {
    let git = Command::new("git")
        .current_dir(checkout)
        .args(args)
        .output();
    let out = git.ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8(out.stdout).ok()?.trim().to_string())
}
