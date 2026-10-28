use super::{Client, served_once};
use crate::wire::storage::*;

fn page(detailed: bool) -> Page {
    Page {
        node_key: vec![2],
        observed_at_ms: 1000,
        tip_height: 9,
        disk: detailed.then_some(Disk {
            total_bytes: 900,
            free_bytes: 400,
            available_bytes: 300,
        }),
        workspace: vec![WorkspaceEntry {
            name: "state".into(),
            allocated_bytes: detailed.then_some(80),
        }],
        blobs: BlobLog {
            segments: 1,
            segment_bytes: 2,
            live_bytes: 3,
            dead_bytes: 4,
            records: 5,
            framed_files: 6,
            framed_bytes: 7,
        },
        namespaces: NamespacePage {
            total: 7,
            rows: match detailed {
                true => vec![Namespace {
                    namespace: "chat".into(),
                    programs: vec!["chat".into()],
                    keys: 12,
                    key_bytes: 96,
                    value_bytes: 480,
                }],
                false => vec![],
            },
            next: detailed.then(|| "chat".into()),
        },
    }
}

#[tokio::test]
async fn storage_posts_its_namespace_cursor_and_decodes_every_observation_field() {
    for detailed in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let expected = page(detailed);
        let server = tokio::spawn(served_once(listener, abi::encode(&expected)));
        let ask = match detailed {
            true => Ask {
                namespace_after: Some("blobs".into()),
                namespace_limit: 2,
            },
            false => Ask::default(),
        };
        assert_eq!(client.storage(&ask).await.unwrap(), expected);
        let (head, body) = server.await.unwrap();
        assert!(head.starts_with("POST /v1/storage HTTP/1.1\r\n"));
        let encoded = match detailed {
            false => vec![0; 5],
            true => vec![1, 5, 0, 0, 0, b'b', b'l', b'o', b'b', b's', 2, 0, 0, 0],
        };
        assert_eq!(body, encoded);
    }
}

#[tokio::test]
async fn malformed_storage_is_an_error_not_an_empty_observation() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
    let server = tokio::spawn(served_once(listener, vec![255]));
    assert!(matches!(
        client.storage(&Ask::default()).await,
        Err(crate::Error::Decode(_))
    ));
    assert_eq!(server.await.unwrap().1, vec![0; 5]);
}
