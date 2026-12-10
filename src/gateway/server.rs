//! The gateway's socket: one request a connection, each read on a thread of its own,
//! admitted against the grants, routed, and answered as JSON. Chain work runs on the
//! app's runtime; cards and app verbs go to the shell and wait for its answer.
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ducktape_host::http1;
use ducktape_host::runtime::consent::{self, Words};
use futures::FutureExt as _;
use futures::channel::{mpsc, oneshot};
use futures::future::BoxFuture;
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::warn;

use super::chain;
use super::grants::{Grant, Grants, Level, Rights};
use super::shell::{AppAnswer, AppVerb, Asked, Opens};

const TARGET: &str = "ducktape::gateway";
const PAGE: usize = 20;

/// Why a request was not answered as asked.
#[derive(Debug)]
pub(super) enum Failure {
    /// The request is no request this gateway reads.
    Malformed(String),
    /// No route has this method and path.
    NoRoute,
    /// The token holds no grant, or none was sent.
    NoGrant,
    /// The grant reads only.
    ReadOnly,
    /// The grant runs no app verbs.
    NoAppRight,
    /// The person said no.
    Denied,
    /// The node the app reaches for the grant's network runs another chain now.
    Elsewhere { runs: String },
    /// The grant's network is not open in the app.
    NotOpen,
    /// The network's key is locked in the app.
    Locked,
    /// The node did not answer.
    Unreached(String),
    /// The node or the program refused.
    Refused { code: String, sentence: String },
    /// JSON and the program's bytes did not convert.
    Unconverted(crate::backend::convert::Unconverted),
    /// No window the verb may touch has the id.
    NoSuchWindow,
    /// Spotlight lists no row under the key.
    NoSuchAction,
    /// The shell is gone: the app is quitting.
    Closing,
}

impl Failure {
    fn reply(&self) -> (u16, Value) {
        let (status, error, sentence) = match self {
            Failure::Malformed(sentence) => (400, "malformed", sentence.clone()),
            Failure::NoRoute => (404, "no_route", "no route has this method and path".into()),
            Failure::NoGrant => (
                401,
                "no_grant",
                "the token holds no grant: ask for one at POST /v1/grant".into(),
            ),
            Failure::ReadOnly => (403, "read_only", "the grant reads only".into()),
            Failure::NoAppRight => (403, "no_app_right", "the grant runs no app verbs".into()),
            Failure::Denied => (403, "denied", "the person said no".into()),
            Failure::Elsewhere { runs } => (
                409,
                "elsewhere",
                format!(
                    "the node the app reaches for this network now runs {runs}, not the chain the grant names"
                ),
            ),
            Failure::NotOpen => (
                409,
                "not_open",
                "the grant's network is not open in the app: open it there".into(),
            ),
            Failure::Locked => (
                409,
                "locked",
                "the network's key is locked in the app: unlock it there".into(),
            ),
            Failure::Unreached(sentence) => (502, "unreached", sentence.clone()),
            Failure::Refused { code, sentence } => (409, "refused", format!("{code}: {sentence}")),
            Failure::Unconverted(unconverted) => (400, "unconverted", unconverted.to_string()),
            Failure::NoSuchWindow => (
                404,
                "no_such_window",
                "no window of the app that a session may touch has this id".into(),
            ),
            Failure::NoSuchAction => (
                404,
                "no_such_action",
                "Spotlight lists no row under this network and key now".into(),
            ),
            Failure::Closing => (503, "closing", "the app is quitting".into()),
        };
        (status, json!({ "error": error, "sentence": sentence }))
    }
}

/// How the gateway asks the person a card's yes.
pub(super) type AskPerson = Arc<dyn Fn(Words) -> BoxFuture<'static, bool> + Send + Sync>;

fn through_consent() -> AskPerson {
    Arc::new(|words| {
        let told = consent::queue_outside(words);
        async move {
            match told {
                Some(mut told) => told.answer().await == Some(true),
                None => false,
            }
        }
        .boxed()
    })
}

/// The gateway: the grants, the way to ask the person, and the way to the shell.
pub(super) struct Gateway {
    grants: Mutex<Grants>,
    ask_person: AskPerson,
    shell: mpsc::UnboundedSender<Asked>,
    runtime: tokio::runtime::Handle,
}

static SERVED: OnceLock<Arc<Gateway>> = OnceLock::new();

pub(super) fn serve(
    listener: UnixListener,
    grants: Grants,
    shell: mpsc::UnboundedSender<Asked>,
) -> Result<(), String> {
    let runtime = rt::task::handle();
    let gateway =
        SERVED.get_or_init(|| Arc::new(Gateway::new(grants, through_consent(), shell, runtime)));
    let gateway = gateway.clone();
    std::thread::Builder::new()
        .name("gateway".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                let gateway = gateway.clone();
                let spawned = std::thread::Builder::new()
                    .name("gateway-request".into())
                    .spawn(move || gateway.serve_one(stream));
                if let Err(error) = spawned {
                    warn!(target: TARGET, event = "request_unserved", %error, "a gateway request found no thread");
                }
            }
        })
        .map(|_| ())
        .map_err(|error| format!("the gateway found no thread: {error}"))
}

pub(super) fn granted() -> Vec<Grant> {
    SERVED
        .get()
        .map(|gateway| gateway.grants().listed())
        .unwrap_or_default()
}

pub(super) fn revoke(id: u64) {
    if let Some(gateway) = SERVED.get() {
        gateway.revoke(id);
    }
}

#[derive(Deserialize)]
struct GrantAsk {
    session: String,
    network: String,
    #[serde(default = "reads_only")]
    rights: Level,
    #[serde(default)]
    app: bool,
}

fn reads_only() -> Level {
    Level::Read
}

#[derive(Deserialize)]
struct Call {
    program: String,
    #[serde(alias = "query")]
    op: Value,
}

#[derive(Deserialize)]
struct OpenAsk {
    link: String,
    #[serde(default, rename = "as")]
    opens: Opens,
}

#[derive(Deserialize)]
struct WindowAsk {
    window: u64,
}

#[derive(Deserialize)]
struct RunAsk {
    #[serde(deserialize_with = "Option::deserialize")]
    network: Option<String>,
    key: String,
}

fn json_of<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(body).map_err(|error| Failure::Malformed(error.to_string()))
}

pub(super) fn split(target: &str) -> (&str, Vec<(String, String)>) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let params = url::form_urlencoded::parse(query.as_bytes());
    (path, params.into_owned().collect())
}

fn param<'a>(params: &'a [(String, String)], name: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(named, _)| named == name)
        .map(|(_, value)| value.as_str())
}

fn page<T: serde::Serialize>(items: Vec<T>, params: &[(String, String)]) -> Result<Value, Failure> {
    let number = |name: &str| {
        param(params, name)
            .map(|value| {
                value
                    .parse::<usize>()
                    .map_err(|_| Failure::Malformed(format!("{name} is no number")))
            })
            .transpose()
    };
    let limit = number("limit")?.unwrap_or(PAGE);
    let after = number("after")?.unwrap_or(0);
    let end = after.saturating_add(limit).min(items.len());
    let next = (end < items.len()).then(|| end.to_string());
    let shown: Vec<T> = items.into_iter().skip(after).take(limit).collect();
    Ok(json!({ "items": shown, "next": next }))
}

fn networks() -> Vec<Value> {
    let bound = crate::backend::send::bound(&crate::backend::recent_endpoints());
    bound
        .into_iter()
        .map(|chain| json!({ "network": chain.network, "chain": chain.full(), "url": chain.url }))
        .collect()
}

impl Gateway {
    pub(super) fn new(
        grants: Grants,
        ask_person: AskPerson,
        shell: mpsc::UnboundedSender<Asked>,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            grants: Mutex::new(grants),
            ask_person,
            shell,
            runtime,
        }
    }

    fn grants(&self) -> std::sync::MutexGuard<'_, Grants> {
        self.grants.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn revoke(&self, id: u64) -> bool {
        let revoked = self.grants().revoke(id);
        if revoked {
            let _ = self.shell.unbounded_send(Asked::GrantsChanged);
        }
        revoked
    }

    fn admitted(&self, bearer: Option<&str>) -> Option<Grant> {
        self.grants().admitted(bearer?)
    }

    pub(super) fn serve_one(&self, mut stream: impl Read + Write) {
        let open_route = |method: &str, target: &str| {
            let (path, _) = split(target);
            matches!(
                (method, path),
                ("GET", "/v1/networks") | ("POST", "/v1/grant")
            )
        };
        let admits = |method: &str, target: &str, bearer: Option<&str>| {
            open_route(method, target) || self.admitted(bearer).is_some()
        };
        let (status, body) = match http1::read_request(&mut stream, admits) {
            Err(_) => Failure::Malformed("not an HTTP/1.1 request".into()).reply(),
            Ok(request) => match self.answer(&request) {
                Ok(answer) => (200, answer),
                Err(failure) => failure.reply(),
            },
        };
        let _ = http1::write_reply(&mut stream, status, "", &body.to_string());
    }

    fn answer(&self, request: &http1::Request) -> Result<Value, Failure> {
        let (path, params) = split(&request.target);
        let method = request.method.as_str();
        match (method, path) {
            ("GET", "/v1/networks") => page(networks(), &params),
            ("POST", "/v1/grant") => self.grant(json_of(&request.body)?),
            _ => {
                let grant = self
                    .admitted(request.bearer.as_deref())
                    .ok_or(Failure::NoGrant)?;
                self.granted_answer(&grant, method, path, &params, &request.body)
            }
        }
    }

    fn granted_answer(
        &self,
        grant: &Grant,
        method: &str,
        path: &str,
        params: &[(String, String)],
        body: &[u8],
    ) -> Result<Value, Failure> {
        match (method, path) {
            ("DELETE", "/v1/grant") => {
                self.revoke(grant.id);
                Ok(json!({ "revoked": grant.id }))
            }
            ("POST", "/v1/schema") => {
                let ask = json_of(body)?;
                self.runtime.block_on(chain::schema(grant, ask))
            }
            ("POST", "/v1/query") => {
                let call: Call = json_of(body)?;
                self.runtime
                    .block_on(chain::query(grant, &call.program, &call.op))
            }
            ("POST", "/v1/op") => {
                let call: Call = json_of(body)?;
                let approved = async |op: &Value| self.approved(grant, &call.program, op).await;
                self.runtime
                    .block_on(chain::op(grant, &call.program, &call.op, approved))
            }
            _ => self.app_answer(grant, method, path, params, body),
        }
    }

    fn app_answer(
        &self,
        grant: &Grant,
        method: &str,
        path: &str,
        params: &[(String, String)],
        body: &[u8],
    ) -> Result<Value, Failure> {
        let verb = match (method, path) {
            ("POST", "/v1/open") => {
                let ask: OpenAsk = json_of(body)?;
                AppVerb::Open {
                    link: ask.link,
                    opens: ask.opens,
                }
            }
            ("GET", "/v1/windows") => AppVerb::Windows,
            ("POST", "/v1/windows/focus") => AppVerb::Focus {
                window: json_of::<WindowAsk>(body)?.window,
            },
            ("POST", "/v1/windows/close") => AppVerb::Close {
                window: json_of::<WindowAsk>(body)?.window,
            },
            ("GET", "/v1/actions") => AppVerb::Actions {
                query: param(params, "query").unwrap_or_default().to_owned(),
            },
            ("POST", "/v1/actions/run") => {
                let ask: RunAsk = json_of(body)?;
                AppVerb::Run {
                    network: ask.network,
                    key: ask.key,
                }
            }
            _ => return Err(Failure::NoRoute),
        };
        if !grant.rights.app {
            return Err(Failure::NoAppRight);
        }
        let (answer, answered) = oneshot::channel();
        self.ask(Asked::Verb { verb, answer })?;
        match futures::executor::block_on(answered).map_err(|_| Failure::Closing)? {
            AppAnswer::Opened { window } => Ok(json!({ "window": window })),
            AppAnswer::Windows(windows) => page(windows, params),
            AppAnswer::Focused => Ok(json!({ "focused": true })),
            AppAnswer::Closed => Ok(json!({ "closed": true })),
            AppAnswer::KeptOut => Ok(json!({ "closed": false })),
            AppAnswer::Actions(actions) => page(actions, params),
            AppAnswer::Ran => Ok(json!({ "ran": true })),
            AppAnswer::NoSuchWindow => Err(Failure::NoSuchWindow),
            AppAnswer::NoSuchAction => Err(Failure::NoSuchAction),
        }
    }

    fn ask(&self, asked: Asked) -> Result<(), Failure> {
        self.shell
            .unbounded_send(asked)
            .map_err(|_| Failure::Closing)
    }

    fn grant(&self, ask: GrantAsk) -> Result<Value, Failure> {
        let bound = crate::backend::send::bound(&crate::backend::recent_endpoints());
        let chain = crate::backend::send::named(&bound, &ask.network).ok_or_else(|| {
            Failure::Malformed(format!("this app holds no network called {}", ask.network))
        })?;
        let rights = Rights {
            level: ask.rights,
            app: ask.app,
        };
        let words =
            consent::outside_grant(&ask.session, &chain.network, chain.founded, &rights.named());
        if !self.runtime.block_on((self.ask_person)(words)) {
            return Err(Failure::Denied);
        }
        let (grant, token) =
            self.grants()
                .give(&ask.session, &chain.network, chain.founded, rights);
        let _ = self.shell.unbounded_send(Asked::GrantsChanged);
        Ok(json!({ "token": token, "chain": grant.chain(), "rights": grant.rights }))
    }

    async fn approved(&self, grant: &Grant, program: &str, op: &Value) -> bool {
        let shown = serde_json::to_string_pretty(op).unwrap_or_else(|_| op.to_string());
        let words = consent::outside_op(
            &grant.session,
            &grant.network,
            grant.founded,
            program,
            &shown,
        );
        (self.ask_person)(words).await
    }
}
