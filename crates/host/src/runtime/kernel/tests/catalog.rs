use super::*;

#[tokio::test]
async fn the_catalog_answers_its_page_with_each_code_named_as_blob_get_names_it() {
    let native = noded_client::wire::CatalogPage {
        offered: vec![noded_client::wire::Offered {
            id: "ducktape-industries/town".into(),
            title: "Town".into(),
            summary: "a field members walk together".into(),
            roles: Vec::new(),
            view: false,
            founded: false,
            required: false,
            needs: vec!["sessions".into()],
            needed_by: Vec::new(),
            code: abi::BlobId::Sha256([7; 32]),
            code_len: 9,
            params: vec![1, 2],
        }],
        next: Some("ducktape-industries/town".into()),
    };
    let ask = methods::catalog::CatalogAsk {
        after: Some("sessions".into()),
        limit: 2,
    };
    let (answer, asked) = asks::<methods::ChainCatalog>(
        "POST /v1/catalog HTTP/1.1",
        ("200 OK", abi::encode(&native)),
        &ask,
    )
    .await;
    let page = answer.unwrap();
    assert_eq!(page.next.as_deref(), Some("ducktape-industries/town"));
    let [town] = page.offered.as_slice() else {
        panic!("{page:?}");
    };
    assert_eq!(town.code, format!("sha256:{}", "07".repeat(32)));
    assert_eq!(
        (town.code_len, &town.needs),
        (9, &vec!["sessions".to_owned()])
    );
    let sent = noded_client::wire::CatalogAsk {
        after: Some("sessions".into()),
        limit: 2,
    };
    assert_eq!(asked, vec![abi::encode(&sent)]);
}

#[tokio::test]
async fn the_pack_answers_each_blob_with_its_kind_and_an_older_node_says_nothing_of_it() {
    let native = noded_client::wire::PackPage {
        packed: vec![
            abi::open::Open::of(&noded_client::wire::Packed {
                name: "web.tar.zst".into(),
                kind: "web".into(),
                blob: abi::BlobId::Sha256([8; 32]),
                len: 12,
            }),
            abi::open::Open::carried(vec![1]),
        ],
        next: None,
    };
    let ask = methods::catalog::CatalogAsk {
        after: None,
        limit: 1,
    };
    let route = "POST /v1/pack HTTP/1.1";
    let newer = ("200 OK", abi::encode(&native));
    let (answer, _) = asks::<methods::ChainPacked>(route, newer, &ask).await;
    let web = methods::catalog::Packed {
        name: "web.tar.zst".into(),
        kind: "web".into(),
        blob: format!("sha256:{}", "08".repeat(32)),
        len: 12,
    };
    assert_eq!(answer.unwrap().packed, vec![web]);
    let older = ("404 Not Found", Vec::new());
    let (answer, _) = asks::<methods::ChainPacked>(route, older, &ask).await;
    assert_eq!(answer.unwrap_err().code, refusal::UNKNOWN_REQUEST);
}

async fn asks<M: methods::Method<Request = methods::catalog::CatalogAsk>>(
    route: &'static str,
    answers: (&str, Vec<u8>),
    ask: &methods::catalog::CatalogAsk,
) -> (Result<M::Reply, wire::Error>, Vec<Vec<u8>>) {
    let (node, server) = node_methods::node_server(route, vec![answers]);
    let network = crate::runtime::roster::Network::new();
    let mut view = view();
    view.connection = network.take(
        &node.client,
        &crate::backend::KeySeats::default().of("catalog-test", &node.network),
        false,
    );
    let payload = M::encode_request(ask);
    let mut changed = view.replies.changes();
    view.answer(
        wire::Request {
            id: 7,
            kind: M::KIND.into(),
            payload,
        },
        &None,
    );
    let result = 'answer: loop {
        view.replies.drain_into(&mut view.pending);
        while let Some(event) = view.pending.pop() {
            if let wire::Event::Response { id, result, .. } = event {
                assert_eq!(id, 7);
                break 'answer result;
            }
        }
        changed.changed().await.unwrap();
    };
    let reply = result.map(|bytes| M::decode_reply(&bytes).unwrap());
    (reply, server.join().unwrap())
}
