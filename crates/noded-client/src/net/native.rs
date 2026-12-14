//! The node's transport in a process: reqwest, with no redirect followed (a redirect would carry a
//! signed frame on to another host, so it is the answer), and tokio-tungstenite for the node's
//! sockets, on the TLS `rt::tls` decides and a TCP connection the OS keeps alive.

use crate::{Error, Result, refusal};
use bytes::Bytes;
use futures::channel::mpsc;
use futures::{Stream, StreamExt as _};
use std::time::Duration;
use tokio_tungstenite::Connector;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::http::Uri;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

#[derive(Clone)]
pub(crate) struct Net(reqwest::Client);

impl Net {
    pub(crate) fn new(deadlines: Option<(Duration, Duration)>) -> Self {
        let builder = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none());
        let builder = match deadlines {
            Some((connect, idle)) => builder.connect_timeout(connect).read_timeout(idle),
            None => builder,
        };
        Self(builder.build().expect("the HTTP client"))
    }

    pub(crate) async fn get(&self, url: &str) -> Result<Answer> {
        Ok(Answer(self.0.get(url).send().await?))
    }

    pub(crate) async fn get_with(&self, url: &str, headers: &[(String, String)]) -> Result<Answer> {
        let mut request = self.0.get(url);
        for (name, value) in headers {
            request = request.header(name.as_str(), value.as_str());
        }
        Ok(Answer(request.send().await?))
    }

    pub(crate) async fn post(&self, url: &str, body: Vec<u8>) -> Result<Answer> {
        Ok(Answer(self.0.post(url).body(body).send().await?))
    }

    pub(crate) async fn post_text(&self, url: &str, kind: &str, text: String) -> Result<Answer> {
        let request = self.0.post(url).header("content-type", kind);
        Ok(Answer(request.body(text).send().await?))
    }

    pub(crate) async fn post_stream(
        &self,
        url: &str,
        body: impl Stream<Item = std::io::Result<Vec<u8>>> + Send + 'static,
    ) -> Result<Answer> {
        let request = self.0.post(url).body(reqwest::Body::wrap_stream(body));
        Ok(Answer(request.send().await?))
    }

    pub(crate) async fn socket_kept(
        &self,
        url: &str,
    ) -> Result<rt::BoxStream<'static, Result<Vec<u8>>>> {
        kept(url, futures::stream::pending::<Message>()).await
    }

    pub(crate) async fn duplex(&self, url: &str) -> Result<super::Duplex> {
        let (sender, sending) = mpsc::unbounded::<Vec<u8>>();
        let socket = kept(url, sending.map(Message::Binary)).await?;
        Ok((sender, socket))
    }
}

const TCP_KEEPALIVE_IDLE_AND_INTERVAL: Duration = Duration::from_secs(45);

async fn reached(uri: &Uri) -> Result<tokio::net::TcpStream> {
    let host = uri
        .host()
        .ok_or_else(|| Error::Transport(format!("{uri} names no host")))?
        .trim_start_matches('[')
        .trim_end_matches(']');
    let default_port = match uri.scheme_str() {
        Some("wss") => 443,
        _ => 80,
    };
    let port = uri.port_u16().unwrap_or(default_port);
    let stream = tokio::net::TcpStream::connect((host, port))
        .await
        .map_err(|error| not_opened(WsError::Io(error)))?;
    let keepalive = socket2::TcpKeepalive::new()
        .with_time(TCP_KEEPALIVE_IDLE_AND_INTERVAL)
        .with_interval(TCP_KEEPALIVE_IDLE_AND_INTERVAL);
    socket2::SockRef::from(&stream)
        .set_tcp_keepalive(&keepalive)
        .map_err(|error| not_opened(WsError::Io(error)))?;
    Ok(stream)
}

async fn kept(
    url: &str,
    outgoing: impl Stream<Item = Message> + Send + 'static,
) -> Result<rt::BoxStream<'static, Result<Vec<u8>>>> {
    let request = url.into_client_request().map_err(not_opened)?;
    let stream = reached(request.uri()).await?;
    let config = Some(unbounded());
    let tls = Some(Connector::Rustls(rt::tls::client()));
    let (socket, _) = tokio_tungstenite::client_async_tls_with_config(request, stream, config, tls)
        .await
        .map_err(not_opened)?;
    let (sink, read) = socket.split();
    let sent = outgoing
        .chain(futures::stream::pending())
        .map(Ok)
        .forward(sink);
    let failed = futures::stream::once(sent).filter_map(|sent| {
        let failed = sent.err().map(|error| Error::Transport(error.to_string()));
        futures::future::ready(failed.map(|error| Some(Err(error))))
    });
    let heard = binaries(read)
        .map(Some)
        .chain(futures::stream::once(futures::future::ready(None)));
    let socket =
        futures::stream::select(heard, failed).scan((), |_, item| futures::future::ready(item));
    Ok(Box::pin(socket))
}

fn binaries(
    read: impl Stream<Item = std::result::Result<Message, WsError>> + Send + Unpin + 'static,
) -> impl Stream<Item = Result<Vec<u8>>> + Send {
    futures::stream::unfold(Some(read), |read| async move {
        let mut read = read?;
        loop {
            match read.next().await? {
                Ok(Message::Binary(bytes)) => return Some((Ok(bytes), Some(read))),
                Ok(_) => {}
                Err(error) => return Some((Err(Error::Transport(error.to_string())), None)),
            }
        }
    })
}

pub(crate) struct Answer(reqwest::Response);

impl Answer {
    pub(crate) fn status(&self) -> u16 {
        self.0.status().as_u16()
    }

    pub(crate) fn said(&self) -> String {
        self.0.status().to_string()
    }

    pub(crate) fn plain(&self) -> bool {
        plain(self.0.headers())
    }

    pub(crate) async fn bytes(self) -> Result<Bytes> {
        Ok(self.0.bytes().await?)
    }

    pub(crate) fn pieces(self) -> rt::BoxStream<'static, Result<Bytes>> {
        Box::pin(
            self.0
                .bytes_stream()
                .map(|piece| piece.map_err(Error::from)),
        )
    }
}

fn plain(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/plain"))
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        match (error.is_connect(), no_way_out(&error)) {
            (true, true) => Error::Offline(error.to_string()),
            (true, false) => Error::Unreachable(error.to_string()),
            (false, _) => Error::Transport(with_causes(&error)),
        }
    }
}

fn no_way_out(error: &reqwest::Error) -> bool {
    use std::io::ErrorKind::{HostUnreachable, NetworkDown, NetworkUnreachable};
    let mut cause = std::error::Error::source(error);
    while let Some(inner) = cause {
        let unrouted = inner.downcast_ref::<std::io::Error>().is_some_and(|io| {
            matches!(
                io.kind(),
                NetworkUnreachable | NetworkDown | HostUnreachable
            )
        });
        let unresolved = inner.to_string() == "dns error";
        let found = unrouted || unresolved;
        if found {
            return true;
        }
        cause = inner.source();
    }
    false
}

fn with_causes(error: &reqwest::Error) -> String {
    let mut sentence = error.to_string();
    let mut cause = std::error::Error::source(error);
    while let Some(inner) = cause {
        let said = inner.to_string();
        let new = !said.is_empty() && !sentence.ends_with(&said);
        if new {
            sentence = format!("{sentence}: {said}");
        }
        cause = inner.source();
    }
    sentence
}

fn unbounded() -> WebSocketConfig {
    WebSocketConfig {
        max_message_size: None,
        max_frame_size: None,
        ..WebSocketConfig::default()
    }
}

fn not_opened(error: WsError) -> Error {
    match error {
        WsError::Http(answer) => {
            let body = answer.body().as_deref().unwrap_or_default();
            refusal(answer.status().as_u16(), plain(answer.headers()), body)
        }
        error => Error::Transport(error.to_string()),
    }
}

#[cfg(test)]
mod tests;
