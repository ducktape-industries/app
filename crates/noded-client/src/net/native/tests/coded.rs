//! An answer that travelled in a coding is read as the bytes it was: by its address, over a way, in
//! pieces, and across a cut.
use std::sync::Arc;

use abi::BlobId;
use async_compression::tokio::write::BrotliEncoder;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};

use super::super::*;
use crate::Client;
use crate::ways::tests::unanswered;
use crate::ways::{At, Links, Opened, hold, release};

const ID: BlobId = BlobId::Sha256([0; 32]);

async fn heard(stream: &mut (impl AsyncRead + AsyncWrite + Unpin)) -> (String, Vec<u8>) {
    let mut stream = BufReader::new(stream);
    let mut head = String::new();
    let mut length = 0;
    loop {
        let from = head.len();
        stream.read_line(&mut head).await.unwrap();
        let line = head[from..].to_ascii_lowercase();
        if line == "\r\n" {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0; length];
    stream.read_exact(&mut body).await.unwrap();
    (head.to_ascii_lowercase(), body)
}

async fn begun(stream: &mut (impl AsyncWrite + Unpin)) {
    let head = "HTTP/1.1 200 OK\r\ncontent-encoding: br\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n";
    stream.write_all(head.as_bytes()).await.unwrap();
}

async fn piece(stream: &mut (impl AsyncWrite + Unpin), bytes: &[u8]) {
    let size = format!("{:x}\r\n", bytes.len());
    let chunk = [size.as_bytes(), bytes, b"\r\n"].concat();
    stream.write_all(&chunk).await.unwrap();
}

async fn coded(plain: &[u8]) -> Vec<u8> {
    let mut encoder = BrotliEncoder::new(Vec::new());
    encoder.write_all(plain).await.unwrap();
    encoder.shutdown().await.unwrap();
    encoder.into_inner()
}

async fn answering(mut stream: impl AsyncRead + AsyncWrite + Unpin) {
    let (head, _) = heard(&mut stream).await;
    assert!(head.contains("accept-encoding: br\r\n"), "{head}");
    begun(&mut stream).await;
    piece(&mut stream, &coded(b"the answer").await).await;
    piece(&mut stream, b"").await;
}

struct Answering;

impl Opener for Answering {
    fn open(&self) -> Opened {
        let (near, mut far) = tokio::io::duplex(4096);
        tokio::spawn(async move {
            let (head, _) = heard(&mut far).await;
            let raced = !head.contains("accept-encoding");
            if raced {
                let status = b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                far.write_all(status).await.unwrap();
                return;
            }
            begun(&mut far).await;
            piece(&mut far, &coded(b"the answer").await).await;
            piece(&mut far, b"").await;
        });
        Box::pin(async move { Ok(Box::new(near) as Box<dyn Carried>) })
    }

    fn links(&self, _: bool) -> Links {
        Box::pin(std::future::pending())
    }
}

#[tokio::test]
async fn an_answer_reads_as_its_own_bytes_by_its_address() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/status", listener.local_addr().unwrap());
    let served = tokio::spawn(async move { answering(listener.accept().await.unwrap().0).await });
    let answer = Net::new(None).get(&url).await.unwrap();
    assert_eq!(answer.bytes().await.unwrap(), &b"the answer"[..]);
    served.await.unwrap();
}

#[tokio::test]
async fn an_answer_reads_as_its_own_bytes_over_a_way() {
    let base = unanswered();
    let base = base.as_str();
    let opener: Arc<dyn Opener> = Arc::new(Answering);
    hold(base, opener.clone(), At::Node([7; 32]));
    let url = format!("{base}/v1/query");
    let answer = Net::new(None).by(base).get(&url).await.unwrap();
    assert_eq!(answer.bytes().await.unwrap(), &b"the answer"[..]);
    release(base, &opener);
}

#[tokio::test]
async fn a_range_cut_midway_goes_on_from_the_bytes_that_were_read() {
    use crate::capabilities::Capabilities;
    const BLOB: &[u8] = b"what the node holds, cut in two on its way here";
    const CUT: usize = 20;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
    client.heard_capabilities(Capabilities::default());
    let (read, cut) = futures::channel::oneshot::channel::<()>();
    let served = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let (head, _) = heard(&mut stream).await;
        assert!(head.contains("accept-encoding: br\r\n"), "{head}");
        begun(&mut stream).await;
        let mut encoder = BrotliEncoder::new(Vec::new());
        encoder.write_all(&[1, 0, 0, 0, 1]).await.unwrap();
        encoder.write_all(&BLOB[..CUT]).await.unwrap();
        encoder.flush().await.unwrap();
        piece(&mut stream, encoder.get_ref()).await;
        cut.await.unwrap();
        drop(stream);
        let (mut stream, _) = listener.accept().await.unwrap();
        let (_, asked) = heard(&mut stream).await;
        let asked: Vec<(BlobId, u64, u64)> = abi::decode(&asked).unwrap();
        let (_, from, length) = asked[0];
        let rest = &BLOB[from as usize..][..length as usize];
        begun(&mut stream).await;
        let answer = [&[1, 0, 0, 0, 1], rest].concat();
        piece(&mut stream, &coded(&answer).await).await;
        piece(&mut stream, b"").await;
    });
    let whole = [(ID, 0, BLOB.len() as u64)];
    let mut ranges = client.blob_ranges_stream(&whole).await.unwrap();
    assert_eq!(ranges.next_blob().await.unwrap(), Some(true));
    let mut held = Vec::new();
    while held.len() < CUT {
        held.extend_from_slice(&ranges.piece().await.unwrap().unwrap());
    }
    read.send(()).unwrap();
    let lost = ranges.piece().await;
    assert!(matches!(lost, Err(Error::Transport(_))), "{lost:?}");
    let rest = [(ID, held.len() as u64, (BLOB.len() - held.len()) as u64)];
    let mut ranges = client.blob_ranges_stream(&rest).await.unwrap();
    assert_eq!(ranges.next_blob().await.unwrap(), Some(true));
    while let Some(piece) = ranges.piece().await.unwrap() {
        held.extend_from_slice(&piece);
    }
    assert_eq!(ranges.next_blob().await.unwrap(), None);
    assert_eq!(held, BLOB);
    served.await.unwrap();
}

#[tokio::test]
async fn an_answer_ends_only_where_its_connection_says_it_does() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/status", listener.local_addr().unwrap());
    let served = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        heard(&mut stream).await;
        begun(&mut stream).await;
        piece(&mut stream, &coded(b"the answer").await).await;
    });
    let lost = Net::new(None).get(&url).await.unwrap().bytes().await;
    assert!(matches!(lost, Err(Error::Transport(_))), "{lost:?}");
    served.await.unwrap();
}

#[tokio::test]
async fn an_answer_in_a_coding_nobody_asked_for_is_not_read_as_its_bytes() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1/status", listener.local_addr().unwrap());
    let served = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        heard(&mut stream).await;
        let answer = b"HTTP/1.1 200 OK\r\ncontent-encoding: gzip\r\ncontent-length: 3\r\n\r\nzip";
        stream.write_all(answer).await.unwrap();
    });
    let unread = Net::new(None).get(&url).await.unwrap().bytes().await;
    assert!(matches!(unread, Err(Error::Transport(_))), "{unread:?}");
    served.await.unwrap();
}
