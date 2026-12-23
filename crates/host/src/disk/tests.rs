use super::*;
use futures::executor::block_on;

fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("ducktape-disk-{}", rand::random::<u64>()))
}

fn records(pairs: &[(&str, u64)]) -> Records {
    pairs
        .iter()
        .map(|(name, record)| ((*name).to_owned(), (*record).into()))
        .collect()
}

#[test]
fn an_instance_puts_in_what_it_changed_and_leaves_every_other_instances_records() {
    let before = records(&[("read", 1), ("dropped", 1), ("same", 1)]);
    let now = records(&[("read", 2), ("same", 1), ("made", 1)]);
    let mut kept = records(&[("read", 1), ("dropped", 1), ("same", 5), ("theirs", 9)]);
    carry_changes(&mut kept, &before, &now);
    let whole = records(&[("read", 2), ("same", 5), ("theirs", 9), ("made", 1)]);
    assert_eq!(kept, whole);
}

#[test]
fn a_refused_change_stands_as_unkept_until_the_device_keeps_the_file_again() {
    let root = scratch();
    std::fs::create_dir_all(&root).unwrap();
    let folder = root.join("full");
    std::fs::write(&folder, b"a file where the folder goes").unwrap();
    let path = folder.join("prefs.json");
    let held = |path: &Path| unkept().borrow().contains_key(path);
    let one = |_: Option<&[u8]>| Ok(Some(b"one".to_vec()));
    assert!(!change(&path, one).stands(), "said to be kept");
    assert!(held(&path), "refused and told to no one");
    assert!(!append(&path, b"more".to_vec()).stands());
    assert!(held(&path));
    std::fs::remove_file(&folder).unwrap();
    assert!(block_on(change(&path, one).into_future()).unwrap());
    assert!(!held(&path), "kept and still said not to be");
    let _ = std::fs::remove_dir_all(root);
}

fn blocked() -> (PathBuf, PathBuf) {
    let folder = scratch().join("full");
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    std::fs::write(&folder, b"a file where the folder goes").unwrap();
    (folder.clone(), folder.join("records.json"))
}

fn put(path: &Path, name: &'static str) -> Landing {
    change(path, move |kept| {
        let mut kept: Records = kept.map_or_else(
            || Ok(Records::new()),
            |bytes| serde_json::from_slice(bytes).map_err(unreadable),
        )?;
        kept.insert(name.into(), 1.into());
        Ok(Some(serde_json::to_vec(&kept)?))
    })
}

#[test]
fn a_change_the_device_refused_lands_with_the_next_one_to_its_file() {
    let (folder, path) = blocked();
    assert!(!put(&path, "first").stands());
    std::fs::remove_file(&folder).unwrap();
    assert!(put(&path, "second").stands());
    let kept: Records = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let names: Vec<&String> = kept.keys().collect();
    assert_eq!(names, ["first", "second"], "refused, then said to be kept");
    assert!(!unkept().borrow().contains_key(&path));
    let _ = std::fs::remove_dir_all(folder.parent().unwrap());
}

#[test]
fn a_change_the_device_refused_is_asked_again_once_it_takes_any_other() {
    let (folder, path) = blocked();
    assert!(!put(&path, "refused").stands());
    std::fs::remove_file(&folder).unwrap();
    assert!(put(&folder.with_file_name("other.json"), "other").stands());
    assert_eq!(std::fs::read(&path).unwrap(), br#"{"refused":1}"#);
    assert!(!unkept().borrow().contains_key(&path));
    let _ = std::fs::remove_dir_all(folder.parent().unwrap());
}

#[test]
fn an_append_the_device_refused_lands_before_the_next_one() {
    let (folder, path) = blocked();
    assert!(!append(&path, b"first\n".to_vec()).stands());
    std::fs::remove_file(&folder).unwrap();
    assert!(append(&path, b"second\n".to_vec()).stands());
    let kept = std::fs::read_to_string(&path).unwrap();
    assert!(kept.starts_with("first\n"), "{kept}");
    assert!(kept.ends_with("second\n"), "{kept}");
    let _ = std::fs::remove_dir_all(folder.parent().unwrap());
}

#[cfg(unix)]
#[test]
fn a_private_change_leaves_a_file_no_one_else_reads() {
    use std::os::unix::fs::PermissionsExt as _;
    let path = scratch().join("private");
    assert!(change_private(&path, |_| Ok(Some(b"mine".to_vec()))).stands());
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o077, 0, "readable by others: {mode:o}");
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn a_full_device_is_told_apart_from_what_it_says() {
    let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
    assert_eq!(Why::from(&full), Why::Full);
    let other = std::io::Error::other("no");
    assert_eq!(Why::from(&other), Why::Said("no".into()));
}

#[test]
fn bytes_a_change_cannot_read_are_set_aside_and_the_change_lands_on_none() {
    let root = scratch();
    let path = root.join("records.json");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(&path, b"{torn").unwrap();
    let landing = change(&path, |kept| {
        let mut kept: Records = match kept {
            Some(bytes) => serde_json::from_slice(bytes).map_err(unreadable)?,
            None => Records::new(),
        };
        kept.insert("mine".into(), 1.into());
        Ok(Some(serde_json::to_vec(&kept)?))
    });
    assert!(landing.ended().unwrap().unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), br#"{"mine":1}"#);
    assert_eq!(std::fs::read(beside(&path, "bad")).unwrap(), b"{torn");
    assert!(!unkept().borrow().contains_key(&path));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_change_goes_on_where_its_landing_is_dropped() {
    let path = scratch().join("kept");
    drop(change(&path, |_| Ok(Some(b"kept".to_vec()))));
    let kept = block_on(latest_or_set_aside(&path, |bytes| {
        std::str::from_utf8(bytes).map(str::to_owned)
    }));
    assert_eq!(kept.unwrap().as_deref(), Some("kept"));
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}
