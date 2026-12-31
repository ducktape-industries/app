//! The node's transport in a process: reqwest, with no redirect followed (a redirect would carry a
//! signed frame on to another host, so it is the answer), and tokio-tungstenite for its sockets, over
//! its address or the way the shell opens for its base in this process (`crate::ways`, hyper's client).
//! Every answer is asked for in brotli and read as the bytes it was before, whichever of them brought it.

use crate::endpoint::{address_now, has_address, host_of, is_on_this_computer};
use crate::ways::{At, Carried, Held, Opener, Route};
use crate::wire::READ_HEADER;
use crate::words::{Told, own, told};
use crate::{Error, Result, refusal};
use async_compression::tokio::bufread::BrotliDecoder;
use bytes::{Bytes, BytesMut};
use ducktape_locale::Phrase;
use futures::channel::mpsc;
use futures::{Stream, StreamExt as _, TryStreamExt as _};
use hyper_util::client::legacy::Client as WayClient;
use hyper_util::client::legacy::connect::{Connected, Connection};
use hyper_util::rt::{TokioExecutor, TokioIo};
use live_wire::{IDLE, KEEP_ALIVE};
use reqwest::header::{ACCEPT_ENCODING, CONTENT_ENCODING};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
use tokio_tungstenite::tungstenite::handshake::client::Request;
use tokio_tungstenite::tungstenite::http::{HeaderValue, Uri};
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};
use tokio_tungstenite::{Connector, MaybeTlsStream};
use tokio_util::io::{ReaderStream, StreamReader};

const CODING: &str = "br";
const HTTP2_DEFAULT_FRAME: usize = 1 << 14;

pub(crate) const SOCKET_TAKES_HEADERS: bool = true;

/// The way to a node, told gone. A connection nothing answers on does not say so by itself, so whoever
/// learned it from its own tells it for all of them.
#[derive(Default)]
pub(crate) struct Lost(watch::Sender<()>);

impl Lost {
    pub(crate) fn tell(&self) {
        self.0.send_replace(());
    }

    pub(crate) fn next(&self) -> impl Future<Output = ()> + Send + use<> {
        let mut told = self.0.subscribe();
        async move {
            if told.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
}

#[cfg(feature = "test-support")]
type Asked = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub(crate) struct Net {
    address: Arc<Mutex<reqwest::Client>>,
    lost: Arc<Lost>,
    routed: Arc<Routed>,
    #[cfg(feature = "test-support")]
    unanswered: Option<Asked>,
}

struct Routed {
    deadlines: Option<(Duration, Duration)>,
    base: Option<String>,
    way: Mutex<Option<Way>>,
}

#[derive(Clone)]
struct Way {
    held: Held,
    client: WayClient<Opening, reqwest::Body>,
}

impl Net {
    pub(crate) fn new(deadlines: Option<(Duration, Duration)>) -> Self {
        Self {
            address: Arc::new(Mutex::new(client(reqwest::Client::builder(), deadlines))),
            lost: Arc::default(),
            routed: Arc::new(Routed {
                deadlines,
                base: None,
                way: Mutex::default(),
            }),
            #[cfg(feature = "test-support")]
            unanswered: None,
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn unanswered(self, asked: Asked) -> Self {
        Self {
            unanswered: Some(asked),
            ..self
        }
    }

    pub(crate) fn told_by(self, lost: &Arc<Lost>) -> Self {
        Self {
            lost: lost.clone(),
            ..self
        }
    }

    pub(crate) fn by(self, base: &str) -> Self {
        Self {
            routed: Arc::new(Routed {
                deadlines: self.routed.deadlines,
                base: Some(base.trim_end_matches('/').to_owned()),
                way: Mutex::default(),
            }),
            ..self
        }
    }

    fn address(&self) -> reqwest::Client {
        let kept = self.address.lock();
        kept.expect("a client lock is never poisoned").clone()
    }

    /// Lets go of the connections kept to the address and over a way: what is under way ends on its
    /// own, and what is asked from here on goes over one opened since.
    pub(crate) fn connects_anew(&self) {
        let anew = client(reqwest::Client::builder(), self.routed.deadlines);
        *(self.address.lock()).expect("a client lock is never poisoned") = anew;
        *(self.routed.way.lock()).expect("a way lock is never poisoned") = None;
    }

    pub(crate) async fn get(&self, url: &str) -> Result<Answer> {
        self.get_with(url, &[]).await
    }

    pub(crate) async fn get_with(&self, url: &str, headers: &[(String, String)]) -> Result<Answer> {
        self.read(url, |client, url| carrying(client.get(url), headers))
            .await
    }

    /// A read whose ask is a body, asked again as every read is ([`Net::read`]).
    pub(crate) async fn read_with(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: Vec<u8>,
    ) -> Result<Answer> {
        let body = Bytes::from(body);
        self.read(url, |client, url| {
            carrying(client.post(url), headers).body(body.clone())
        })
        .await
    }

    pub(crate) async fn post(&self, url: &str, body: Vec<u8>) -> Result<Answer> {
        self.post_with(url, &[], body).await
    }

    pub(crate) async fn post_with(
        &self,
        url: &str,
        headers: &[(String, String)],
        body: Vec<u8>,
    ) -> Result<Answer> {
        self.sent(url, |client, url| {
            carrying(client.post(url), headers).body(body)
        })
        .await
    }

    pub(crate) async fn post_stream(
        &self,
        url: &str,
        body: impl Stream<Item = std::io::Result<Vec<u8>>> + Send + 'static,
    ) -> Result<Answer> {
        self.sent(url, |client, url| {
            client.post(url).body(reqwest::Body::wrap_stream(body))
        })
        .await
    }

    pub(crate) async fn socket_kept(
        &self,
        url: &str,
        pass: Option<&str>,
    ) -> Result<rt::BoxStream<'static, Result<Vec<u8>>>> {
        let sends_nothing = futures::stream::pending::<Message>();
        let (socket, _) = self.kept(url, pass, sends_nothing).await?;
        Ok(socket)
    }

    pub(crate) async fn duplex(&self, url: &str, pass: Option<&str>) -> Result<super::Duplex> {
        let (sender, sending) = mpsc::unbounded::<Vec<u8>>();
        let (socket, _) = self.kept(url, pass, sending.map(Message::Binary)).await?;
        Ok((sender, socket))
    }

    pub(crate) async fn duplex_that_leaves(
        &self,
        url: &str,
    ) -> Result<(super::Duplex, super::Leaves)> {
        let (sender, sending) = mpsc::unbounded::<Vec<u8>>();
        let (socket, leaves) = self.kept(url, None, sending.map(Message::Binary)).await?;
        Ok(((sender, socket), leaves))
    }

    /// Sends what changes nothing at the node, and so may be sent twice: still unanswered where it went once that is
    /// to be left ([`Went::leaves`]), it is sent again where the node is reached now.
    async fn read(
        &self,
        url: &str,
        request: impl Fn(&reqwest::Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<Answer> {
        loop {
            let way = self.over(url).await?;
            let mut leaves = leaves(self.went(url, way.as_ref()).as_ref());
            tokio::select! {
                biased;
                Some(()) = leaves.next() => {}
                answer = self.sent_over(way, url, &request) => return answer,
            }
        }
    }

    async fn sent(
        &self,
        url: &str,
        request: impl FnOnce(&reqwest::Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<Answer> {
        let way = self.over(url).await?;
        self.sent_over(way, url, request).await
    }

    async fn sent_over(
        &self,
        way: Option<Way>,
        url: &str,
        request: impl FnOnce(&reqwest::Client, &str) -> reqwest::RequestBuilder,
    ) -> Result<Answer> {
        let asked = |url: &str| request(&self.address(), url).header(ACCEPT_ENCODING, CODING);
        let sent = match &way {
            Some(way) => way.send(asked(&plain_scheme(url))).await,
            None => asked(&self.addressed(url))
                .send()
                .await
                .map_err(Error::from),
        };
        match sent {
            Ok(answer) => Ok(Answer(answer)),
            Err(error) => {
                let is_elsewhere = !is_on_this_computer(url);
                let error = match error {
                    Error::Unreachable(why) if is_elsewhere && is_offline() => Error::Offline(why),
                    error => error,
                };
                let unconnected = matches!(error, Error::Offline(_) | Error::Unreachable(_));
                match &way {
                    Some(way) => way.held.doubts(Route::Way),
                    None if unconnected => self.doubts_address(url),
                    None => {}
                }
                Err(error)
            }
        }
    }

    /// A socket leaves where it goes while it opens as it does once it stands ([`Settled::leaves`]).
    pub(crate) async fn socket(
        &self,
        url: &str,
        pass: Option<&str>,
        config: Option<WebSocketConfig>,
        unsent: Option<usize>,
    ) -> Result<(Socket, Settled)> {
        self.doubts_address(url);
        loop {
            let way = self.over(url).await?;
            let mut settled = Settled::by(self.went(url, way.as_ref()));
            tokio::select! {
                biased;
                Some(()) = settled.leaves.next() => {}
                socket = self.opened(way, url, pass, config, unsent) => return Ok((socket?, settled)),
            }
        }
    }

    async fn opened(
        &self,
        way: Option<Way>,
        url: &str,
        pass: Option<&str>,
        config: Option<WebSocketConfig>,
        unsent: Option<usize>,
    ) -> Result<Socket> {
        let (socket, _) = match way {
            Some(way) => {
                let request = opening(&plain_scheme(url), pass)?;
                let stream = way.held.opener.open().await;
                let stream = stream.map_err(|error| not_opened(WsError::Io(error)))?;
                let stream = MaybeTlsStream::Plain(stream);
                tokio_tungstenite::client_async_with_config(request, stream, config).await
            }
            None => {
                let request = opening(&self.addressed(url), pass)?;
                let stream = reached(request.uri()).await?;
                if let Some(bytes) = unsent {
                    rt::net::unsent_at_most(&stream, bytes);
                }
                let stream = rt::net::ending_with_its_address(stream);
                let stream: Box<dyn Carried> = Box::new(stream);
                let tls = Some(Connector::Rustls(rt::tls::client()));
                tokio_tungstenite::client_async_tls_with_config(request, stream, config, tls).await
            }
        }
        .map_err(not_opened)?;
        Ok(socket)
    }

    async fn kept(
        &self,
        url: &str,
        pass: Option<&str>,
        outgoing: impl Stream<Item = Message> + Send + 'static,
    ) -> Result<(rt::BoxStream<'static, Result<Vec<u8>>>, super::Leaves)> {
        let gone = Box::pin(self.lost.next());
        let (socket, mut settled) = self.socket(url, pass, Some(unbounded()), None).await?;
        let leaves = settled.leaves();
        let (sink, read) = socket.split();
        let mut socket = kept(Box::pin(sink), read.boxed(), outgoing).take_until(gone);
        let socket = futures::stream::poll_fn(move |cx| {
            let heard = socket.poll_next_unpin(cx);
            if matches!(heard, Poll::Ready(None | Some(Err(_)))) {
                settled.unsettle();
            }
            heard
        });
        Ok((Box::pin(socket), leaves))
    }

    async fn over(&self, url: &str) -> Result<Option<Way>> {
        #[cfg(feature = "test-support")]
        if let Some(asked) = &self.unanswered {
            asked(url);
            std::future::pending::<()>().await;
        }
        let base = self.routed.base.as_deref().filter(|base| under(base, url));
        let Some((base, way)) = base.and_then(|base| Some((base, self.way_of(base)?))) else {
            return Ok(None);
        };
        if !has_address(base) {
            return Ok(Some(way));
        }
        let address = self.address();
        let route = match way.held.route() {
            Route::Undecided => tokio::select! {
                route = raced(&address, base, &way) => route?,
                () = way.held.taken(Route::Way) => Route::Way,
            },
            settled => settled,
        };
        Ok((route == Route::Way).then_some(way))
    }

    fn way_of(&self, base: &str) -> Option<Way> {
        let held = crate::ways::of(base)?;
        let mut kept = self
            .routed
            .way
            .lock()
            .expect("a way lock is never poisoned");
        if let Some(way) = kept.as_ref().filter(|way| way.held.same(&held)) {
            return Some(way.clone());
        }
        let way = Way::over(held, self.routed.deadlines);
        *kept = Some(way.clone());
        Some(way)
    }

    fn went(&self, url: &str, way: Option<&Way>) -> Option<Went> {
        let base = self.routed.base.as_deref().filter(|base| under(base, url));
        match way {
            Some(way) => Some(Went::Over(way.held.clone())),
            None => base.map(|base| Went::ToTheAddress(base.to_owned())),
        }
    }

    /// `url` where its node answers now ([`address_now`]).
    fn addressed(&self, url: &str) -> String {
        let base = self.routed.base.as_deref();
        let moved = base.and_then(|base| {
            let (path, address) = (path_under(base, url)?, address_now(base));
            (address != base).then(|| at_a_node_here(&address, path, url))
        });
        moved.unwrap_or_else(|| url.to_owned())
    }

    pub(crate) fn doubts_address(&self, url: &str) {
        if let Some(base) = self.routed.base.as_deref().filter(|base| under(base, url)) {
            crate::ways::doubts_address(base);
        }
    }
}

/// Has the way `held` for `base` carry it from each time its link stands and the node answers over it, however
/// much sooner the address answers: what stands before a node can go on taking connections there and hang.
pub(crate) async fn takes_over(base: String, held: Held) {
    let way = Way::over(held.clone(), None);
    let taking = async {
        loop {
            held.opener.links(true).await;
            // Asked for before the node is: it is of the link that stands now, whatever stands by the time of the answer.
            let mut fell = held.opener.links(false);
            let answers = tokio::select! {
                answers = way.answers(&base) => answers,
                () = &mut fell => continue,
            };
            if !answers {
                fell.await;
                continue;
            }
            held.took(Route::Way);
            tokio::select! {
                () = &mut fell => held.doubts(Route::Way),
                () = held.taken(Route::Address) => {}
            }
        }
    };
    tokio::select! {
        () = crate::ways::followed(&base, &held) => {}
        () = taking => {}
    }
}

pub type Socket = tokio_tungstenite::WebSocketStream<MaybeTlsStream<Box<dyn Carried>>>;

/// The route a socket settled as it opened: raced anew once this is dropped, unless another was taken since.
pub struct Settled {
    went: Option<Went>,
    leaves: super::Leaves,
}

/// What a request or a socket went to its node by.
enum Went {
    ToTheAddress(String),
    Over(Held),
}

impl Went {
    /// An item each time what went by it is to go again: at an address, once a way carries its node, and over a way,
    /// once its link fell. Each is told once a link, so what goes nowhere else is left where it is until the next.
    fn leaves(&self) -> super::Leaves {
        match self {
            Went::ToTheAddress(base) => {
                let left_for = (base.clone(), None::<Held>);
                Box::pin(futures::stream::unfold(
                    left_for,
                    |(base, before)| async move {
                        if let Some(before) = before {
                            before.opener.links(false).await;
                        }
                        let way = crate::ways::carrying(&base).await;
                        Some(((), (base, Some(way))))
                    },
                ))
            }
            Went::Over(way) => Box::pin(futures::stream::unfold(way.clone(), |way| async move {
                way.opener.links(true).await;
                way.opener.links(false).await;
                way.doubts(Route::Way);
                Some(((), way))
            })),
        }
    }
}

fn leaves(went: Option<&Went>) -> super::Leaves {
    match went {
        Some(went) => went.leaves(),
        None => Box::pin(futures::stream::pending()),
    }
}

impl Settled {
    fn by(went: Option<Went>) -> Settled {
        let leaves = leaves(went.as_ref());
        Settled { went, leaves }
    }

    fn unsettle(&mut self) {
        match self.went.take() {
            Some(Went::Over(held)) => held.doubts(Route::Way),
            Some(Went::ToTheAddress(base)) => crate::ways::doubts_address(&base),
            None => {}
        }
    }

    /// An item each time this socket is to be opened again ([`Went::leaves`]), told to whoever asks first.
    pub fn leaves(&mut self) -> rt::BoxStream<'static, ()> {
        std::mem::replace(&mut self.leaves, leaves(None))
    }
}

impl Drop for Settled {
    fn drop(&mut self) {
        self.unsettle();
    }
}

/// As many as a browser keeps to one host; one that speaks HTTP/2 is asked everything over one.
const KEPT_AT_REST_OVER_HTTP1: usize = 6;

/// Keeps its connections however long they rest. One that speaks HTTP/2 is pinged, as a live connection is,
/// so no proxy on the way takes it for idle, and is given up once nothing comes back on it.
fn client(
    builder: reqwest::ClientBuilder,
    deadlines: Option<(Duration, Duration)>,
) -> reqwest::Client {
    let builder = builder
        .redirect(reqwest::redirect::Policy::none())
        .pool_idle_timeout(None::<Duration>)
        .pool_max_idle_per_host(KEPT_AT_REST_OVER_HTTP1)
        .http2_keep_alive_interval(KEEP_ALIVE)
        .http2_keep_alive_timeout(IDLE - KEEP_ALIVE)
        .http2_keep_alive_while_idle(true);
    let builder = match deadlines {
        Some((connect, idle)) => builder.connect_timeout(connect).read_timeout(idle),
        None => builder,
    };
    builder.build().expect("the HTTP client")
}

fn opening(url: &str, pass: Option<&str>) -> Result<Request> {
    let mut request = url.into_client_request().map_err(not_opened)?;
    if let Some(pass) = pass {
        let pass = HeaderValue::from_str(pass).map_err(|error| not_opened(error.into()))?;
        request.headers_mut().insert(READ_HEADER, pass);
    }
    Ok(request)
}

fn under(base: &str, url: &str) -> bool {
    path_under(base, url).is_some()
}

fn path_under<'a>(base: &str, url: &'a str) -> Option<&'a str> {
    let path = host_of(url).strip_prefix(host_of(base))?;
    (path.is_empty() || path.starts_with('/')).then_some(path)
}

/// `path` at `address`, where a node speaks no TLS, by the protocol `url` is asked by.
fn at_a_node_here(address: &str, path: &str, url: &str) -> String {
    let is_a_socket = url.starts_with("ws");
    let scheme = if is_a_socket { "ws" } else { "http" };
    format!("{scheme}://{}{path}", host_of(address))
}

fn plain_scheme(url: &str) -> String {
    match url.split_once("://") {
        Some(("https", rest)) => format!("http://{rest}"),
        Some(("wss", rest)) => format!("ws://{rest}"),
        _ => url.to_owned(),
    }
}

enum AtTheAddress {
    TheNode,
    AnythingElse,
    Nothing,
}

async fn at_the_address(address: &reqwest::Client, status: &str, at: At) -> AtTheAddress {
    if at == At::Nowhere {
        return AtTheAddress::Nothing;
    }
    let answered = async { address.get(status).send().await?.bytes().await };
    let Ok(body) = answered.await else {
        return AtTheAddress::Nothing;
    };
    match at.is(&body) {
        true => AtTheAddress::TheNode,
        false => AtTheAddress::AnythingElse,
    }
}

async fn raced(address: &reqwest::Client, base: &str, way: &Way) -> Result<Route> {
    let there = address_now(base);
    let status_there = format!("{there}{}", crate::wire::route::STATUS);
    let by_address = Box::pin(at_the_address(address, &status_there, way.held.at));
    let by_way = Box::pin(way.answers(base));
    let (at_the_address, way_answered) = match futures::future::select(by_address, by_way).await {
        futures::future::Either::Left((AtTheAddress::TheNode, _)) => (AtTheAddress::TheNode, false),
        futures::future::Either::Left((other, by_way)) => (other, by_way.await),
        futures::future::Either::Right((true, _)) => (AtTheAddress::Nothing, true),
        futures::future::Either::Right((false, by_address)) => (by_address.await, false),
    };
    let route = match (at_the_address, way_answered) {
        (_, true) => Route::Way,
        (AtTheAddress::TheNode, false) => Route::Address,
        (AtTheAddress::Nothing, false) => Route::Undecided,
        (AtTheAddress::AnythingElse, false) => {
            return Err(Error::Unreachable(phrase!(
                what_answers_at_base_is,
                base = there
            )));
        }
    };
    way.held.took(route);
    Ok(route)
}

const TCP_KEEPALIVE_IDLE_AND_INTERVAL: Duration = Duration::from_secs(45);

async fn reached(uri: &Uri) -> Result<tokio::net::TcpStream> {
    let host = uri
        .host()
        .ok_or_else(|| Error::Transport(phrase!(uri_names_no_host, uri)))?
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

type Sink = std::pin::Pin<Box<dyn futures::Sink<Message, Error = WsError> + Send>>;
type Read = futures::stream::BoxStream<'static, std::result::Result<Message, WsError>>;

fn kept(
    sink: Sink,
    read: Read,
    outgoing: impl Stream<Item = Message> + Send + 'static,
) -> rt::BoxStream<'static, Result<Vec<u8>>> {
    let sent = outgoing
        .chain(futures::stream::pending())
        .map(Ok)
        .forward(sink);
    let failed = futures::stream::once(sent).filter_map(|sent| {
        let failed = sent.err().map(|error| Error::Transport(own(error)));
        futures::future::ready(failed.map(|error| Some(Err(error))))
    });
    let heard = binaries(read)
        .map(Some)
        .chain(futures::stream::once(futures::future::ready(None)));
    let socket =
        futures::stream::select(heard, failed).scan((), |_, item| futures::future::ready(item));
    Box::pin(socket)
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
                Err(error) => return Some((Err(Error::Transport(own(error))), None)),
            }
        }
    })
}

pub(crate) struct Answer(reqwest::Response);

impl Answer {
    pub(crate) fn status(&self) -> u16 {
        self.0.status().as_u16()
    }

    pub(crate) fn plain(&self) -> bool {
        plain(self.0.headers())
    }

    pub(crate) fn header(&self, name: &str) -> Option<String> {
        let value = self.0.headers().get(name)?;
        value.to_str().ok().map(str::to_owned)
    }

    pub(crate) async fn bytes(self) -> Result<Bytes> {
        let mut pieces = self.pieces();
        let mut whole = BytesMut::new();
        while let Some(piece) = pieces.next().await {
            whole.extend_from_slice(&piece?);
        }
        Ok(whole.freeze())
    }

    pub(crate) fn pieces(self) -> rt::BoxStream<'static, Result<Bytes>> {
        let coding = self.0.headers().get(CONTENT_ENCODING).cloned();
        let pieces = self.0.bytes_stream();
        match coding {
            None => Box::pin(pieces.map_err(Error::from)),
            Some(coding) if coding == CODING => Box::pin(decoded(pieces)),
            Some(coding) => {
                let unread = Err(Error::Transport(phrase!(
                    answer_came_in_coding_coding,
                    coding = format_args!("{:?}", coding)
                )));
                Box::pin(futures::stream::once(std::future::ready(unread)))
            }
        }
    }
}

fn decoded(
    pieces: impl Stream<Item = reqwest::Result<Bytes>> + Send + 'static,
) -> impl Stream<Item = Result<Bytes>> + Send {
    let coded = StreamReader::new(pieces.map_err(io::Error::other));
    let mut decoder = BrotliDecoder::new(coded);
    decoder.multiple_members(true);
    ReaderStream::with_capacity(decoder, HTTP2_DEFAULT_FRAME)
        .map_err(|error| Error::Transport(own(with_causes(&error))))
}

fn plain(headers: &reqwest::header::HeaderMap) -> bool {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/plain"))
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        match (error.is_connect(), error.is_timeout()) {
            (true, true) => Error::Unreachable(late()),
            (true, false) => Error::Unreachable(own(error)),
            (false, true) => Error::Transport(late()),
            (false, false) => Error::Transport(own(with_causes(&error))),
        }
    }
}

fn late() -> Phrase {
    phrase!(it_did_not_answer_in)
}

fn too_late() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, Told(late()))
}

/// Whether this device has no way out to the internet. A lookup or a computer that fails says nothing of that, since
/// either does while the device is online.
pub fn is_offline() -> bool {
    let out: [(IpAddr, IpAddr); 2] = [
        (
            Ipv4Addr::UNSPECIFIED.into(),
            Ipv4Addr::new(1, 1, 1, 1).into(),
        ),
        (
            Ipv6Addr::UNSPECIFIED.into(),
            Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111).into(),
        ),
    ];
    !out.into_iter().any(|(from, to)| is_routed(from, to))
}

/// Whether the system finds a way to `to` from an address others could answer. It looks as a datagram socket is
/// connected, and nothing is sent.
fn is_routed(from: IpAddr, to: IpAddr) -> bool {
    let connected = std::net::UdpSocket::bind((from, 0)).and_then(|socket| {
        socket.connect((to, 443))?;
        socket.local_addr()
    });
    connected.is_ok_and(|at| match at.ip() {
        IpAddr::V4(ip) => !(ip.is_unspecified() | ip.is_loopback() | ip.is_link_local()),
        IpAddr::V6(ip) => !(ip.is_unspecified() | ip.is_loopback() | ip.is_unicast_link_local()),
    })
}

fn with_causes(error: &(dyn std::error::Error + 'static)) -> String {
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

impl Way {
    fn over(held: Held, deadlines: Option<(Duration, Duration)>) -> Way {
        let opening = Opening {
            opener: held.opener.clone(),
            deadlines,
        };
        Way {
            client: WayClient::builder(TokioExecutor::new()).build(opening),
            held,
        }
    }

    /// Whether the node answers over it, whatever it says.
    async fn answers(&self, base: &str) -> bool {
        let status = plain_scheme(&format!("{base}{}", crate::wire::route::STATUS));
        let Ok(asked) = http::Request::get(status).body(reqwest::Body::from("")) else {
            return false;
        };
        self.client.request(asked).await.is_ok()
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let request = http::Request::<reqwest::Body>::try_from(request.build()?)?;
        let answer = self.client.request(request).await.map_err(way_failed)?;
        Ok(reqwest::Response::from(answer.map(reqwest::Body::wrap)))
    }
}

fn carrying(
    request: reqwest::RequestBuilder,
    headers: &[(String, String)],
) -> reqwest::RequestBuilder {
    headers.iter().fold(request, |request, (name, value)| {
        request.header(name.as_str(), value.as_str())
    })
}

fn way_failed(error: hyper_util::client::legacy::Error) -> Error {
    let said = told(&error).unwrap_or_else(|| own(with_causes(&error)));
    match error.is_connect() {
        true => Error::Unreachable(said),
        false => Error::Transport(said),
    }
}

#[derive(Clone)]
struct Opening {
    opener: Arc<dyn Opener>,
    deadlines: Option<(Duration, Duration)>,
}

impl tower_service::Service<http::Uri> for Opening {
    type Response = TokioIo<Carrying>;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<TokioIo<Carrying>>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, _: http::Uri) -> Self::Future {
        let opened = self.opener.open();
        let deadlines = self.deadlines;
        Box::pin(async move {
            let stream = match deadlines {
                Some((connect, _)) => tokio::time::timeout(connect, opened)
                    .await
                    .map_err(|_| too_late())??,
                None => opened.await?,
            };
            let idle = deadlines.map(|(_, idle)| (idle, Box::pin(tokio::time::sleep(idle))));
            Ok(TokioIo::new(Carrying { stream, idle }))
        })
    }
}

struct Carrying {
    stream: Box<dyn Carried>,
    idle: Option<(Duration, Pin<Box<tokio::time::Sleep>>)>,
}

impl Carrying {
    fn heard(&mut self) {
        if let Some((idle, deadline)) = &mut self.idle {
            deadline.as_mut().reset(tokio::time::Instant::now() + *idle);
        }
    }

    fn idled<T>(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<T>> {
        let Some((_, deadline)) = &mut self.idle else {
            return Poll::Pending;
        };
        match deadline.as_mut().poll(cx) {
            Poll::Ready(()) => Poll::Ready(Err(too_late())),
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Connection for Carrying {
    fn connected(&self) -> Connected {
        Connected::new()
    }
}

impl AsyncRead for Carrying {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        match Pin::new(&mut this.stream).poll_read(cx, buf) {
            Poll::Ready(read) => {
                this.heard();
                Poll::Ready(read)
            }
            Poll::Pending => this.idled(cx),
        }
    }
}

impl AsyncWrite for Carrying {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        match Pin::new(&mut this.stream).poll_write(cx, buf) {
            Poll::Ready(written) => {
                this.heard();
                Poll::Ready(written)
            }
            Poll::Pending => this.idled(cx),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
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
        error => Error::Transport(own(error)),
    }
}

#[cfg(test)]
mod tests;
