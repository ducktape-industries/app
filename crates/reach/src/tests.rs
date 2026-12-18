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

#[tokio::test]
async fn a_connection_crosses_to_the_opened_stream_both_ways() {
    let (local, mut asker) = tokio::io::duplex(64);
    let (node, mut far) = tokio::io::duplex(64);
    tokio::spawn(piped(local, async { Some(node) }));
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
async fn a_connection_no_stream_opens_for_is_closed() {
    let (local, mut asker) = tokio::io::duplex(64);
    piped(local, async { None::<tokio::io::DuplexStream> }).await;
    let mut answer = Vec::new();
    assert_eq!(asker.read_to_end(&mut answer).await.unwrap(), 0);
}
