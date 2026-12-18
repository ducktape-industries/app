use std::path::Path;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::{Route, hold, of, release};
use crate::Client;

const ANSWER: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\nconnection: close\r\n\r\nway";

#[tokio::test]
#[ignore = "binds a unix socket, which the pods sandbox refuses; integration.toml runs it"]
async fn a_base_the_shell_holds_a_way_for_is_read_over_it_when_its_address_takes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let socket = folder.path().join("node.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut asked = [0; 1024];
                let _ = stream.read(&mut asked).await;
                stream.write_all(ANSWER).await.unwrap();
            });
        }
    });
    let refused = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", refused.local_addr().unwrap());
    drop(refused);
    let client = Client::new(base.clone());
    hold(&base, socket.clone());
    let answer = client
        .http()
        .get(&format!("{base}/v1/status"))
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.bytes().await.unwrap().as_ref(), b"way");
    assert_eq!(of(&base).unwrap().route(), Route::Way);
    let elsewhere = client.http().get("http://127.0.0.1:9/v1/status").await;
    assert!(elsewhere.is_err());
    assert_eq!(of(&base).unwrap().route(), Route::Way);
    release(&base, &socket);
    assert!(of(&base).is_none());
}

#[test]
fn an_older_way_let_go_leaves_the_newer_way_of_its_base() {
    let base = "http://older-way.invalid";
    let (older, newer) = (Path::new("/older.sock"), Path::new("/newer.sock"));
    hold(base, older.to_owned());
    hold(base, newer.to_owned());
    release(base, older);
    assert_eq!(of(base).unwrap().socket, newer);
    release(base, newer);
    assert!(of(base).is_none());
}
