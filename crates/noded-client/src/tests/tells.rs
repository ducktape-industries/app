use super::{Client, Error, Tip, pass_in, read_by_a_signer, served_once, wire};
use crate::capabilities::{Capabilities, TELLS};
use crate::wire::tells::{SlowBlocksAsk, SlowBlocksPage};

async fn a_node_serving(capabilities: &[&str]) -> (tokio::net::TcpListener, Client) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = Client::new(format!("http://{}", listener.local_addr().unwrap()));
    let named = capabilities.iter().map(|name| (*name).to_owned());
    client.heard_capabilities(Capabilities::named(named.collect()));
    (listener, client)
}

fn told_nothing(told: &crate::Result<Vec<u8>>) -> bool {
    matches!(told, Err(Error::Failed { status: 404, .. }))
}

#[tokio::test]
async fn what_a_node_learnt_to_tell_after_this_client_was_built_is_carried_both_ways_unread() {
    let (listener, client) = a_node_serving(&[TELLS]).await;
    let answer = vec![9, 0, 255, 7];
    let served = tokio::spawn(served_once(listener, answer.clone()));
    let told = client.told("told_later", vec![3, 1]).await.unwrap();
    assert_eq!(told, answer);
    let (head, body) = served.await.unwrap();
    assert_eq!(
        head.lines().next(),
        Some("POST /v1/tells/told_later HTTP/1.1")
    );
    assert_eq!(body, [3, 1]);
}

#[tokio::test]
async fn a_name_that_leads_anywhere_else_is_asked_of_no_node() {
    for serves in [&[TELLS][..], &[]] {
        let (listener, client) = a_node_serving(serves).await;
        drop(listener);
        for name in [
            "",
            "..",
            "../submit",
            "storage/../../submit",
            "storage?since=1",
            "Storage",
        ] {
            let told = client.told(name, Vec::new()).await;
            assert!(told_nothing(&told), "{name:?}: {told:?}");
        }
    }
}

#[tokio::test]
async fn a_node_from_before_the_names_is_asked_at_the_route_it_had_for_each() {
    let asked = vec![1, 2, 3];
    let nothing = Vec::new();
    let taking_nothing = abi::encode(&wire::CoreAsk::default());
    for (name, line, carried) in [
        ("network", "GET /v1/network HTTP/1.1", &nothing),
        ("storage", "POST /v1/storage HTTP/1.1", &asked),
        ("traffic", "POST /v1/traffic HTTP/1.1", &asked),
        ("catalog", "POST /v1/catalog HTTP/1.1", &asked),
        ("pack", "POST /v1/pack HTTP/1.1", &asked),
        ("core", "POST /v1/core HTTP/1.1", &taking_nothing),
        ("core_source", "GET /v1/core/source HTTP/1.1", &nothing),
    ] {
        let (listener, client) = a_node_serving(&[]).await;
        let served = tokio::spawn(served_once(listener, vec![7, 8]));
        assert_eq!(client.told(name, asked.clone()).await.unwrap(), [7, 8]);
        let (head, body) = served.await.unwrap();
        assert_eq!(head.lines().next(), Some(line));
        assert_eq!(&body, carried, "{name}");
    }
    let (listener, client) = a_node_serving(&[]).await;
    drop(listener);
    let told = client.told("told_later", asked).await;
    assert!(told_nothing(&told), "{told:?}");
}

#[tokio::test]
async fn slow_blocks_of_such_a_node_are_read_out_of_its_health_with_the_readers_pass() {
    let (listener, _) = a_node_serving(&[]).await;
    let anchor = Tip {
        height: 5,
        id: [4; 32],
    };
    let client = read_by_a_signer(&listener, anchor);
    client.heard_capabilities(Capabilities::default());
    let health = wire::health::Health {
        now_ms: 2000,
        ..wire::health::Health::default()
    };
    let health = serde_json::to_vec(&health).unwrap();
    let served = tokio::spawn(served_once(listener, health));
    let asked = abi::encode(&SlowBlocksAsk {
        since: 4,
        ..SlowBlocksAsk::default()
    });
    let told = client.told("slow_blocks", asked).await.unwrap();
    let page: SlowBlocksPage = abi::open::read(&told).unwrap();
    assert_eq!(page.observed_at_ms, 2000);
    let (head, _) = served.await.unwrap();
    assert_eq!(head.split(' ').nth(1), Some("/v1/health?since=4"));
    assert!(pass_in(&head).is_some(), "{head}");
}
