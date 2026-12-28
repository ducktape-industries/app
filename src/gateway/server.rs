//! The gateway's socket: one request a connection, each read on a thread of its own,
//! admitted against the grants, routed, and answered as JSON. Cards and app verbs go to the
//! shell and wait for its answer.
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use ducktape_host::http1;
use ducktape_host::locale::{Both, Phrase};
use ducktape_host::runtime::consent::{self, Card};
use futures::FutureExt as _;
use futures::channel::{mpsc, oneshot};
use futures::future::BoxFuture;
use noded_client::words::{because, own};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::warn;

use super::grants::{Grant, Grants, RIGHT};
use super::routes::{self, App, Verb};
use super::shell::{Acted, AppAnswer, AppVerb, Asked, Opens};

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
    /// The person said no.
    Denied,
    /// No window the verb may touch has the id.
    NoSuchWindow,
    /// No row is listed under the key, nor is it a link on its network.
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
            Failure::Denied => (403, "denied", "the person said no".into()),
            Failure::NoSuchWindow => (
                404,
                "no_such_window",
                "no window of the app that a session may touch has this id".into(),
            ),
            Failure::NoSuchAction => (
                404,
                "no_such_action",
                "no row is listed under this network and key now, and the key is no link there"
                    .into(),
            ),
            Failure::Closing => (503, "closing", "the app is quitting".into()),
        };
        (status, json!({ "error": error, "sentence": sentence }))
    }
}

/// How the gateway asks the person a card's yes.
pub(super) type AskPerson = Arc<dyn Fn(Both<Card>) -> BoxFuture<'static, bool> + Send + Sync>;

fn through_consent() -> AskPerson {
    Arc::new(|words| {
        let mut told = consent::queue_outside(words);
        async move { told.answer().await == Some(true) }.boxed()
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
) -> Result<(), Phrase> {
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
        .map_err(|error| {
            because(
                "the gateway found no thread",
                "게이트웨이가 쓸 스레드를 얻지 못했습니다",
                &own(error),
            )
        })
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
    #[serde(default)]
    values: std::collections::BTreeMap<String, String>,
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
        let admits = |method: &str, target: &str, bearer: Option<&str>| {
            let free = routes::routed(method, split(target).0)
                .is_some_and(|route| route.verb == Verb::Grant);
            free || self.admitted(bearer).is_some()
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
        let body = &request.body;
        let grant = || {
            self.admitted(request.bearer.as_deref())
                .ok_or(Failure::NoGrant)
        };
        match routes::routed(&request.method, path).map(|route| route.verb) {
            Some(Verb::Grant) => self.grant(json_of(body)?),
            Some(Verb::Revoke) => {
                let id = grant()?.id;
                self.revoke(id);
                Ok(json!({ "revoked": id }))
            }
            Some(Verb::App(verb)) => grant().and_then(|_| self.app_answer(verb, &params, body)),
            None => grant().and(Err(Failure::NoRoute)),
        }
    }

    fn app_answer(
        &self,
        verb: App,
        params: &[(String, String)],
        body: &[u8],
    ) -> Result<Value, Failure> {
        let verb = match verb {
            App::Open => {
                let ask: OpenAsk = json_of(body)?;
                AppVerb::Open {
                    link: ask.link,
                    opens: ask.opens,
                }
            }
            App::Windows => AppVerb::Windows,
            App::Focus => AppVerb::Focus {
                window: json_of::<WindowAsk>(body)?.window,
            },
            App::Close => AppVerb::Close {
                window: json_of::<WindowAsk>(body)?.window,
            },
            App::Actions => AppVerb::Actions {
                query: param(params, "query").unwrap_or_default().to_owned(),
            },
            App::Run => {
                let ask: RunAsk = json_of(body)?;
                AppVerb::Run {
                    network: ask.network,
                    key: ask.key,
                    values: ask.values,
                }
            }
        };
        let (answer, answered) = oneshot::channel();
        self.ask(Asked::Verb { verb, answer })?;
        match futures::executor::block_on(answered).map_err(|_| Failure::Closing)? {
            AppAnswer::Opened { window } => Ok(json!({ "window": window })),
            AppAnswer::Windows(windows) => page(windows, params),
            AppAnswer::Focused => Ok(json!({ "focused": true })),
            AppAnswer::Closed => Ok(json!({ "closed": true })),
            AppAnswer::KeptOut => Ok(json!({ "closed": false })),
            AppAnswer::Actions { rows, missed } => {
                let mut listed = page(rows, params)?;
                listed["missed"] = json!(missed);
                Ok(listed)
            }
            AppAnswer::Ran => Ok(json!({ "ran": true })),
            AppAnswer::Acted(Acted::Done(said)) => {
                Ok(json!({ "ran": true, "outcome": "done", "said": said }))
            }
            AppAnswer::Acted(Acted::Refused(reason)) => {
                Ok(json!({ "ran": false, "outcome": "refused", "said": reason }))
            }
            AppAnswer::Acted(Acted::Cancelled) => {
                Ok(json!({ "ran": false, "outcome": "cancelled" }))
            }
            AppAnswer::Acted(Acted::Unconfirmed) => {
                Ok(json!({ "ran": null, "outcome": "unconfirmed" }))
            }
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
        let words = consent::outside_grant(&ask.session, RIGHT);
        if !self.runtime.block_on((self.ask_person)(words)) {
            return Err(Failure::Denied);
        }
        let (_, token) = self.grants().give(&ask.session);
        let _ = self.shell.unbounded_send(Asked::GrantsChanged);
        Ok(json!({ "token": token }))
    }
}
