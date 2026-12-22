use std::os::unix::fs::PermissionsExt as _;

use noded_client::ways::Opener as _;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;

#[test]
fn the_halo_key_is_made_once_and_read_back_after() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("keys").join(KEY);
    let made = identity(&path).unwrap();
    let read = identity(&path).unwrap();
    assert_eq!(made.public_key(), read.public_key());
    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn a_halo_key_cut_off_as_it_was_written_is_made_again() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(KEY);
    for cut_off in [&[][..], &[7; KEY_BYTES - 1]] {
        std::fs::write(&path, cut_off).unwrap();
        let made = identity(&path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap().len(), KEY_BYTES);
        assert_eq!(identity(&path).unwrap().public_key(), made.public_key());
    }
}

#[tokio::test]
async fn a_connection_crosses_to_the_opened_stream_both_ways() {
    let (local, mut asker) = tokio::io::duplex(64);
    let (node, mut far) = tokio::io::duplex(64);
    tokio::spawn(piped(local, node));
    asker.write_all(b"asked").await.unwrap();
    let mut asked = [0; 5];
    far.read_exact(&mut asked).await.unwrap();
    assert_eq!(&asked, b"asked");
    far.write_all(b"answer").await.unwrap();
    drop(far);
    let mut answer = Vec::new();
    asker.read_to_end(&mut answer).await.unwrap();
    assert_eq!(answer, b"answer");
}

#[tokio::test]
async fn a_way_opened_carries_the_stream_its_reach_answers_with() {
    let (opens, mut opened) = mpsc::unbounded_channel::<Opening>();
    let opening = Ways(opens).open();
    let (near, mut far) = tokio::io::duplex(64);
    let answer = opened.recv().await.unwrap();
    assert!(answer.send(Ok(near)).is_ok());
    let Ok(mut way) = opening.await else {
        panic!("the way did not open");
    };
    way.write_all(b"asked").await.unwrap();
    let mut asked = [0; 5];
    far.read_exact(&mut asked).await.unwrap();
    assert_eq!(&asked, b"asked");
}

#[tokio::test]
async fn a_way_whose_reach_has_stopped_opens_nothing() {
    let (opens, opened) = mpsc::unbounded_channel::<Opening>();
    drop(opened);
    let Err(stopped) = Ways(opens).open().await else {
        panic!("a stopped reach opened a way");
    };
    assert_eq!(stopped.to_string(), "this device's reach has stopped");
}
