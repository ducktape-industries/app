//! The `push` channel: an account's notices to its phones.
//!
//! A notice the centre lets through goes to each of the account's devices
//! the registry lists ([`Devices`]): a call ([`NoticeKind::Call`]) to an
//! iPhone's PushKit token as an APNs VoIP push and to an Android phone's
//! Firebase token as a high-priority data message, both expiring at its
//! `until` (huddle call SPEC §5); any other notice to an iPhone's
//! remote-notification token as an alert and to an Android phone as a
//! high-priority data message the app shows (`Ring.kt`). Each notice is
//! its own notification under its id, the hash of its tag and link
//! (`Notice::os_id`: APNs's collapse id, Android's notification tag), and
//! a group's notices stack together (iOS's `thread-id` and Android's group
//! are `Notice::group`: a conversation's messages, else the tag): a
//! chat room's messages stand side by side, and the same notice posted
//! again (a run restarted) replaces itself. A notice in a group still
//! standing goes quietly (no sound, a lower priority, `quiet` for
//! Android), so a conversation sounds once until it is read. Taken down
//! (the program's `notify.seen` of its tag, a device's read of the
//! conversation, or its `until`), the tag or group is withdrawn, every
//! notice under it at once: a background push to the
//! remote-notification token (never a second VoIP push, which iOS would
//! ring) and `kind: withdraw` to Android, both naming the tag. Past its
//! `until` a notice is dropped. Every notice is also one `log` line. What
//! stands is kept per account across a restart, each tag under its group,
//! so a group taken down takes its tags out of what stands with it.
//!
//! A notice's title and body are cut to fit: APNs takes a payload of 4 KB
//! at most, and FCM a message's data of 4 KB ([`fitted`]). A token APNs or
//! FCM calls gone is dropped from the registry ([`gone`]).
//!
//! An APNs token is sent to the server its `env` names: Apple's sandbox for
//! a build signed for development, production for the rest. Both carry one
//! payload, `{kind, chain, program, tag, title, body, link, until}`, a
//! notice also its `id` and a call its `end` (the notice's `end_link`);
//! FCM's data values are strings. pushd names no program: a call is a
//! call whoever posts it.
//!
//! A notice that needs the person (`attention`) carries `attention` and its
//! `answers` too, and to an iPhone goes Time Sensitive (`interruption-level`)
//! in the `attention` category, whose content extension (`AskContent`) makes
//! the answers its actions.
//!
//! Before every send to an account's devices, identity is asked which of
//! their keys still act as the account ([`Eligibility`]): a device whose key
//! left gets nothing. While identity does not answer, the notice or withdraw
//! is held, each tag once, and goes when it does ([`Push::release`], at each
//! new head): at a start or a reconnect, nothing waiting goes before that. One
//! account's sends, from any thread, go in one order under its held lock, what
//! is held first, each to the keys the answer it was checked with names, and a
//! withdraw reads what stands on the phones in that same order.
//!
//! A browser's subscription (`web`, [`WebPush`]) takes each notice and call as one Web Push
//! sealed to it, `{kind, tag, group, title, body, link}`: `tag` the page's own banner's
//! (`<chain>/<id>`), so either replaces the other, `group` the notice's tag. The page's service
//! worker shows every push (a browser revokes a subscription whose pushes show nothing), so a
//! withdraw goes to no browser: an open page takes a withdrawn notice down itself.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use ducktape_host::contract::Banners;
use ducktape_host::runtime::notify::{Click, Notice, NoticeKind, SOUND};
use ring::signature::{self, EcdsaKeyPair, RsaKeyPair};

use crate::Log;
use crate::attend::Desks;
use crate::registry::Devices;
use crate::web_push::WebPush;

/// `[apns]` in pushd.toml: the team's APNs auth key, kept out of any repo.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct ApnsConfig {
    /// The auth key's `.p8` file (PKCS#8 PEM).
    pub key_file: PathBuf,
    pub key_id: String,
    pub team_id: String,
    /// The app's bundle id; a VoIP push goes to `<topic>.voip`.
    pub topic: String,
    /// Where every push goes instead of Apple, whatever a token's env: a
    /// stage's recorder.
    #[serde(default)]
    pub endpoint: Option<String>,
}

/// `[fcm]` in pushd.toml: the Firebase project's service account.
#[derive(Clone, Debug, serde::Deserialize)]
pub struct FcmConfig {
    /// The service account's JSON key file.
    pub service_account: PathBuf,
    /// Where every message goes instead of Google: a stage's recorder.
    #[serde(default)]
    pub endpoint: Option<String>,
}

/// One HTTP request a channel sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    /// The device's row it goes to, by kind and token: the one dropped when
    /// the answer says the token is gone. None for a request to no device.
    pub device: Option<(&'static str, String)>,
}

/// What came back: the status and the body.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Answer {
    pub status: u16,
    pub body: String,
}

/// What sends a [`Request`]: the [`Answer`] that came back.
/// Blocks; a channel's calls run on the blocking pool.
pub trait Http: Send + Sync {
    fn send(&self, request: &Request) -> Result<Answer, String>;
}

/// The internet: HTTP/2, which APNs requires, through reqwest. Every
/// request gives up in bounded time: the channel's sends run one after
/// another in the account's queue, and one stuck connection would hold
/// every later ring past its `until`. Idle HTTP/2 connections are pinged,
/// so a dead one is found before a ring waits on it. No redirect is
/// followed: a push goes to the server its token names, or nowhere.
pub struct Client(reqwest::Client);

impl Client {
    pub fn new() -> Result<Self, String> {
        Self::http_client_with_request_and_connect_deadlines(Duration::from_secs(10))
    }

    fn http_client_with_request_and_connect_deadlines(timeout: Duration) -> Result<Self, String> {
        reqwest::Client::builder()
            .timeout(timeout)
            .connect_timeout(timeout / 2)
            .http2_keep_alive_interval(Duration::from_secs(30))
            .http2_keep_alive_timeout(Duration::from_secs(10))
            .http2_keep_alive_while_idle(true)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map(Self)
            .map_err(|error| format!("no HTTP client: {error}"))
    }
}

impl Http for Client {
    fn send(&self, request: &Request) -> Result<Answer, String> {
        let mut post = self.0.post(&request.url);
        for (name, value) in &request.headers {
            post = post.header(*name, value);
        }
        rt::task::handle().block_on(async move {
            let answer = post
                .body(request.body.clone())
                .send()
                .await
                .map_err(|error| error.without_url().to_string())?;
            let status = answer.status().as_u16();
            let body = answer.text().await.unwrap_or_default();
            Ok(Answer { status, body })
        })
    }
}

type Kept = Mutex<Option<(String, Instant)>>;

/// The APNs auth key, and the provider token signed with it.
pub struct Apns {
    key: EcdsaKeyPair,
    key_id: String,
    team_id: String,
    topic: String,
    endpoint: Option<String>,
    token: Kept,
}

impl Apns {
    pub fn load(config: &ApnsConfig) -> Result<Self, String> {
        let file = &config.key_file;
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        let key = EcdsaKeyPair::from_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &der(&text)?,
            &ring::rand::SystemRandom::new(),
        )
        .map_err(|error| format!("{}: not a P-256 auth key: {error}", file.display()))?;
        Ok(Self {
            key,
            key_id: config.key_id.clone(),
            team_id: config.team_id.clone(),
            topic: config.topic.clone(),
            endpoint: config.endpoint.clone(),
            token: Mutex::default(),
        })
    }

    /// Apple's server for a token of `env`, or the configured endpoint.
    pub fn host(&self, env: &str) -> &str {
        match (&self.endpoint, env) {
            (Some(endpoint), _) => endpoint,
            (None, "sandbox") => "https://api.sandbox.push.apple.com",
            (None, _) => "https://api.push.apple.com",
        }
    }

    fn bearer(&self, now: u64) -> Result<String, String> {
        kept(&self.token, || {
            let header = serde_json::json!({ "alg": "ES256", "kid": self.key_id });
            let claims = serde_json::json!({ "iss": self.team_id, "iat": now });
            let token = jwt(&header, &claims, |signing| {
                self.key
                    .sign(&ring::rand::SystemRandom::new(), signing)
                    .map(|signed| signed.as_ref().to_vec())
                    .map_err(|_| "the APNs key did not sign".to_string())
            })?;
            Ok((token, Duration::from_secs(40 * 60)))
        })
    }

    fn request(
        &self,
        (kind, token, env): (&'static str, &str, &str),
        bearer: &str,
        mut headers: Vec<(&'static str, String)>,
        body: &serde_json::Value,
    ) -> Request {
        headers.insert(0, ("authorization", format!("bearer {bearer}")));
        Request {
            url: format!("{}/3/device/{token}", self.host(env)),
            headers,
            body: body.to_string().into_bytes(),
            device: Some((kind, token.to_owned())),
        }
    }
}

type Signer = Box<dyn Fn(&[u8]) -> Result<Vec<u8>, String> + Send + Sync>;

/// The Firebase service account, and the access token it is exchanged for.
pub struct Fcm {
    project: String,
    email: String,
    token_uri: String,
    endpoint: Option<String>,
    sign: Signer,
    token: Kept,
}

#[derive(serde::Deserialize)]
struct ServiceAccount {
    project_id: String,
    client_email: String,
    private_key: String,
    token_uri: String,
}

impl Fcm {
    pub fn load(config: &FcmConfig) -> Result<Self, String> {
        let file = &config.service_account;
        let text = std::fs::read_to_string(file)
            .map_err(|error| format!("{}: {error}", file.display()))?;
        let account: ServiceAccount =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", file.display()))?;
        let key = RsaKeyPair::from_pkcs8(&der(&account.private_key)?)
            .map_err(|error| format!("{}: not an RSA key: {error}", file.display()))?;
        let sign: Signer = Box::new(move |signing| {
            let mut signed = vec![0; key.public().modulus_len()];
            key.sign(
                &signature::RSA_PKCS1_SHA256,
                &ring::rand::SystemRandom::new(),
                signing,
                &mut signed,
            )
            .map_err(|_| "the service account's key did not sign".to_string())?;
            Ok(signed)
        });
        Ok(Self {
            project: account.project_id,
            email: account.client_email,
            token_uri: account.token_uri,
            endpoint: config.endpoint.clone(),
            sign,
            token: Mutex::default(),
        })
    }

    fn url(&self) -> String {
        match &self.endpoint {
            Some(endpoint) => format!("{endpoint}/v1/projects/{}/messages:send", self.project),
            None => format!(
                "https://fcm.googleapis.com/v1/projects/{}/messages:send",
                self.project
            ),
        }
    }

    fn bearer(&self, http: &dyn Http, now: u64) -> Result<String, String> {
        kept(&self.token, || {
            let header = serde_json::json!({ "alg": "RS256", "typ": "JWT" });
            let claims = serde_json::json!({
                "iss": self.email,
                "scope": "https://www.googleapis.com/auth/firebase.messaging",
                "aud": self.token_uri,
                "iat": now,
                "exp": now + 3600,
            });
            let assertion = jwt(&header, &claims, &self.sign)?;
            let Answer { status, body, .. } = http.send(&Request {
                url: self.token_uri.clone(),
                headers: vec![(
                    "content-type",
                    "application/x-www-form-urlencoded".into(),
                )],
                body: format!(
                    "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={assertion}"
                )
                .into_bytes(),
                device: None,
            })?;
            #[derive(serde::Deserialize)]
            struct Granted {
                access_token: String,
                expires_in: u64,
            }
            let granted: Granted = serde_json::from_str(&body)
                .map_err(|error| format!("token endpoint answered {status}: {error}"))?;
            let lasts = Duration::from_secs(granted.expires_in.saturating_sub(60));
            Ok((granted.access_token, lasts))
        })
    }
}

fn kept(
    token: &Kept,
    make: impl FnOnce() -> Result<(String, Duration), String>,
) -> Result<String, String> {
    let mut token = token
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((kept, until)) = &*token
        && Instant::now() < *until
    {
        return Ok(kept.clone());
    }
    let (made, lasts) = make()?;
    *token = Some((made.clone(), Instant::now() + lasts));
    Ok(made)
}

pub(crate) fn jwt(
    header: &serde_json::Value,
    claims: &serde_json::Value,
    sign: impl FnOnce(&[u8]) -> Result<Vec<u8>, String>,
) -> Result<String, String> {
    let url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
    let signing = format!(
        "{}.{}",
        url.encode(header.to_string()),
        url.encode(claims.to_string())
    );
    let signature = sign(signing.as_bytes())?;
    Ok(format!("{signing}.{}", url.encode(signature)))
}

pub(crate) fn der(pem: &str) -> Result<Vec<u8>, String> {
    let body: String = pem
        .lines()
        .filter(|line| !line.starts_with("-----"))
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(body.trim())
        .map_err(|error| format!("not a PEM key: {error}"))
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Unix milliseconds now.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// The `push` channel of one account ([module docs](self)).
pub struct Push {
    /// Where every notice is also written.
    pub log: Log,
    /// The chain the payload names, as `duck://` links spell it.
    pub chain: String,
    pub account: u64,
    /// The network's registry: the account's devices, as registered now.
    pub devices: Arc<Devices>,
    pub apns: Option<Arc<Apns>>,
    pub fcm: Option<Arc<Fcm>>,
    pub web: Option<Arc<WebPush>>,
    pub http: Arc<dyn Http>,
    /// The network's desks: a focused one takes a notice before the phones.
    pub desks: Arc<Desks>,
    shown: Mutex<Shown>,
    kept: Mutex<Option<PathBuf>>,
    eligibility: Arc<dyn Eligibility>,
    held: Mutex<Vec<Held>>,
}

/// What an account's phones show, kept across a restart: the standing tags.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct Shown {
    standing: HashMap<String, u64>,
    #[serde(default)]
    tags_of: HashMap<String, BTreeSet<String>>,
}

pub trait Eligibility: Send + Sync {
    fn acting(&self, account: u64, keys: &[String]) -> Result<BTreeSet<String>, String>;
}

enum Held {
    Notice(Notice),
    Withdraw(String, u64),
}

impl Held {
    fn tag(&self) -> &str {
        match self {
            Held::Notice(notice) => &notice.tag,
            Held::Withdraw(tag, _) => tag,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

const ATTENTION_CATEGORY: &str = "attention";

type ApnsSend<'a> = (&'a Apns, String, Vec<(String, String)>);

const LOUD: &str = "10";

const QUIET: &str = "5";

impl Push {
    pub fn new(
        log: Log,
        chain: String,
        account: u64,
        devices: Arc<Devices>,
        (apns, fcm): (Option<Arc<Apns>>, Option<Arc<Fcm>>),
        http: Arc<dyn Http>,
        eligibility: Arc<dyn Eligibility>,
    ) -> Self {
        Self {
            log,
            chain,
            account,
            devices,
            apns,
            fcm,
            web: None,
            http,
            desks: Arc::default(),
            shown: Mutex::default(),
            kept: Mutex::default(),
            eligibility,
            held: Mutex::default(),
        }
    }

    /// The channel, routing to `desks` too.
    pub fn with_desks(self, desks: Arc<Desks>) -> Self {
        Self { desks, ..self }
    }

    /// The channel, sealing to browsers' subscriptions with `web`'s key too.
    pub fn with_web(self, web: Option<Arc<WebPush>>) -> Self {
        Self { web, ..self }
    }

    pub fn kept_at(self, file: PathBuf) -> Self {
        let mut kept: Shown = match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(target: "pushd", file = %file.display(), %error, "what the phones show is unreadable: starting from none");
                Shown::default()
            }),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Shown::default(),
            Err(error) => {
                tracing::warn!(target: "pushd", file = %file.display(), %error, "what the phones show is unread: starting from none");
                Shown::default()
            }
        };
        let now = now();
        kept.standing.retain(|_, until| *until == 0 || *until > now);
        Self {
            shown: Mutex::new(kept),
            kept: Mutex::new(Some(file)),
            ..self
        }
    }

    fn keep(&self) {
        let file = self
            .kept
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(file) = file.as_ref() else {
            return;
        };
        let kept = self.shown().clone();
        if let Err(error) = written_whole(file, &kept) {
            tracing::warn!(target: "pushd", account = self.account, file = %file.display(), %error, "what the phones show is not kept");
        }
    }

    fn tokens(&self, kind: &str, acting: &BTreeSet<String>) -> Vec<(String, String)> {
        (self.devices.keyed_tokens(self.account, kind).into_iter())
            .filter(|(key, ..)| acting.contains(key))
            .map(|(_, token, env)| (token, env))
            .collect()
    }

    fn acting(&self) -> Option<BTreeSet<String>> {
        let keys = self.devices.keys(self.account);
        match self.eligibility.acting(self.account, &keys) {
            Ok(acting) => Some(acting),
            Err(error) => {
                tracing::warn!(target: "pushd", account = self.account, %error,
                    "identity did not answer: held until it does");
                None
            }
        }
    }

    fn delivered(&self, item: Held, now: u64) -> bool {
        self.delivered_in(&mut lock(&self.held), item, now)
    }

    fn delivered_in(&self, held: &mut Vec<Held>, item: Held, now: u64) -> bool {
        let untagged = item.tag().is_empty();
        held.retain(|kept| untagged || kept.tag() != item.tag());
        let Some(acting) = self.acting() else {
            held.push(item);
            return false;
        };
        for kept in std::mem::take(held) {
            self.sent(kept, &acting, now);
        }
        self.sent(item, &acting, now)
    }

    fn sent(&self, item: Held, acting: &BTreeSet<String>, now: u64) -> bool {
        match item {
            Held::Notice(notice) if notice.until == 0 || notice.until > now => {
                self.to_phones(&notice, acting, now)
            }
            Held::Withdraw(tag, until) if until == 0 || until > now => {
                self.send(self.withdrawal(&tag, acting, until, now))
            }
            Held::Notice(_) | Held::Withdraw(..) => false,
        }
    }

    pub fn holding(&self) -> bool {
        !lock(&self.held).is_empty()
    }

    pub fn release(&self) {
        let mut held = lock(&self.held);
        if held.is_empty() {
            return;
        }
        if let Some(acting) = self.acting() {
            let now = now();
            for kept in std::mem::take(&mut *held) {
                self.sent(kept, &acting, now);
            }
        }
    }

    fn apns_for(&self, kind: &str, acting: &BTreeSet<String>, now: u64) -> Option<ApnsSend<'_>> {
        let apns = self.apns.as_deref()?;
        let tokens = self.tokens(kind, acting);
        if tokens.is_empty() {
            return None;
        }
        match apns.bearer(now) {
            Ok(bearer) => Some((apns, bearer, tokens)),
            Err(error) => {
                tracing::warn!(target: "pushd", %error, "no APNs provider token");
                None
            }
        }
    }

    fn payload(&self, notice: &Notice, kind: &str) -> serde_json::Value {
        let mut payload = serde_json::json!({
            "kind": kind,
            "chain": self.chain,
            "program": notice.program,
            "tag": notice.tag,
            "title": notice.title,
            "body": notice.body,
            "link": notice.link,
            "until": notice.until,
        });
        if notice.attention {
            payload["attention"] = true.into();
        }
        if !notice.answers.is_empty() {
            payload["answers"] = serde_json::to_value(&notice.answers).unwrap_or_default();
        }
        payload
    }

    fn ring(&self, call: &Notice, acting: &BTreeSet<String>, now: u64) -> Vec<Request> {
        let mut payload = self.payload(call, "call");
        payload["end"] = call.end_link.clone().into();
        let mut requests = Vec::new();
        if let Some((apns, bearer, tokens)) = self.apns_for("voip", acting, now) {
            requests.extend(tokens.iter().map(|(token, env)| {
                apns.request(
                    ("voip", token, env),
                    &bearer,
                    vec![
                        ("apns-push-type", "voip".into()),
                        ("apns-topic", format!("{}.voip", apns.topic)),
                        ("apns-priority", LOUD.into()),
                        ("apns-expiration", call.until.to_string()),
                        ("apns-collapse-id", collapse_id(&call.tag)),
                    ],
                    &payload,
                )
            }));
        }
        let fcm = self.fcm(
            strings(&payload),
            Some(&call.tag),
            acting,
            call.until,
            now,
            "high",
        );
        requests.extend(fcm);
        let web = self.web_payload(call, "call");
        requests.extend(self.web(&web, acting, call.until, now, "high"));
        requests
    }

    fn show(
        &self,
        notice: &Notice,
        acting: &BTreeSet<String>,
        now: u64,
        quiet: bool,
    ) -> Vec<Request> {
        let id = notice.os_id();
        let payload = |notice: &Notice| {
            let mut payload = self.payload(notice, "notice");
            payload["id"] = id.clone().into();
            payload["group"] = notice.group().into();
            payload
        };
        let mut requests = Vec::new();
        if let Some((apns, bearer, tokens)) = self.apns_for("apns", acting, now) {
            let body = |notice: &Notice| {
                let mut aps = serde_json::json!({
                    "alert": { "title": notice.title, "body": notice.body },
                    "thread-id": notice.group(),
                });
                if notice.attention {
                    aps["interruption-level"] = "time-sensitive".into();
                    aps["category"] = ATTENTION_CATEGORY.into();
                    aps["relevance-score"] = 1.into();
                }
                if !quiet {
                    aps["sound"] = SOUND.into();
                }
                let mut body = payload(notice);
                body["aps"] = aps;
                body
            };
            let body = body(&fitted(notice, |notice| body(notice).to_string().len()));
            let mut headers = vec![
                ("apns-push-type", "alert".into()),
                ("apns-topic", apns.topic.clone()),
                ("apns-priority", if quiet { QUIET } else { LOUD }.into()),
                ("apns-collapse-id", id.clone()),
            ];
            if notice.until != 0 {
                headers.push(("apns-expiration", notice.until.to_string()));
            }
            requests.extend(tokens.iter().map(|(token, env)| {
                apns.request(("apns", token, env), &bearer, headers.clone(), &body)
            }));
        }
        let data = |notice: &Notice| {
            let mut data = strings(&payload(notice));
            if quiet {
                data.insert("quiet".into(), "1".into());
            }
            data
        };
        let data = data(&fitted(notice, |notice| {
            serde_json::Value::Object(data(notice)).to_string().len()
        }));
        requests.extend(self.fcm(data, None, acting, notice.until, now, "high"));
        let web = |notice: &Notice| {
            let mut web = self.web_payload(notice, "notice");
            web["quiet"] = quiet.into();
            web
        };
        let sealed = |notice: &Notice| web(notice).to_string().len() + crate::web_push::OVERHEAD;
        let web = web(&fitted(notice, sealed));
        requests.extend(self.web(&web, acting, notice.until, now, "high"));
        requests
    }

    fn withdrawal(
        &self,
        tag: &str,
        acting: &BTreeSet<String>,
        until: u64,
        now: u64,
    ) -> Vec<Request> {
        let mut requests = Vec::new();
        if let Some((apns, bearer, tokens)) = self.apns_for("apns", acting, now) {
            let body = serde_json::json!({
                "aps": { "content-available": 1 },
                "kind": "withdraw",
                "tag": tag,
            });
            let mut headers = vec![
                ("apns-push-type", "background".into()),
                ("apns-topic", apns.topic.clone()),
                ("apns-priority", QUIET.into()),
            ];
            if until != 0 {
                headers.push(("apns-expiration", until.to_string()));
            }
            requests.extend(tokens.iter().map(|(token, env)| {
                apns.request(("apns", token, env), &bearer, headers.clone(), &body)
            }));
        }
        let data = serde_json::json!({ "kind": "withdraw", "tag": tag });
        let data = data.as_object().cloned().unwrap_or_default();
        requests.extend(self.fcm(data, None, acting, until, now, "normal"));
        requests
    }

    fn fcm(
        &self,
        data: serde_json::Map<String, serde_json::Value>,
        collapse: Option<&str>,
        acting: &BTreeSet<String>,
        until: u64,
        now: u64,
        priority: &str,
    ) -> Vec<Request> {
        let Some(fcm) = self.fcm.as_deref() else {
            return Vec::new();
        };
        let tokens = self.tokens("fcm", acting);
        if tokens.is_empty() {
            return Vec::new();
        }
        let bearer = match fcm.bearer(&*self.http, now) {
            Ok(bearer) => bearer,
            Err(error) => {
                tracing::warn!(target: "pushd", %error, "no FCM access token");
                return Vec::new();
            }
        };
        tokens
            .iter()
            .map(|(token, _)| {
                let mut android = serde_json::json!({ "priority": priority });
                if until != 0 {
                    android["ttl"] = format!("{}s", until.saturating_sub(now)).into();
                }
                if let Some(collapse) = collapse {
                    android["collapse_key"] = collapse.into();
                }
                Request {
                    url: fcm.url(),
                    headers: vec![
                        ("authorization", format!("Bearer {bearer}")),
                        ("content-type", "application/json".into()),
                    ],
                    body: serde_json::json!({
                        "message": { "token": token, "data": data, "android": android },
                    })
                    .to_string()
                    .into_bytes(),
                    device: Some(("fcm", token.clone())),
                }
            })
            .collect()
    }

    fn web_payload(&self, notice: &Notice, kind: &str) -> serde_json::Value {
        serde_json::json!({
            "kind": kind,
            "tag": format!("{}/{}", notice.chain, notice.os_id()),
            "group": notice.tag,
            "title": notice.title,
            "body": notice.body,
            "link": notice.link,
        })
    }

    fn web(
        &self,
        payload: &serde_json::Value,
        acting: &BTreeSet<String>,
        until: u64,
        now: u64,
        urgency: &str,
    ) -> Vec<Request> {
        let Some(web) = self.web.as_deref() else {
            return Vec::new();
        };
        let ttl = match until {
            0 => WEB_PUSH_KEPT,
            until => until.saturating_sub(now),
        };
        self.tokens("web", acting)
            .iter()
            .filter_map(|(token, _)| {
                web.request(token, payload, (ttl, urgency), now)
                    .map_err(|error| tracing::warn!(target: "pushd", %error, "no web push"))
                    .ok()
            })
            .collect()
    }

    fn send(&self, requests: Vec<Request>) -> bool {
        let mut taken = false;
        for request in requests {
            match self.http.send(&request) {
                Ok(Answer {
                    status: 200..=299, ..
                }) => taken = true,
                Ok(Answer { status, body, .. }) => {
                    let to = logged(&request);
                    match &request.device {
                        Some((kind, token)) if gone(kind, status, &body) => {
                            match self.devices.drop_token(kind, token) {
                                Ok(_) => tracing::info!(target: "pushd", to, kind, status, body,
                                    "a token APNs or FCM calls gone: dropped"),
                                Err(error) => tracing::warn!(target: "pushd", to, kind, status,
                                    body, %error, "a token APNs or FCM calls gone: not dropped"),
                            }
                        }
                        _ => tracing::warn!(target: "pushd", to, status, body, "push refused"),
                    }
                }
                Err(error) => {
                    let to = logged(&request);
                    tracing::warn!(target: "pushd", to, %error, "push not sent")
                }
            }
        }
        taken
    }

    fn route(&self, notice: &Notice, now: u64) -> bool {
        let held_by_a_pause =
            notice.kind == NoticeKind::Notice && self.desks.paused(self.account, now);
        if held_by_a_pause {
            tracing::info!(target: "pushd", account = self.account, tag = notice.tag, "held: paused");
            return false;
        }
        if self.desks.to_focused(self.account, notice) {
            tracing::info!(target: "pushd", account = self.account, tag = notice.tag, to = "desk", "routed");
            return true;
        }
        self.delivered(Held::Notice(notice.clone()), now)
    }

    fn to_phones(&self, notice: &Notice, acting: &BTreeSet<String>, now: u64) -> bool {
        let group = notice.group();
        let quiet = self.shown().standing.contains_key(&group);
        let taken = match notice.kind {
            NoticeKind::Call => self.send(self.ring(notice, acting, now)),
            NoticeKind::Notice => self.send(self.show(notice, acting, now, quiet)),
        };
        let stands_on_the_phones = taken && !notice.tag.is_empty();
        if stands_on_the_phones {
            {
                let mut shown = self.shown();
                shown.standing.insert(notice.tag.clone(), notice.until);
                shown.standing.insert(group.clone(), notice.until);
                shown
                    .tags_of
                    .entry(group)
                    .or_default()
                    .insert(notice.tag.clone());
            }
            self.keep();
        }
        if taken {
            tracing::info!(target: "pushd", account = self.account, tag = notice.tag, to = "phones", "routed");
            return true;
        }
        if self.desks.to_every(self.account, notice) {
            tracing::info!(target: "pushd", account = self.account, tag = notice.tag, to = "desk out of focus", "routed");
            return true;
        }
        false
    }

    fn shown(&self) -> std::sync::MutexGuard<'_, Shown> {
        self.shown
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn gone(kind: &str, status: u16, body: &str) -> bool {
    let said: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    match kind {
        "fcm" => said["error"]["details"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|detail| detail["errorCode"] == "UNREGISTERED"),
        "web" => matches!(status, 404 | 410),
        _ => {
            status == 410
                || matches!(
                    said["reason"].as_str(),
                    Some("Unregistered" | "BadDeviceToken")
                )
        }
    }
}

fn written_whole(file: &std::path::Path, kept: &Shown) -> std::io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let tmp = file.with_extension("json.tmp");
    let mut written = std::fs::OpenOptions::new()
        .create(true)
        .truncate(true)
        .write(true)
        .mode(0o600)
        .open(&tmp)?;
    written.write_all(&serde_json::to_vec(kept)?)?;
    drop(written);
    std::fs::rename(&tmp, file)
}

const MAX_PUSH_PAYLOAD_BYTES: usize = 4096;

/// How long a push service keeps a notice with no `until` for a browser that is away: FCM's
/// longest, four weeks.
const WEB_PUSH_KEPT: u64 = 28 * 24 * 60 * 60;

fn fitted(notice: &Notice, size: impl Fn(&Notice) -> usize) -> Notice {
    let words: [fn(&mut Notice) -> &mut String; 2] =
        [|notice| &mut notice.body, |notice| &mut notice.title];
    let mut fit = notice.clone();
    for words in words {
        if size(&fit) <= MAX_PUSH_PAYLOAD_BYTES {
            break;
        }
        let whole = std::mem::take(words(&mut fit));
        let ends: Vec<usize> = whole.char_indices().map(|(at, _)| at).collect();
        let cut = |end: usize| format!("{}…", &whole[..end]);
        let fits = ends.partition_point(|&end| {
            let mut tried = fit.clone();
            *words(&mut tried) = cut(end);
            size(&tried) <= MAX_PUSH_PAYLOAD_BYTES
        });
        *words(&mut fit) = match fits {
            0 => String::new(),
            fits => cut(ends[fits - 1]),
        };
    }
    fit
}

fn strings(payload: &serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
    payload
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, value)| {
            let text = value
                .as_str()
                .map_or_else(|| value.to_string(), str::to_owned);
            (key.clone(), serde_json::Value::String(text))
        })
        .collect()
}

fn logged(request: &Request) -> String {
    match &request.device {
        Some(("web", _)) => {
            let origin: Vec<&str> = request.url.split('/').take(3).collect();
            format!("{}/…", origin.join("/"))
        }
        _ => request_url_with_redacted_device_token(&request.url),
    }
}

fn request_url_with_redacted_device_token(url: &str) -> String {
    match url.rsplit_once("/device/") {
        Some((host, token)) => {
            let tail = token.get(token.len().saturating_sub(4)..).unwrap_or("");
            format!("{host}/device/…{tail}")
        }
        None => url.to_owned(),
    }
}

fn collapse_id(tag: &str) -> String {
    match tag.len() <= 64 {
        true => tag.to_owned(),
        false => sha256(tag),
    }
}

fn sha256(text: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, text.as_bytes())
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

impl Banners for Push {
    fn post(&self, notice: &Notice, click: Option<Click>) -> bool {
        let now = now();
        self.log.post(notice, click);
        if notice.until != 0 && notice.until <= now {
            return false;
        }
        self.route(notice, now)
    }

    fn withdraw(&self, chain: &str, tag: &str) {
        self.log.withdraw(chain, tag);
        self.desks.withdraw(self.account, tag);
        let mut held = lock(&self.held);
        let (until, moved) = {
            let mut shown = self.shown();
            let until = shown.standing.remove(tag);
            let in_group = shown.tags_of.remove(tag).unwrap_or_default();
            for gone in &in_group {
                shown.standing.remove(gone);
            }
            (until, until.is_some() || !in_group.is_empty())
        };
        let now = now();
        if moved {
            self.keep();
        }
        held.retain(|kept| match kept {
            Held::Notice(notice) => notice.tag != tag && notice.group() != tag,
            Held::Withdraw(..) => true,
        });
        if let Some(until) = until.filter(|until| *until == 0 || *until > now) {
            self.delivered_in(&mut held, Held::Withdraw(tag.to_owned(), until), now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHAIN: &str = "testkit-0a1b2c3d";
    use ring::signature::KeyPair as _;

    #[derive(Default)]
    struct Recorded(Mutex<Vec<Request>>);

    impl Http for Recorded {
        fn send(&self, request: &Request) -> Result<Answer, String> {
            self.0.lock().unwrap().push(request.clone());
            let body = match request.url.contains("oauth2") {
                true => r#"{"access_token":"ya29.test","expires_in":3600}"#,
                false => "{}",
            };
            Ok(Answer {
                status: 200,
                body: body.into(),
            })
        }
    }

    fn apns_with(endpoint: Option<String>) -> Apns {
        let dir = tempfile::tempdir().unwrap();
        let key = EcdsaKeyPair::generate_pkcs8(
            &signature::ECDSA_P256_SHA256_FIXED_SIGNING,
            &ring::rand::SystemRandom::new(),
        )
        .unwrap();
        let pem = base64::engine::general_purpose::STANDARD.encode(key.as_ref());
        let p8 = dir.path().join("AuthKey_TESTKEY123.p8");
        let p8_text = format!("-----BEGIN PRIVATE KEY-----\n{pem}\n-----END PRIVATE KEY-----\n");
        std::fs::write(&p8, p8_text).unwrap();
        Apns::load(&ApnsConfig {
            key_file: p8,
            key_id: "TESTKEY123".into(),
            team_id: "8464KRUNQG".into(),
            topic: "industries.ducktape.mobile".into(),
            endpoint,
        })
        .unwrap()
    }

    fn push(devices: &[(&str, &str)]) -> (Push, Arc<Recorded>) {
        push_checked(devices, Arc::new(EveryKey))
    }

    fn push_checked(
        devices: &[(&str, &str)],
        eligibility: Arc<dyn Eligibility>,
    ) -> (Push, Arc<Recorded>) {
        let apns = apns_with(None);
        let fcm = Fcm {
            project: "ducktape-test".into(),
            email: "pushd@ducktape-test.iam.gserviceaccount.com".into(),
            token_uri: "https://oauth2.googleapis.com/token".into(),
            endpoint: None,
            sign: Box::new(|_| Ok(b"signed".to_vec())),
            token: Mutex::default(),
        };
        let http = Arc::new(Recorded::default());
        let registry = Arc::new(Devices::default());
        for (at, (kind, token)) in devices.iter().enumerate() {
            registry
                .put(crate::registry::Row {
                    account: 2,
                    key: format!("key{at}"),
                    kind: (*kind).into(),
                    token: (*token).into(),
                    env: match *kind {
                        "fcm" => String::new(),
                        _ => "production".into(),
                    },
                    at: 1,
                    reader: String::new(),
                })
                .unwrap();
        }
        let push = Push::new(
            Log {
                network: "testkit".into(),
                account: 2,
            },
            CHAIN.into(),
            2,
            registry,
            (Some(Arc::new(apns)), Some(Arc::new(fcm))),
            http.clone(),
            eligibility,
        );
        (push, http)
    }

    struct EveryKey;

    impl Eligibility for EveryKey {
        fn acting(&self, _: u64, keys: &[String]) -> Result<BTreeSet<String>, String> {
            Ok(keys.iter().cloned().collect())
        }
    }

    struct Scripted(Mutex<Vec<Result<BTreeSet<String>, String>>>);

    impl Eligibility for Scripted {
        fn acting(&self, _: u64, _: &[String]) -> Result<BTreeSet<String>, String> {
            let mut answers = self.0.lock().unwrap();
            match answers.len() {
                1 => answers[0].clone(),
                _ => answers.remove(0),
            }
        }
    }

    #[test]
    fn nothing_goes_before_identity_answers_and_nothing_to_a_key_that_left() {
        let unanswered = Err("the node did not answer".to_owned());
        let answered = Ok(BTreeSet::from(["key0".to_owned()]));
        let answers = vec![unanswered.clone(), unanswered, answered];
        let identity = Arc::new(Scripted(Mutex::new(answers)));
        let (push, http) = push_checked(&[("apns", SEVEN), ("apns", EIGHT)], identity);
        assert!(!push.post(&message(1), None));
        assert!(push.holding());
        assert!(
            http.0.lock().unwrap().is_empty(),
            "nothing goes before identity answers"
        );
        push.release();
        assert!(
            http.0.lock().unwrap().is_empty(),
            "nor while it still does not"
        );
        push.release();
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        assert_eq!(sent.len(), 1, "the held notice goes once: {sent:#?}");
        assert!(
            sent[0].url.ends_with(SEVEN),
            "to the key that acts, never the one that left"
        );
        assert!(!push.holding());
        push.release();
        assert!(http.0.lock().unwrap().is_empty(), "and never again");
    }

    fn withdrawn_while_held(held: Notice, withdrawn: &str) {
        let unanswered = Err("the node did not answer".to_owned());
        let answered = Ok(BTreeSet::from(["key0".to_owned()]));
        let answers = vec![unanswered.clone(), unanswered, answered];
        let identity = Arc::new(Scripted(Mutex::new(answers)));
        let (push, http) = push_checked(&[("apns", SEVEN), ("apns", EIGHT)], identity);
        let outside = Notice {
            tag: "task/7".into(),
            link: format!("duck://{CHAIN}/task/7"),
            ..message(2)
        };
        assert!(!push.post(&held, None));
        assert!(!push.post(&outside, None));
        push.withdraw(CHAIN, withdrawn);
        push.release();
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        let shown: Vec<&Request> = (sent.iter())
            .filter(|request| header(request, "apns-push-type") == "alert")
            .collect();
        let taken_down = (sent.iter())
            .filter(|request| header(request, "apns-push-type") == "background")
            .count();
        assert_eq!(
            shown.len(),
            1,
            "only the notice outside the withdraw shows: {sent:#?}"
        );
        assert!(shown[0].url.ends_with(SEVEN), "on the key that acts");
        let body: serde_json::Value = serde_json::from_slice(&shown[0].body).unwrap();
        assert_eq!(body["tag"], "task/7");
        assert_eq!(taken_down, 0, "nothing stood, so no withdraw goes");
        assert_eq!(sent.len(), 1);
        assert!(!push.holding());
    }

    #[test]
    fn a_withdraw_held_after_its_notice_showed_goes_once_to_the_key_that_acts() {
        let both = Ok(BTreeSet::from(["key0".to_owned(), "key1".to_owned()]));
        let unanswered = Err("the node did not answer".to_owned());
        let key0 = Ok(BTreeSet::from(["key0".to_owned()]));
        let identity = Arc::new(Scripted(Mutex::new(vec![both, unanswered, key0])));
        let (push, http) = push_checked(&[("apns", SEVEN), ("apns", EIGHT)], identity);
        assert!(push.post(&message(1), None));
        let shown = std::mem::take(&mut *http.0.lock().unwrap());
        assert_eq!(shown.len(), 2, "shown on both devices: {shown:#?}");
        push.withdraw(CHAIN, "chat/#general");
        assert!(push.holding());
        assert!(
            http.0.lock().unwrap().is_empty(),
            "nothing while identity is silent"
        );
        push.release();
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        assert_eq!(sent.len(), 1, "one withdraw and no notice again: {sent:#?}");
        assert_eq!(header(&sent[0], "apns-push-type"), "background");
        assert!(
            sent[0].url.ends_with(SEVEN),
            "to the key that acts, never the one that left"
        );
        assert!(!push.holding());
        push.release();
        assert!(http.0.lock().unwrap().is_empty(), "and never again");
    }

    struct Gated {
        entered: Mutex<std::sync::mpsc::Sender<()>>,
        go: Mutex<std::sync::mpsc::Receiver<()>>,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl Eligibility for Gated {
        fn acting(&self, _: u64, _: &[String]) -> Result<BTreeSet<String>, String> {
            use std::sync::atomic::Ordering::SeqCst;
            match self.calls.fetch_add(1, SeqCst) {
                0 => Err("the node did not answer".to_owned()),
                1 => {
                    self.entered.lock().unwrap().send(()).unwrap();
                    self.go.lock().unwrap().recv().unwrap();
                    Ok(BTreeSet::from(["key0".to_owned()]))
                }
                _ => Ok(BTreeSet::from(["key0".to_owned()])),
            }
        }
    }

    #[test]
    fn a_withdraw_while_a_release_sends_its_notice_takes_it_down() {
        let (entered, entering) = std::sync::mpsc::channel();
        let (go, going) = std::sync::mpsc::channel();
        let identity = Arc::new(Gated {
            entered: Mutex::new(entered),
            go: Mutex::new(going),
            calls: Default::default(),
        });
        let (push, http) = push_checked(&[("apns", SEVEN)], identity);
        let desks = Arc::new(Desks::default());
        let push = Arc::new(push.with_desks(desks.clone()));
        let (down, mut heard) = tokio::sync::mpsc::unbounded_channel();
        desks.seat(2, "key9".into(), down);
        assert!(!push.post(&message(1), None));
        let releasing = std::thread::spawn({
            let push = push.clone();
            move || push.release()
        });
        entering.recv().unwrap();
        let withdrawing = std::thread::spawn({
            let push = push.clone();
            move || push.withdraw(CHAIN, "chat/#general")
        });
        assert!(heard.blocking_recv().unwrap().contains("\"withdraw\""));
        go.send(()).unwrap();
        releasing.join().unwrap();
        withdrawing.join().unwrap();
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        let kinds: Vec<&str> = (sent.iter())
            .map(|request| header(request, "apns-push-type"))
            .collect();
        assert_eq!(kinds, ["alert", "background"], "{sent:#?}");
        assert!(!push.holding());
    }

    #[test]
    fn what_is_held_goes_before_anything_newer() {
        let unanswered = Err("the node did not answer".to_owned());
        let answered = Ok(BTreeSet::from(["key0".to_owned()]));
        let identity = Arc::new(Scripted(Mutex::new(vec![unanswered, answered])));
        let (push, http) = push_checked(&[("apns", SEVEN), ("apns", EIGHT)], identity);
        let newer = Notice {
            tag: "task/7".into(),
            link: format!("duck://{CHAIN}/task/7"),
            ..message(2)
        };
        assert!(!push.post(&message(1), None));
        assert!(push.post(&newer, None));
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        let tags: Vec<String> = (sent.iter())
            .map(|request| serde_json::from_slice::<serde_json::Value>(&request.body).unwrap())
            .map(|body| body["tag"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(tags, ["chat/#general", "task/7"], "{sent:#?}");
        assert!(!push.holding());
    }

    #[test]
    fn a_held_notice_withdrawn_by_its_tag_never_shows() {
        withdrawn_while_held(message(1), "chat/#general");
    }

    #[test]
    fn a_held_notice_withdrawn_by_its_group_never_shows() {
        let reply = Notice {
            tag: "chat/message/m7".into(),
            link: format!("duck://{CHAIN}/@ducktape-industries/conversations/chat/room/r1/7"),
            ..message(7)
        };
        withdrawn_while_held(reply, "chat/chat/room/r1");
    }

    fn call(until: u64) -> Notice {
        Notice {
            title: "ada is calling".into(),
            body: "Huddle with 2 people".into(),
            tag: "huddle/call/c1".into(),
            program: "huddle".into(),
            link: "duck://testkit-0a1b2c3d/huddle/call/c1".into(),
            kind: NoticeKind::Call,
            until,
            end_link: "duck://testkit-0a1b2c3d/huddle/call/c1/leave".into(),
            chain: CHAIN.into(),
            attention: false,
            answers: Vec::new(),
            opens_on_device: false,
        }
    }

    fn header<'a>(request: &'a Request, name: &str) -> &'a str {
        request
            .headers
            .iter()
            .find(|(key, _)| *key == name)
            .map_or("", |(_, value)| value)
    }

    #[test]
    fn a_call_is_a_voip_push_and_a_high_priority_message() {
        let (push, http) = push(&[("voip", "ab12"), ("fcm", "fcm-token")]);
        let until = now() + 45;
        assert!(push.post(
            &call(until),
            Some(Click::Row {
                chain: CHAIN.into(),
                row: 1
            })
        ));
        let sent = http.0.lock().unwrap().clone();
        let [oauth, apns, fcm] = &sent[..] else {
            panic!("three requests: {sent:#?}");
        };

        assert_eq!(apns.url, "https://api.push.apple.com/3/device/ab12");
        assert_eq!(header(apns, "apns-push-type"), "voip");
        assert_eq!(
            header(apns, "apns-topic"),
            "industries.ducktape.mobile.voip"
        );
        assert_eq!(header(apns, "apns-expiration"), until.to_string());
        assert_eq!(header(apns, "apns-collapse-id"), "huddle/call/c1");
        let body: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "kind": "call", "chain": "testkit-0a1b2c3d", "program": "huddle",
                "tag": "huddle/call/c1", "title": "ada is calling", "body": "Huddle with 2 people",
                "link": "duck://testkit-0a1b2c3d/huddle/call/c1", "until": until,
                "end": "duck://testkit-0a1b2c3d/huddle/call/c1/leave",
            })
        );
        let jwt = header(apns, "authorization")
            .strip_prefix("bearer ")
            .unwrap();
        let (signing, signature) = jwt.rsplit_once('.').unwrap();
        let url = base64::engine::general_purpose::URL_SAFE_NO_PAD;
        let claims: serde_json::Value =
            serde_json::from_slice(&url.decode(signing.split('.').nth(1).unwrap()).unwrap())
                .unwrap();
        assert_eq!(claims["iss"], "8464KRUNQG");
        let public = push
            .apns
            .as_ref()
            .unwrap()
            .key
            .public_key()
            .as_ref()
            .to_vec();
        signature::UnparsedPublicKey::new(&signature::ECDSA_P256_SHA256_FIXED, public)
            .verify(signing.as_bytes(), &url.decode(signature).unwrap())
            .expect("the provider token verifies with the key");

        assert_eq!(oauth.url, "https://oauth2.googleapis.com/token");
        let assertion = std::str::from_utf8(&oauth.body)
            .unwrap()
            .split_once("&assertion=")
            .unwrap()
            .1;
        let claims = assertion.split('.').nth(1).unwrap();
        let claims: serde_json::Value =
            serde_json::from_slice(&url.decode(claims).unwrap()).unwrap();
        assert_eq!(claims["iss"], "pushd@ducktape-test.iam.gserviceaccount.com");
        assert_eq!(
            claims["scope"],
            "https://www.googleapis.com/auth/firebase.messaging"
        );

        assert_eq!(
            fcm.url,
            "https://fcm.googleapis.com/v1/projects/ducktape-test/messages:send"
        );
        assert_eq!(header(fcm, "authorization"), "Bearer ya29.test");
        let message: serde_json::Value = serde_json::from_slice(&fcm.body).unwrap();
        let message = &message["message"];
        assert_eq!(message["token"], "fcm-token");
        assert_eq!(message["android"]["priority"], "high");
        let ttl = message["android"]["ttl"].as_str().unwrap();
        assert!(ttl == "45s" || ttl == "44s", "{ttl}");
        assert_eq!(message["data"]["kind"], "call");
        assert_eq!(message["data"]["until"], until.to_string());
        assert_eq!(
            message["data"]["link"],
            "duck://testkit-0a1b2c3d/huddle/call/c1"
        );
        assert_eq!(
            message["data"]["end"],
            "duck://testkit-0a1b2c3d/huddle/call/c1/leave"
        );
    }

    #[test]
    fn a_notifiers_call_notification_rings_the_phones() {
        let (push, http) = push(&[("voip", "ab12"), ("fcm", "fcm-token")]);
        let until = now() + 45;
        let ring = view_wire::methods::Notification {
            title: "ada is calling".into(),
            body: String::new(),
            tag: "call/c1".into(),
            link: "duck://testkit-0a1b2c3d/huddle/call/c1".into(),
            kind: NoticeKind::Call,
            until,
            end_link: "duck://testkit-0a1b2c3d/huddle/call/c1/leave".into(),
            ..Default::default()
        };
        let center = ducktape_host::runtime::notify::CenterHandle::of("testkit");
        let wall = i64::try_from(now()).unwrap();
        let (_, banner) = center.lock().post(
            "testkit",
            &crate::settings(),
            "huddle",
            "Huddle",
            ring,
            wall,
        );
        let banner = banner.expect("the call passed the centre");
        assert_eq!((banner.kind, banner.until), (NoticeKind::Call, until));
        assert_eq!(
            banner.end_link,
            "duck://testkit-0a1b2c3d/huddle/call/c1/leave"
        );
        assert!(push.post(&banner, None));
        let sent = http.0.lock().unwrap().clone();
        let apns = sent
            .iter()
            .find(|request| request.url.contains("/3/device/ab12"));
        let apns = apns.expect("a push to the iPhone");
        assert_eq!(header(apns, "apns-push-type"), "voip");
        assert_eq!(header(apns, "apns-expiration"), until.to_string());
        let fcm = sent
            .iter()
            .find(|request| request.url.contains("messages:send"));
        let fcm: serde_json::Value =
            serde_json::from_slice(&fcm.expect("an FCM message").body).unwrap();
        assert_eq!(fcm["message"]["android"]["priority"], "high");
        assert_eq!(
            (
                &fcm["message"]["data"]["kind"],
                &fcm["message"]["data"]["tag"]
            ),
            (&"call".into(), &"huddle/call/c1".into())
        );
    }

    #[test]
    fn a_withdraw_before_until_is_a_background_push_and_a_withdraw_message() {
        let (push, http) = push(&[("voip", "ab12"), ("apns", "cd34"), ("fcm", "fcm-token")]);
        push.post(&call(now() + 45), None);
        http.0.lock().unwrap().clear();
        push.withdraw(CHAIN, "huddle/call/c1");
        let sent = http.0.lock().unwrap().clone();
        let apns = &sent[0];
        assert_eq!(apns.url, "https://api.push.apple.com/3/device/cd34");
        assert_eq!(header(apns, "apns-push-type"), "background");
        assert_eq!(header(apns, "apns-topic"), "industries.ducktape.mobile");
        let body: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
        assert_eq!(body["aps"]["content-available"], 1);
        assert_eq!(
            (&body["kind"], &body["tag"]),
            (&"withdraw".into(), &"huddle/call/c1".into())
        );
        let fcm: serde_json::Value = serde_json::from_slice(&sent.last().unwrap().body).unwrap();
        assert_eq!(
            fcm["message"]["data"],
            serde_json::json!({ "kind": "withdraw", "tag": "huddle/call/c1" })
        );
        assert_eq!(fcm["message"]["android"]["priority"], "normal");
        assert!(
            sent.iter()
                .all(|request| header(request, "apns-push-type") != "voip")
        );

        http.0.lock().unwrap().clear();
        push.withdraw(CHAIN, "huddle/call/c1");
        assert!(http.0.lock().unwrap().is_empty(), "withdrawn twice");
        push.post(&call(now() - 1), None);
        push.withdraw(CHAIN, "huddle/call/c1");
        assert!(
            http.0.lock().unwrap().is_empty(),
            "a call past its until rung or withdrawn"
        );
    }

    #[test]
    fn a_hung_endpoint_times_out_and_the_next_request_goes() {
        use std::io::{Read as _, Write as _};
        let hung = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let answers = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (hung_at, answers_at) = (hung.local_addr().unwrap(), answers.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut connection, _) = answers.accept().unwrap();
            let _ = connection.read(&mut [0; 4096]);
            let _ = connection.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok");
        });
        let client =
            Client::http_client_with_request_and_connect_deadlines(Duration::from_millis(300))
                .unwrap();
        let to = |at: std::net::SocketAddr| Request {
            url: format!("http://{at}/3/device/ab12cd34"),
            headers: Vec::new(),
            body: "{}".into(),
            device: None,
        };
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send((client.send(&to(hung_at)), client.send(&to(answers_at))));
        });
        let (first, second) = finished
            .recv_timeout(Duration::from_secs(10))
            .expect("a hung endpoint held the next request");
        let error = first.expect_err("the hung endpoint answered");
        assert!(
            !error.contains("ab12cd34"),
            "the token in an error: {error}"
        );
        let second = second.map(|answer| (answer.status, answer.body));
        assert_eq!(second, Ok((200, "ok".to_owned())));
        drop(hung);
    }

    #[test]
    fn a_logged_url_cuts_the_device_token() {
        assert_eq!(
            request_url_with_redacted_device_token("https://api.push.apple.com/3/device/ab12cd34"),
            "https://api.push.apple.com/3/device/…cd34"
        );
        let fcm = "https://fcm.googleapis.com/v1/projects/p/messages:send";
        assert_eq!(request_url_with_redacted_device_token(fcm), fcm);
    }

    #[test]
    fn a_notice_alerts_once_then_replaces_quietly_until_withdrawn() {
        let (push, http) = push(&[("voip", "ab12"), ("apns", "cd34"), ("fcm", "fcm-token")]);
        let notice = Notice {
            kind: NoticeKind::Notice,
            title: "ada mentioned you".into(),
            body: "hey @bob".into(),
            tag: "chat/#general".into(),
            program: "chat".into(),
            link: "duck://testkit-0a1b2c3d/chat/general/7".into(),
            until: 0,
            end_link: "duck://testkit-0a1b2c3d/chat/general/7/end".into(),
            chain: CHAIN.into(),
            attention: false,
            answers: Vec::new(),
            opens_on_device: false,
        };
        assert!(push.post(
            &notice,
            Some(Click::Row {
                chain: CHAIN.into(),
                row: 1
            })
        ));
        let sent = http.0.lock().unwrap().clone();
        let apns: Vec<_> = sent
            .iter()
            .filter(|request| request.url.contains("/3/device/"))
            .collect();
        assert_eq!(apns.len(), 1, "{sent:#?}");
        assert_eq!(apns[0].url, "https://api.push.apple.com/3/device/cd34");
        assert_eq!(header(apns[0], "apns-push-type"), "alert");
        assert_eq!(header(apns[0], "apns-topic"), "industries.ducktape.mobile");
        assert_eq!(header(apns[0], "apns-priority"), "10");
        assert_eq!(header(apns[0], "apns-collapse-id"), SEVEN);
        assert_eq!(header(apns[0], "apns-expiration"), "");
        let body: serde_json::Value = serde_json::from_slice(&apns[0].body).unwrap();
        assert_eq!(body["aps"]["alert"]["title"], "ada mentioned you");
        assert_eq!(body["aps"]["alert"]["body"], "hey @bob");
        assert_eq!(body["aps"]["sound"], SOUND);
        assert_eq!(body["aps"]["thread-id"], "chat/#general");
        assert_eq!(body["kind"], "notice");
        assert_eq!(body["link"], "duck://testkit-0a1b2c3d/chat/general/7");
        assert!(body.get("end").is_none(), "{body}");
        let fcm = sent
            .iter()
            .find(|request| request.url.contains("messages:send"));
        let fcm: serde_json::Value = serde_json::from_slice(&fcm.unwrap().body).unwrap();
        assert_eq!(fcm["message"]["android"]["priority"], "high");
        assert!(fcm["message"]["android"].get("ttl").is_none());
        assert!(fcm["message"]["android"].get("collapse_key").is_none());
        assert_eq!(fcm["message"]["data"]["kind"], "notice");
        assert!(fcm["message"]["data"].get("end").is_none());
        assert!(fcm["message"]["data"].get("quiet").is_none());

        http.0.lock().unwrap().clear();
        push.post(&notice, None);
        let sent = http.0.lock().unwrap().clone();
        let apns = sent
            .iter()
            .find(|request| request.url.contains("/3/device/"))
            .unwrap();
        assert_eq!(header(apns, "apns-priority"), "5");
        let body: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
        assert!(body["aps"].get("sound").is_none(), "{body}");
        let fcm = sent
            .iter()
            .find(|request| request.url.contains("messages:send"));
        let fcm: serde_json::Value = serde_json::from_slice(&fcm.unwrap().body).unwrap();
        assert_eq!(fcm["message"]["data"]["quiet"], "1");

        http.0.lock().unwrap().clear();
        push.withdraw(CHAIN, "chat/#general");
        let sent = http.0.lock().unwrap().clone();
        let apns = sent
            .iter()
            .find(|request| request.url.contains("/3/device/"))
            .unwrap();
        assert_eq!(header(apns, "apns-push-type"), "background");
        assert_eq!(header(apns, "apns-expiration"), "");
        let fcm = sent
            .iter()
            .find(|request| request.url.contains("messages:send"));
        let fcm: serde_json::Value = serde_json::from_slice(&fcm.unwrap().body).unwrap();
        assert_eq!(fcm["message"]["data"]["kind"], "withdraw");
        assert!(fcm["message"]["data"].get("end").is_none());

        http.0.lock().unwrap().clear();
        push.post(&notice, None);
        let sent = http.0.lock().unwrap().clone();
        let apns = sent
            .iter()
            .find(|request| request.url.contains("/3/device/"))
            .unwrap();
        assert_eq!(header(apns, "apns-priority"), "10");
    }

    const SEVEN: &str = "91456d85cdd6e18a45793477650461b03e8b429f5051379cbfd1158c169df970";
    const EIGHT: &str = "cd2c0f5bebda5c4d861fe2ed7fcce6bc611e5c293363c5bb41a4bd645473cb73";

    fn message(seq: u32) -> Notice {
        Notice {
            kind: NoticeKind::Notice,
            title: "ada mentioned you".into(),
            body: "hey @bob".into(),
            tag: "chat/#general".into(),
            program: "chat".into(),
            link: format!("duck://testkit-0a1b2c3d/chat/general/{seq}"),
            until: 0,
            end_link: String::new(),
            chain: CHAIN.into(),
            attention: false,
            answers: Vec::new(),
            opens_on_device: false,
        }
    }

    fn sent(http: &Recorded) -> (Request, serde_json::Value) {
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        let mut apns = sent
            .iter()
            .filter(|request| request.url.contains("/3/device/"));
        let mut fcm = sent
            .iter()
            .filter(|request| request.url.contains("messages:send"));
        let (Some(alert), None, Some(message), None) =
            (apns.next(), apns.next(), fcm.next(), fcm.next())
        else {
            panic!("one alert and one message: {sent:#?}");
        };
        let message: serde_json::Value = serde_json::from_slice(&message.body).unwrap();
        (alert.clone(), message["message"].clone())
    }

    fn headers(request: &Request) -> Vec<(&'static str, String)> {
        request
            .headers
            .iter()
            .filter(|(name, _)| *name != "authorization")
            .cloned()
            .collect()
    }

    fn alert(priority: &str, id: &str) -> Vec<(&'static str, String)> {
        vec![
            ("apns-push-type", "alert".into()),
            ("apns-topic", "industries.ducktape.mobile".into()),
            ("apns-priority", priority.into()),
            ("apns-collapse-id", id.into()),
        ]
    }

    fn carried(notice: &Notice, id: &str) -> serde_json::Value {
        serde_json::json!({
            "kind": "notice", "chain": "testkit-0a1b2c3d", "program": notice.program,
            "tag": notice.tag, "group": notice.group(), "title": notice.title, "body": notice.body,
            "link": notice.link, "until": notice.until, "id": id,
        })
    }

    #[test]
    fn an_attention_notice_is_time_sensitive_with_its_answers() {
        let (push, http) = push(&[("apns", "cd34"), ("fcm", "fcm-token")]);
        let ask = Notice {
            attention: true,
            answers: vec![
                ducktape_host::runtime::notify::NoticeAnswer {
                    key: "pick/1/Now".into(),
                    label: "Now".into(),
                    typed: false,
                },
                ducktape_host::runtime::notify::NoticeAnswer {
                    key: "words/1".into(),
                    label: "Answer…".into(),
                    typed: true,
                },
            ],
            tag: "chat/ask/general/1".into(),
            title: "ada asks you in #general".into(),
            body: "Ship it?".into(),
            ..message(7)
        };
        assert!(push.post(&ask, None));
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        assert!(
            (sent.iter()).all(|request| request.url.ends_with("/3/device/cd34")
                || request.url.contains("fcm")
                || request.url.contains("oauth2")),
            "an ask goes to the phones' tokens and nowhere else"
        );
        let alert = (sent.iter()).find(|request| request.url.ends_with("/3/device/cd34"));
        let alert: serde_json::Value =
            serde_json::from_slice(&alert.expect("a push to the token").body).unwrap();
        assert_eq!(alert["aps"]["interruption-level"], "time-sensitive");
        assert_eq!(alert["aps"]["category"], "attention");
        assert_eq!(alert["attention"], true);
        assert_eq!(alert["answers"][1]["key"], "words/1");
    }

    #[test]
    fn a_restarted_push_still_withdraws_the_notice() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("2").join("shown.json");
        let devices = [("apns", "cd34")];
        let ask = Notice {
            attention: true,
            tag: "chat/ask/general/1".into(),
            title: "ada asks you in #general".into(),
            body: "Ship it?".into(),
            ..message(7)
        };
        let (before, _) = push(&devices);
        let before = before.kept_at(file.clone());
        assert!(before.post(&ask, None));
        drop(before);
        let (after, http) = push(&devices);
        let after = after.kept_at(file);
        after.withdraw(CHAIN, &ask.tag);
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        let withdraw = (sent.iter()).find(|request| request.url.ends_with("/3/device/cd34"));
        let withdraw = withdraw.expect("the notice is withdrawn");
        let withdraw: serde_json::Value = serde_json::from_slice(&withdraw.body).unwrap();
        assert_eq!(withdraw["kind"], "withdraw");
    }

    #[test]
    fn two_notices_in_a_room_stand_apart_in_its_thread() {
        let (push, http) = push(&[("apns", "cd34"), ("fcm", "fcm-token")]);
        for (seq, id, quiet) in [(7, SEVEN, false), (8, EIGHT, true)] {
            let notice = message(seq);
            assert!(push.post(&notice, None));
            let (apns, fcm) = sent(&http);
            assert_eq!(apns.url, "https://api.push.apple.com/3/device/cd34");
            assert_eq!(headers(&apns), alert(if quiet { "5" } else { "10" }, id));
            let mut body = carried(&notice, id);
            body["aps"] = serde_json::json!({
                "alert": { "title": "ada mentioned you", "body": "hey @bob" },
                "thread-id": "chat/#general",
            });
            if !quiet {
                body["aps"]["sound"] = SOUND.into();
            }
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&apns.body).unwrap(),
                body
            );
            let mut data = serde_json::Value::Object(strings(&carried(&notice, id)));
            if quiet {
                data["quiet"] = "1".into();
            }
            assert_eq!(
                fcm,
                serde_json::json!({
                    "token": "fcm-token", "data": data, "android": { "priority": "high" },
                })
            );
        }
    }

    #[test]
    fn a_conversation_sounds_once_until_it_is_read() {
        let (push, http) = push(&[("apns", "cd34"), ("fcm", "fcm-token")]);
        let reply = |seq: u32| Notice {
            tag: format!("chat/message/m{seq}"),
            link: format!(
                "duck://testkit-0a1b2c3d/@ducktape-industries/conversations/chat/room/r1/{seq}"
            ),
            ..message(seq)
        };
        let group = "chat/chat/room/r1";
        for (seq, priority) in [(7, "10"), (8, "5")] {
            assert!(push.post(&reply(seq), None));
            let (apns, _) = sent(&http);
            assert_eq!(header(&apns, "apns-priority"), priority);
            let body: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
            assert_eq!(body["aps"]["thread-id"], group);
            assert_eq!(body["tag"], format!("chat/message/m{seq}"));
        }
        push.withdraw(CHAIN, group);
        let (withdrawn, _) = sent(&http);
        assert_eq!(header(&withdrawn, "apns-push-type"), "background");
        assert!(push.post(&reply(9), None));
        let (apns, _) = sent(&http);
        assert_eq!(
            header(&apns, "apns-priority"),
            "10",
            "read, the conversation sounds again"
        );
    }

    #[test]
    fn a_group_taken_down_takes_its_tags_out_of_what_stands() {
        let (push, _http) = push(&[("apns", "cd34"), ("fcm", "fcm-token")]);
        let reply = |seq: u32| Notice {
            tag: format!("chat/message/m{seq}"),
            link: format!(
                "duck://testkit-0a1b2c3d/@ducktape-industries/conversations/chat/room/r1/{seq}"
            ),
            ..message(seq)
        };
        assert!(push.post(&reply(7), None));
        assert!(push.post(&reply(8), None));
        push.withdraw(CHAIN, "chat/chat/room/r1");
        assert!(push.shown().standing.is_empty());
        assert!(push.shown().tags_of.is_empty());
    }

    #[test]
    fn a_repost_keeps_its_id() {
        let (push, http) = push(&[("apns", "cd34"), ("fcm", "fcm-token")]);
        push.post(&message(7), None);
        sent(&http);
        push.post(&message(7), None);
        let (apns, fcm) = sent(&http);
        assert_eq!(headers(&apns), alert("5", SEVEN));
        let body: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
        assert_eq!(body["id"], SEVEN);
        assert_eq!(fcm["data"]["id"], SEVEN);
        assert_eq!(fcm["data"]["quiet"], "1");
    }

    #[test]
    fn a_withdraw_takes_down_the_whole_room() {
        let (push, http) = push(&[("apns", "cd34"), ("fcm", "fcm-token")]);
        push.post(&message(7), None);
        push.post(&message(8), None);
        http.0.lock().unwrap().clear();
        push.withdraw(CHAIN, "chat/#general");
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        let [apns, fcm] = &sent[..] else {
            panic!("one push and one message: {sent:#?}");
        };
        assert_eq!(apns.url, "https://api.push.apple.com/3/device/cd34");
        assert_eq!(
            headers(apns),
            vec![
                ("apns-push-type", "background".to_owned()),
                ("apns-topic", "industries.ducktape.mobile".to_owned()),
                ("apns-priority", "5".to_owned()),
            ]
        );
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&apns.body).unwrap(),
            serde_json::json!({
                "aps": { "content-available": 1 }, "kind": "withdraw", "tag": "chat/#general",
            })
        );
        let fcm: serde_json::Value = serde_json::from_slice(&fcm.body).unwrap();
        assert_eq!(
            fcm["message"],
            serde_json::json!({
                "token": "fcm-token",
                "data": { "kind": "withdraw", "tag": "chat/#general" },
                "android": { "priority": "normal" },
            })
        );
    }

    #[test]
    fn an_apns_token_goes_to_the_server_its_env_names() {
        let (push, http) = push(&[("apns", "cd34")]);
        push.devices
            .put(crate::registry::Row {
                account: 2,
                key: "dev-key".into(),
                kind: "apns".into(),
                token: "ef56".into(),
                env: "sandbox".into(),
                at: 1,
                reader: String::new(),
            })
            .unwrap();
        push.post(
            &Notice {
                kind: NoticeKind::Notice,
                ..call(0)
            },
            None,
        );
        let sent = http.0.lock().unwrap().clone();
        let mut urls: Vec<_> = sent
            .iter()
            .filter(|request| request.url.contains("/3/device/"))
            .map(|request| request.url.as_str())
            .collect();
        urls.sort();
        assert_eq!(
            urls,
            [
                "https://api.push.apple.com/3/device/cd34",
                "https://api.sandbox.push.apple.com/3/device/ef56"
            ]
        );
        let apns = push.apns.as_ref().unwrap();
        assert_eq!(apns.host("sandbox"), "https://api.sandbox.push.apple.com");
        let staged = apns_with(Some("http://127.0.0.1:9".into()));
        assert_eq!(staged.host("sandbox"), "http://127.0.0.1:9");
        assert_eq!(staged.host("production"), "http://127.0.0.1:9");
    }

    #[test]
    fn a_tag_stands_once_a_device_took_it() {
        let (push, http) = push(&[("voip", "ab12")]);
        let notice = Notice {
            kind: NoticeKind::Notice,
            ..call(0)
        };
        assert!(!push.post(&notice, None));
        assert!(http.0.lock().unwrap().is_empty());
        push.devices
            .put(crate::registry::Row {
                account: 2,
                key: "key9".into(),
                kind: "apns".into(),
                token: "cd34".into(),
                env: "production".into(),
                at: 1,
                reader: String::new(),
            })
            .unwrap();
        assert!(push.post(&notice, None));
        let sent = http.0.lock().unwrap().clone();
        let [apns] = &sent[..] else {
            panic!("one alert: {sent:#?}");
        };
        assert_eq!(header(apns, "apns-priority"), "10");
        let body: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
        assert_eq!(body["aps"]["sound"], SOUND);
    }

    #[test]
    fn a_long_notice_is_cut_to_fit_four_kilobytes() {
        let (push, http) = push(&[("apns", "cd34"), ("fcm", "fcm-token")]);
        let long = Notice {
            body: "가".repeat(3000),
            ..message(1)
        };
        assert!(push.post(&long, None));
        let (apns, fcm) = sent(&http);
        let id = long.os_id();
        assert_eq!(apns.body.len(), 4093);
        let alert: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
        let body = alert["body"].as_str().unwrap();
        assert!(body.ends_with('…'), "{body}");
        assert!(long.body.starts_with(body.trim_end_matches('…')));
        assert_eq!(alert["aps"]["alert"]["body"], body);
        assert_eq!(alert["title"], long.title);
        for (field, whole) in [("link", &long.link), ("tag", &long.tag), ("id", &id)] {
            assert_eq!(alert[field], **whole, "{field} was cut");
            assert_eq!(fcm["data"][field], **whole, "{field} was cut");
        }
        assert_eq!(alert["until"], 0);
        let data = serde_json::to_string(&fcm["data"]).unwrap();
        assert_eq!(data.len(), 4096);
        assert!(fcm["data"]["body"].as_str().unwrap().ends_with('…'));

        let longer = Notice {
            title: "t".repeat(5000),
            body: "b".repeat(5000),
            ..message(2)
        };
        assert!(push.post(&longer, None));
        let (apns, fcm) = sent(&http);
        assert_eq!(apns.body.len(), 4095);
        let alert: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
        assert_eq!(alert["body"], "");
        assert!(alert["title"].as_str().unwrap().ends_with("t…"));
        assert_eq!(serde_json::to_string(&fcm["data"]).unwrap().len(), 4096);

        assert!(push.post(&message(3), None));
        let (apns, _) = sent(&http);
        let alert: serde_json::Value = serde_json::from_slice(&apns.body).unwrap();
        assert_eq!(alert["body"], "hey @bob");

        let ring = Notice {
            body: "c".repeat(5000),
            ..call(now() + 45)
        };
        assert!(push.post(&ring, None));
        let sent = std::mem::take(&mut *http.0.lock().unwrap());
        let message: serde_json::Value = serde_json::from_slice(&sent[0].body).unwrap();
        assert_eq!(message["message"]["data"]["body"], ring.body);
    }

    #[test]
    fn a_token_called_gone_is_dropped() {
        struct Answers;
        impl Http for Answers {
            fn send(&self, request: &Request) -> Result<Answer, String> {
                if request.url.contains("oauth2") {
                    let token = r#"{"access_token":"ya29.test","expires_in":3600}"#;
                    return Ok(Answer {
                        status: 200,
                        body: token.into(),
                    });
                }
                let to = request.device.as_ref().map_or("", |(_, token)| token);
                Ok(match to {
                    "dead" => (410, r#"{"reason":"Unregistered","timestamp":1700000000000}"#),
                    "bad0" => (400, r#"{"reason":"BadDeviceToken"}"#),
                    "fcm-dead" => (
                        404,
                        r#"{"error":{"code":404,"status":"NOT_FOUND","details":[{"@type":"type.googleapis.com/google.firebase.fcm.v1.FcmError","errorCode":"UNREGISTERED"}]}}"#,
                    ),
                    "fcm-busy" => (503, r#"{"error":{"code":503,"status":"UNAVAILABLE"}}"#),
                    _ => (200, "{}"),
                })
                .map(|(status, body)| Answer {
                    status,
                    body: body.to_owned(),
                })
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("testkit").join("devices.json");
        let (mut push, _) = push(&[]);
        push.devices = Devices::load(&file).unwrap();
        push.http = Arc::new(Answers);
        let rows = [
            ("k1", "apns", "dead"),
            ("k2", "apns", "bad0"),
            ("k3", "apns", "cd34"),
            ("k4", "fcm", "fcm-dead"),
            ("k5", "fcm", "fcm-busy"),
        ];
        for (key, kind, token) in rows {
            let env = if kind == "fcm" { "" } else { "production" };
            push.devices
                .put(crate::registry::Row {
                    account: 2,
                    key: key.into(),
                    kind: kind.into(),
                    token: token.into(),
                    env: env.into(),
                    at: 1,
                    reader: String::new(),
                })
                .unwrap();
        }
        assert!(push.post(&message(1), None));
        let left = |devices: &Devices, kind: &str| -> Vec<String> {
            let tokens = devices.tokens(2, kind).into_iter();
            tokens.map(|(token, _)| token).collect()
        };
        assert_eq!(left(&push.devices, "apns"), ["cd34"]);
        assert_eq!(left(&push.devices, "fcm"), ["fcm-busy"]);
        let kept = Devices::load(&file).unwrap();
        assert_eq!(left(&kept, "apns"), ["cd34"]);
        assert_eq!(left(&kept, "fcm"), ["fcm-busy"]);
    }

    #[test]
    fn gone_is_the_answers_reason_exactly() {
        assert!(gone("apns", 410, r#"{"reason":"Unregistered"}"#));
        assert!(gone("voip", 400, r#"{"reason":"BadDeviceToken"}"#));
        let fcm_gone = r#"{"error":{"code":404,"details":[{"errorCode":"UNREGISTERED"}]}}"#;
        assert!(gone("fcm", 404, fcm_gone));
        for (kind, status, body) in [
            ("apns", 403, r#"{"reason":"InvalidProviderToken"}"#),
            (
                "apns",
                400,
                r#"{"reason":"BadTopic","note":"BadDeviceToken"}"#,
            ),
            ("apns", 400, "Unregistered"),
            (
                "fcm",
                403,
                r#"{"error":{"code":403,"message":"not UNREGISTERED","details":[{"errorCode":"SENDER_ID_MISMATCH"}]}}"#,
            ),
            (
                "fcm",
                401,
                r#"{"error":{"code":401,"status":"UNAUTHENTICATED"}}"#,
            ),
        ] {
            assert!(
                !gone(kind, status, body),
                "{kind} {status} {body} called gone"
            );
        }
    }

    #[test]
    fn a_focused_desk_takes_a_notice_before_the_phones_and_hears_every_withdraw() {
        let (push, http) = push(&[("apns", "aa11")]);
        let desks = Arc::new(Desks::default());
        let push = push.with_desks(desks.clone());
        let (down, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let desk = desks.seat(2, "key9".into(), down);
        let notice = Notice {
            title: "ada".into(),
            tag: "chat/#room".into(),
            program: "chat".into(),
            ..Notice::default()
        };
        let sent = |http: &Recorded| http.0.lock().unwrap().len();
        desks.focus(desk, true);
        assert!(push.post(&notice, None));
        assert_eq!(sent(&http), 0, "a phone heard what the desk in front took");
        let line = heard.try_recv().unwrap();
        assert!(line.contains("\"notice\""), "{line}");
        push.withdraw(CHAIN, "chat/#room");
        assert!(heard.try_recv().unwrap().contains("\"withdraw\""));
        assert_eq!(
            sent(&http),
            0,
            "a withdraw went to a phone that took nothing"
        );
        desks.focus(desk, false);
        assert!(push.post(&notice, None));
        assert_eq!(sent(&http), 1);
        assert!(
            heard.try_recv().is_err(),
            "a desk out of focus heard what a phone took"
        );
        push.withdraw(CHAIN, "chat/#room");
        assert_eq!(sent(&http), 2);
        assert!(heard.try_recv().unwrap().contains("\"withdraw\""));
    }

    #[test]
    fn with_no_phone_a_desk_out_of_focus_takes_the_notice() {
        let (push, http) = push(&[]);
        let desks = Arc::new(Desks::default());
        let push = push.with_desks(desks.clone());
        let notice = Notice {
            title: "ada".into(),
            program: "chat".into(),
            ..Notice::default()
        };
        assert!(!push.post(&notice, None));
        let (down, mut heard) = tokio::sync::mpsc::unbounded_channel();
        desks.seat(2, "key9".into(), down);
        assert!(push.post(&notice, None));
        assert!(http.0.lock().unwrap().is_empty());
        assert!(heard.try_recv().unwrap().contains("\"notice\""));
    }

    #[test]
    fn a_pause_holds_every_notice_from_the_phones_after_its_desk_left_until_it_ends() {
        let (push, http) = push(&[("apns", "aa11")]);
        let desks = Arc::new(Desks::default());
        let push = push.with_desks(desks.clone());
        let (down, _heard) = tokio::sync::mpsc::unbounded_channel();
        let desk = desks.seat(2, "key9".into(), down);
        let notice = Notice {
            title: "ada".into(),
            tag: "chat/#room".into(),
            program: "chat".into(),
            ..Notice::default()
        };
        let sent = |http: &Recorded| http.0.lock().unwrap().len();
        desks.pause(2, u64::MAX);
        desks.leave(desk);
        assert!(!push.post(&notice, None));
        assert_eq!(sent(&http), 0, "a phone rang through the pause");
        desks.pause(2, 1);
        assert!(push.post(&notice, None));
        assert_eq!(sent(&http), 1, "a pause that ended held a notice");
    }

    #[test]
    fn a_browser_takes_a_notice_sealed_and_its_withdraw_by_the_notices_tag() {
        let token = crate::web_push::subscription("https://fcm.googleapis.com/fcm/send/abc");
        let (push, http) = push(&[("web", &token)]);
        let push = push.with_web(Some(Arc::new(crate::web_push::made())));
        let notice = Notice {
            title: "ada".into(),
            body: "hey @bob".into(),
            tag: "room/1".into(),
            program: "chat".into(),
            link: "duck://testkit-0a1b2c3d/chat/room/1".into(),
            chain: CHAIN.into(),
            ..Notice::default()
        };
        assert!(push.post(&notice, None));
        let sent = http.0.lock().unwrap().clone();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].url, "https://fcm.googleapis.com/fcm/send/abc");
        assert_eq!(sent[0].device, Some(("web", token.clone())));
        assert!(
            sent[0]
                .headers
                .contains(&("content-encoding", "aes128gcm".into()))
        );
        assert_eq!(logged(&sent[0]), "https://fcm.googleapis.com/…");
        push.withdraw(CHAIN, "room/1");
        assert_eq!(
            http.0.lock().unwrap().len(),
            1,
            "a withdraw went to a browser"
        );
        assert!(gone("web", 410, "") && gone("web", 404, "") && !gone("web", 429, ""));
    }

    #[test]
    fn a_long_tag_collapses_by_its_hash() {
        assert_eq!(collapse_id("huddle/call/c1"), "huddle/call/c1");
        assert_eq!(collapse_id(&"x".repeat(65)).len(), 64);
    }
}
