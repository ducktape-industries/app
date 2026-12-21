//! A model account made on this machine for the node that will hold it: a browser sign-in's PKCE
//! verifier and state kept here until its code comes back and is traded for the grant, or a key,
//! made into the account the model extension takes and sealed to that node's key for the program
//! there that the asker names, which alone opens it.

use std::sync::{Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use model_wire::dpop;
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use view_wire::methods::{ModelPlan, ModelTo};

use noded_client::Client as RpcClient;

pub mod preflight;
#[cfg(test)]
mod tests;

const GRANT_HEADER: &str = "authorization";
const GRANT_PREFIX: &str = "Bearer ";

static WAITING: Mutex<Vec<Waiting>> = Mutex::new(Vec::new());

/// Why no account was made: what was asked can't be acted on, or the provider or node wasn't reached.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    Asked(String),
    Unreached(String),
}

/// A browser sign-in begun: its id and the page to sign in at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Begun {
    pub login: String,
    pub url: String,
}

/// Whose wire a key, or a server of the person's own, speaks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wire {
    #[default]
    Anthropic,
    OpenAi,
    Google,
}

/// An account a key opens, or a server that needs none, at the base it answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keyed {
    pub wire: Wire,
    pub base: String,
    pub key: String,
}

/// The account sealed for its node, as model's `Add` names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    pub node: Vec<u8>,
    pub base: String,
    pub kind: model::Kind,
    pub sealed: Vec<u8>,
}

struct Login {
    base: &'static str,
    headers: &'static [(&'static str, &'static str)],
    claims: &'static [(&'static str, &'static str)],
    authorize_url: &'static str,
    token_url: &'static str,
    client_id: &'static str,
    client_secret: Option<&'static str>,
    scopes: &'static [&'static str],
    redirect_uri: &'static str,
    form: bool,
    params: &'static [(&'static str, &'static str)],
    bound: bool,
    issuers: &'static [&'static str],
    granted: Option<&'static str>,
}

const CLAUDE: Login = Login {
    base: "https://api.anthropic.com",
    headers: &[("anthropic-beta", "oauth-2025-04-20")],
    claims: &[],
    authorize_url: "https://claude.ai/oauth/authorize",
    token_url: "https://platform.claude.com/v1/oauth/token",
    client_id: "9d1c250a-e61b-44d9-88ed-5944d1962f5e",
    client_secret: None,
    scopes: &["user:profile", "user:inference"],
    redirect_uri: "https://platform.claude.com/oauth/code/callback",
    form: false,
    params: &[("code", "true")],
    bound: false,
    issuers: &[],
    granted: None,
};

const CHATGPT: Login = Login {
    base: "https://chatgpt.com/backend-api/codex",
    headers: &[],
    claims: &[(
        "chatgpt-account-id",
        "/https:~1~1api.openai.com~1auth/chatgpt_account_id",
    )],
    authorize_url: "https://auth.openai.com/oauth/authorize",
    token_url: "https://auth.openai.com/oauth/token",
    client_id: "app_EMoamEEZ73f0CkXaXp7hrann",
    client_secret: None,
    scopes: &["openid", "profile", "email", "offline_access"],
    redirect_uri: "http://localhost:1455/auth/callback",
    form: true,
    params: &[
        ("id_token_add_organizations", "true"),
        ("codex_cli_simplified_flow", "true"),
        ("originator", "codex_cli_rs"),
    ],
    bound: false,
    issuers: &[],
    granted: None,
};

const GOOGLE_AI_ULTRA_QUOTA: &str =
    "https://www.googleapis.com/auth/generative-language.peruserquota";

const GOOGLE_AI_ULTRA: Login = Login {
    base: model_wire::google::BASE,
    headers: &[],
    claims: &[],
    authorize_url: "https://accounts.google.com/o/oauth2/v2/auth",
    token_url: "https://oauth2.googleapis.com/token",
    client_id: "1023131902207-qip7ip8p3hl0hi4cptjkv2dkigkt03om.apps.googleusercontent.com",
    client_secret: Some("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"),
    scopes: &["openid", "email", "profile", GOOGLE_AI_ULTRA_QUOTA],
    redirect_uri: "http://127.0.0.1:1457/oauth2callback",
    form: true,
    params: &[],
    bound: true,
    issuers: &["https://accounts.google.com", "accounts.google.com"],
    granted: Some(GOOGLE_AI_ULTRA_QUOTA),
};

struct Waiting {
    login: String,
    pending: Pending,
}

/// A plan's browser sign-in begun and not yet finished: its plan, the PKCE verifier and state its
/// code is traded with, the nonce its ID token must name, and the key a bound grant proves with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    plan: ModelPlan,
    verifier: String,
    state: String,
    #[serde(default)]
    nonce: String,
    #[serde(default)]
    proof_key: Option<dpop::Key>,
}

#[derive(Serialize)]
struct Account {
    name: String,
    service: String,
    base: String,
    auth: Auth,
    headers: Vec<(String, String)>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Auth {
    None,
    Key { header: String, value: String },
    Grant(Grant),
}

#[derive(Serialize)]
struct Grant {
    header: String,
    prefix: String,
    access: String,
    expires_at: u64,
    refresh: String,
    token_url: String,
    client_id: String,
    scopes: Vec<String>,
    form: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proof: Option<Box<Proof>>,
}

#[derive(Serialize)]
struct Proof {
    key: dpop::Key,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    id_token: Option<String>,
    #[serde(default)]
    scope: Option<String>,
    #[serde(default)]
    token_type: Option<String>,
}

fn login(plan: ModelPlan) -> &'static Login {
    match plan {
        ModelPlan::Claude => &CLAUDE,
        ModelPlan::ChatGpt => &CHATGPT,
        ModelPlan::GoogleAiUltra => &GOOGLE_AI_ULTRA,
    }
}

impl Wire {
    pub fn of(provider: &str) -> Option<Wire> {
        match provider.split('.').next() {
            Some("anthropic") => Some(Wire::Anthropic),
            Some("openai") => Some(Wire::OpenAi),
            Some("google") => Some(Wire::Google),
            _ => None,
        }
    }

    pub fn service(self) -> &'static str {
        match self {
            Wire::Anthropic => "anthropic",
            Wire::OpenAi => "openai",
            Wire::Google => "google",
        }
    }

    pub fn base(self) -> &'static str {
        match self {
            Wire::Anthropic => "https://api.anthropic.com",
            Wire::OpenAi => "https://api.openai.com/v1",
            Wire::Google => model_wire::google::BASE,
        }
    }

    fn auth(self, key: &str) -> Auth {
        match (self, key.is_empty()) {
            (_, true) => Auth::None,
            (Wire::Anthropic, false) => Auth::Key {
                header: "x-api-key".to_owned(),
                value: key.to_owned(),
            },
            (Wire::OpenAi, false) => Auth::Key {
                header: GRANT_HEADER.to_owned(),
                value: format!("{GRANT_PREFIX}{key}"),
            },
            (Wire::Google, false) => Auth::Key {
                header: model_wire::google::KEY_HEADER.to_owned(),
                value: key.to_owned(),
            },
        }
    }
}

fn random() -> String {
    URL_SAFE_NO_PAD.encode(rand::random::<[u8; 32]>())
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn waiting() -> std::sync::MutexGuard<'static, Vec<Waiting>> {
    WAITING.lock().unwrap_or_else(PoisonError::into_inner)
}

fn authorize(facts: &Login, challenge: &str, state: &str, nonce: &str) -> Result<String, Failed> {
    let mut url = url::Url::parse(facts.authorize_url)
        .map_err(|error| Failed::Asked(format!("the authorize URL: {error}")))?;
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("response_type", "code");
        query.append_pair("client_id", facts.client_id);
        query.append_pair("redirect_uri", facts.redirect_uri);
        query.append_pair("code_challenge", challenge);
        query.append_pair("code_challenge_method", "S256");
        query.append_pair("state", state);
        let identified = !facts.issuers.is_empty();
        if identified {
            query.append_pair("nonce", nonce);
        }
        let scoped = !facts.scopes.is_empty();
        if scoped {
            query.append_pair("scope", &facts.scopes.join(" "));
        }
        for (name, value) in facts.params {
            query.append_pair(name, value);
        }
    }
    Ok(url.to_string())
}

pub fn start(plan: ModelPlan) -> Result<(String, Pending), Failed> {
    let facts = login(plan);
    let proof_key = match facts.bound {
        true => Some(dpop::Key::from_secret(&rand::random()).map_err(Failed::Asked)?),
        false => None,
    };
    let pending = Pending {
        plan,
        verifier: random(),
        state: random(),
        nonce: random(),
        proof_key,
    };
    let url = authorize(
        facts,
        &challenge(&pending.verifier),
        &pending.state,
        &pending.nonce,
    )?;
    Ok((url, pending))
}

pub fn begin(plan: ModelPlan) -> Result<Begun, Failed> {
    let (url, pending) = start(plan)?;
    let begun = Begun {
        login: random(),
        url,
    };
    let mut held = waiting();
    held.retain(|kept| kept.pending.plan != plan);
    held.push(Waiting {
        login: begun.login.clone(),
        pending,
    });
    Ok(begun)
}

pub fn pasted_parts(pasted: &str) -> (String, Option<String>) {
    let pasted = pasted.trim();
    if let Ok(url) = url::Url::parse(pasted) {
        let pairs: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        let named = |wanted: &str| {
            let found = pairs.iter().find(|(name, _)| name == wanted);
            found.map(|(_, value)| value.clone())
        };
        if let Some(code) = named("code") {
            return (code, named("state"));
        }
    }
    match pasted.split_once('#') {
        Some((code, state)) => (code.to_owned(), Some(state.to_owned())),
        None => (pasted.to_owned(), None),
    }
}

fn claim(token: &str, pointer: &str) -> Option<String> {
    let payload = token.split('.').nth(1)?;
    let bytes = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let found = claims.pointer(pointer)?;
    Some(match found.as_str() {
        Some(text) => text.to_owned(),
        None => found.to_string(),
    })
}

fn now_ms() -> Result<u64, Failed> {
    let since = rt::time::SystemTime::now()
        .duration_since(rt::time::UNIX_EPOCH)
        .map_err(|error| Failed::Asked(format!("this machine's clock: {error}")))?;
    Ok(since.as_millis() as u64)
}

async fn tokens(
    client: &noded_client::oauth::Provider,
    facts: &Login,
    fields: &[(String, String)],
    headers: &[(String, String)],
) -> Result<Tokens, Failed> {
    let exchanged =
        noded_client::oauth::exchange(client, facts.token_url, facts.form, fields, headers).await;
    let (status, body) = exchanged.map_err(Failed::Unreached)?;
    if status != 200 {
        let words: String = String::from_utf8_lossy(&body).chars().take(300).collect();
        let said = format!("{} answered {status}: {words}", facts.token_url);
        return Err(Failed::Asked(said));
    }
    serde_json::from_slice(&body).map_err(|error| Failed::Asked(error.to_string()))
}

fn proof_of(facts: &Login, key: &dpop::Key, code: &str) -> Result<String, Failed> {
    let at_seconds = now_ms()? / 1000;
    let id = dpop::id_of(code);
    dpop::proof(key, facts.token_url, &id, at_seconds, None).map_err(Failed::Asked)
}

fn checked(facts: &Login, tokens: &Tokens, nonce: &str, now_ms: u64) -> Result<(), Failed> {
    if dpop::binds_access(tokens.token_type.as_deref()) {
        return Err(Failed::Asked(format!(
            "{} bound the access token to the proof key (token_type DPoP), which this sign-in does not send",
            facts.token_url
        )));
    }
    if let Some(wanted) = facts.granted {
        let scopes = tokens.scope.as_deref().unwrap_or_default();
        let granted = scopes.split(' ').any(|scope| scope == wanted);
        if !granted {
            return Err(Failed::Asked(format!(
                "the sign-in did not grant {wanted}: sign in again and allow it"
            )));
        }
    }
    let identified = !facts.issuers.is_empty();
    if !identified {
        return Ok(());
    }
    let token = tokens
        .id_token
        .as_deref()
        .ok_or_else(|| Failed::Asked("the provider sent no ID token".to_owned()))?;
    let said = |pointer: &str| claim(token, pointer);
    let issued_here = said("/iss").is_some_and(|issuer| facts.issuers.contains(&issuer.as_str()));
    let for_this_app = said("/aud").as_deref() == Some(facts.client_id);
    let for_this_sign_in = said("/nonce").as_deref() == Some(nonce);
    let expires_s = said("/exp").and_then(|exp| exp.parse::<u64>().ok());
    let unexpired = expires_s.unwrap_or_default().saturating_mul(1000) > now_ms;
    let held = [issued_here, for_this_app, for_this_sign_in, unexpired];
    match held.iter().all(|check| *check) {
        true => Ok(()),
        false => Err(Failed::Asked(
            "the provider's ID token is not this sign-in's".to_owned(),
        )),
    }
}

fn take(login: &str) -> Result<Pending, Failed> {
    let taken = {
        let mut held = waiting();
        let at = held.iter().position(|kept| kept.login == login);
        at.map(|at| held.remove(at))
    };
    let waiting = taken.ok_or_else(|| {
        Failed::Asked("this sign-in is over or another began since: sign in again".to_owned())
    })?;
    Ok(waiting.pending)
}

pub async fn finish(
    client: &RpcClient,
    login: &str,
    pasted: &str,
    to: ModelTo,
) -> Result<Made, Failed> {
    complete(client, take(login)?, pasted, to).await
}

pub async fn complete(
    client: &RpcClient,
    pending: Pending,
    pasted: &str,
    to: ModelTo,
) -> Result<Made, Failed> {
    let http = noded_client::oauth::Provider::from(client);
    let account = grant(&http, pending, pasted, to.provider, to.name).await?;
    sealed(to.node, &to.program, &account, model::Kind::Grant)
}

async fn grant(
    client: &noded_client::oauth::Provider,
    pending: Pending,
    pasted: &str,
    provider: String,
    name: String,
) -> Result<Account, Failed> {
    let facts = self::login(pending.plan);
    let (code, state) = pasted_parts(pasted);
    let another = state.as_ref().is_some_and(|state| *state != pending.state);
    if another {
        return Err(Failed::Asked(
            "the pasted code belongs to another sign-in".to_owned(),
        ));
    }
    let proven = match &pending.proof_key {
        Some(key) => vec![(dpop::HEADER.to_owned(), proof_of(facts, key, &code)?)],
        None => Vec::new(),
    };
    let mut fields = vec![
        ("grant_type".to_owned(), "authorization_code".to_owned()),
        ("code".to_owned(), code),
        ("redirect_uri".to_owned(), facts.redirect_uri.to_owned()),
        ("client_id".to_owned(), facts.client_id.to_owned()),
        ("code_verifier".to_owned(), pending.verifier),
        ("state".to_owned(), pending.state),
    ];
    if let Some(secret) = facts.client_secret {
        fields.push(("client_secret".to_owned(), secret.to_owned()));
    }
    let tokens = tokens(client, facts, &fields, &proven).await?;
    checked(facts, &tokens, &pending.nonce, now_ms()?)?;
    let refresh = tokens
        .refresh_token
        .clone()
        .ok_or_else(|| Failed::Asked("the provider granted no refresh token".to_owned()))?;
    let mut headers: Vec<(String, String)> = facts
        .headers
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect();
    for (header, pointer) in facts.claims {
        let claimed = tokens
            .id_token
            .as_deref()
            .and_then(|token| claim(token, pointer));
        let value =
            claimed.ok_or_else(|| Failed::Asked(format!("the ID token names no {pointer}")))?;
        headers.push((header.to_string(), value));
    }
    let lasts_ms = tokens.expires_in.unwrap_or(3600).saturating_mul(1000);
    let grant = Grant {
        header: GRANT_HEADER.to_owned(),
        prefix: GRANT_PREFIX.to_owned(),
        access: tokens.access_token,
        expires_at: now_ms()?.saturating_add(lasts_ms),
        refresh,
        token_url: facts.token_url.to_owned(),
        client_id: facts.client_id.to_owned(),
        scopes: Vec::new(),
        form: facts.form,
        client_secret: facts.client_secret.map(str::to_owned),
        proof: pending.proof_key.map(|key| Box::new(Proof { key })),
    };
    Ok(Account {
        name,
        service: provider,
        base: facts.base.to_owned(),
        auth: Auth::Grant(grant),
        headers,
    })
}

pub fn key(keyed: Keyed, to: ModelTo) -> Result<Made, Failed> {
    let (account, kind) = keyed_account(keyed, to.provider, to.name);
    sealed(to.node, &to.program, &account, kind)
}

fn keyed_account(keyed: Keyed, provider: String, name: String) -> (Account, model::Kind) {
    let auth = keyed.wire.auth(keyed.key.trim());
    let kind = match auth {
        Auth::None => model::Kind::None,
        Auth::Key { .. } | Auth::Grant(_) => model::Kind::Key,
    };
    let account = Account {
        name,
        service: provider,
        base: keyed.base.trim_end_matches('/').to_owned(),
        auth,
        headers: Vec::new(),
    };
    (account, kind)
}

fn plain(program: &str, account: &Account) -> Result<Vec<u8>, Failed> {
    let json = serde_json::to_vec(account).map_err(|error| Failed::Asked(error.to_string()))?;
    Ok(abi::encode(&(program.to_owned(), json)))
}

fn sealed(
    node: Vec<u8>,
    program: &str,
    account: &Account,
    kind: model::Kind,
) -> Result<Made, Failed> {
    let key: [u8; delivery::KEY] = node
        .as_slice()
        .try_into()
        .map_err(|_| Failed::Asked("a node's key is 32 bytes".to_owned()))?;
    let recipient =
        delivery::node_recipient(&key).map_err(|refused| Failed::Asked(refused.to_string()))?;
    let seeds = delivery::Seeds {
        ephemeral: rand::random(),
        file_key: rand::random(),
        nonce: rand::random(),
    };
    let sealed = delivery::seal(recipient, &seeds, &plain(program, account)?)
        .map_err(|refused| Failed::Asked(refused.to_string()))?;
    Ok(Made {
        node,
        base: account.base.clone(),
        kind,
        sealed,
    })
}
