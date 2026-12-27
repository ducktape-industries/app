//! The browser half against a fake node (`tests/web_node.py`, at `NODED_FAKE` when built), in Chrome
//! through wasm-bindgen-test-runner: `ops/web/test.sh net::web` starts both.

use crate::capabilities::{self, Capabilities};
use crate::wire::{PartPut, Submitted};
use crate::{Client, Error, hex::hex_encode, net::Net, session::Session};
use abi::BlobId;
use futures::StreamExt as _;
use std::time::Duration;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

const NODE: &str = env!(
    "NODED_FAKE",
    "run these through ops/web/test.sh, which starts the fake node; to lint them any address does"
);
const ID: BlobId = BlobId::Sha256([0; 32]);

fn answering(bytes: &[u8]) -> Client {
    Client::new(format!("{NODE}/answer/{}", hex_encode(bytes)))
}

#[wasm_bindgen_test]
async fn a_blob_streams_whole_and_a_short_one_fails() {
    let blob = b"program 9\0\0asm\x01\0\0\0!".to_vec();
    let whole = abi::encode(&Some(blob.clone()));
    let mut stream = answering(&whole).blob_stream(ID).await.unwrap().unwrap();
    let mut read = Vec::new();
    while let Some(piece) = stream.next().await.unwrap() {
        read.extend_from_slice(&piece);
    }
    assert_eq!(read, blob);
    let short = answering(&whole[..whole.len() - 2]);
    let mut stream = short.blob_stream(ID).await.unwrap().unwrap();
    let ended = loop {
        match stream.next().await {
            Ok(Some(_)) => continue,
            other => break other,
        }
    };
    assert!(matches!(ended, Err(Error::Decode(_))), "{ended:?}");
    let none = answering(&abi::encode(&None::<Vec<u8>>));
    assert!(none.blob_stream(ID).await.unwrap().is_none());
}

#[wasm_bindgen_test]
async fn a_blobs_answer_reads_each_blob_in_order() {
    let (first, second) = (b"program 3\0abc".to_vec(), b"program 1\0z".to_vec());
    let answer = [
        3u32.to_le_bytes().to_vec(),
        abi::encode(&Some(first.clone())),
        vec![0],
        abi::encode(&Some(second.clone())),
    ]
    .concat();
    let mut blobs = answering(&answer)
        .blobs_stream(&[ID, ID, ID])
        .await
        .unwrap();
    let mut read = Vec::new();
    while let Some(held) = blobs.next_blob().await.unwrap() {
        let mut bytes = Vec::new();
        while let Some(piece) = blobs.piece().await.unwrap() {
            bytes.extend_from_slice(&piece);
        }
        read.push(held.then_some(bytes));
    }
    assert_eq!(read, [Some(first), None, Some(second)]);
}

#[wasm_bindgen_test]
async fn raw_ranges_stream_without_blob_frames() {
    let answer = [3u32.to_le_bytes().to_vec(), vec![1, b'a', b'b', 0, 1]].concat();
    let packed = zstd::encode_all(&answer[..], 3).unwrap();
    let packs = vec![capabilities::BLOBS_RANGES_ZSTD.to_owned()];
    for (serves, answer) in [(Vec::new(), answer), (packs, packed)] {
        let node = answering(&answer);
        node.heard_capabilities(Capabilities::named(serves));
        let asked = [(ID, 7, 2), (ID, 0, 9), (ID, 11, 0)];
        let mut ranges = node.blob_ranges_stream(&asked).await.unwrap();
        let mut read = Vec::new();
        while let Some(held) = ranges.next_blob().await.unwrap() {
            let mut bytes = Vec::new();
            while let Some(piece) = ranges.piece().await.unwrap() {
                bytes.extend_from_slice(&piece);
            }
            read.push(held.then_some(bytes));
        }
        assert_eq!(read, [Some(b"ab".to_vec()), None, Some(Vec::new())]);
    }
}

#[wasm_bindgen_test]
async fn a_read_gives_up_on_a_node_that_says_nothing() {
    let within = |connect, idle, base| {
        let nets = |_| Net::new(Some((connect, idle)));
        Client::on(base, Session::over(nets))
    };
    let silent = within(
        Duration::from_secs(5),
        Duration::from_millis(200),
        format!("{NODE}/silent"),
    );
    let read = silent.blob(ID).await;
    assert!(matches!(read, Err(Error::Transport(_))), "{read:?}");
    let mute = within(
        Duration::from_millis(100),
        Duration::from_millis(100),
        format!("{NODE}/mute"),
    );
    let read = mute.blob(ID).await;
    assert!(matches!(read, Err(Error::Transport(_))), "{read:?}");
}

#[wasm_bindgen_test]
async fn a_failure_a_redirect_and_no_node_read_as_the_native_half_reads_them() {
    let busy = Client::new(format!("{NODE}/busy")).status().await;
    assert!(
        matches!(&busy, Err(Error::Failed { status: 503, sentence }) if sentence == "busy"),
        "{busy:?}"
    );
    let moved = Client::new(format!("{NODE}/redirect")).status().await;
    assert!(
        matches!(moved, Err(Error::Failed { status: 0, .. })),
        "{moved:?}"
    );
    let nobody = Client::new("http://127.0.0.1:9").status().await;
    assert!(matches!(nobody, Err(Error::Transport(_))), "{nobody:?}");
}

#[wasm_bindgen_test]
async fn an_upload_part_is_one_request_the_frame_by_its_length_where_it_starts_then_each_blob() {
    let pooled = abi::encode(&PartPut::Submitted(Submitted::Pooled));
    let client = Client::new(format!("{NODE}/keep/upload/{}", hex_encode(&pooled)));
    let blobs = [b"chunk 3\0abc".to_vec(), b"chunk 0\0".to_vec()];
    let parts = futures::stream::iter(blobs.clone().map(Ok));
    let submitted = client.put_part(&[7; 300], 0, parts).await.unwrap();
    assert_eq!(submitted, PartPut::Submitted(Submitted::Pooled));
    let seen = client.http().get(&format!("{NODE}/seen/upload")).await;
    let seen = seen.unwrap().bytes().await.unwrap();
    let mut sent = 300u32.to_le_bytes().to_vec();
    sent.extend([7; 300]);
    sent.extend(0u64.to_le_bytes());
    sent.extend(blobs.concat());
    assert_eq!(&seen[..], &sent[..]);
}

#[wasm_bindgen_test]
async fn a_duplex_the_node_has_no_route_for_is_its_404_and_any_other_failure_the_transport() {
    let net = Net::new(None);
    let ws = NODE.replacen("http", "ws", 1);
    let item = hex_encode(b"one");
    let (_sender, mut socket) = net
        .duplex(&format!("{ws}/socket/{item}"), None)
        .await
        .unwrap();
    assert_eq!(socket.next().await.unwrap().unwrap(), b"one");
    assert!(socket.next().await.is_none());
    let none = net.duplex(&format!("{ws}/nosocket"), None).await.err();
    assert!(
        matches!(none, Some(Error::Failed { status: 404, .. })),
        "{none:?}"
    );
    let busy = net.duplex(&format!("{ws}/busy"), None).await.err();
    assert!(matches!(busy, Some(Error::Transport(_))), "{busy:?}");
}

#[wasm_bindgen_test]
async fn a_socket_hands_on_each_message_and_ends_when_the_node_closes_it() {
    let net = Net::new(None);
    let ws = NODE.replacen("http", "ws", 1);
    let items = format!("{},{}", hex_encode(b"one"), hex_encode(b"two"));
    let mut socket = net
        .socket_kept(&format!("{ws}/socket/{items}"), None)
        .await
        .unwrap();
    assert_eq!(socket.next().await.unwrap().unwrap(), b"one");
    assert_eq!(socket.next().await.unwrap().unwrap(), b"two");
    assert!(socket.next().await.is_none());
    let refused = net.socket_kept(&format!("{ws}/nosocket"), None).await;
    assert!(matches!(refused, Err(Error::Transport(_))));
}

#[wasm_bindgen_test]
async fn a_socket_offers_its_read_pass_as_a_subprotocol_and_never_in_its_url() {
    let net = Net::new(None);
    let ws = NODE.replacen("http", "ws", 1);
    let mut socket = net
        .socket_kept(&format!("{ws}/offered"), Some("abcd"))
        .await
        .unwrap();
    let offered = socket.next().await.unwrap().unwrap();
    let [taken, carrying] = crate::wire::socket_protocols("abcd");
    assert_eq!(
        offered,
        format!("/offered {taken}, {carrying}").into_bytes()
    );
}

#[wasm_bindgen_test]
fn a_fresh_id_reads_the_browsers_clock() {
    let first = crate::ids::fresh_id("post");
    let second = crate::ids::fresh_id("post");
    assert!(first.starts_with("post-"), "{first}");
    assert_ne!(first, second);
}
