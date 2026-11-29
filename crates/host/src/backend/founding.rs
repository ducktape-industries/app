//! Founding a network from this app: the setup channel an unfounded node answers under its setup
//! code, the halo code a founder places on its node once its account is made, the routes and
//! the model accounts that node holds.

use std::sync::Arc;

use halo_contract as halo;
use node_seal::SetupCode;
use noded_client::wire::{CONSENT, ConsentAsk, OnboardingAsk, SetupAnswer, SetupAsk};
use noded_client::{Error, Signer};
use serde_json::{Value, json};

use harness::config::{Config, Pin};

use super::onboarding::{Onboarding, Seeded};
use super::sign_in::{self, Failed, Keyed, Made};
use super::{RpcClient, rpc_client, seated_frame, seated_signer, views};
use view_wire::methods::ModelTo;

const MODELS_PAGE: u64 = 100;
const VOTER: &str = "validator";
const COMPUTE: &str = "compute";
const MODEL: &str = "model";
const WORKSPACE: &str = "workspace";
const OWNERSHIP: &str = "ownership";
const TEAM_POLICY: &str = "Team";
const PAGE: u64 = 100;
const ONBOARDING_PAGE: u32 = 100;
const CHUNK: usize = 1 << 20;
const ANOTHER_VERSION: &str =
    "This node and the app are different versions. Update the node, then try again.";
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
            Error::Failed { status: 400, .. } => {
                "This node is older than the app. Update it, then try again.".to_owned()
            }
            error => error.to_string(),
        })?;
    let opened = code
        .open(&answered)
        .map_err(|unsealed| unsealed.to_string())?;
    answer_of(&opened)
}

fn unlisted(error: Error) -> String {
    match error {
        Error::Failed { status: 404, .. } => ANOTHER_VERSION.to_owned(),
        Error::Failed { sentence, .. } => format!("This node's halo is not running: {sentence}"),
        error => error.to_string(),
    }
}

fn answer_of(opened: &[u8]) -> Result<SetupAnswer, String> {
    abi::decode(opened).map_err(|_| ANOTHER_VERSION.to_owned())
}

pub async fn onboarding(endpoint: &str, code: &SetupCode) -> Result<Onboarding, String> {
    let mut files = Vec::new();
    let mut after = None;
    loop {
        let limit = ONBOARDING_PAGE;
        let ask = SetupAsk::Onboarding(OnboardingAsk { after, limit });
        let page = match set_up(endpoint, code, &ask).await? {
            SetupAnswer::Onboarding(page) => page,
            SetupAnswer::Refused(why) => return Err(why),
            _ => return Err("The node answered something other than its onboarding.".to_owned()),
        };
        files.extend(page.files);
        after = page.next;
        if after.is_none() {
            return Onboarding::read(&files);
        }
    }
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

pub async fn vote(
    client: &RpcClient,
    network: &str,
    founder: u64,
    node: &[u8],
) -> Result<(), String> {
    let sentence = |refusal: abi::Refusal| refusal.sentence;
    let bound = async |role: &str| client.bound(role).await.map_err(|error| error.to_string());
    let (valset, identity) = (
        bound(abi::role::VALIDATORS).await?,
        bound(abi::role::IDENTITY).await?,
    );
    let signer = seated_signer(network).map_err(|refusal| refusal.message)?;
    let voices = json!({"voices": {"key": hex(&signer.public_key())}});
    let voices = queried(client, network, &valset, voices)
        .await
        .map_err(sentence)?;
    let voiced = voices
        .pointer("/voices")
        .and_then(Value::as_array)
        .is_some_and(|voices| !voices.is_empty());
    if voiced {
        return Ok(());
    }
    let account = agent(client, network, &identity, founder, VOTER).await?;
    join_key(client, network, &identity, account, node, "node").await
}

async fn agent(
    client: &RpcClient,
    network: &str,
    identity: &str,
    founder: u64,
    name: &str,
) -> Result<u64, String> {
    let held = managed(client, network, identity, founder).await?;
    match named(&held, name) {
        Some(account) => Ok(account),
        None => created(client, network, identity, name).await,
    }
}

async fn join_key(
    client: &RpcClient,
    network: &str,
    identity: &str,
    account: u64,
    key: &[u8],
    label: &str,
) -> Result<(), String> {
    let sentence = |refusal: abi::Refusal| refusal.sentence;
    let joined = json!({"of_key": {"key": hex(key)}});
    let joined = queried(client, network, identity, joined)
        .await
        .map_err(sentence)?;
    if joined.pointer("/number").and_then(Value::as_u64).is_some() {
        return Ok(());
    }
    let generation = json!({"generation": {"key": hex(key)}});
    let generation = queried(client, network, identity, generation)
        .await
        .map_err(sentence)?
        .pointer("/generation")
        .and_then(Value::as_u64)
        .ok_or("identity answered no generation for the key")?;
    let asked = ConsentAsk {
        account,
        generation,
        expires_at: u64::MAX,
    };
    let frame = seated_frame(client, network, CONSENT, abi::encode(&asked))
        .await
        .map_err(|refusal| refusal.message)?;
    let consented = client
        .consent(frame.encode())
        .await
        .map_err(|error| error.to_string())?;
    let consent = json!({
        "account": account,
        "expires_at": u64::MAX,
        "key": hex(&consented.key),
        "proof": hex(&consented.proof),
    });
    let add = json!({"add_key": {"consent": consent, "label": label, "scheme": "ed25519"}});
    sent(client, network, identity, add).await.map_err(sentence)
}

pub async fn place(
    client: &RpcClient,
    network: &str,
    node: &[u8],
    program: &str,
    folder: Option<String>,
) -> Result<(), String> {
    client.listed().await.map_err(unlisted)?;
    let signer = seated_signer(network).map_err(|refusal| refusal.message)?;
    let asked = halo::Query::Node { key: node.to_vec() };
    let halo::Reply::Node(Some(listed)) = halo_asked(client, network, &signer, asked).await? else {
        return Err("This node is not listed on the network.".to_owned());
    };
    if listed.owner.is_none() {
        let target = client
            .bound(abi::role::HALO)
            .await
            .map_err(|error| error.to_string())?;
        let claim = halo::Op::Claim {
            node: node.to_vec(),
        };
        submitted(client, network, &target, abi::encode(&claim))
            .await
            .map_err(|refusal| refusal.sentence)?;
    }
    let asked = halo::Query::Code {
        program: program.to_owned(),
    };
    let code = match halo_asked(client, network, &signer, asked).await? {
        halo::Reply::Code(Some(code)) => code,
        halo::Reply::Code(None) => {
            return Err(format!("This network keeps no halo code for {program}."));
        }
        other => return Err(format!("halo answered {other:?} for {program}'s code")),
    };
    if placed(client, network, &signer, node, program, &code).await? {
        return Ok(());
    }
    let entry = blob::contract::Entry {
        id: code.code,
        kind: ::programs::CODE_KIND.to_owned(),
        len: code.len,
    };
    crate::runtime::hold_codes(client.clone(), network.to_owned(), vec![entry]).await?;
    let sentence = |refusal: abi::Refusal| refusal.sentence;
    let bound = async |role: &str| client.bound(role).await.map_err(|error| error.to_string());
    let (target, valset) = (
        bound(abi::role::HALO).await?,
        bound(abi::role::VALIDATORS).await?,
    );
    let place = json!({"place_on": {
        "node": hex(node),
        "program": program,
        "folder": folder,
        "listen": [],
    }});
    let place = interface(client, network, &signer, &target)
        .await
        .map_err(sentence)?
        .encode_op(&place)
        .map_err(|fault| format!("{target} takes no placement from the vote: {fault}"))?;
    let motion = json!({"vote": {"role": {"role": abi::role::HALO, "op": hex(&place)}}});
    let voted = applied(client, network, &valset, motion)
        .await
        .map_err(sentence)?;
    match abi::decode(&voted).map_err(sentence)? {
        valset_contract::Voted::Counted { votes, needed } => Err(format!(
            "Your vote to place {program} on this node is counted, {votes} of the {needed} it needs: it is placed once the other validators vote for it."
        )),
        valset_contract::Voted::Enacted => {
            match placed(client, network, &signer, node, program, &code).await? {
                true => Ok(()),
                false => Err(format!(
                    "The validators' vote passed, but halo refused to place {program} on this node."
                )),
            }
        }
    }
}

async fn placed(
    client: &RpcClient,
    network: &str,
    signer: &dyn Signer,
    node: &[u8],
    program: &str,
    code: &halo::Code,
) -> Result<bool, String> {
    let mut after = None;
    loop {
        let asked = halo::Query::Placements {
            node: node.to_vec(),
            after,
            limit: Some(halo::MAX_PAGE),
        };
        let (placements, next) = match halo_asked(client, network, signer, asked).await? {
            halo::Reply::Placements {
                placements, next, ..
            } => (placements, next),
            other => return Err(format!("halo answered {other:?} for the node's placements")),
        };
        let same = |placement: &halo::Placement| {
            placement.program == program && placement.code == code.code
        };
        if placements.iter().any(same) {
            return Ok(true);
        }
        match next {
            Some(next) => after = Some(next),
            None => return Ok(false),
        }
    }
}

async fn halo_asked(
    client: &RpcClient,
    network: &str,
    signer: &dyn Signer,
    asked: halo::Query,
) -> Result<halo::Reply, String> {
    let answer = client
        .role_query(
            noded_client::wire::Layer::Preconfirmed,
            signer,
            network.as_bytes(),
            abi::role::HALO,
            abi::encode(&asked),
        )
        .await
        .map_err(|asked| match asked {
            noded_client::Asked::Unsigned(refusal) => refusal.0,
            noded_client::Asked::Node(error) => error.to_string(),
        })?;
    abi::decode(&answer).map_err(|refusal| refusal.sentence)
}

pub async fn offer_compute(
    client: &RpcClient,
    network: &str,
    node: &[u8],
    read: &[String],
) -> Result<(), String> {
    let offer = json!({
        "labels": [],
        "reserved": false,
        "read": read,
        "toolchains": [],
        "connect": null,
        "cache_bound": null,
    });
    let offered = json!({"offer": {"node": hex(node), "offer": offer}});
    sent(client, network, COMPUTE, offered)
        .await
        .map_err(|refusal| refusal.sentence)
}

pub async fn allow(
    client: &RpcClient,
    network: &str,
    node: &[u8],
    agents: &[u64],
) -> Result<(), String> {
    let allowed = json!({"allow": {"node": hex(node), "agents": agents}});
    sent(client, network, WORKSPACE, allowed)
        .await
        .map_err(|refusal| refusal.sentence)
}

pub fn tools_on(text: &str, node: &[u8]) -> String {
    let named = format!("[[step]]\nworkspace = \"{}\"", hex(node));
    text.replace("[[step]]", &named)
}

pub async fn model_accounts(
    client: &RpcClient,
    network: &str,
    after: Option<Value>,
) -> Result<(Vec<ModelAccount>, Option<Value>), String> {
    let page = json!({"after": after, "limit": MODELS_PAGE});
    let reply = queried(client, network, MODEL, json!({"accounts": {"page": page}}))
        .await
        .map_err(|refusal| refusal.sentence)?;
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

pub async fn add_model(
    client: &RpcClient,
    network: &str,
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
    sent(client, network, MODEL, add)
        .await
        .map_err(|refusal| refusal.sentence)
}

async fn on_this_node(
    client: &RpcClient,
    provider: String,
    name: String,
) -> Result<ModelTo, String> {
    let node = sign_in::here(client).await.map_err(said)?;
    let node = node.ok_or("this node does not say its key, so no account can be sealed for it")?;
    Ok(ModelTo {
        provider,
        name,
        node,
    })
}

pub async fn signed_in(
    client: &RpcClient,
    network: &str,
    login: &str,
    pasted: &str,
    (provider, name): (String, String),
) -> Result<(), String> {
    let to = on_this_node(client, provider.clone(), name.clone()).await?;
    let made = sign_in::finish(client, login, pasted, to)
        .await
        .map_err(said)?;
    add_model(client, network, (&provider, &name), made).await
}

pub async fn keyed(
    client: &RpcClient,
    network: &str,
    keyed: Keyed,
    (provider, name): (String, String),
) -> Result<(), String> {
    let to = on_this_node(client, provider.clone(), name.clone()).await?;
    let made = sign_in::key(keyed, to).map_err(said)?;
    add_model(client, network, (&provider, &name), made).await
}

pub fn said(failed: Failed) -> String {
    match failed {
        Failed::Asked(sentence) | Failed::Unreached(sentence) => sentence,
    }
}

pub async fn remove_model(
    client: &RpcClient,
    network: &str,
    provider: &str,
    name: &str,
) -> Result<(), String> {
    let remove = json!({"remove": {"provider": provider, "name": name}});
    sent(client, network, MODEL, remove)
        .await
        .map_err(|refusal| refusal.sentence)
}

pub async fn route(client: &RpcClient, network: &str, provider: &str) -> Result<(), String> {
    let services = [json!({"service": provider, "wire": "harness"})];
    let set_route = json!({"set_route": {"provider": provider, "services": services}});
    sent(client, network, "harness", set_route)
        .await
        .map_err(|refusal| refusal.sentence)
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
        let listing = services
            .iter()
            .filter(|service| service.get("wire").and_then(Value::as_str) == Some("harness"));
        Some((provider, listing.count() as u64))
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
            noded_client::Asked::Node(noded_client::Error::Refused(refusal)) => refusal,
            noded_client::Asked::Node(error) => unasked(error.to_string()),
        })?;
    interface
        .decode_reply(&answer)
        .map_err(|fault| unasked(format!("{program}'s answer does not read: {fault}")))
}

pub(crate) async fn interface(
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub account: u64,
    pub manager: u64,
}

pub async fn team_accounts(
    client: &RpcClient,
    network: &str,
    founder: u64,
    onboarding: &Onboarding,
) -> Result<Vec<Member>, String> {
    let identity = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| error.to_string())?;
    let names = onboarding.names();
    let Some((root, rest)) = names.split_first() else {
        return Ok(Vec::new());
    };
    let held = managed(client, network, &identity, founder).await?;
    let (root_account, root_manager) = match named(&held, root) {
        Some(account) => (account, founder),
        None => match self_rooted(client, network, &identity, founder, root).await? {
            Some(account) => (account, account),
            None => (created(client, network, &identity, root).await?, founder),
        },
    };
    let rooted = managed(client, network, &identity, root_account).await?;
    let mut team = vec![Member {
        name: (*root).to_owned(),
        account: root_account,
        manager: root_manager,
    }];
    for name in rest {
        let (account, manager) = match (named(&held, name), named(&rooted, name)) {
            (Some(account), _) => (account, founder),
            (None, Some(account)) => (account, root_account),
            (None, None) => (created(client, network, &identity, name).await?, founder),
        };
        let name = (*name).to_owned();
        team.push(Member {
            name,
            account,
            manager,
        });
    }
    Ok(team)
}

async fn managed(
    client: &RpcClient,
    network: &str,
    identity: &str,
    by: u64,
) -> Result<Vec<(String, u64)>, String> {
    let mut held = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"after": after, "limit": PAGE});
        let query = json!({"managed": {"by": by, "page": page}});
        let reply = queried(client, network, identity, query)
            .await
            .map_err(|refusal| refusal.sentence)?;
        held.extend(live_agents(&reply));
        match reply.pointer("/accounts/next") {
            Some(next) if !next.is_null() => after = next.clone(),
            _ => return Ok(held),
        }
    }
}

async fn self_rooted(
    client: &RpcClient,
    network: &str,
    identity: &str,
    founder: u64,
    root: &str,
) -> Result<Option<u64>, String> {
    let policies = policies_of(client, network, founder).await?;
    for account in listed_roots(&policies) {
        let rooted = managed(client, network, identity, account).await?;
        if named(&rooted, root) == Some(account) {
            return Ok(Some(account));
        }
    }
    Ok(None)
}

fn named(agents: &[(String, u64)], name: &str) -> Option<u64> {
    (agents.iter())
        .find(|(held, _)| held == name)
        .map(|(_, account)| *account)
}

async fn created(
    client: &RpcClient,
    network: &str,
    identity: &str,
    name: &str,
) -> Result<u64, String> {
    let op = json!({"create_agent": {"name": name}});
    let output = applied(client, network, identity, op)
        .await
        .map_err(|refusal| refusal.sentence)?;
    abi::decode(&output).map_err(|refusal| refusal.sentence)
}

pub fn live_agents(managed: &Value) -> Vec<(String, u64)> {
    let items = managed.pointer("/accounts/items").and_then(Value::as_array);
    let live = |account: &Value| {
        let life = account.pointer("/control/program/life")?;
        if *life == "revoked" {
            return None;
        }
        let name = account.pointer("/card/name")?.as_str()?.to_owned();
        Some((name, account.get("number")?.as_u64()?))
    };
    items.into_iter().flatten().filter_map(live).collect()
}

pub fn team_files(
    onboarding: &Onboarding,
    members: &[Member],
    (provider, model): (&str, &str),
    workspace: Option<&[u8]>,
) -> Vec<(String, Vec<u8>)> {
    let mut wanted = Vec::new();
    for Member { name, .. } in members {
        let seeded = onboarding
            .members
            .iter()
            .find(|seeded| seeded.name == *name);
        let Some(seeded) = seeded else {
            continue;
        };
        let configuration = configuration(onboarding, seeded, provider, model);
        wanted.push((configuration_path(name), configuration.into_bytes()));
        if let Some(node) = workspace {
            for (tool, text) in &onboarding.tools {
                wanted.push((tool_path(name, tool), tools_on(text, node).into_bytes()));
            }
        }
    }
    wanted
}

fn configuration(onboarding: &Onboarding, seeded: &Seeded, provider: &str, model: &str) -> String {
    let config = Config {
        model: model.to_owned(),
        max_tokens: onboarding.max_tokens,
        wait: None,
        thinking: None,
        server_tools: Vec::new(),
        listen: seeded.listen.clone(),
        compact_at: None,
        system: seeded.prompt.trim().to_owned(),
        single_conversation: false,
    };
    let pin = Pin {
        provider: Some(provider.to_owned()),
        ..Pin::default()
    };
    config.write(&pin)
}

fn configuration_path(name: &str) -> String {
    format!("/shared/agents/{name}/agent.md")
}

fn tool_path(name: &str, tool: &str) -> String {
    format!("/home/{name}/tools/{tool}.toml")
}

pub fn put_change(path: &str, size: usize, chunks: &[[u8; 32]]) -> Value {
    let chunks: Vec<Value> = (chunks.iter())
        .map(|id| json!({"sha256": hex(id)}))
        .collect();
    let content = json!({"chunks": {"size": size, "chunks": chunks}});
    json!({"put": {"path": path, "exec": false, "meta": [], "content": content}})
}

fn live(policies: &[Value]) -> impl Iterator<Item = &Value> + '_ {
    policies.iter().filter(|policy| {
        let is_retired = policy.get("retired") != Some(&json!(false));
        let is_switched = policy.get("switched_to").is_some_and(|to| !to.is_null());
        !(is_retired || is_switched)
    })
}

pub fn listing(policies: &[Value], root: u64) -> Option<u64> {
    let write = json!({"listed": [{"account": root}]});
    let lists_root = |policy: &&Value| policy.get("write") == Some(&write);
    live(policies).find(lists_root)?.get("id")?.as_u64()
}

pub fn listed_roots(policies: &[Value]) -> Vec<u64> {
    let named_team = |policy: &&Value| policy.get("name") == Some(&json!(TEAM_POLICY));
    let alone = |policy: &Value| match policy.pointer("/write/listed")?.as_array()?.as_slice() {
        [party] => party.get("account")?.as_u64(),
        _ => None,
    };
    live(policies)
        .filter(named_team)
        .filter_map(alone)
        .collect()
}

pub async fn configure_team<Put, Held>(
    client: &RpcClient,
    network: &str,
    founder: u64,
    members: &[Member],
    wanted: &[(String, Vec<u8>)],
    put: Put,
) -> Result<(), String>
where
    Put: FnOnce(Vec<(String, Vec<u8>)>) -> Held,
    Held: std::future::Future<Output = Result<Vec<[u8; 32]>, String>>,
{
    let sentence = |refusal: abi::Refusal| refusal.sentence;
    let Some(root) = members.first().map(|member| member.account) else {
        return Ok(());
    };
    write_files(client, network, wanted, put).await?;
    let identity = client
        .bound(abi::role::IDENTITY)
        .await
        .map_err(|error| error.to_string())?;
    let roles = client
        .status()
        .await
        .map_err(|error| error.to_string())?
        .roles;
    let access = roles.bound(abi::role::ACCESS).ok().cloned();
    let policy = team_policy(client, network, founder, root).await?;
    for member in members {
        let path = configuration_path(&member.name);
        if let Some(access) = &access {
            let list = json!({"listed": [{"account": root}]});
            let list = json!({"set": {"program": files::PROGRAM, "key": path, "list": list}});
            sent(client, network, access, list)
                .await
                .map_err(sentence)?;
        }
        let guarded = json!({"guarded": {"path": path}});
        let guarded = queried(client, network, files::PROGRAM, guarded)
            .await
            .map_err(sentence)?;
        if guarded.get("guarded").and_then(Value::as_str) != Some(path.as_str()) {
            let guard = json!({"guard": {"path": path}});
            sent(client, network, files::PROGRAM, guard)
                .await
                .map_err(sentence)?;
        }
        let key = hex(&files::guard_key(&path));
        let relink = json!({"relink": {"program": files::PROGRAM, "key": key, "policy": policy}});
        sent(client, network, OWNERSHIP, relink)
            .await
            .map_err(sentence)?;
        if member.manager == founder {
            let script = json!({"calls": harness::PROGRAM, "config": path});
            let script = json!({"set_script": {"account": member.account, "script": script}});
            sent(client, network, &identity, script)
                .await
                .map_err(sentence)?;
        }
    }
    for op in handed_over(members, founder) {
        sent(client, network, &identity, op)
            .await
            .map_err(sentence)?;
    }
    Ok(())
}

pub fn handed_over(members: &[Member], founder: u64) -> Vec<Value> {
    let Some(root) = members.first() else {
        return Vec::new();
    };
    (members.iter().rev())
        .filter(|member| member.manager == founder)
        .map(|member| json!({"set_manager": {"account": member.account, "manager": root.account}}))
        .collect()
}

pub async fn greet(
    client: &RpcClient,
    network: &str,
    founder: u64,
    chief: &Member,
    room: &str,
) -> Result<String, String> {
    once(sent(client, network, chat::PROGRAM, open_room(room)).await)?;
    let place = json!({"channel": {"channel": room}});
    let bind = json!({"open_thread": {"agent": chief.account, "place": place}});
    once(sent(client, network, harness::PROGRAM, bind).await)?;
    let told = founded(founder, chief.account, room);
    once(sent(client, network, conversations::PROGRAM, told).await)?;
    Ok(room.to_owned())
}

fn open_room(room: &str) -> Value {
    json!({"create_channel": {"channel_id": room, "name": room, "post_policy": "open"}})
}

fn once(sent: Result<(), abi::Refusal>) -> Result<(), String> {
    match sent {
        Err(refusal) if refusal.reason != abi::reason::ALREADY_EXISTS => Err(refusal.sentence),
        _ => Ok(()),
    }
}

fn founded(founder: u64, chief: u64, room: &str) -> Value {
    let detail = "Nobody has asked for anything yet.";
    let notice = json!({
        "kind": "network",
        "group": "founded",
        "subject": "This network was just founded",
        "detail": detail,
        "link": null,
        "status": "note",
        "concerns": [chief],
    });
    let id = format!("founded-{founder}");
    let at = json!({"resource": {"program": chat::PROGRAM, "kind": chat::ROOM, "id": room}, "anchor": []});
    json!({"notify": {"at": at, "message_id": id, "notice": notice, "by": null, "text": null}})
}

async fn write_files<Put, Held>(
    client: &RpcClient,
    network: &str,
    wanted: &[(String, Vec<u8>)],
    put: Put,
) -> Result<(), String>
where
    Put: FnOnce(Vec<(String, Vec<u8>)>) -> Held,
    Held: std::future::Future<Output = Result<Vec<[u8; 32]>, String>>,
{
    let sentence = |refusal: abi::Refusal| refusal.sentence;
    let (mut first, mut base, mut writes) = (None, None, Vec::new());
    for (path, bytes) in wanted {
        let stat = json!({"stat": {"at": null, "path": path}});
        let stat = queried(client, network, files::PROGRAM, stat)
            .await
            .map_err(sentence)?;
        first = first.or_else(|| stat.pointer("/stat/snapshot").cloned());
        if stat.pointer("/stat/entry").is_none_or(Value::is_null) {
            writes.push((path, bytes));
            continue;
        }
        let len = bytes.len() as u64 + 1;
        let read = json!({"read": {"at": null, "path": path, "offset": 0, "len": len}});
        let read = queried(client, network, files::PROGRAM, read)
            .await
            .map_err(sentence)?;
        let held = (read.pointer("/contents/bytes"))
            .and_then(Value::as_str)
            .and_then(unhex);
        if held.as_deref() != Some(bytes.as_slice()) {
            base = first.clone();
            writes.push((path, bytes));
        }
    }
    if writes.is_empty() {
        return Ok(());
    }
    let (mut blobs, mut spans) = (Vec::new(), Vec::new());
    for (_, bytes) in &writes {
        let start = blobs.len();
        blobs.extend((bytes.chunks(CHUNK)).map(|chunk| ("chunk".to_owned(), chunk.to_vec())));
        spans.push(start..blobs.len());
    }
    let ids = put(blobs).await?;
    let mut changes = Vec::new();
    for ((path, bytes), span) in writes.iter().zip(spans) {
        let chunks = (ids.get(span)).ok_or("the upload answered fewer blobs than it was given")?;
        changes.push(put_change(path, bytes.len(), chunks));
    }
    let commit =
        json!({"commit": {"base": base, "message": "Set up the team", "changes": changes}});
    sent(client, network, files::PROGRAM, commit)
        .await
        .map_err(sentence)
}

async fn policies_of(client: &RpcClient, network: &str, owner: u64) -> Result<Vec<Value>, String> {
    let mut policies = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = json!({"after": after, "limit": PAGE});
        let query = json!({"policies": {"owner": {"account": owner}, "page": page}});
        let reply = queried(client, network, OWNERSHIP, query)
            .await
            .map_err(|refusal| refusal.sentence)?;
        let items = reply.pointer("/policies/items").and_then(Value::as_array);
        policies.extend(items.into_iter().flatten().cloned());
        match reply.pointer("/policies/next") {
            Some(next) if !next.is_null() => after = next.clone(),
            _ => return Ok(policies),
        }
    }
}

async fn team_policy(
    client: &RpcClient,
    network: &str,
    founder: u64,
    root: u64,
) -> Result<u64, String> {
    let policies = policies_of(client, network, founder).await?;
    if let Some(policy) = listing(&policies, root) {
        return Ok(policy);
    }
    let write = json!({"listed": [{"account": root}]});
    let create = json!({"create": {"name": TEAM_POLICY, "write": write}});
    let output = applied(client, network, OWNERSHIP, create)
        .await
        .map_err(|refusal| refusal.sentence)?;
    abi::decode(&output).map_err(|refusal| refusal.sentence)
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
    submitted(client, network, program, payload).await
}

async fn submitted(
    client: &RpcClient,
    network: &str,
    program: &str,
    payload: Vec<u8>,
) -> Result<Vec<u8>, abi::Refusal> {
    let unsent = |sentence: String| abi::Refusal::new(abi::reason::INVALID_INPUT, sentence);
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

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn unhex(text: &str) -> Option<Vec<u8>> {
    let pairs = (0..text.len()).step_by(2);
    pairs
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_team_reuses_the_managers_live_agents_by_name() {
        let agent = |number: u64, name: &str, life: Value| {
            let control = json!({"program": {"category": "agent", "life": life, "manager": 20, "script": null}});
            json!({"number": number, "card": {"name": name, "bio": null, "avatar": null, "updated_at": 0}, "control": control})
        };
        let items = [
            agent(21, "chief", json!({"active": {"keys": []}})),
            agent(22, "tech", json!("revoked")),
            agent(23, "reviewer", json!({"suspended": {"keys": []}})),
        ];
        let managed = json!({"accounts": {"height": 9, "next": null, "items": items}});
        assert_eq!(
            live_agents(&managed),
            [("chief".to_owned(), 21), ("reviewer".to_owned(), 23)]
        );
    }

    #[test]
    fn each_member_gets_its_configuration_and_on_this_computer_its_tools() {
        let onboarding = crate::backend::onboarding::seeded();
        let members = vec![
            member("chief", 21, 20),
            member("tech", 22, 20),
            member("stranger", 30, 20),
        ];
        let model = ("anthropic", "claude-opus-5");
        let away = team_files(&onboarding, &members, model, None);
        let paths: Vec<&str> = away.iter().map(|(path, _)| path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/shared/agents/chief/agent.md",
                "/shared/agents/tech/agent.md"
            ]
        );
        let (config, pin) = Config::parse_pinned(&away[0].1).unwrap();
        assert_eq!(config.system, "You are chief.");
        assert_eq!(config.listen, ["founders"]);
        assert_eq!(config.max_tokens, 32000);
        assert_eq!(config.model, "claude-opus-5");
        assert_eq!(pin.provider.as_deref(), Some("anthropic"));
        let (tech, _) = Config::parse_pinned(&away[1].1).unwrap();
        assert!(tech.listen.is_empty());
        let here = team_files(&onboarding, &members, model, Some(&[7; 32]));
        assert_eq!(here.len(), 2 * (1 + onboarding.tools.len()));
        assert!(
            here.iter()
                .any(|(path, _)| path == "/home/tech/tools/bash.toml")
        );
    }

    fn member(name: &str, account: u64, manager: u64) -> Member {
        let name = name.to_owned();
        Member {
            name,
            account,
            manager,
        }
    }

    #[test]
    fn the_founder_hands_the_team_to_its_chief_and_the_chief_to_itself_last() {
        let team = [
            member("chief", 21, 20),
            member("tech", 22, 21),
            member("reviewer", 23, 20),
        ];
        let moves = [
            json!({"set_manager": {"account": 23, "manager": 21}}),
            json!({"set_manager": {"account": 21, "manager": 21}}),
        ];
        assert_eq!(handed_over(&team, 20), moves);
        let rooted = [
            member("chief", 21, 21),
            member("tech", 22, 21),
            member("reviewer", 23, 21),
        ];
        assert!(handed_over(&rooted, 20).is_empty());
        assert!(handed_over(&[], 20).is_empty());
    }

    #[test]
    fn the_room_it_greets_in_is_open_to_every_poster() {
        let room = open_room("founders");
        assert_eq!(
            room.pointer("/create_channel/channel_id"),
            Some(&json!("founders"))
        );
        assert_eq!(
            room.pointer("/create_channel/post_policy"),
            Some(&json!("open"))
        );
    }

    #[test]
    fn the_founded_notice_is_posted_once_in_its_room_and_concerns_the_chief() {
        let told = founded(12, 30, "founders");
        assert_eq!(
            told.pointer("/notify/at/resource/id"),
            Some(&json!("founders"))
        );
        assert_eq!(
            told.pointer("/notify/at/resource/program"),
            Some(&json!(chat::PROGRAM))
        );
        assert_eq!(
            told.pointer("/notify/message_id"),
            Some(&json!("founded-12"))
        );
        assert_eq!(told.pointer("/notify/notice/concerns"), Some(&json!([30])));
    }

    #[test]
    fn a_retried_greeting_goes_on_past_what_already_landed() {
        let refused = |reason| Err(abi::Refusal::new(reason, "refused".to_owned()));
        assert_eq!(once(Ok(())), Ok(()));
        assert_eq!(once(refused(abi::reason::ALREADY_EXISTS)), Ok(()));
        assert_eq!(
            once(refused(abi::reason::UNAUTHORIZED)),
            Err("refused".to_owned())
        );
    }

    #[test]
    fn bytes_go_out_as_the_hex_they_come_back_as() {
        let bytes = vec![0, 15, 16, 255];
        assert_eq!(hex(&bytes), "000f10ff");
        assert_eq!(unhex("000f10ff"), Some(bytes));
        assert_eq!(unhex("0g"), None);
        assert_eq!(unhex("abc"), None);
    }

    #[test]
    fn a_file_is_put_as_its_chunks_and_the_live_team_policy_names_its_chief() {
        let put = put_change("/shared/agents/chief/agent.md", 5, &[[0xab; 32]]);
        let chunks = json!({"size": 5, "chunks": [{"sha256": "ab".repeat(32)}]});
        let expected = json!({"put": {"path": "/shared/agents/chief/agent.md", "exec": false, "meta": [], "content": {"chunks": chunks}}});
        assert_eq!(put, expected);
        let policy = |id: u64,
                      name: &str,
                      retired: bool,
                      switched_to: Option<u64>,
                      write: Value| json!({"id": id, "name": name, "owner": {"account": 20}, "retired": retired, "switched_to": switched_to, "write": write});
        let chief = json!({"listed": [{"account": 21}]});
        let two = json!({"listed": [{"account": 17}, {"account": 18}]});
        let policies = [
            policy(1, "Team", true, None, chief.clone()),
            policy(2, "Team", false, Some(4), chief.clone()),
            policy(3, "Only me", false, None, json!("owner")),
            policy(4, "Team", false, None, chief),
            policy(5, "Team", false, None, two),
        ];
        assert_eq!(listing(&policies, 21), Some(4));
        assert_eq!(listing(&policies, 22), None);
        assert_eq!(listed_roots(&policies), [21]);
        assert!(listed_roots(&[]).is_empty());
    }

    #[test]
    fn each_tool_step_names_the_node_its_workspace_runs_on() {
        let text = "name = \"read\"\n\n[[step]]\ntool = \"read\"\n";
        let on = tools_on(text, &[0x0a, 0xff]);
        assert_eq!(
            on,
            "name = \"read\"\n\n[[step]]\nworkspace = \"0aff\"\ntool = \"read\"\n"
        );
    }

    #[test]
    fn a_setup_answer_in_another_versions_shape_says_the_versions_differ() {
        #[derive(borsh::BorshSerialize)]
        enum OlderSetupAnswer {
            Facts {
                node: Vec<u8>,
                seal: [u8; 32],
                halo: Vec<String>,
            },
        }
        let older = OlderSetupAnswer::Facts {
            node: vec![7; 32],
            seal: [9; 32],
            halo: vec!["127.0.0.1:4000".to_owned()],
        };
        let read = answer_of(&borsh::to_vec(&older).unwrap());
        assert_eq!(read, Err(ANOTHER_VERSION.to_owned()));
    }

    #[test]
    fn a_node_whose_halo_is_not_listed_says_why_and_an_older_node_says_the_versions_differ() {
        let older = Error::Failed {
            status: 404,
            sentence: String::new(),
        };
        assert_eq!(unlisted(older), ANOTHER_VERSION);
        let stopped = Error::Failed {
            status: 503,
            sentence: "the founder halo stopped serving".to_owned(),
        };
        assert_eq!(
            unlisted(stopped),
            "This node's halo is not running: the founder halo stopped serving"
        );
    }

    #[test]
    fn a_setup_code_reads_as_printed_and_refuses_anything_else() {
        let minted = SetupCode::mint();
        assert!(code(&minted.to_string()) == Ok(minted));
        assert!(code("not a code").is_err());
    }
}
