use view_wire::methods::{self, traffic::*};

fn counts<T: borsh::BorshDeserialize>(fields: u64) -> T {
    let bytes: Vec<_> = (1..=fields).flat_map(u64::to_le_bytes).collect();
    borsh::from_slice(&bytes).unwrap()
}

pub(super) fn page(detailed: bool) -> Page {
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
                PeerObservation {
                    status: methods::Peer {
                        key: vec![2],
                        signed: None,
                    },
                    local: true,
                    paths: Some(vec![]),
                },
                PeerObservation {
                    status: methods::Peer {
                        key: vec![3],
                        signed: Some(8),
                    },
                    local: false,
                    paths: Some(vec![PeerPath::Direct, PeerPath::Relayed]),
                },
                PeerObservation {
                    status: methods::Peer {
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
