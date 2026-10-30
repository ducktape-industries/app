//! Which node the page reaches: its own origin when its link carries a setup code (`#setup=`), else `/app/config.json`'s
//! `node` where the server gives one, else the page's own origin where it answers `/v1/status`, else the node this browser
//! reached for the opened link's network, or with no link the last it reached; and the validator set `light` names.

use ducktape_host::backend::RecentEndpoint;
use wasm_bindgen::JsCast as _;
use wasm_bindgen_futures::JsFuture;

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

pub async fn served(config: Option<&serde_json::Value>) -> Option<String> {
    if let Some(node) = config.and_then(|config| config.get("node")?.as_str()) {
        return Some(node.to_owned());
    }
    let origin = origin();
    let origin_answers = noded_client::Client::new(origin.clone())
        .status()
        .await
        .is_ok();
    origin_answers.then_some(origin)
}

pub fn reached_before(links: &[String], recent: &[RecentEndpoint]) -> Option<String> {
    let Some(link) = links.first() else {
        return recent.first().map(|entry| entry.url.clone());
    };
    let chain = ducklink::Link::parse(link).ok()?.chain;
    recent.iter().find_map(|entry| {
        let genesis = entry.genesis?;
        let reached = ducklink::ChainId::of(&entry.network, &genesis)?;
        (reached == chain).then(|| entry.url.clone())
    })
}

pub fn trust(config: Option<&serde_json::Value>) {
    let Some(light) = config.and_then(|config| config.get("light")) else {
        return;
    };
    match trust_of(light) {
        Some(trust) => ducktape_host::backend::light::trust(trust),
        None => ducktape_host::backend::light::unusable(
            "/app/config.json's light names no network, epoch_length, epoch and hex validators, so no \
             roster is believed"
                .into(),
        ),
    }
}

fn trust_of(light: &serde_json::Value) -> Option<ducktape_host::backend::light::Trust> {
    let validators = light
        .get("validators")?
        .as_array()?
        .iter()
        .map(|key| hex_of(key.as_str()?))
        .collect::<Option<Vec<_>>>()?;
    Some(ducktape_host::backend::light::Trust {
        network: light.get("network")?.as_str()?.to_owned(),
        epoch_length: light.get("epoch_length")?.as_u64()?,
        epoch: light.get("epoch")?.as_u64()?,
        validators,
    })
}

fn hex_of(text: &str) -> Option<Vec<u8>> {
    let even = text.len().is_multiple_of(2);
    if !even {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

pub async fn configured() -> Option<serde_json::Value> {
    let response: web_sys::Response = JsFuture::from(page().fetch_with_str("/app/config.json"))
        .await
        .ok()?
        .dyn_into()
        .ok()?;
    if !response.ok() {
        return None;
    }
    let text = JsFuture::from(response.text().ok()?)
        .await
        .ok()?
        .as_string()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::reached_before;
    use ducktape_host::backend::RecentEndpoint;
    use wasm_bindgen_test::wasm_bindgen_test;

    fn reached(url: &str, network: &str, genesis: [u8; 32]) -> RecentEndpoint {
        RecentEndpoint {
            url: url.to_owned(),
            network: network.to_owned(),
            genesis: Some(genesis),
            ..RecentEndpoint::default()
        }
    }

    #[wasm_bindgen_test]
    fn a_link_opens_on_the_node_reached_for_its_network_and_no_other() {
        let recent = [
            reached("https://last.example", "lastpond", [1; 32]),
            reached("https://pond.example", "pond", [2; 32]),
        ];
        let pond = ducklink::ChainId::of("pond", &[2; 32]).expect("a chain");
        let link = format!("duck://{pond}/chat/room");
        assert_eq!(
            reached_before(&[link], &recent).as_deref(),
            Some("https://pond.example")
        );
        let elsewhere = ducklink::ChainId::of("pond", &[9; 32]).expect("a chain");
        let unreached = format!("duck://{elsewhere}/chat/room");
        assert_eq!(reached_before(&[unreached], &recent), None);
    }

    #[wasm_bindgen_test]
    fn with_no_link_the_last_node_reached_and_with_none_reached_no_node() {
        let recent = [
            reached("https://last.example", "lastpond", [1; 32]),
            reached("https://pond.example", "pond", [2; 32]),
        ];
        assert_eq!(
            reached_before(&[], &recent).as_deref(),
            Some("https://last.example")
        );
        assert_eq!(reached_before(&[], &[]), None);
    }
}
