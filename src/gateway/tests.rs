//! The gateway at its boundary: requests in over an in-memory connection, the shell played
//! by a thread that answers each card and app verb as a script says.
use std::io::{Cursor, Read, Write};

use futures::StreamExt as _;
use futures::channel::mpsc;
use serde_json::{Value, json};

use std::sync::Arc;

use futures::FutureExt as _;

use super::grants::Grants;
use super::server::{AskPerson, Gateway};
use super::shell::{Acted, Action, ActionInput, AppAnswer, AppVerb, Asked};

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

fn granted(gateway: &Gateway) -> String {
    let asked = json!({ "session": "a test" });
    let (status, answer) = request(gateway, "POST", "/v1/grant", None, asked);
    assert_eq!(status, 200, "{answer}");
    answer["token"].as_str().unwrap().to_owned()
}

fn the_person_gives_what_is_asked(asked: Asked) {
    match asked {
        Asked::Verb { verb, answer } => {
            let answered = match verb {
                AppVerb::Windows => AppAnswer::Windows(Vec::new()),
                AppVerb::Actions { .. } => AppAnswer::Actions {
                    rows: [(None, "help"), (None, "settings"), (Some(NETWORK), "lock")]
                        .into_iter()
                        .map(|(network, key)| Action {
                            network: network.map(str::to_owned),
                            key: key.into(),
                            kind: "Command".into(),
                            title: key.into(),
                            meta: String::new(),
                            inputs: Vec::new(),
                        })
                        .collect(),
                    missed: vec![NETWORK.to_owned()],
                },
                AppVerb::Run { network, key, .. } => match (network.as_deref(), key.as_str()) {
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
fn a_request_with_no_grant_is_refused() {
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
}

#[test]
fn a_refused_card_gives_no_token() {
    let gateway = gateway_where(false, the_person_gives_what_is_asked);
    let asked = json!({ "session": "a test" });
    let (status, answer) = request(&gateway, "POST", "/v1/grant", None, asked);
    assert_eq!((status, answer["error"].as_str()), (403, Some("denied")));
}

#[test]
fn app_verbs_answer_the_routers_outcome() {
    let gateway = gateway(the_person_gives_what_is_asked);
    let app = granted(&gateway);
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
    for page in [&answer, &rest] {
        assert_eq!(page["missed"], json!([NETWORK]));
    }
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

fn a_screen_answers_its_action_once_it_is_done(asked: Asked) {
    let Asked::Verb { verb, answer } = asked else {
        return;
    };
    let answered = match verb {
        AppVerb::Actions { .. } => AppAnswer::Actions {
            rows: vec![Action {
                network: Some(NETWORK.into()),
                key: "act/7/1/3".into(),
                kind: "Sidebar".into(),
                title: "Rename · Plans".into(),
                meta: "Desk".into(),
                inputs: vec![ActionInput {
                    name: "title".into(),
                    about: "The new title".into(),
                }],
            }],
            missed: Vec::new(),
        },
        AppVerb::Run { values, .. } => {
            let title = values.get("title").cloned().unwrap_or_default();
            AppAnswer::Acted(match title.as_str() {
                "refused" => Acted::Refused("That row is no longer on Desk.".into()),
                "cancelled" => Acted::Cancelled,
                "gone" => Acted::Unconfirmed,
                _ => Acted::Done(format!("Renamed to {title}")),
            })
        }
        _ => AppAnswer::NoSuchAction,
    };
    std::thread::spawn(move || {
        let _ = answer.send(answered);
    });
}

#[test]
fn a_screens_action_lists_its_inputs_takes_named_values_and_answers_its_outcome() {
    let gateway = gateway(a_screen_answers_its_action_once_it_is_done);
    let app = granted(&gateway);
    let (_, listed) = request(&gateway, "GET", "/v1/actions", Some(&app), Value::Null);
    assert_eq!(
        listed["items"][0]["inputs"],
        json!([{ "name": "title", "about": "The new title" }])
    );
    let run = |title: &str| {
        let asked = json!({ "network": NETWORK, "key": "act/7/1/3", "values": { "title": title } });
        request(&gateway, "POST", "/v1/actions/run", Some(&app), asked)
    };
    assert_eq!(
        run("Roadmap"),
        (
            200,
            json!({ "ran": true, "outcome": "done", "said": "Renamed to Roadmap" })
        )
    );
    assert_eq!(
        run("refused"),
        (
            200,
            json!({ "ran": false, "outcome": "refused", "said": "That row is no longer on Desk." })
        )
    );
    assert_eq!(
        run("cancelled"),
        (200, json!({ "ran": false, "outcome": "cancelled" }))
    );
    assert_eq!(
        run("gone"),
        (200, json!({ "ran": null, "outcome": "unconfirmed" }))
    );
}

#[test]
fn no_grant_reaches_a_network() {
    let gateway = gateway(the_person_gives_what_is_asked);
    let token = granted(&gateway);
    let op = json!({ "program": "chat", "op": { "post": {} } });
    for (method, path) in [
        ("GET", "/v1/networks"),
        ("POST", "/v1/schema"),
        ("POST", "/v1/query"),
        ("POST", "/v1/op"),
    ] {
        let (status, answer) = request(&gateway, method, path, Some(&token), op.clone());
        assert_eq!(
            (status, answer["error"].as_str()),
            (404, Some("no_route")),
            "{method} {path}"
        );
    }
}

#[test]
fn a_session_drops_its_own_grant() {
    let gateway = gateway(the_person_gives_what_is_asked);
    let token = granted(&gateway);
    let (status, _) = request(&gateway, "DELETE", "/v1/grant", Some(&token), Value::Null);
    assert_eq!(status, 200);
    let (status, answer) = request(&gateway, "GET", "/v1/windows", Some(&token), Value::Null);
    assert_eq!((status, answer["error"].as_str()), (401, Some("no_grant")));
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
    let gateway = gateway(the_person_gives_what_is_asked);
    for route in super::routes::ROUTES {
        let token = granted(&gateway);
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
