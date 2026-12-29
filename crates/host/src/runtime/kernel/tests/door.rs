use super::*;
use noded_client::{ways, wire::Status};
use view_wire::methods::Method as _;

const NODE: [u8; 32] = [0x5a; 32];
const HALO: [u8; 32] = [0xa7; 32];

struct At(String);

impl ways::Opener for At {
    fn open(&self) -> ways::Opened {
        let stands = self.0.clone();
        Box::pin(async move {
            let stream = tokio::net::TcpStream::connect(stands).await?;
            Ok(Box::new(stream) as Box<dyn ways::Carried>)
        })
    }

    fn links(&self, _: bool) -> ways::Links {
        Box::pin(std::future::pending())
    }
}

fn status(node: [u8; 32]) -> Mode {
    Mode::Answer(abi::encode(&Status {
        network: "test-network".into(),
        time: 1,
        block_time_ms: 1000,
        epoch_length: 10,
        height: 3,
        tip: [1; 32],
        root: abi::Root([2; 32]),
        epoch: 0,
        identity: node.to_vec(),
        contract: noded_client::wire::NODE_CONTRACT,
        genesis: [3; 32],
        roles: crate::backend::test_roles(),
    }))
}

fn node_of(node: [u8; 32], listed: Mode) -> node::Node {
    fake_node(vec![("/v1/listed", listed), ("/v1/status", status(node))]).node
}

fn named() -> Mode {
    Mode::Answer(noded_client::hex::hex_encode(&HALO).into_bytes())
}

async fn asked(node: node::Node) -> Option<methods::HaloDoor> {
    let ask = methods::ChainDoor::encode_request(&methods::HaloAt::Node);
    let answer = node::door(node, ask).await.unwrap();
    methods::ChainDoor::decode_reply(&answer).unwrap()
}

#[tokio::test]
async fn the_halo_at_the_nodes_address_is_the_one_the_node_names() {
    for (listed, halo) in [
        (named(), Some(HALO.to_vec())),
        (Mode::Answer(b"listed".to_vec()), None),
        (Mode::Refuse("404 Not Found"), None),
    ] {
        let node = node_of(NODE, listed);
        let address = Some(node.client.endpoint().to_owned());
        let door = methods::HaloDoor {
            address,
            halo,
            ends_with_app: Some(false),
        };
        assert_eq!(asked(node).await, Some(door));
    }
    let without = node_of(NODE, Mode::Refuse("503 Service Unavailable"));
    assert_eq!(asked(without).await, None);
}

#[tokio::test]
async fn an_address_the_node_no_longer_answers_at_is_none_however_the_node_is_reached() {
    let closed = "http://127.0.0.1:2".to_owned();
    let taken = node_of([0x66; 32], named());
    let taken = taken.client.endpoint().to_owned();
    for base in [closed, taken] {
        let stands = node_of(NODE, named());
        let at = noded_client::endpoint::host_of(stands.client.endpoint());
        ways::hold(
            &base,
            std::sync::Arc::new(At(at.to_owned())),
            ways::At::Node(NODE),
        );
        let reached = node::Node {
            client: RpcClient::new(base.clone()),
            ..stands
        };
        let unaddressed = methods::HaloDoor {
            address: None,
            halo: Some(HALO.to_vec()),
            ends_with_app: Some(false),
        };
        assert_eq!(asked(reached).await, Some(unaddressed), "{base}");
        ways::let_go(&base);
    }
}

#[tokio::test]
async fn a_node_of_this_computer_is_at_the_port_its_home_says() {
    const MOVED: [u8; 32] = [0x5b; 32];
    let base = node_of([0x66; 32], named()).client.endpoint().to_owned();
    let stands = node_of(MOVED, named());
    let address = stands.client.endpoint().to_owned();
    let at = noded_client::endpoint::host_of(&address).to_owned();
    ways::hold(&base, std::sync::Arc::new(At(at)), ways::At::Node(MOVED));
    ways::answers_at(MOVED, address.clone());
    let reached = node::Node {
        client: RpcClient::new(base.clone()),
        ..stands
    };
    let door = methods::HaloDoor {
        address: Some(address),
        halo: Some(HALO.to_vec()),
        ends_with_app: Some(false),
    };
    assert_eq!(asked(reached).await, Some(door));
    ways::let_go(&base);
}

#[test]
fn the_halo_on_this_computer_is_the_one_its_views_are_handed_and_none_waits_for_it() {
    let here = methods::HaloDoor {
        address: Some("http://127.0.0.1:4000".into()),
        halo: Some(HALO.to_vec()),
        ends_with_app: Some(true),
    };
    for halo in [Some(here), None] {
        let mut view = view();
        let session = crate::runtime::props(true, "test-network", "", None, "");
        let asked = wire::Request {
            id: 9,
            kind: "chain.door".into(),
            payload: methods::ChainDoor::encode_request(&methods::HaloAt::Computer),
        };
        view.answer(asked, &Some(session.with_halo(halo.clone())));
        let Some(wire::Event::Response { result, .. }) = view.pending.pop() else {
            panic!("the view is told nothing")
        };
        let told = methods::ChainDoor::decode_reply(&result.unwrap()).unwrap();
        assert_eq!(told, halo);
    }
}
