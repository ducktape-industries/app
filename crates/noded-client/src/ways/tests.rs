use std::io;
use std::sync::Arc;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::{Carried, Opened, Opener, Route, hold, of, release};
use crate::Client;

const ANSWER: &[u8] = b"HTTP/1.1 200 OK\r\ncontent-length: 3\r\nconnection: close\r\n\r\nway";

struct Answering;

impl Opener for Answering {
    fn open(&self) -> Opened {
        let (near, mut far) = tokio::io::duplex(1024);
        tokio::spawn(async move {
            let mut asked = [0; 1024];
            let _ = far.read(&mut asked).await;
            far.write_all(ANSWER).await.unwrap();
        });
        Box::pin(async move { Ok(Box::new(near) as Box<dyn Carried>) })
    }
}

struct Unopened;

impl Opener for Unopened {
    fn open(&self) -> Opened {
        Box::pin(async { Err(io::Error::other("no stream opens")) })
    }
}

#[tokio::test]
async fn a_base_the_shell_holds_a_way_for_is_read_over_it_when_its_address_takes_nothing() {
    let refused = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", refused.local_addr().unwrap());
    drop(refused);
    let client = Client::new(base.clone());
    let opener: Arc<dyn Opener> = Arc::new(Answering);
    hold(&base, opener.clone());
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
    release(&base, &opener);
    assert!(of(&base).is_none());
}

#[test]
fn an_older_way_let_go_leaves_the_newer_way_of_its_base() {
    let base = "http://older-way.invalid";
    let older: Arc<dyn Opener> = Arc::new(Unopened);
    let newer: Arc<dyn Opener> = Arc::new(Unopened);
    hold(base, older.clone());
    hold(base, newer.clone());
    release(base, &older);
    assert!(Arc::ptr_eq(&of(base).unwrap().opener, &newer));
    release(base, &newer);
    assert!(of(base).is_none());
}
