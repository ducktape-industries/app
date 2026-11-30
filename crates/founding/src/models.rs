//! The model accounts a founder's node holds and the routes its agents reach models by: an
//! account made here from a browser sign-in or a key and sealed to that node, and the models
//! each provider lists.

use serde_json::{Value, json};
use view_wire::methods::ModelTo;

use crate::halo::{MODEL, model_node};
use crate::sign_in::{self, Failed, Keyed, Made};
use crate::{Node, ask, hex, sent};

const MODELS_PAGE: u64 = 100;
const HARNESS: &str = "harness";
#[cfg(not(target_arch = "wasm32"))]
const HEAD_BYTES: usize = 16 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const CAME_BACK: &str = "<!doctype html><meta charset=utf-8><title>Signed in</title><p>Signed in. You can close this tab and go back to ducktape.</p>";
#[cfg(not(target_arch = "wasm32"))]
const TURNED_AWAY: &str = "<!doctype html><meta charset=utf-8><title>Not signed in</title><p>The sign-in did not finish. Go back to ducktape and try again.</p>";

/// A model account a node holds, as the model program lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelAccount {
    pub provider: String,
    pub name: String,
    pub base: String,
    pub kind: String,
    pub state: String,
}

pub async fn model_accounts(
    node: &Node<'_>,
    after: Option<Value>,
) -> Result<(Vec<ModelAccount>, Option<Value>), String> {
    let page = json!({"after": after, "limit": MODELS_PAGE});
    let reply = ask(node, MODEL, json!({"accounts": {"page": page}})).await?;
    let rows = reply.pointer("/accounts/items").and_then(Value::as_array);
    let next = reply
        .pointer("/accounts/next")
        .filter(|next| !next.is_null())
        .cloned();
    let held = |row: &Value| {
        let account = row.get("account")?;
        let word = |field: &str| Some(account.get(field)?.as_str()?.to_owned());
        let state = match account.get("state")? {
            Value::String(state) => state.clone(),
            Value::Object(said) => said
                .iter()
                .map(|(state, why)| format!("{state}: {}", why.as_str().unwrap_or_default()))
                .collect(),
            _ => return None,
        };
        Some(ModelAccount {
            provider: word("provider")?,
            name: word("name")?,
            base: word("base")?,
            kind: word("kind")?,
            state,
        })
    };
    Ok((rows.into_iter().flatten().filter_map(held).collect(), next))
}

async fn add_model(
    node: &Node<'_>,
    (provider, name): (&str, &str),
    made: Made,
) -> Result<(), String> {
    let kind = match made.kind {
        model::Kind::None => "none",
        model::Kind::Key => "key",
        model::Kind::Grant => "grant",
    };
    let add = json!({"add": {
        "node": hex(&made.node),
        "provider": provider,
        "name": name,
        "base": made.base,
        "kind": kind,
        "sealed": hex(&made.sealed),
    }});
    sent(node, MODEL, add).await
}

async fn held_by(
    node: &Node<'_>,
    owner: u64,
    provider: String,
    name: String,
) -> Result<ModelTo, String> {
    let key = model_node(node, owner).await?;
    Ok(ModelTo {
        provider,
        name,
        node: key,
    })
}

pub async fn signed_in(
    node: &Node<'_>,
    owner: u64,
    login: &str,
    pasted: &str,
    (provider, name): (String, String),
) -> Result<(), String> {
    let to = held_by(node, owner, provider.clone(), name.clone()).await?;
    let made = sign_in::finish(node.client, login, pasted, to)
        .await
        .map_err(said)?;
    add_model(node, (&provider, &name), made).await
}

pub async fn keyed(
    node: &Node<'_>,
    owner: u64,
    keyed: Keyed,
    (provider, name): (String, String),
) -> Result<(), String> {
    let to = held_by(node, owner, provider.clone(), name.clone()).await?;
    let made = sign_in::key(keyed, to).map_err(said)?;
    add_model(node, (&provider, &name), made).await
}

pub fn said(failed: Failed) -> String {
    match failed {
        Failed::Asked(sentence) | Failed::Unreached(sentence) => sentence,
    }
}

pub async fn remove_model(node: &Node<'_>, provider: &str, name: &str) -> Result<(), String> {
    let remove = json!({"remove": {"provider": provider, "name": name}});
    sent(node, MODEL, remove).await
}

pub async fn route(node: &Node<'_>, provider: &str) -> Result<(), String> {
    let services = [json!({"service": provider, "wire": "harness"})];
    let set_route = json!({"set_route": {"provider": provider, "services": services}});
    sent(node, HARNESS, set_route).await
}

pub async fn route_connected(node: &Node<'_>) -> Result<Vec<String>, String> {
    let (accounts, _) = model_accounts(node, None).await?;
    let providers = providers_of(accounts.iter().map(|account| account.provider.as_str()));
    let routed = routes(node).await?;
    for provider in unrouted(&providers, &routed) {
        route(node, provider).await?;
    }
    Ok(providers)
}

fn providers_of<'a>(providers: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut each: Vec<String> = Vec::new();
    for provider in providers {
        if !each.iter().any(|seen| seen == provider) {
            each.push(provider.to_owned());
        }
    }
    each
}

fn unrouted<'a>(providers: &'a [String], routed: &[(String, u64)]) -> Vec<&'a str> {
    let routed = |provider: &String| routed.iter().any(|(name, _)| name == provider);
    (providers.iter())
        .filter(|provider| !routed(provider))
        .map(String::as_str)
        .collect()
}

pub async fn routes(node: &Node<'_>) -> Result<Vec<(String, u64)>, String> {
    let page = json!({"after": null, "limit": MODELS_PAGE});
    let query = json!({"provider_routes": {"page": page}});
    let reply = ask(node, HARNESS, query).await?;
    let rows = reply
        .pointer("/provider_routes/items")
        .and_then(Value::as_array);
    let routed = |row: &Value| {
        let provider = row.get("provider")?.as_str()?.to_owned();
        let services = row.get("services")?.as_array()?;
        let listing = services
            .iter()
            .filter(|service| service.get("wire").and_then(Value::as_str) == Some("harness"));
        Some((provider, listing.count() as u64))
    };
    Ok(rows.into_iter().flatten().filter_map(routed).collect())
}

pub async fn models(
    node: &Node<'_>,
    provider: &str,
) -> Result<(u64, Vec<(String, String)>), String> {
    let list = json!({"list_models": {"provider": provider}});
    sent(node, HARNESS, list).await?;
    listed(node, provider).await
}

pub async fn listed(
    node: &Node<'_>,
    provider: &str,
) -> Result<(u64, Vec<(String, String)>), String> {
    let page = json!({"after": null, "limit": MODELS_PAGE});
    let query = json!({"provider_models": {"provider": provider, "page": page}});
    let reply = ask(node, HARNESS, query).await?;
    let rows = reply
        .pointer("/provider_models/items")
        .and_then(Value::as_array);
    let height = reply
        .pointer("/provider_models/height")
        .and_then(Value::as_u64);
    let named = |row: &Value| {
        let id = row.get("id")?.as_str()?.to_owned();
        let name = row.get("name")?.as_str()?.to_owned();
        Some((id, name))
    };
    let models = rows.into_iter().flatten().filter_map(named).collect();
    Ok((height.unwrap_or_default(), models))
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn came_back(url: &str) -> Option<String> {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let authorize = url::Url::parse(url).ok()?;
    let redirect = authorize
        .query_pairs()
        .find(|(name, _)| name == "redirect_uri")
        .map(|(_, value)| value.into_owned())?;
    let redirect = url::Url::parse(&redirect).ok()?;
    let local = matches!(redirect.host_str(), Some("localhost" | "127.0.0.1"));
    let comes_back_here = redirect.scheme() == "http" && local;
    if !comes_back_here {
        return None;
    }
    let at = (std::net::Ipv4Addr::LOCALHOST, redirect.port()?);
    let listener = tokio::net::TcpListener::bind(at).await.ok()?;
    loop {
        let (mut stream, _) = listener.accept().await.ok()?;
        let mut head = Vec::new();
        let mut read = [0u8; 1024];
        while !head.windows(4).any(|end| end == b"\r\n\r\n") && head.len() < HEAD_BYTES {
            let count = stream.read(&mut read).await.ok()?;
            if count == 0 {
                break;
            }
            head.extend_from_slice(&read[..count]);
        }
        let head = String::from_utf8_lossy(&head);
        let target = head.split_whitespace().nth(1).unwrap_or_default();
        let back = redirect.join(target).ok();
        let on_path = back
            .as_ref()
            .is_some_and(|back| back.path() == redirect.path());
        let pairs: Vec<(String, String)> = back
            .iter()
            .flat_map(|back| back.query_pairs().into_owned())
            .collect();
        let named = |wanted: &str| {
            let found = pairs.iter().find(|(name, _)| name == wanted);
            found.map(|(_, value)| value.clone())
        };
        let code = named("code").filter(|_| on_path);
        let page = match code {
            Some(_) => CAME_BACK,
            None => TURNED_AWAY,
        };
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
            page.len()
        );
        stream.write_all(reply.as_bytes()).await.ok();
        match (code, on_path) {
            (Some(code), _) => {
                return Some(match named("state") {
                    Some(state) => format!("{code}#{state}"),
                    None => code,
                });
            }
            (None, true) => return None,
            (None, false) => {}
        }
    }
}

#[cfg(target_arch = "wasm32")]
pub async fn came_back(_url: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::fake::{Fake, node, unreached};

    #[test]
    fn the_accounts_read_each_state_and_the_page_after_them() {
        let rows = json!([
            {"account": {"provider": "anthropic", "name": "work", "base": "https://api.anthropic.com", "kind": "key", "state": "ready"}},
            {"account": {"provider": "openai", "name": "home", "base": "https://chatgpt.com", "kind": "grant", "state": {"failed": "the grant lapsed"}}},
            {"account": {"provider": "openai"}},
        ]);
        let accounts = json!({"accounts": {"items": rows, "next": 2}});
        let (client, host) = (
            unreached(),
            Fake::answering(&[("model accounts", accounts)]),
        );
        let (held, next) = block_on(model_accounts(&node(&client, &host), None)).unwrap();
        let work = ModelAccount {
            provider: "anthropic".to_owned(),
            name: "work".to_owned(),
            base: "https://api.anthropic.com".to_owned(),
            kind: "key".to_owned(),
            state: "ready".to_owned(),
        };
        assert_eq!(held.len(), 2);
        assert_eq!(held[0], work);
        assert_eq!(held[1].state, "failed: the grant lapsed");
        assert_eq!(next, Some(json!(2)));
    }

    #[test]
    fn a_route_counts_only_the_services_on_the_harness_wire() {
        let items = json!([{"provider": "anthropic", "services": [{"service": "anthropic", "wire": "harness"}, {"service": "mirror", "wire": "http"}]}]);
        let reply = json!({"provider_routes": {"items": items}});
        let (client, host) = (
            unreached(),
            Fake::answering(&[("harness provider_routes", reply)]),
        );
        let routed = block_on(routes(&node(&client, &host))).unwrap();
        assert_eq!(routed, [("anthropic".to_owned(), 1)]);
    }

    #[test]
    fn a_route_and_a_removal_go_to_their_programs() {
        let (client, host) = (unreached(), Fake::default());
        let on = node(&client, &host);
        block_on(route(&on, "anthropic")).unwrap();
        block_on(remove_model(&on, "anthropic", "work")).unwrap();
        let services = json!([{"service": "anthropic", "wire": "harness"}]);
        let routed = json!({"set_route": {"provider": "anthropic", "services": services}});
        let removed = json!({"remove": {"provider": "anthropic", "name": "work"}});
        assert_eq!(
            host.sent(),
            [(HARNESS.to_owned(), routed), (MODEL.to_owned(), removed)]
        );
    }

    #[test]
    fn asking_for_models_lists_them_then_reads_what_is_listed() {
        let items = json!([{"id": "claude-opus-5", "name": "Claude Opus 5"}, {"id": 3}]);
        let reply = json!({"provider_models": {"height": 12, "items": items}});
        let (client, host) = (
            unreached(),
            Fake::answering(&[("harness provider_models", reply)]),
        );
        let listed = block_on(models(&node(&client, &host), "anthropic")).unwrap();
        let opus = ("claude-opus-5".to_owned(), "Claude Opus 5".to_owned());
        assert_eq!(listed, (12, vec![opus]));
        let asked = json!({"list_models": {"provider": "anthropic"}});
        assert_eq!(host.sent(), [(HARNESS.to_owned(), asked)]);
    }
}

#[cfg(test)]
mod connected {
    #[test]
    fn only_the_providers_of_connected_accounts_are_routed_each_once() {
        let providers = super::providers_of(["openai", "anthropic", "openai"]);
        assert_eq!(providers, ["openai", "anthropic"]);
        let routed = vec![("anthropic".to_owned(), 1)];
        assert_eq!(super::unrouted(&providers, &routed), ["openai"]);
        assert!(super::providers_of([]).is_empty());
    }
}
