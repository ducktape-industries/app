use super::{Client, served_once};
use crate::wire::{self, traffic::*};

fn counts<T: borsh::BorshDeserialize>(fields: u64) -> T {
    let bytes: Vec<_> = (1..=fields).flat_map(u64::to_le_bytes).collect();
    borsh::from_slice(&bytes).unwrap()
}

fn page(detailed: bool) -> Page {
    let key = HaloKey {
        lane: "blocks".into(),
        peer: vec![3],
    };
    let mut page = Page {
        node_key: vec![2],
        observed_at_ms: 1000,
        node_started_at_ms: 100,
        node_started_at_height: 1,
        tip_height: 9,
        halo: HaloPage {
            total: counts(11),
            rows: vec![
                HaloRow {
                    key: key.clone(),
                    counts: counts(11),
                },
                HaloRow {
                    key: HaloKey {
                        lane: "blocks".into(),
                        peer: vec![4],
                    },
                    counts: counts(11),
                },
            ],
            next: detailed.then_some(HaloKey {
                lane: "blocks".into(),
                peer: vec![4],
            }),
        },
        peers: PeerPage {
            total: 4,
            rows: vec![
                Peer {
                    status: wire::PeerStatus {
                        key: vec![2],
                        signed: None,
                    },
                    local: true,
                    paths: Some(vec![]),
                },
                Peer {
                    status: wire::PeerStatus {
                        key: vec![3],
                        signed: Some(8),
                    },
                    local: false,
                    paths: Some(vec![PeerPath::Direct, PeerPath::Relayed]),
                },
                Peer {
                    status: wire::PeerStatus {
                        key: vec![4],
                        signed: None,
                    },
                    local: false,
                    paths: None,
                },
            ],
            next: detailed.then_some(vec![4]),
        },
        blobs: BlobTransfers {
            fetching: counts(7),
            serving: counts(7),
        },
        http: counts(8),
        egress: EgressPage {
            total: counts(10),
            rows: ["beta", "gamma", "node", "other"]
                .into_iter()
                .map(|service| EgressRow {
                    service: service.into(),
                    counts: counts(10),
                })
                .collect(),
            next: detailed.then_some("other".into()),
        },
    };
    if !detailed {
        page.halo.rows.clear();
        page.peers.rows.clear();
        page.egress.rows.clear();
    }
    page
}

#[tokio::test]
async fn traffic_posts_independent_cursors_and_decodes_observation_fields() {
    for detailed in [false, true] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
        let expected = page(detailed);
        let server = tokio::spawn(served_once(listener, abi::encode(&expected)));
        let ask = match detailed {
            true => Ask {
                halo_after: Some(HaloKey {
                    lane: "blocks".into(),
                    peer: vec![1],
                }),
                halo_limit: 2,
                peer_after: Some(vec![1]),
                peer_limit: 3,
                egress_after: Some("alpha".into()),
                egress_limit: 4,
            },
            false => Ask::default(),
        };
        assert_eq!(client.traffic(&ask).await.unwrap(), expected);
        let (head, body) = server.await.unwrap();
        assert!(head.starts_with("POST /v1/traffic HTTP/1.1\r\n"));
        let encoded = match detailed {
            false => vec![0; 15],
            true => vec![
                1, 6, 0, 0, 0, b'b', b'l', b'o', b'c', b'k', b's', 1, 0, 0, 0, 1, 2, 0, 0, 0, 1, 1,
                0, 0, 0, 1, 3, 0, 0, 0, 1, 5, 0, 0, 0, b'a', b'l', b'p', b'h', b'a', 4, 0, 0, 0,
            ],
        };
        assert_eq!(body, encoded);
    }
}

#[tokio::test]
async fn malformed_traffic_is_an_error_not_a_zero_observation() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
    let server = tokio::spawn(served_once(listener, vec![255]));
    assert!(matches!(
        client.traffic(&Ask::default()).await,
        Err(crate::Error::Decode(_))
    ));
    assert_eq!(server.await.unwrap().1, vec![0; 15]);
}
