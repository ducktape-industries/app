//! `build.rs`'s stamp reads a checkout and writes nothing to it: cargo runs the script again when
//! git's index moves, so a stamp that refreshed the index had the next cargo call build the app again.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

#[path = "../build.rs"]
#[expect(dead_code, reason = "cargo runs the script's main")]
mod build;

fn git(checkout: &Path, args: &[&str]) {
    let who = ["-c", "user.name=Ada", "-c", "user.email=ada@example.org"];
    let mut git = Command::new("git");
    let status = git.current_dir(checkout).args(who).args(args).status();
    assert!(status.unwrap().success(), "git {args:?}");
}

fn write_later(path: &Path, text: &str, seconds: u64) {
    fs::write(path, text).unwrap();
    let written = fs::File::options().write(true).open(path).unwrap();
    let later = SystemTime::now() + Duration::from_secs(seconds);
    written.set_modified(later).unwrap();
}

#[test]
fn a_checkout_whose_files_are_newer_than_its_index_is_stamped_and_its_index_left_alone() {
    let checkout = tempfile::tempdir().unwrap();
    let checkout = checkout.path();
    let notes = checkout.join("notes.txt");
    fs::write(&notes, "one").unwrap();
    git(checkout, &["init", "-q"]);
    git(checkout, &["add", "."]);
    git(checkout, &["commit", "-q", "-m", "one"]);
    let index = || fs::read(checkout.join(".git/index")).unwrap();

    write_later(&notes, "one", 60);
    let before = index();
    let clean = build::commit_with_worktree_digest(checkout).unwrap();
    assert!(
        !clean.contains('-'),
        "the same bytes are no change: {clean}"
    );
    let whole = build::whole_commit(checkout, &clean).unwrap();
    assert!(whole.starts_with(&clean) && whole.len() == 40, "{whole}");
    assert!(index() == before, "a clean checkout's index was rewritten");

    write_later(&notes, "two", 120);
    let dirty = build::commit_with_worktree_digest(checkout).unwrap();
    assert!(dirty.starts_with(&format!("{clean}-")), "{dirty}");
    assert_eq!(build::whole_commit(checkout, &dirty), None);
    assert!(index() == before, "a dirty checkout's index was rewritten");
}
