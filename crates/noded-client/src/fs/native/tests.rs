//! A path's line: asking waits for no one, what was asked reads as kept while another instance holds the file, what
//! waited lands as one write in the order asked, and each step hears how it ended.
use super::*;
use futures::FutureExt as _;
use futures::executor::block_on;

fn whole(bytes: &'static [u8]) -> Change {
    Arc::new(move |_| Ok(Some(bytes.to_vec())))
}

fn line(kept: Option<&[u8]>) -> Result<Bytes> {
    match kept {
        Some(kept) if !kept.starts_with(b"line") => Err(ErrorKind::InvalidData.into()),
        kept => Ok(Some([kept.unwrap_or_default(), b"line\n"].concat())),
    }
}

#[test]
fn what_waits_for_another_instance_reads_as_kept_and_is_not_on_the_disk_yet() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("journal");
    let another = locked(&beside(&path, "lock")).unwrap();
    let one = Native.change(&path, false, whole(b"one\n"));
    assert_eq!(Native.read(&path).unwrap().as_deref(), Some(&b"one\n"[..]));
    let two = Native.append(&path, b"two\n".to_vec());
    let refused = Native.change(&path, false, Arc::new(|_| Err(Error::other("no"))));
    let asked = Native.read(&path).unwrap();
    assert_eq!(asked.as_deref(), Some(&b"one\ntwo\n"[..]));
    assert!(!path.exists(), "written under another instance's lock");
    drop(another);
    assert!(block_on(one).unwrap());
    assert!(block_on(two).unwrap());
    assert_eq!(block_on(refused).unwrap_err().to_string(), "no");
    assert_eq!(std::fs::read(&path).unwrap(), b"one\ntwo\n");
    assert_eq!(Native.read(&path).unwrap(), asked);
}

#[test]
fn changes_that_waited_together_land_as_one_write() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs");
    let another = locked(&beside(&path, "lock")).unwrap();
    let on_disk = Arc::new(Mutex::new(Vec::new()));
    let asked: Vec<_> = (0..50u8)
        .map(|nth| {
            let (on_disk, at) = (on_disk.clone(), path.clone());
            let change = move |_: Option<&[u8]>| {
                lock(&on_disk).push(std::fs::read(&at).ok());
                Ok(Some(vec![nth]))
            };
            Native.change(&path, false, Arc::new(change))
        })
        .collect();
    drop(another);
    for asked in asked {
        assert!(block_on(asked).unwrap());
    }
    assert_eq!(std::fs::read(&path).unwrap(), [49]);
    let mut writes = lock(&on_disk).clone();
    writes.dedup();
    assert!(writes.len() <= 2, "{} writes for 50 changes", writes.len());
}

#[test]
fn every_step_of_a_write_the_disk_refused_hears_why() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("full");
    let path = folder.join("prefs");
    std::fs::write(&folder, b"a file where the folder goes").unwrap();
    let asked = [whole(b"one"), whole(b"two")].map(|change| Native.change(&path, false, change));
    let refused = asked.map(|asked| block_on(asked).unwrap_err().raw_os_error());
    assert!(refused[0].is_some());
    assert_eq!(refused[0], refused[1]);
    std::fs::remove_file(&folder).unwrap();
    assert_eq!(
        Native.read(&path).unwrap(),
        None,
        "refused and read as kept"
    );
}

#[test]
fn only_bytes_the_file_held_are_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("records");
    let another = locked(&beside(&path, "lock")).unwrap();
    let torn = Native.change(&path, false, whole(b"torn"));
    let lines = Native.change(&path, false, Arc::new(line));
    assert_eq!(Native.read(&path).unwrap().as_deref(), Some(&b"line\n"[..]));
    drop(another);
    assert!(block_on(torn).unwrap());
    assert!(block_on(lines).unwrap());
    assert_eq!(std::fs::read(beside(&path, "bad")).unwrap(), b"torn");
    assert_eq!(std::fs::read(&path).unwrap(), b"line\n");
}

#[test]
fn a_change_that_panics_ends_unanswered_and_the_next_one_lands() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs");
    let panics = Native.change(&path, false, Arc::new(|_| panic!("a change that panics")));
    assert!(block_on(panics).is_err());
    assert!(block_on(Native.change(&path, false, whole(b"next"))).unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"next");
}

#[test]
fn a_process_about_to_end_waits_for_what_it_asked() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs");
    let another = locked(&beside(&path, "lock")).unwrap();
    drop(Native.change(&path, false, whole(b"last")));
    let at = path.clone();
    let ending = std::thread::spawn(move || {
        settled();
        std::fs::read(at)
    });
    drop(another);
    assert_eq!(ending.join().unwrap().unwrap(), b"last");
}

#[test]
fn asking_to_hold_a_path_another_holds_waits_for_no_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kept.turn");
    let first = block_on(Native.hold(&path)).unwrap();
    let mut second = Native.hold(&path);
    assert!((&mut second).now_or_never().is_none(), "held twice");
    drop(first);
    block_on(second).unwrap();
}

#[test]
fn instances_changing_one_file_at_once_each_change_what_the_other_kept() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prefs");
    let instances: Vec<_> = (1..=4u8)
        .map(|instance| {
            let path = path.clone();
            std::thread::spawn(move || {
                let more: Change = Arc::new(move |kept| {
                    Ok(Some([kept.unwrap_or_default(), &[instance]].concat()))
                });
                for _ in 0..50 {
                    written(&path, &[Work::Change(more.clone(), false)]).unwrap();
                }
            })
        })
        .collect();
    for instance in instances {
        instance.join().unwrap();
    }
    assert_eq!(std::fs::read(&path).unwrap().len(), 200);
}

#[test]
fn a_name_the_file_system_cannot_hold_keeps_nothing_and_takes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("k".repeat(256)).join("chat.borsh");
    assert_eq!(Native.read(&path).unwrap(), None);
    assert_eq!(block_on(Native.latest(&path)).unwrap(), None);
    block_on(Native.change(&path, false, whole(b"kept"))).unwrap_err();
}
