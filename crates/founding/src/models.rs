//! The model accounts of the network's one pool: an account made here from a browser sign-in or a
//! key and sealed to the founder's node, each provider's ready accounts, and the models each
//! provider lists.

use futures::{Stream, StreamExt as _};
use serde_json::{Value, json};
use view_wire::methods::ModelTo;

use crate::halo::{MODEL, model_node};
use crate::sign_in::{self, Failed, Keyed, Made};
use crate::{Node, ask, hex, sent};

const MODELS_PAGE: u64 = 100;
const HARNESS: &str = "harness";
const READY: &str = "ready";
const WAITING: &str = "waiting";
const STOPPED: &str = "The node stopped telling model's writes before an account was ready.";
#[cfg(not(target_arch = "wasm32"))]
const HEAD_BYTES: usize = 16 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const MARK: &str = include_str!("../../../assets/icon.svg");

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

fn kind_word(kind: model::Kind) -> &'static str {
    match kind {
        model::Kind::None => "none",
        model::Kind::Key => "key",
        model::Kind::Grant => "grant",
    }
}

pub fn founding_account(provider: String, name: String, made: Made) -> abi::founding::ModelAccount {
    abi::founding::ModelAccount {
        provider,
        name,
        base: made.base,
        kind: kind_word(made.kind).to_owned(),
        sealed: made.sealed,
    }
}

async fn add_model(node: &Node<'_>, name: &str, made: Made) -> Result<(), String> {
    let add = json!({"add": {
        "node": hex(&made.node),
        "name": name,
        "base": made.base,
        "kind": kind_word(made.kind),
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
        program: MODEL.to_owned(),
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
    add_model(node, &name, made).await
}

pub async fn keyed(
    node: &Node<'_>,
    owner: u64,
    keyed: Keyed,
    (provider, name): (String, String),
) -> Result<(), String> {
    let to = held_by(node, owner, provider.clone(), name.clone()).await?;
    let made = sign_in::key(keyed, to).map_err(said)?;
    add_model(node, &name, made).await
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

/// What the pool's accounts let the models be asked of.
#[derive(Debug, PartialEq, Eq)]
enum Pool {
    /// A provider with no ready account holds one its node has not said of yet.
    Waiting,
    /// Each provider with a ready account, with how many it holds.
    Ready(Vec<(String, u64)>),
    /// No account is ready or waiting: why the first one cannot be used.
    Unusable(String),
}

pub async fn ready_providers<W>(
    node: &Node<'_>,
    mut model_wrote: W,
    mut seen: impl FnMut(Vec<ModelAccount>),
) -> Result<Vec<(String, u64)>, String>
where
    W: Stream<Item = Result<(), String>> + Unpin,
{
    loop {
        let accounts = every_account(node).await?;
        let pool = pool_of(&accounts);
        seen(accounts);
        match pool {
            Pool::Ready(providers) => return Ok(providers),
            Pool::Unusable(why) => return Err(why),
            Pool::Waiting => match model_wrote.next().await {
                Some(wrote) => wrote?,
                None => return Err(STOPPED.to_owned()),
            },
        }
    }
}

async fn every_account(node: &Node<'_>) -> Result<Vec<ModelAccount>, String> {
    let mut accounts = Vec::new();
    let mut after = None;
    loop {
        let (page, next) = model_accounts(node, after).await?;
        accounts.extend(page);
        match next {
            Some(next) => after = Some(next),
            None => return Ok(accounts),
        }
    }
}

fn pool_of(accounts: &[ModelAccount]) -> Pool {
    let mut ready: Vec<(String, u64)> = Vec::new();
    for account in accounts.iter().filter(|account| account.state == READY) {
        let held = ready
            .iter_mut()
            .find(|(provider, _)| *provider == account.provider);
        match held {
            Some((_, count)) => *count += 1,
            None => ready.push((account.provider.clone(), 1)),
        }
    }
    let waits = accounts.iter().any(|account| {
        let unready = !ready
            .iter()
            .any(|(provider, _)| *provider == account.provider);
        let waiting = account.state == WAITING;
        unready && waiting
    });
    let unusable = accounts.first().filter(|_| ready.is_empty());
    match (waits, unusable) {
        (true, _) => Pool::Waiting,
        (false, Some(account)) => {
            let ModelAccount {
                provider,
                name,
                state,
                ..
            } = account;
            Pool::Unusable(format!(
                "The {provider} account {name} cannot be used: {state}"
            ))
        }
        (false, None) => Pool::Ready(ready),
    }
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
    let named = |row: &Value| {
        let id = row.get("id")?.as_str()?.to_owned();
        let name = row.get("name")?.as_str()?.to_owned();
        Some((id, name))
    };
    let mut models = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"after": after, "limit": MODELS_PAGE});
        let query = json!({"provider_models": {"provider": provider, "page": page}});
        let reply = ask(node, HARNESS, query).await?;
        let listed = &reply["provider_models"];
        if let Some(rows) = listed["items"].as_array() {
            models.extend(rows.iter().filter_map(named));
        }
        after = listed["next"].clone();
        if after.is_null() {
            return Ok((listed["height"].as_u64().unwrap_or_default(), models));
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub async fn came_back(url: &str, account: &str) -> Option<String> {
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
            Some(_) => landing(
                "Signed in",
                &format!("{} is signed in. You can close this tab.", escaped(account)),
            ),
            None => landing(
                "Not signed in",
                "The sign-in did not finish. Close this tab and try again in ducktape.",
            ),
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

#[cfg(not(target_arch = "wasm32"))]
fn landing(heading: &str, said: &str) -> String {
    let palette = |palette: &design::Palette| {
        format!(
            "--bg:{};--ink:{};--muted:{}",
            rgb(palette.background),
            rgb(palette.foreground),
            rgb(palette.muted)
        )
    };
    let (light, dark) = (palette(&design::LIGHT), palette(&design::DARK));
    format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><meta name=\"color-scheme\" content=\"light dark\"><title>{heading} · ducktape</title><style>:root{{{light}}}@media (prefers-color-scheme:dark){{:root{{{dark}}}}}body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:var(--bg);color:var(--ink);font:15px/1.5 -apple-system,BlinkMacSystemFont,\"Segoe UI\",sans-serif}}main{{width:min(420px,100% - 48px);display:flex;flex-direction:column;gap:14px}}main>svg{{width:56px;height:56px;margin-left:-6px}}small{{font:13px ui-monospace,SFMono-Regular,Menlo,monospace;color:var(--muted)}}h1{{margin:0;font-size:28px;font-weight:500}}p{{margin:0;color:var(--muted)}}</style><main>{MARK}<small>Model account</small><h1>{heading}</h1><p>{said}</p></main></html>"
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn rgb([red, green, blue, _]: [f32; 4]) -> String {
    let byte = |part: f32| (part * 255.).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(red), byte(green), byte(blue))
}

#[cfg(not(target_arch = "wasm32"))]
fn escaped(text: &str) -> String {
    text.chars()
        .map(|said| match said {
            '<' => "&lt;".to_owned(),
            '>' => "&gt;".to_owned(),
            '&' => "&amp;".to_owned(),
            '"' => "&quot;".to_owned(),
            other => other.to_string(),
        })
        .collect()
}

#[cfg(target_arch = "wasm32")]
pub async fn came_back(_url: &str, _account: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use futures::executor::block_on;

    use super::*;
    use crate::fake::{Fake, node, unreached};

    static ACCOUNTS: std::sync::LazyLock<String> =
        std::sync::LazyLock::new(|| format!("{MODEL} accounts"));

    #[test]
    fn the_accounts_read_each_state_and_the_page_after_them() {
        let rows = json!([
            {"account": {"provider": "anthropic", "name": "work", "base": "https://api.anthropic.com", "kind": "key", "state": "ready"}},
            {"account": {"provider": "openai", "name": "home", "base": "https://chatgpt.com", "kind": "grant", "state": {"failed": "the grant lapsed"}}},
            {"account": {"provider": "openai"}},
        ]);
        let accounts = json!({"accounts": {"items": rows, "next": 2}});
        let client = unreached();
        let host = Fake::answering(&[(&ACCOUNTS, accounts)]);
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

    fn held(provider: &str, name: &str, state: Value) -> Value {
        json!({"account": {"provider": provider, "name": name, "base": "https://api.example.com", "kind": "key", "state": state}})
    }

    fn accounts(rows: &[Value]) -> (&'static str, Value) {
        (
            &ACCOUNTS,
            json!({"accounts": {"items": rows, "next": null}}),
        )
    }

    fn states(accounts: Vec<ModelAccount>) -> Vec<String> {
        accounts.into_iter().map(|account| account.state).collect()
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_page_a_sign_in_comes_back_to_names_the_account_in_both_palettes() {
        let said = format!("{} is signed in.", escaped("home <1> · Anthropic"));
        let page = landing("Signed in", &said);
        assert!(page.contains("<h1>Signed in</h1>"));
        assert!(page.contains("home &lt;1&gt; · Anthropic is signed in."));
        assert!(page.contains(&rgb(design::LIGHT.background)));
        assert!(page.contains(&format!(
            "prefers-color-scheme:dark){{:root{{--bg:{}",
            rgb(design::DARK.background)
        )));
        assert!(page.contains("<svg"));
    }

    #[test]
    fn a_waiting_account_is_read_again_on_each_model_write_until_its_node_says() {
        let waiting = accounts(&[held("anthropic", "work", json!("waiting"))]);
        let said = accounts(&[
            held("anthropic", "work", json!("ready")),
            held("anthropic", "spare", json!("ready")),
            held("openai", "home", json!({"lapsed": "signed out"})),
        ]);
        let host = Fake::answering(&[waiting.clone(), waiting, said]);
        let client = unreached();
        let writes = futures::stream::iter([Ok(()), Ok(())]);
        let mut seen = Vec::new();
        let read = |accounts| seen.push(states(accounts));
        let providers = block_on(ready_providers(&node(&client, &host), writes, read));
        assert_eq!(providers, Ok(vec![("anthropic".to_owned(), 2)]));
        let said = ["ready", "ready", "lapsed: signed out"];
        assert_eq!(seen, [vec!["waiting"], vec!["waiting"], said.to_vec()]);
    }

    #[test]
    fn a_provider_waits_only_while_none_of_its_accounts_is_ready() {
        let client = unreached();
        let host = Fake::answering(&[accounts(&[
            held("anthropic", "work", json!("ready")),
            held("anthropic", "spare", json!("waiting")),
            held("openai", "home", json!("waiting")),
        ])]);
        let unwritten = futures::stream::empty();
        let waited = block_on(ready_providers(&node(&client, &host), unwritten, |_| {}));
        assert_eq!(waited, Err(STOPPED.to_owned()));
        let host = Fake::answering(&[accounts(&[
            held("anthropic", "work", json!("ready")),
            held("anthropic", "spare", json!("waiting")),
        ])]);
        let unwritten = futures::stream::empty();
        let ready = block_on(ready_providers(&node(&client, &host), unwritten, |_| {}));
        assert_eq!(ready, Ok(vec![("anthropic".to_owned(), 1)]));
    }

    #[test]
    fn with_no_account_ready_or_waiting_the_first_ones_state_says_why() {
        let client = unreached();
        let failed = json!({"failed": "the grant lapsed"});
        let host = Fake::answering(&[accounts(&[held("openai", "home", failed)])]);
        let unwritten = futures::stream::empty();
        let refused = block_on(ready_providers(&node(&client, &host), unwritten, |_| {}));
        let why = "The openai account home cannot be used: failed: the grant lapsed";
        assert_eq!(refused, Err(why.to_owned()));
        let host = Fake::answering(&[accounts(&[])]);
        let unwritten = futures::stream::empty();
        let none = block_on(ready_providers(&node(&client, &host), unwritten, |_| {}));
        assert_eq!(none, Ok(Vec::new()));
    }

    #[test]
    fn a_removal_goes_to_model() {
        let (client, host) = (unreached(), Fake::default());
        block_on(remove_model(&node(&client, &host), "anthropic", "work")).unwrap();
        let removed = json!({"remove": {"provider": "anthropic", "name": "work"}});
        assert_eq!(host.sent(), [(MODEL.to_owned(), removed)]);
    }

    #[test]
    fn asking_for_models_lists_them_then_reads_what_is_listed() {
        let items = json!([{"id": "claude-opus-5", "name": "Claude Opus 5"}, {"id": 3}]);
        let first = json!({"provider_models": {"height": 12, "items": items, "next": "ab"}});
        let newer = json!([{"id": "claude-opus-5-5", "name": "Opus"}]);
        let last = json!({"provider_models": {"height": 12, "items": newer, "next": null}});
        let client = unreached();
        let host = Fake::answering(&[
            ("harness provider_models", first),
            ("harness provider_models", last),
        ]);
        let listed = block_on(models(&node(&client, &host), "anthropic")).unwrap();
        let opus = ("claude-opus-5".to_owned(), "Claude Opus 5".to_owned());
        let latest = ("claude-opus-5-5".to_owned(), "Opus".to_owned());
        assert_eq!(listed, (12, vec![opus, latest]));
        let asked = json!({"list_models": {"provider": "anthropic"}});
        assert_eq!(host.sent(), [(HARNESS.to_owned(), asked)]);
    }
}
