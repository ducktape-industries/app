//! The one-shot loopback listener the browser's page answers to: an
//! ephemeral 127.0.0.1 port, a secret callback path, one POST of
//! `result=<JSON>`. With it, the form codec that POST is written in.
//! `ax/http.rs` has a sync twin of [`read_request`].

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _, BufReader};
use tokio::net::{TcpListener, TcpStream};

use ducktape_host::backend::passkey::Answer;
use ducktape_host::locale::{Both, Phrase, Tongue, phrase};

pub(super) struct Listener {
    listener: TcpListener,
    path: String,
}

impl Listener {
    pub(super) async fn bind() -> std::io::Result<Listener> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let path = format!("/cb/{}", B64.encode(rand::random::<[u8; 32]>()));
        Ok(Listener { listener, path })
    }

    pub(super) fn callback_url(&self) -> String {
        let port = self
            .listener
            .local_addr()
            .map(|addr| addr.port())
            .unwrap_or_default();
        format!("http://127.0.0.1:{port}{}", self.path)
    }

    pub(super) async fn wait(self) -> Result<Answer, Phrase> {
        let callback = Arc::new(Callback { path: self.path });
        let mut reading = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept() => {
                    let (stream, _) = accepted
                        .map_err(|error| phrase(
                            format!("Lost the browser's connection: {error}"),
                            format!("브라우저와의 연결이 끊겼습니다: {error}"),
                        ))?;
                    reading.spawn(callback.clone().answer(stream));
                }
                Some(joined) = reading.join_next() => {
                    if let Ok(Some(outcome)) = joined {
                        return outcome;
                    }
                }
            }
        }
    }
}

struct Callback {
    path: String,
}

struct LastPage {
    title: Both<&'static str>,
    what: Both<&'static str>,
}

impl LastPage {
    const DONE: LastPage = LastPage {
        title: Both::new("Done", "완료"),
        what: Both::new(
            "Go back to Ducktape. If there is another step, it shows you where.",
            "Ducktape로 돌아가세요. 다음 단계가 있으면 거기서 안내합니다.",
        ),
    };
    const FAILED: LastPage = LastPage {
        title: Both::new("That didn't finish", "끝내지 못했습니다"),
        what: Both::new(
            "Ducktape has the details. Go back to it to try again.",
            "자세한 내용은 Ducktape에 있습니다. 돌아가서 다시 시도하세요.",
        ),
    };

    fn html(&self, t: Tongue) -> String {
        let (title, what) = (self.title.of(t), self.what.of(t));
        let (lang, passkey) = (t.tag(), t.says("Passkey", "패스키"));
        format!(
            "<!doctype html><html lang=\"{lang}\"><meta charset=\"utf-8\">\
             <meta name=\"viewport\" content=\"width=device-width\">\
             <meta name=\"color-scheme\" content=\"light dark\">\
             <title>{title} · Ducktape</title>\
             <body style=\"font:16px/1.5 system-ui,sans-serif;max-width:32rem;margin:15vh auto;padding:0 1.5rem\">\
             <p style=\"opacity:.6;margin:0\">{passkey}</p>\
             <h1 style=\"margin:.25rem 0 1rem\">{title}</h1><p>{what}</p></body></html>"
        )
    }
}

impl Callback {
    async fn answer(self: Arc<Self>, mut stream: TcpStream) -> Option<Result<Answer, Phrase>> {
        let (method, path, body) = read_request(&mut stream).await.ok()?;
        let result = (path == self.path && method == "POST")
            .then(|| form_field(&body, "result"))
            .flatten();
        let Some(result) = result else {
            reply_and_close(&mut stream, "404 Not Found", "").await;
            return None;
        };
        let outcome = Answer::of_page(&result);
        let last_page = match outcome {
            Ok(_) => LastPage::DONE,
            Err(_) => LastPage::FAILED,
        };
        reply_and_close(&mut stream, "200 OK", &last_page.html(crate::os::tongue())).await;
        Some(outcome)
    }
}

pub(super) async fn read_request(
    stream: &mut TcpStream,
) -> std::io::Result<(String, String, Vec<u8>)> {
    let mut first = [0u8; 1];
    stream.peek(&mut first).await?;
    let opens_with_a_method = first[0].is_ascii_uppercase();
    if !opens_with_a_method {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).await?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let mut length = 0u64;
    loop {
        line.clear();
        if reader.read_line(&mut line).await? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = Vec::new();
    reader.take(length).read_to_end(&mut body).await?;
    Ok((method, path, body))
}

async fn reply_and_close(stream: &mut TcpStream, status: &str, html: &str) {
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{html}",
        html.len()
    );
    let _ = stream.write_all(reply.as_bytes()).await;
    let _ = stream.flush().await;
}

fn form_field(body: &[u8], name: &str) -> Option<String> {
    body.split(|byte| *byte == b'&').find_map(|pair| {
        let at = pair.iter().position(|byte| *byte == b'=')?;
        (form_decode(&pair[..at]) == name.as_bytes())
            .then(|| String::from_utf8(form_decode(&pair[at + 1..])).ok())
            .flatten()
    })
}

fn form_decode(value: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(value.len());
    let mut i = 0;
    while i < value.len() {
        let escaped = (value[i] == b'%')
            .then(|| value.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok());
        match (value[i], escaped) {
            (_, Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (b'+', None) => {
                out.push(b' ');
                i += 1;
            }
            (byte, None) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyscheme::testkit;
    use noded_client::relay::url_encode;

    #[tokio::test]
    async fn the_listener_takes_one_post_on_its_path() {
        let listener = Listener::bind().await.unwrap();
        let callback = listener.callback_url();
        let waiting = tokio::spawn(listener.wait());
        let http = reqwest::Client::new();
        let wrong = callback.rsplit_once('/').unwrap().0.to_owned() + "/nope";
        assert_eq!(
            http.post(&wrong).body("").send().await.unwrap().status(),
            404
        );
        let key = testkit::passkey_pubkey(&testkit::passkey(2));
        let result = format!(r#"{{"op":"create","publicKey":"{}"}}"#, B64.encode(&key));
        let form = format!("result={}", url_encode(&result));
        let answer = http
            .post(&callback)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 200);
        assert!(answer.text().await.unwrap().contains(">Done</h1>"));
        assert_eq!(waiting.await.unwrap(), Ok(Answer::Created(key)));
    }

    #[tokio::test]
    async fn a_failure_is_answered_with_the_page_that_says_so() {
        let listener = Listener::bind().await.unwrap();
        let callback = listener.callback_url();
        let waiting = tokio::spawn(listener.wait());
        let result = r#"{"op":"create","error":"NotAllowedError","message":"no"}"#;
        let answer = reqwest::Client::new()
            .post(&callback)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("result={}", url_encode(result)))
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 200);
        let page = answer.text().await.unwrap();
        assert!(page.contains(">That didn't finish</h1>"));
        assert!(waiting.await.unwrap().is_err());
    }

    #[tokio::test]
    async fn a_stalled_local_client_does_not_hold_up_the_answer() {
        let listener = Listener::bind().await.unwrap();
        let callback = listener.callback_url();
        let port = callback
            .split(':')
            .nth(2)
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        let waiting = tokio::spawn(listener.wait());
        let _stalled = TcpStream::connect(format!("127.0.0.1:{port}"))
            .await
            .unwrap();
        let key = testkit::passkey_pubkey(&testkit::passkey(3));
        let result = format!(r#"{{"op":"create","publicKey":"{}"}}"#, B64.encode(&key));
        let answer = reqwest::Client::new()
            .post(&callback)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("result={}", url_encode(&result)))
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 200);
        assert_eq!(waiting.await.unwrap(), Ok(Answer::Created(key)));
    }

    #[tokio::test]
    async fn a_tls_hello_is_closed_unanswered_and_the_post_after_it_lands() {
        let listener = Listener::bind().await.unwrap();
        let callback = listener.callback_url();
        let address = callback
            .trim_start_matches("http://")
            .split('/')
            .next()
            .unwrap()
            .to_owned();
        let waiting = tokio::spawn(listener.wait());
        let mut https_first = TcpStream::connect(&address).await.unwrap();
        https_first
            .write_all(&[0x16, 0x03, 0x01, 0x00, 0xf4, 0x01, 0x00, 0x00, 0xf0])
            .await
            .unwrap();
        let mut bytes_back = Vec::new();
        let ended = https_first.read_to_end(&mut bytes_back).await;
        let answered_nothing = match ended {
            Ok(read) => read == 0,
            Err(_) => true,
        };
        assert!(answered_nothing);
        let key = testkit::passkey_pubkey(&testkit::passkey(4));
        let result = format!(r#"{{"op":"create","publicKey":"{}"}}"#, B64.encode(&key));
        let answer = reqwest::Client::new()
            .post(&callback)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(format!("result={}", url_encode(&result)))
            .send()
            .await
            .unwrap();
        assert_eq!(answer.status(), 200);
        assert_eq!(waiting.await.unwrap(), Ok(Answer::Created(key)));
    }

    #[tokio::test]
    async fn a_connection_that_ends_unanswered_never_hides_the_answer_already_in_flight() {
        let listener = Listener::bind().await.unwrap();
        let callback = listener.callback_url();
        let (address, path) = callback
            .trim_start_matches("http://")
            .split_once('/')
            .unwrap();
        let (address, path) = (address.to_owned(), format!("/{path}"));
        let waiting = tokio::spawn(listener.wait());
        let key = testkit::passkey_pubkey(&testkit::passkey(5));
        let result = format!(r#"{{"op":"create","publicKey":"{}"}}"#, B64.encode(&key));
        let body = format!("result={}", url_encode(&result));
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: {address}\r\n\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let mut answering = TcpStream::connect(&address).await.unwrap();
        answering.write_all(head.as_bytes()).await.unwrap();
        let refused = reqwest::Client::new()
            .post(format!("http://{address}/nope"))
            .body("")
            .send()
            .await
            .unwrap();
        assert_eq!(refused.status(), 404);
        answering.write_all(body.as_bytes()).await.unwrap();
        let mut reply = Vec::new();
        answering.read_to_end(&mut reply).await.unwrap();
        assert!(reply.starts_with(b"HTTP/1.1 200 OK\r\n"));
        assert_eq!(waiting.await.unwrap(), Ok(Answer::Created(key)));
    }

    #[tokio::test]
    async fn the_status_source_reads_a_node_over_loopback() {
        use crate::shell::entities::Session;
        use noded_client::wire::{NODE_CONTRACT, Status};
        let status = Status {
            network: "loopback".into(),
            time: 1,
            block_time_ms: 2,
            epoch_length: 3,
            height: 42,
            tip: [4; 32],
            root: abi::Root([5; 32]),
            epoch: 6,
            identity: vec![7],
            contract: NODE_CONTRACT,
            genesis: [8; 32],
            roles: crate::backend::test_roles(),
        };
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let served = abi::encode(&status);
        let (asked, mut paths) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (method, path, _) = read_request(&mut stream).await.unwrap();
                assert_eq!(method, "GET");
                let (status, body): (&str, &[u8]) = match path.as_str() {
                    "/v1/status" => ("200 OK", &served),
                    _ => ("404 Not Found", b"nothing here"),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/octet-stream\r\n\
                     Content-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all(head.as_bytes()).await.unwrap();
                stream.write_all(body).await.unwrap();
                stream.flush().await.unwrap();
                asked.send(path).unwrap();
            }
        });
        let source = Session::status_source(&origin);
        assert_eq!(source().await.unwrap(), status);
        assert_eq!(paths.recv().await.unwrap(), "/v1/status");
        let gone = Session::status_source("http://127.0.0.1:1");
        assert!(
            gone()
                .await
                .unwrap_err()
                .to_string()
                .contains("error sending request")
        );
    }
}
