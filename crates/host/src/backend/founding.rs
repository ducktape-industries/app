//! Founding a network from this app: the setup channel an unfounded node answers under its setup
//! code, the services and routes a founder sets up once its account is made, and the model
//! accounts its node keeps.

use std::sync::Arc;

use node_seal::SetupCode;
use noded_client::wire::{
    AccountsAnswer, AccountsAsk, MODEL_ACCOUNTS, Sealed, SetupAnswer, SetupAsk,
};
use noded_client::{Error, Signer};
use serde_json::{Value, json};

use super::{RpcClient, edit_prefs, read_prefs, rpc_client, seated_frame, seated_signer, views};

const MODELS_PAGE: u64 = 100;
const MODEL_NODES: &str = "model_nodes";
#[cfg(not(target_arch = "wasm32"))]
const HEAD_BYTES: usize = 16 * 1024;
#[cfg(not(target_arch = "wasm32"))]
const CAME_BACK: &str = "<!doctype html><meta charset=utf-8><title>Signed in</title><p>Signed in. You can close this tab and go back to ducktape.</p>";
#[cfg(not(target_arch = "wasm32"))]
const TURNED_AWAY: &str = "<!doctype html><meta charset=utf-8><title>Not signed in</title><p>The sign-in did not finish. Go back to ducktape and try again.</p>";

/// A subscription a person signs in to in the browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// A Claude plan, served as `anthropic`.
    Claude,
    /// A ChatGPT plan, served as `openai`.
    ChatGpt,
}

impl Plan {
    pub fn service(self) -> &'static str {
        match self {
            Plan::Claude => "anthropic",
            Plan::ChatGpt => "openai",
        }
    }
}

/// A node of this person's that joined a network to serve their own model accounts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mine {
    pub url: String,
    pub node: Vec<u8>,
}

pub fn mine(network: &str) -> Option<Mine> {
    mine_in(&read_prefs().ok()?, network)
}

fn mine_in(prefs: &Value, network: &str) -> Option<Mine> {
    let row = prefs.get(MODEL_NODES)?.get(network)?;
    let url = row.get("url")?.as_str()?.to_owned();
    let node = noded_client::hex::hex_decode(row.get("node")?.as_str()?).ok()?;
    Some(Mine { url, node })
}

pub fn note_mine(network: &str, mine: &Mine) -> bool {
    edit_prefs(|prefs| put_mine(prefs, network, mine))
}

fn put_mine(prefs: &mut Value, network: &str, mine: &Mine) {
    let row = json!({"url": mine.url, "node": noded_client::hex::hex_encode(&mine.node)});
    let nodes = &mut prefs[MODEL_NODES];
    if !nodes.is_object() {
        *nodes = json!({});
    }
    nodes[network] = row;
}

pub fn service_of(base: &str, account: u64) -> String {
    format!("{base}.{account}")
}

pub fn code(text: &str) -> Result<SetupCode, String> {
    SetupCode::parse(text)
        .map_err(|_| "A setup code is 32 letters and digits, as the node printed it.".to_owned())
}

pub async fn set_up(
    endpoint: &str,
    code: &SetupCode,
    ask: &SetupAsk,
) -> Result<SetupAnswer, String> {
    let closed = code
        .close(&abi::encode(ask))
        .map_err(|unsealed| unsealed.to_string())?;
    let answered = rpc_client(endpoint)
        .setup(closed)
        .await
        .map_err(|error| match error {
            Error::Failed { status: 403, .. } => {
                "That setup code does not match this node.".to_owned()
            }
            Error::Failed { status: 410, .. } => {
                "This node is founded already. Connect to it instead.".to_owned()
            }
            error => error.to_string(),
        })?;
    let opened = code
        .open(&answered)
        .map_err(|unsealed| unsealed.to_string())?;
    abi::decode(&opened).map_err(|refusal| refusal.sentence)
}

pub async fn founder_key(network: &str, founded: u64) -> Result<Arc<dyn Signer>, String> {
    let os = crate::contract::os();
    let keyring = noded_client::keyring::bind(os.disk(), &os.dirs().remotes, network, founded)?;
    match os.device_key(&keyring.dir).await {
        Ok(Some(key)) => Ok(key),
        Ok(None) => Err(
            "This device keeps a password-locked key under that name. Name the network otherwise."
                .to_owned(),
        ),
        Err(refused) => Err(refused.sentence()),
    }
}

pub async fn serve(
    client: &RpcClient,
    network: &str,
    service: &str,
    node: &[u8],
) -> Result<(), String> {
    let egress = egress_program(client).await?;
    register(client, network, &egress, service).await?;
    assign(client, network, &egress, service, node).await
}

async fn egress_program(client: &RpcClient) -> Result<String, String> {
    client
        .bound(abi::role::EGRESS)
        .await
        .map_err(|error| error.to_string())
}

async fn register(
    client: &RpcClient,
    network: &str,
    egress: &str,
    service: &str,
) -> Result<(), String> {
    let registered = sent(
        client,
        network,
        egress,
        json!({"register": {"service": service}}),
    )
    .await;
    match registered {
        Ok(()) => Ok(()),
        Err(refusal) if refusal.reason == abi::reason::ALREADY_EXISTS => Ok(()),
        Err(refusal) => Err(refusal.sentence),
    }
}

async fn assign(
    client: &RpcClient,
    network: &str,
    egress: &str,
    service: &str,
    node: &[u8],
) -> Result<(), String> {
    let nodes = vec![noded_client::hex::hex_encode(node)];
    let assign = json!({"assign": {"service": service, "nodes": nodes}});
    sent(client, network, egress, assign)
        .await
        .map_err(|refusal| refusal.sentence)
}

pub async fn route(client: &RpcClient, network: &str, provider: &str) -> Result<(), String> {
    let services = [json!({"service": provider, "wire": "adapted"})];
    let set_route = json!({"set_route": {"provider": provider, "services": services}});
    sent(client, network, "harness", set_route)
        .await
        .map_err(|refusal| refusal.sentence)
}

pub async fn keep(
    client: &RpcClient,
    network: &str,
    service: &str,
    node: &[u8],
) -> Result<(), String> {
    let egress = egress_program(client).await?;
    register(client, network, &egress, service).await?;
    let kept = json!({"serve_managed": {"service": service, "managed_only": true}});
    sent(client, network, "harness", kept)
        .await
        .map_err(|refusal| refusal.sentence)?;
    assign(client, network, &egress, service, node).await?;
    route(client, network, service).await
}

pub async fn share(
    client: &RpcClient,
    network: &str,
    service: &str,
    accounts: &[u64],
) -> Result<(), String> {
    let op = json!({"share_service": {"service": service, "accounts": accounts}});
    sent(client, network, "harness", op)
        .await
        .map_err(|refusal| refusal.sentence)
}

pub async fn shares(client: &RpcClient, network: &str, service: &str) -> Result<Vec<u64>, String> {
    let page = json!({"after": null, "limit": MODELS_PAGE});
    let query = json!({"service_kept": {"service": service, "page": page}});
    let reply = queried(client, network, "harness", query)
        .await
        .map_err(|refusal| refusal.sentence)?;
    let shares = reply
        .pointer("/service_kept/shares/items")
        .and_then(Value::as_array);
    Ok(shares
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .collect())
}

pub async fn routes(client: &RpcClient, network: &str) -> Result<Vec<(String, u64)>, String> {
    let page = json!({"after": null, "limit": MODELS_PAGE});
    let query = json!({"provider_routes": {"page": page}});
    let reply = queried(client, network, "harness", query)
        .await
        .map_err(|refusal| refusal.sentence)?;
    let rows = reply
        .pointer("/provider_routes/items")
        .and_then(Value::as_array);
    let routed = |row: &Value| {
        let provider = row.get("provider")?.as_str()?.to_owned();
        let services = row.get("services")?.as_array()?;
        let spelled = services
            .iter()
            .filter(|service| service.get("wire").and_then(Value::as_str) != Some("harness"));
        Some((provider, spelled.count() as u64))
    };
    Ok(rows.into_iter().flatten().filter_map(routed).collect())
}

pub async fn models(
    client: &RpcClient,
    network: &str,
    provider: &str,
) -> Result<(u64, Vec<(String, String)>), String> {
    let list = json!({"list_models": {"provider": provider}});
    sent(client, network, "harness", list)
        .await
        .map_err(|refusal| refusal.sentence)?;
    listed(client, network, provider).await
}

pub async fn listed(
    client: &RpcClient,
    network: &str,
    provider: &str,
) -> Result<(u64, Vec<(String, String)>), String> {
    let page = json!({"after": null, "limit": MODELS_PAGE});
    let query = json!({"provider_models": {"provider": provider, "page": page}});
    let reply = queried(client, network, "harness", query)
        .await
        .map_err(|refusal| refusal.sentence)?;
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

pub(crate) async fn queried(
    client: &RpcClient,
    network: &str,
    program: &str,
    query: Value,
) -> Result<Value, abi::Refusal> {
    let unasked = |sentence: String| abi::Refusal::new(abi::reason::INVALID_INPUT, sentence);
    let signer = seated_signer(network).map_err(|refusal| unasked(refusal.message))?;
    let interface = interface(client, network, &signer, program).await?;
    let payload = interface
        .encode_query(&query)
        .map_err(|fault| unasked(format!("{program} answers no such query: {fault}")))?;
    let answer = client
        .query(
            noded_client::wire::Layer::Preconfirmed,
            &signer,
            network.as_bytes(),
            program,
            payload,
        )
        .await
        .map_err(|asked| match asked {
            noded_client::Asked::Unsigned(refusal) => unasked(refusal.0),
            noded_client::Asked::Node(error) => unasked(error.to_string()),
        })?;
    interface
        .decode_reply(&answer)
        .map_err(|fault| unasked(format!("{program}'s answer does not read: {fault}")))
}

async fn interface(
    client: &RpcClient,
    network: &str,
    signer: &dyn Signer,
    program: &str,
) -> Result<borsh_json::Interface, abi::Refusal> {
    let unsent = |sentence: String| abi::Refusal::new(abi::reason::INVALID_INPUT, sentence);
    let roster = views::programs(client, network, signer)
        .await
        .map_err(|fetch| unsent(fetch.to_string()))?;
    let listed = roster
        .iter()
        .find(|entry| entry.name == program && !entry.bare)
        .ok_or_else(|| unsent(format!("the network runs no {program}")))?;
    let (code, _) = views::program_bytes(client, &listed.code)
        .await
        .map_err(|fetch| unsent(fetch.to_string()))?;
    let section = views::section(&code, borsh_json::SECTION)
        .ok_or_else(|| unsent(format!("{program} publishes no interface")))?;
    borsh_json::Interface::read(section)
        .map_err(|why| unsent(format!("{program}'s interface does not read: {why}")))
}

pub async fn create_agents(
    client: &RpcClient,
    network: &str,
    names: &[&str],
) -> Result<Vec<(String, u64)>, String> {
    let identity = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| error.to_string())?;
    let mut made = Vec::new();
    for name in names {
        let op = json!({"create_agent": {"name": name}});
        let output = applied(client, network, &identity, op)
            .await
            .map_err(|refusal| refusal.sentence)?;
        let account: u64 = abi::decode(&output).map_err(|refusal| refusal.sentence)?;
        made.push((name.to_string(), account));
    }
    Ok(made)
}

async fn sent(
    client: &RpcClient,
    network: &str,
    program: &str,
    op: Value,
) -> Result<(), abi::Refusal> {
    applied(client, network, program, op).await.map(|_| ())
}

pub(crate) async fn applied(
    client: &RpcClient,
    network: &str,
    program: &str,
    op: Value,
) -> Result<Vec<u8>, abi::Refusal> {
    let unsent = |sentence: String| abi::Refusal::new(abi::reason::INVALID_INPUT, sentence);
    let signer = seated_signer(network).map_err(|refusal| unsent(refusal.message))?;
    let interface = interface(client, network, &signer, program).await?;
    let payload = interface
        .encode_op(&op)
        .map_err(|fault| unsent(format!("{program} takes no such op: {fault}")))?;
    let frame = seated_frame(client, network, program, payload)
        .await
        .map_err(|refusal| unsent(refusal.message))?;
    let receipt = client
        .preconfirm(frame.encode())
        .await
        .map_err(|error| unsent(error.to_string()))?;
    match receipt.outcome {
        abi::Outcome::Applied { output } => Ok(output),
        abi::Outcome::Rejected(refusal) => Err(refusal),
    }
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
    if redirect.scheme() != "http" || !local {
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

pub async fn accounts(
    client: &RpcClient,
    network: &str,
    mine: Option<&str>,
    ask: AccountsAsk,
) -> Result<AccountsAnswer, String> {
    let frame = seated_frame(client, network, MODEL_ACCOUNTS, abi::encode(&ask))
        .await
        .map_err(|refusal| refusal.message)?;
    let keeper = match mine {
        Some(url) => rpc_client(url),
        None => client.clone(),
    };
    keeper
        .model_accounts(frame.encode())
        .await
        .map_err(|error| error.to_string())
}

pub fn sealed(seal: [u8; 32], secret: &str) -> Result<Sealed, String> {
    let (from, text) =
        node_seal::seal(seal, secret.as_bytes()).map_err(|unsealed| unsealed.to_string())?;
    Ok(Sealed { from, text })
}

pub fn login_facts(plan: Plan, name: &str, service: &str) -> String {
    let facts = match plan {
        Plan::Claude => json!({
            "name": name,
            "service": service,
            "base": "https://api.anthropic.com",
            "header": "authorization",
            "prefix": "Bearer ",
            "headers": [["anthropic-beta", "oauth-2025-04-20"]],
            "authorize_url": "https://claude.ai/oauth/authorize",
            "token_url": "https://platform.claude.com/v1/oauth/token",
            "client_id": "9d1c250a-e61b-44d9-88ed-5944d1962f5e",
            "scopes": ["org:create_api_key", "user:profile", "user:inference"],
            "redirect_uri": "http://localhost:0/callback",
            "form": false,
        }),
        Plan::ChatGpt => json!({
            "name": name,
            "service": service,
            "base": "https://chatgpt.com/backend-api/codex",
            "header": "authorization",
            "prefix": "Bearer ",
            "claims": [["chatgpt-account-id", "/https:~1~1api.openai.com~1auth/chatgpt_account_id"]],
            "authorize_url": "https://auth.openai.com/oauth/authorize",
            "token_url": "https://auth.openai.com/oauth/token",
            "client_id": "app_EMoamEEZ73f0CkXaXp7hrann",
            "scopes": ["openid", "profile", "email", "offline_access"],
            "redirect_uri": "http://localhost:1455/auth/callback",
            "form": true,
            "params": [
                ["id_token_add_organizations", "true"],
                ["codex_cli_simplified_flow", "true"],
                ["originator", "codex_cli_rs"],
            ],
        }),
    };
    facts.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_sealed_for_the_node_opens_only_with_its_seal_key() {
        let node = node_seal::SealKey::from_seed([7; 32]);
        let sealed = sealed(node.public(), "sk-ant-secret").unwrap();
        let opened = node.open(sealed.from, &sealed.text).unwrap();
        assert_eq!(opened, b"sk-ant-secret");
        let stranger = node_seal::SealKey::from_seed([8; 32]);
        assert!(stranger.open(sealed.from, &sealed.text).is_err());
    }

    #[test]
    fn each_plan_names_its_service_and_the_account_name_given() {
        for (plan, service) in [(Plan::Claude, "anthropic"), (Plan::ChatGpt, "openai")] {
            assert_eq!(plan.service(), service);
            let labelled = service_of(service, 21);
            let facts: Value = serde_json::from_str(&login_facts(plan, "mine", &labelled)).unwrap();
            assert_eq!(facts["name"], "mine");
            assert_eq!(facts["service"], format!("{service}.21"));
        }
    }

    #[test]
    fn a_node_of_mine_is_kept_per_network_beside_the_other_prefs() {
        let mut prefs = json!({"endpoints": []});
        let mine = Mine {
            url: "http://127.0.0.1:7000".to_owned(),
            node: vec![1, 2, 3],
        };
        put_mine(&mut prefs, "duckpond", &mine);
        assert_eq!(mine_in(&prefs, "duckpond"), Some(mine));
        assert_eq!(mine_in(&prefs, "dognet"), None);
        assert_eq!(prefs["endpoints"], json!([]));
    }

    #[test]
    fn a_setup_code_reads_as_printed_and_refuses_anything_else() {
        let minted = SetupCode::mint();
        assert!(code(&minted.to_string()) == Ok(minted));
        assert!(code("not a code").is_err());
    }
}
