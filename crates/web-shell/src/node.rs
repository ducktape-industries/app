//! Which node the page reads: its own origin when its link carries a setup code (`#setup=`), else `/config.json`'s `node` where the server gives one, else the page's own origin where it answers
//! `/v1/status`, else the node this build names (`DUCKTAPE_WEB_NODE` at build time, else duckpond's); and the
//! validator set `/config.json`'s `light` names, which puts the host in light mode.

use wasm_bindgen::JsCast as _;
use wasm_bindgen_futures::JsFuture;

const BUILT_IN_NODE: &str = match option_env!("DUCKTAPE_WEB_NODE") {
    Some(node) => node,
    None => "https://duckpond.ducktape.industries",
};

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

pub async fn choose(config: Option<&serde_json::Value>) -> String {
    if let Some(node) = config.and_then(|config| config.get("node")?.as_str()) {
        return node.to_owned();
    }
    let origin = origin();
    let origin_answers = noded_client::Client::new(origin.clone())
        .status()
        .await
        .is_ok();
    match origin_answers {
        true => origin,
        false => BUILT_IN_NODE.to_owned(),
    }
}

pub fn trust(config: Option<&serde_json::Value>) {
    let Some(light) = config.and_then(|config| config.get("light")) else {
        return;
    };
    match trust_of(light) {
        Some(trust) => ducktape_host::backend::light::trust(trust),
        None => ducktape_host::backend::light::unusable(
            "/config.json's light names no network, epoch_length, epoch and hex validators, so no \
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
    let response: web_sys::Response = JsFuture::from(page().fetch_with_str("/config.json"))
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
