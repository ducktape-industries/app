use super::*;
use std::sync::mpsc;

fn run<T>(future: impl std::future::Future<Output = T>) -> T {
    let runtime = tokio::runtime::Builder::new_current_thread().build();
    runtime.unwrap().block_on(future)
}

fn parts_of(pieces: &[&[u8]]) -> Parts {
    let pieces: Vec<Result<Vec<u8>, String>> =
        pieces.iter().map(|piece| Ok(piece.to_vec())).collect();
    Box::pin(futures::stream::iter(pieces))
}

fn written(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn a_slice_is_read_in_parts_and_stops_when_no_more_is_taken() {
    let dir = tempfile::tempdir().unwrap();
    let bytes = vec![7u8; 20_000];
    let [opened] =
        <[Opened; 1]>::try_from(open_paths(vec![written(dir.path(), "tape.bin", &bytes)]).unwrap())
            .ok()
            .unwrap();
    let mut read = Vec::new();
    opened
        .read_parts(5, bytes.len() as u64 - 9, |part| {
            read.extend_from_slice(part);
            true
        })
        .unwrap();
    assert_eq!(read, bytes[5..bytes.len() - 4]);
    let mut calls = 0;
    opened
        .read_parts(0, bytes.len() as u64, |_| {
            calls += 1;
            false
        })
        .unwrap();
    assert_eq!(calls, 1);
}

#[test]
fn a_handle_reads_its_slice_as_a_stream_of_parts() {
    let dir = tempfile::tempdir().unwrap();
    let handles = handles(open_paths(vec![written(dir.path(), "tape.txt", b"duck tape")]).unwrap());
    assert_eq!((handles[0].name(), handles[0].len()), ("tape.txt", 9));
    let read: Vec<u8> = run(async {
        let parts: Vec<_> = handles[0].read(5, 4).collect().await;
        parts.into_iter().flat_map(Result::unwrap).collect()
    });
    assert_eq!(read, b"tape");
}

#[test]
fn a_file_that_changed_size_since_it_was_picked_is_not_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = written(dir.path(), "tape.txt", b"tape");
    let opened = open_paths(vec![path.clone()]).unwrap().remove(0);
    std::fs::write(&path, b"longer tape").unwrap();
    let changed = opened.read_parts(0, 3, |_| true).unwrap_err();
    assert_eq!(changed, "tape.txt changed since it was picked");
}

#[test]
fn a_pick_that_cannot_be_opened_is_refused_by_its_name_alone() {
    let dir = tempfile::tempdir().unwrap();
    let Err(gone) = open_paths(vec![dir.path().join("gone.txt")]) else {
        panic!("a missing file opened");
    };
    let gone = gone.of(Tongue::English);
    assert!(gone.starts_with("gone.txt could not be opened: "), "{gone}");
    let Err(folder) = open_paths(vec![dir.path().to_path_buf()]) else {
        panic!("a folder opened");
    };
    let folder = folder.of(Tongue::English);
    assert!(folder.contains(" is a folder. "), "{folder}");
}

#[test]
fn a_phones_copies_are_opened_as_handles_and_then_removed() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("pick-1");
    std::fs::create_dir_all(&folder).unwrap();
    let copy = written(&folder, "tape.png", b"tape");
    let (told, heard) = mpsc::channel();
    opening_copies(Box::new(move |picked| told.send(picked).unwrap()))(Ok(Some(vec![
        copy.clone(),
    ])));
    let picked = heard.recv().unwrap().unwrap().unwrap();
    assert_eq!((picked[0].name(), picked[0].len()), ("tape.png", 4));
    assert!(!folder.exists(), "the copy's folder outlived the pick");
    let (told, heard) = mpsc::channel();
    opening_copies(Box::new(move |picked| told.send(picked).unwrap()))(Ok(None));
    assert!(heard.recv().unwrap().unwrap().is_none());
}

#[test]
fn a_file_to_keep_has_a_folder_of_its_own_and_its_own_last_name() {
    let cache = Path::new("/cache");
    let first = keeping_path(cache, "../../etc/passwd");
    assert_eq!(first.file_name(), Some("passwd".as_ref()));
    assert!(first.starts_with("/cache/kept"));
    assert_ne!(first.parent(), keeping_path(cache, "passwd").parent());
    assert_eq!(keeping_path(cache, "..").file_name(), Some("file".as_ref()));
}

type Shown = (PathBuf, Vec<u8>, KeepDone);

fn showing(
    unkept: Arc<std::sync::atomic::AtomicBool>,
) -> (
    impl FnOnce(&Path, KeepDone) -> Unkeep + Send + 'static,
    tokio::sync::oneshot::Receiver<Shown>,
) {
    let (told, shown) = tokio::sync::oneshot::channel();
    let show = move |path: &Path, done: KeepDone| -> Unkeep {
        let _ = told.send((path.to_path_buf(), std::fs::read(path).unwrap(), done));
        Box::new(move || unkept.store(true, std::sync::atomic::Ordering::SeqCst))
    };
    (show, shown)
}

fn kept_folders(cache: &Path) -> usize {
    std::fs::read_dir(cache.join("kept")).map_or(0, Iterator::count)
}

/// Parts the writer first finds missing, then finds there with no wake of their own.
struct Held {
    polled: tokio::sync::oneshot::Receiver<()>,
    there: Arc<std::sync::atomic::AtomicBool>,
    taken: Arc<std::sync::atomic::AtomicUsize>,
}

fn held(pieces: Vec<Result<Vec<u8>, String>>) -> (Parts, Held) {
    let (told, polled) = tokio::sync::oneshot::channel();
    let mut told = Some(told);
    let there = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let taken = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (are_they_there, counting) = (there.clone(), taken.clone());
    let mut pieces = pieces.into_iter();
    let parts = futures::stream::poll_fn(move |_| {
        let are_there = are_they_there.load(std::sync::atomic::Ordering::SeqCst);
        if let Some(told) = told.take() {
            let _ = told.send(());
        }
        if !are_there {
            return std::task::Poll::Pending;
        }
        let piece = pieces.next();
        if piece.is_some() {
            counting.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        std::task::Poll::Ready(piece)
    });
    (
        Box::pin(parts),
        Held {
            polled,
            there,
            taken,
        },
    )
}

impl Held {
    async fn let_go_once_they_are_there(
        self,
        unkeep: Unkeep,
    ) -> Arc<std::sync::atomic::AtomicUsize> {
        self.polled.await.unwrap();
        self.there.store(true, std::sync::atomic::Ordering::SeqCst);
        unkeep();
        self.taken
    }
}

#[test]
fn a_keep_is_written_whole_then_shown_and_its_folder_goes_once_the_os_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (show, shown) = showing(Default::default());
    let (answer, answered) = mpsc::channel();
    run(async {
        let _unkeep = keep_in_cache(
            dir.path(),
            "tape.txt",
            parts_of(&[b"duck", b" ", b"tape"]),
            Box::new(move |kept| answer.send(kept).unwrap()),
            show,
        );
        let (path, bytes, done) = shown.await.unwrap();
        assert_eq!(bytes, b"duck tape");
        assert_eq!(path.file_name(), Some("tape.txt".as_ref()));
        assert!(answered.try_recv().is_err(), "answered before the OS did");
        done(Ok(true));
    });
    assert_eq!(answered.recv().unwrap(), Ok(true));
    assert_eq!(
        kept_folders(dir.path()),
        0,
        "the folder outlived the answer"
    );
}

#[test]
fn a_keep_let_go_before_the_hand_off_is_never_shown_and_takes_its_folder_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let (show, shown) = showing(Default::default());
    let (parts, held) = held(vec![Ok(b"tape".to_vec())]);
    let (answer, answered) = tokio::sync::oneshot::channel();
    run(async {
        let unkeep = keep_in_cache(
            dir.path(),
            "tape.txt",
            parts,
            Box::new(move |kept| {
                let _ = answer.send(kept);
            }),
            show,
        );
        held.let_go_once_they_are_there(unkeep).await;
        assert_eq!(answered.await.unwrap(), Ok(false));
    });
    assert!(run(shown).is_err(), "shown after it was let go");
    assert_eq!(kept_folders(dir.path()), 0);
}

#[test]
fn a_keep_let_go_after_the_hand_off_is_the_oss_to_unkeep() {
    let dir = tempfile::tempdir().unwrap();
    let unkept = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (show, shown) = showing(unkept.clone());
    let (answer, answered) = tokio::sync::oneshot::channel();
    run(async {
        let unkeep = keep_in_cache(
            dir.path(),
            "tape.txt",
            parts_of(&[b"tape"]),
            Box::new(move |kept| {
                let _ = answer.send(kept);
            }),
            show,
        );
        let (path, _, done) = shown.await.unwrap();
        unkeep();
        assert!(
            unkept.load(std::sync::atomic::Ordering::SeqCst),
            "the OS hears the host let go"
        );
        assert!(
            path.exists(),
            "a viewer the OS already shows still reads it"
        );
        done(Ok(false));
        assert_eq!(answered.await.unwrap(), Ok(false));
    });
    assert_eq!(
        kept_folders(dir.path()),
        0,
        "the folder goes once the OS answers"
    );
}

#[test]
fn a_keep_whose_part_fails_says_why_and_shows_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (show, shown) = showing(Default::default());
    let (answer, answered) = tokio::sync::oneshot::channel();
    let failing: Parts = Box::pin(futures::stream::iter(vec![
        Ok(b"duck".to_vec()),
        Err("the node holds no blob".to_owned()),
    ]));
    run(async {
        let _unkeep = keep_in_cache(
            dir.path(),
            "tape.txt",
            failing,
            Box::new(move |kept| {
                let _ = answer.send(kept);
            }),
            show,
        );
        assert_eq!(
            answered.await.unwrap(),
            Err("the node holds no blob".to_owned())
        );
    });
    assert!(run(shown).is_err());
    assert_eq!(kept_folders(dir.path()), 0);
}

#[test]
fn a_keep_let_go_while_a_part_is_still_coming_stops_waiting_cleans_up_and_answers_false_once() {
    let dir = tempfile::tempdir().unwrap();
    let (show, shown) = showing(Default::default());
    let (answer, answered) = tokio::sync::oneshot::channel();
    let (first_taken, taken) = tokio::sync::oneshot::channel::<()>();
    let mut first_taken = Some(first_taken);
    let parts: Parts = Box::pin(futures::stream::iter(vec![Ok(b"duck".to_vec())]).chain(
        futures::stream::poll_fn(move |_| {
            if let Some(told) = first_taken.take() {
                let _ = told.send(());
            }
            std::task::Poll::Pending
        }),
    ));
    run(async {
        let unkeep = keep_in_cache(
            dir.path(),
            "tape.txt",
            parts,
            Box::new(move |kept| {
                let _ = answer.send(kept);
            }),
            show,
        );
        taken.await.unwrap();
        unkeep();
        assert_eq!(answered.await.unwrap(), Ok(false));
    });
    assert_eq!(
        kept_folders(dir.path()),
        0,
        "the folder outlived the unkeep"
    );
    assert!(run(shown).is_err(), "shown after it was let go");
}

#[test]
fn an_unkeep_comes_before_parts_already_there_and_before_a_failed_one() {
    let dir = tempfile::tempdir().unwrap();
    let ready = (0..6).map(|_| Ok(b"tape".to_vec())).collect();
    let failing = vec![Err("failed part".to_owned())];
    for pieces in [ready, failing] {
        let (show, shown) = showing(Default::default());
        let (parts, held) = held(pieces);
        let (answer, answered) = tokio::sync::oneshot::channel();
        let taken = run(async {
            let unkeep = keep_in_cache(
                dir.path(),
                "tape.txt",
                parts,
                Box::new(move |kept| {
                    let _ = answer.send(kept);
                }),
                show,
            );
            let taken = held.let_go_once_they_are_there(unkeep).await;
            assert_eq!(answered.await.unwrap(), Ok(false));
            taken
        });
        assert_eq!(
            taken.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "parts taken after the unkeep"
        );
        assert_eq!(kept_folders(dir.path()), 0);
        assert!(run(shown).is_err());
    }
}

#[test]
fn an_unkeep_made_while_a_part_fails_answers_false() {
    let dir = tempfile::tempdir().unwrap();
    let (show, shown) = showing(Default::default());
    let (hand, handed) = tokio::sync::oneshot::channel::<Unkeep>();
    let parts: Parts = Box::pin(futures::stream::once(async move {
        let unkeep = handed.await.unwrap();
        unkeep();
        Err("failed part".to_owned())
    }));
    let (answer, answered) = tokio::sync::oneshot::channel();
    run(async {
        let unkeep = keep_in_cache(
            dir.path(),
            "tape.txt",
            parts,
            Box::new(move |kept| {
                let _ = answer.send(kept);
            }),
            show,
        );
        hand.send(unkeep).ok().unwrap();
        assert_eq!(answered.await.unwrap(), Ok(false));
    });
    assert_eq!(kept_folders(dir.path()), 0);
    assert!(run(shown).is_err());
}

#[test]
fn a_gallery_keeps_order_and_duplicate_names_until_the_native_viewer_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (told, shown) = tokio::sync::oneshot::channel();
    let (answer, answered) = mpsc::channel();
    run(async {
        let _unkeep = keep_many_in_cache(
            dir.path(),
            vec![
                ("same.png".into(), parts_of(&[b"first"])),
                ("same.png".into(), parts_of(&[b"second"])),
            ],
            Box::new(move |result| answer.send(result).unwrap()),
            move |paths, done| {
                let bytes: Vec<_> = paths
                    .iter()
                    .map(|path| std::fs::read(path).unwrap())
                    .collect();
                told.send((paths.to_vec(), bytes, done)).ok().unwrap();
                Box::new(|| {})
            },
        );
        let (paths, bytes, done) = shown.await.unwrap();
        assert_eq!(bytes, [b"first".to_vec(), b"second".to_vec()]);
        assert_ne!(paths[0], paths[1]);
        assert!(
            paths
                .iter()
                .all(|path| path.file_name() == Some("same.png".as_ref()))
        );
        assert_eq!(kept_folders(dir.path()), 2);
        assert!(answered.try_recv().is_err());
        done(Ok(true));
    });
    assert_eq!(answered.recv().unwrap(), Ok(true));
    assert_eq!(kept_folders(dir.path()), 0);
}

#[test]
fn a_gallery_part_failure_cleans_preceding_files_and_never_opens_the_viewer() {
    let dir = tempfile::tempdir().unwrap();
    let (answer, answered) = mpsc::channel();
    let _unkeep = keep_many_in_cache(
        dir.path(),
        vec![
            ("first.png".into(), parts_of(&[b"first"])),
            (
                "second.png".into(),
                Box::pin(futures::stream::iter([Err("unavailable".into())])),
            ),
        ],
        Box::new(move |result| answer.send(result).unwrap()),
        |_, _| panic!("a partially written gallery was shown"),
    );
    assert_eq!(answered.recv().unwrap(), Err("unavailable".into()));
    assert_eq!(kept_folders(dir.path()), 0);
}

#[test]
fn cancelling_a_gallery_while_its_next_file_is_pending_cleans_every_written_folder() {
    let dir = tempfile::tempdir().unwrap();
    let (began, started) = tokio::sync::oneshot::channel();
    let (answer, answered) = tokio::sync::oneshot::channel();
    let waiting = futures::stream::once(async move {
        began.send(()).unwrap();
        std::future::pending::<Result<Vec<u8>, String>>().await
    });
    let unkeep = keep_many_in_cache(
        dir.path(),
        vec![
            ("first.png".into(), parts_of(&[b"first"])),
            ("waiting.png".into(), Box::pin(waiting)),
            ("last.png".into(), parts_of(&[b"last"])),
        ],
        Box::new(move |result| {
            answer.send(result).ok().unwrap();
        }),
        |_, _| panic!("a cancelled gallery was shown"),
    );
    let result = run(async {
        started.await.unwrap();
        assert_eq!(kept_folders(dir.path()), 2);
        unkeep();
        answered.await.unwrap()
    });
    assert_eq!(result, Ok(false));
    assert_eq!(kept_folders(dir.path()), 0);
}
