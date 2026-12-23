use super::*;
use view_wire::methods::Method as _;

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
    let (node, server) = node_methods::node_server(
        "POST /v1/catalog HTTP/1.1",
        vec![("200 OK", abi::encode(&native))],
    );
    let network = crate::runtime::roster::Network::new();
    let mut view = view();
    view.connection = network.take(
        &node.client,
        &crate::backend::KeySeats::default().of("catalog-test", &node.network),
        false,
    );
    let ask = methods::catalog::CatalogAsk {
        after: Some("sessions".into()),
        limit: 2,
    };
    let payload = methods::ChainCatalog::encode_request(&ask);
    let mut changed = view.replies.changes();
    view.answer(
        wire::Request {
            id: 7,
            kind: methods::ChainCatalog::KIND.into(),
            payload,
        },
        &None,
    );
    let result = 'answer: loop {
        view.replies.drain_into(&mut view.pending);
        while let Some(event) = view.pending.pop() {
            if let wire::Event::Response { id, result, .. } = event {
                assert_eq!(id, 7);
                break 'answer result.unwrap();
            }
        }
        changed.changed().await.unwrap();
    };
    let page = methods::ChainCatalog::decode_reply(&result).unwrap();
    assert_eq!(page.next.as_deref(), Some("ducktape-industries/town"));
    let [town] = page.offered.as_slice() else {
        panic!("{page:?}");
    };
    assert_eq!(town.code, format!("sha256:{}", "07".repeat(32)));
    assert_eq!(
        (town.code_len, &town.needs),
        (9, &vec!["sessions".to_owned()])
    );
    let asked = noded_client::wire::CatalogAsk {
        after: Some("sessions".into()),
        limit: 2,
    };
    assert_eq!(server.join().unwrap(), vec![abi::encode(&asked)]);
}
