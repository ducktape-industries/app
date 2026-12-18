//! The gateway at its boundary: requests in over an in-memory connection, the shell played
//! by a thread that answers each card and app verb as a script says.
use std::io::{Cursor, Read, Write};

use futures::StreamExt as _;
use futures::channel::mpsc;
use serde_json::{Value, json};

use std::sync::Arc;

use futures::FutureExt as _;

use super::grants::{Grants, Level, Rights};
use super::server::{AskPerson, Gateway};
use super::shell::{Action, AppAnswer, AppVerb, Asked};

struct Connection {
    asked: Cursor<Vec<u8>>,
    answered: Vec<u8>,
}

impl Read for Connection {
    fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
        self.asked.read(into)
    }
}

impl Write for Connection {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.answered.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn gateway_where(yes: bool, script: impl Fn(Asked) + Send + 'static) -> Gateway {
    let (shell, mut asks) = mpsc::unbounded();
    std::thread::spawn(move || {
        while let Some(asked) = futures::executor::block_on(asks.next()) {
            script(asked);
        }
    });
    let person: AskPerson = Arc::new(move |_| futures::future::ready(yes).boxed());
    Gateway::new(Grants::in_memory(), person, shell, rt::task::handle())
}

fn gateway(script: impl Fn(Asked) + Send + 'static) -> Gateway {
    gateway_where(true, script)
}

fn request(
    gateway: &Gateway,
    method: &str,
    target: &str,
    token: Option<&str>,
    body: Value,
) -> (u16, Value) {
    let body = match body {
        Value::Null => String::new(),
        body => body.to_string(),
    };
    let bearer = token.map_or(String::new(), |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let asked = format!(
        "{method} {target} HTTP/1.1\r\n{bearer}Content-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let mut connection = Connection {
        asked: Cursor::new(asked.into_bytes()),
        answered: Vec::new(),
    };
    gateway.serve_one(&mut connection);
    let answered = String::from_utf8(connection.answered).unwrap();
    let status = answered[9..12].parse().unwrap();
    let (_, body) = answered.split_once("\r\n\r\n").unwrap();
    (status, serde_json::from_str(body).unwrap())
}

const NETWORK: &str = "gateway-test";

fn bound_network() -> impl Sized {
    crate::backend::note_endpoint(crate::backend::RecentEndpoint {
        url: "http://127.0.0.1:9".into(),
        network: NETWORK.into(),
        founded: 1,
        ..Default::default()
    });
}

fn granted(gateway: &Gateway, level: &str, app: bool) -> String {
    let asked = json!({ "session": "a test", "network": NETWORK, "rights": level, "app": app });
    let (status, answer) = request(gateway, "POST", "/v1/grant", None, asked);
    assert_eq!(status, 200, "{answer}");
    assert_eq!(answer["chain"], format!("{NETWORK}+1"));
    answer["token"].as_str().unwrap().to_owned()
}

fn the_person_gives_what_is_asked(asked: Asked) {
    match asked {
        Asked::Verb { verb, answer } => {
            let answered = match verb {
                AppVerb::Windows => AppAnswer::Windows(Vec::new()),
                AppVerb::Actions { .. } => AppAnswer::Actions(
                    [(None, "help"), (None, "settings"), (Some(NETWORK), "lock")]
                        .into_iter()
                        .map(|(network, key)| Action {
                            network: network.map(str::to_owned),
                            key: key.into(),
                            kind: "Command".into(),
                            title: key.into(),
                            meta: String::new(),
                        })
                        .collect(),
                ),
                AppVerb::Run { network, key } => match (network.as_deref(), key.as_str()) {
                    (None, "help") | (Some(NETWORK), "lock") => AppAnswer::Ran,
                    _ => AppAnswer::NoSuchAction,
                },
                AppVerb::Focus { .. } | AppVerb::Close { .. } => AppAnswer::NoSuchWindow,
                AppVerb::Open { .. } => AppAnswer::Opened { window: Some(1) },
            };
            let _ = answer.send(answered);
        }
        Asked::GrantsChanged => {}
    }
}

#[test]
fn a_request_with_no_grant_is_refused_and_networks_need_none() {
    let _bound = bound_network();
    let gateway = gateway(the_person_gives_what_is_asked);
    let (status, answer) = request(&gateway, "GET", "/v1/windows", None, Value::Null);
    assert_eq!((status, answer["error"].as_str()), (401, Some("no_grant")));
    let (status, answer) = request(
        &gateway,
        "GET",
        "/v1/windows",
        Some("not a token"),
        Value::Null,
    );
    assert_eq!((status, answer["error"].as_str()), (401, Some("no_grant")));
    let (status, answer) = request(&gateway, "GET", "/v1/networks", None, Value::Null);
    assert_eq!(status, 200);
    let chains: Vec<&str> = (answer["items"].as_array().unwrap().iter())
        .filter_map(|network| network["chain"].as_str())
        .collect();
    assert!(chains.contains(&"gateway-test+1"), "{answer}");
}

#[test]
fn a_refused_card_gives_no_token() {
    let _bound = bound_network();
    let gateway = gateway_where(false, the_person_gives_what_is_asked);
    let asked = json!({ "session": "a test", "network": NETWORK });
    let (status, answer) = request(&gateway, "POST", "/v1/grant", None, asked);
    assert_eq!((status, answer["error"].as_str()), (403, Some("denied")));
}

#[test]
fn app_verbs_need_the_app_right_and_answer_the_routers_outcome() {
    let _bound = bound_network();
    let gateway = gateway(the_person_gives_what_is_asked);
    let reader = granted(&gateway, "read", false);
    let (status, answer) = request(&gateway, "GET", "/v1/windows", Some(&reader), Value::Null);
    assert_eq!(
        (status, answer["error"].as_str()),
        (403, Some("no_app_right"))
    );
    let app = granted(&gateway, "read", true);
    let (status, answer) = request(
        &gateway,
        "GET",
        "/v1/actions?limit=2",
        Some(&app),
        Value::Null,
    );
    assert_eq!(status, 200);
    assert_eq!(answer["items"].as_array().map(Vec::len), Some(2));
    assert_eq!(answer["next"], "2");
    let (_, rest) = request(
        &gateway,
        "GET",
        "/v1/actions?after=2",
        Some(&app),
        Value::Null,
    );
    assert_eq!(rest["items"][0]["key"], "lock");
    assert_eq!(rest["items"][0]["network"], NETWORK);
    assert_eq!(answer["items"][0]["network"], Value::Null);
    assert_eq!(rest["next"], Value::Null);
    let run = |asked: Value| request(&gateway, "POST", "/v1/actions/run", Some(&app), asked);
    let ran = json!({ "ran": true });
    assert_eq!(
        run(json!({ "network": null, "key": "help" })),
        (200, ran.clone())
    );
    assert_eq!(
        run(json!({ "network": NETWORK, "key": "lock" })),
        (200, ran)
    );
    let (status, answer) = run(json!({ "key": "help" }));
    assert_eq!((status, answer["error"].as_str()), (400, Some("malformed")));
    for elsewhere in [
        json!({ "network": NETWORK, "key": "help" }),
        json!({ "network": null, "key": "lock" }),
        json!({ "network": null, "key": "nothing" }),
    ] {
        let (status, answer) = run(elsewhere);
        assert_eq!(
            (status, answer["error"].as_str()),
            (404, Some("no_such_action"))
        );
    }
    let (status, answer) = request(
        &gateway,
        "POST",
        "/v1/windows/close",
        Some(&app),
        json!({ "window": 7 }),
    );
    assert_eq!(
        (status, answer["error"].as_str()),
        (404, Some("no_such_window"))
    );
    let opened = request(
        &gateway,
        "POST",
        "/v1/open",
        Some(&app),
        json!({ "link": "duck://chat", "as": "window" }),
    );
    assert_eq!(opened, (200, json!({ "window": 1 })));
}

#[test]
fn an_op_needs_a_grant_that_writes_and_a_network_open_in_the_app() {
    let _bound = bound_network();
    let gateway = gateway(the_person_gives_what_is_asked);
    let op = json!({ "program": "chat", "op": { "post": {} } });
    let reader = granted(&gateway, "read", false);
    let (status, answer) = request(&gateway, "POST", "/v1/op", Some(&reader), op.clone());
    assert_eq!((status, answer["error"].as_str()), (403, Some("read_only")));
    let writer = granted(&gateway, "write", false);
    let (status, answer) = request(&gateway, "POST", "/v1/op", Some(&writer), op);
    assert_eq!((status, answer["error"].as_str()), (409, Some("not_open")));
}

#[test]
fn a_session_drops_its_own_grant() {
    let _bound = bound_network();
    let gateway = gateway(the_person_gives_what_is_asked);
    let token = granted(&gateway, "read", true);
    let (status, _) = request(&gateway, "DELETE", "/v1/grant", Some(&token), Value::Null);
    assert_eq!(status, 200);
    let (status, answer) = request(&gateway, "GET", "/v1/windows", Some(&token), Value::Null);
    assert_eq!((status, answer["error"].as_str()), (401, Some("no_grant")));
}

#[test]
fn rights_read_as_the_card_gives_them() {
    let rights: Rights =
        serde_json::from_value(json!({ "level": "approve_each", "app": true })).unwrap();
    assert_eq!(
        rights,
        Rights {
            level: Level::ApproveEach,
            app: true
        }
    );
}

#[test]
fn a_query_reads_its_percent_encoded_words() {
    let (path, params) = super::server::split("/v1/actions?query=%ED%95%9C%EA%B8%80+chat&limit=5");
    assert_eq!(path, "/v1/actions");
    let words = |(name, value): (&str, &str)| (name.to_owned(), value.to_owned());
    assert_eq!(params, [("query", "한글 chat"), ("limit", "5")].map(words));
}

#[test]
fn every_route_is_answered_and_told_and_its_socket_is_one_shell_word() {
    let _bound = bound_network();
    let gateway = gateway(the_person_gives_what_is_asked);
    for route in super::routes::ROUTES {
        let token = granted(&gateway, "write", true);
        let (_, answer) = request(
            &gateway,
            route.method,
            route.path,
            Some(&token),
            Value::Null,
        );
        assert_ne!(
            answer["error"], "no_route",
            "{} {}",
            route.method, route.path
        );
        assert_ne!(
            answer["error"], "no_grant",
            "{} {}",
            route.method, route.path
        );
    }
    let guide = super::guide(std::path::Path::new("/tmp/it's.gateway"));
    assert!(
        guide.contains(r"--unix-socket '/tmp/it'\''s.gateway' "),
        "{guide}"
    );
    for route in super::routes::ROUTES {
        assert!(guide.contains(&format!("{} {}", route.method, route.path)));
    }
}
