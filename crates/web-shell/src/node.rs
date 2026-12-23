//! Which node the page reaches: its own origin when its link carries a setup code (`#setup=`) or answers `/v1/status`,
//! as a node serving its web app does, else the node this browser reached for the opened link's network, or with no link
//! the last it reached.

use ducktape_host::backend::NetworkRecord;

pub fn page() -> web_sys::Window {
    web_sys::window().expect("the shell runs in a page")
}

pub fn setup_asked() -> Option<String> {
    let location = page().location();
    let hash = location.hash().ok()?;
    let code = hash.strip_prefix("#setup=")?.to_owned();
    let _ = location.set_hash("");
    (!code.is_empty()).then_some(code)
}

pub fn origin() -> String {
    page().location().origin().unwrap_or_default()
}

pub async fn served() -> Option<String> {
    let origin = origin();
    let origin_answers = noded_client::Client::new(origin.clone())
        .status()
        .await
        .is_ok();
    origin_answers.then_some(origin)
}

pub fn reached_before(links: &[String], networks: &[NetworkRecord]) -> Option<String> {
    let last_reached = || {
        let last = ducktape_host::backend::recent_of(networks)
            .into_iter()
            .next();
        last.map(|node| node.url)
    };
    let Some(link) = links.first() else {
        return last_reached();
    };
    if link.starts_with(ducktape_app::ADDRESS_SCHEME) {
        return last_reached();
    }
    of_link(link, networks)
}

pub fn of_link(link: &str, networks: &[NetworkRecord]) -> Option<String> {
    let chain = ducklink::Link::parse(link).ok()?.chain;
    ducktape_host::session::node_of_chain(networks, &chain.to_string())
}

#[cfg(test)]
mod tests {
    use super::reached_before;
    use ducktape_host::backend::{NetworkRecord, NodeRecord};
    use wasm_bindgen_test::wasm_bindgen_test;

    fn reached(url: &str, network: &str, genesis: [u8; 32], reached: u64) -> NetworkRecord {
        NetworkRecord {
            network: network.to_owned(),
            genesis: Some(genesis),
            nodes: vec![NodeRecord {
                url: url.to_owned(),
                reached,
                ..NodeRecord::default()
            }],
            ..NetworkRecord::default()
        }
    }

    #[wasm_bindgen_test]
    fn a_link_opens_on_the_node_reached_for_its_network_and_no_other() {
        let recent = [
            reached("https://last.example", "lastpond", [1; 32], 2),
            reached("https://pond.example", "pond", [2; 32], 1),
        ];
        let pond = ducklink::ChainId::of("pond", &[2; 32]).expect("a chain");
        let link = format!("duck://{}/chat/room", pond.authority());
        assert_eq!(
            reached_before(&[link], &recent).as_deref(),
            Some("https://pond.example")
        );
        let elsewhere = ducklink::ChainId::of("pond", &[9; 32]).expect("a chain");
        let unreached = format!("duck://{}/chat/room", elsewhere.authority());
        assert_eq!(reached_before(&[unreached], &recent), None);
    }

    #[wasm_bindgen_test]
    fn with_no_link_the_last_node_reached_and_with_none_reached_no_node() {
        let recent = [
            reached("https://last.example", "lastpond", [1; 32], 2),
            reached("https://pond.example", "pond", [2; 32], 1),
        ];
        assert_eq!(
            reached_before(&[], &recent).as_deref(),
            Some("https://last.example")
        );
        assert_eq!(reached_before(&[], &[]), None);
    }

    #[wasm_bindgen_test]
    fn an_app_address_opens_on_the_last_node_reached_as_no_link_does() {
        let recent = [
            reached("https://last.example", "lastpond", [1; 32], 2),
            reached("https://pond.example", "pond", [2; 32], 1),
        ];
        let address = ["ducktape:settings/notifications".to_owned()];
        assert_eq!(
            reached_before(&address, &recent).as_deref(),
            Some("https://last.example")
        );
    }

    #[wasm_bindgen_test]
    fn an_artifact_is_served_by_a_node_of_its_own_network() {
        let recent = [
            reached("https://studio.example", "studio", [1; 32], 2),
            reached("https://garage.example", "garage", [2; 32], 1),
        ];
        let garage = ducklink::ChainId::of("garage", &[2; 32]).expect("a chain");
        let artifact = format!("duck://{}/files/shared/chart.html", garage.authority());
        assert_eq!(
            super::of_link(&artifact, &recent).as_deref(),
            Some("https://garage.example")
        );
    }
}
