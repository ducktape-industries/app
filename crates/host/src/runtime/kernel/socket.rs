//! `socket.open` and `socket.send`: a WebSocket from this device to a host the view's
//! manifest lists, opened once the person said yes to its hosts.
use std::collections::HashMap;
use std::path::PathBuf;

use futures::{Sink, SinkExt as _, Stream, StreamExt as _};
#[cfg(not(feature = "browser"))]
use tokio::io::{AsyncRead, AsyncWrite};
#[cfg(not(feature = "browser"))]
use tokio_tungstenite::WebSocketStream;
#[cfg(not(feature = "browser"))]
use tokio_tungstenite::tungstenite::Message;
#[cfg(not(feature = "browser"))]
use tokio_tungstenite::tungstenite::client::IntoClientRequest as _;
#[cfg(not(feature = "browser"))]
use tokio_tungstenite::tungstenite::http::HeaderValue;
#[cfg(not(feature = "browser"))]
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

use super::node::{Items, spawn_host_subscription, spawn_reply};
use super::*;
use crate::runtime::consent;

type Outgoing = (Vec<u8>, tokio::sync::oneshot::Sender<Answer>);
type Said = tokio::sync::mpsc::UnboundedReceiver<Outgoing>;

#[derive(Default)]
pub(in crate::runtime) struct Sockets(HashMap<u64, tokio::sync::mpsc::UnboundedSender<Outgoing>>);

impl Sockets {
    fn open(&mut self, socket: u64) -> Option<Said> {
        self.0.retain(|_, said| !said.is_closed());
        if self.0.contains_key(&socket) {
            return None;
        }
        let (said, outgoing) = tokio::sync::mpsc::unbounded_channel();
        self.0.insert(socket, said);
        Some(outgoing)
    }

    fn said(&self, socket: u64) -> Option<tokio::sync::mpsc::UnboundedSender<Outgoing>> {
        self.0
            .get(&socket)
            .filter(|said| !said.is_closed())
            .cloned()
    }
}

pub(super) fn open(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::SocketOpen>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if let Err(refused) = listed(&ask.url, &view.listing.hosts) {
        return view.reply(id, Err(refused));
    }
    if view.connection.chain.is_empty() {
        return view.refuse(id, refusal::NOT_CONNECTED, "not connected to a network");
    }
    let Some(outgoing) = view.sockets.open(ask.socket) else {
        let open = format!("this view has socket {} open already", ask.socket);
        return view.refuse(id, refusal::MALFORMED_REQUEST, open);
    };
    let metered = crate::perf::Key::View {
        program: view.program,
        instance: view.instance,
    };
    let asking = Asking {
        kept: approvals(&view.connection.chain, view.program),
        hosts: view.listing.hosts.clone(),
        pressed: view.take_activation(),
        waiting: consent::waiting(),
        program: view.program,
        instance: view.instance,
    };
    spawn_host_subscription(view, id, move |mut items| async move {
        if let Err(refused) = asking.yes().await {
            return items.last(refused);
        }
        if let Some(last) = carry(&ask, &mut items, outgoing, metered).await {
            items.end(last);
        }
    });
}

pub(super) fn send(view: &mut View, id: u64, payload: &[u8]) {
    let ask = match methods::decode::<methods::SocketSend>(payload) {
        Ok(ask) => ask,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let (tell, told) = tokio::sync::oneshot::channel();
    let handed = view
        .sockets
        .said(ask.socket)
        .is_some_and(|said| said.send((ask.body, tell)).is_ok());
    if !handed {
        let closed = format!("this view has no socket {} open", ask.socket);
        return view.refuse(id, refusal::MALFORMED_REQUEST, closed);
    }
    spawn_reply(view, id, async move {
        told.await
            .unwrap_or_else(|_| Err(host_fault("the socket closed before it took the message")))
    });
}

fn listed(url: &str, hosts: &[String]) -> Result<(), wire::Error> {
    let reaches = url::Url::parse(url).is_ok_and(|parsed| {
        parsed.scheme() == "wss"
            && parsed.username().is_empty()
            && parsed.password().is_none()
            && parsed.port().is_none()
            && parsed
                .host_str()
                .is_some_and(|host| hosts.iter().any(|listed| listed == host))
    });
    match reaches {
        true => Ok(()),
        false => Err(wire::Error::new(
            refusal::UNDECLARED_HOST,
            format!("`socket.open` reaches a wss:// url on a host the manifest lists, not {url}"),
        )),
    }
}

#[cfg(not(feature = "browser"))]
fn request(
    ask: &methods::SocketOpen,
) -> Result<tokio_tungstenite::tungstenite::handshake::client::Request, wire::Error> {
    let mut request = ask.url.as_str().into_client_request().map_err(malformed)?;
    if !ask.protocols.is_empty() {
        let offered = HeaderValue::from_str(&ask.protocols.join(", ")).map_err(malformed)?;
        request
            .headers_mut()
            .insert("sec-websocket-protocol", offered);
    }
    Ok(request)
}

fn approvals(chain: &str, program: &str) -> PathBuf {
    let sockets = crate::backend::dirs().config.join("sockets");
    crate::runtime::store::path(&sockets, chain, program)
}

async fn approved(path: PathBuf) -> Vec<String> {
    let kept = crate::disk::latest_or_set_aside(&path, methods::decode::<Vec<String>>);
    kept.await.ok().flatten().unwrap_or_default()
}

async fn approve(path: PathBuf, hosts: Vec<String>) -> std::io::Result<()> {
    let hosts = methods::encode(&hosts);
    let landing = crate::disk::change(&path, move |_| Ok(Some(hosts.clone())));
    landing.await.map(drop)
}

struct Asking {
    kept: PathBuf,
    hosts: Vec<String>,
    pressed: bool,
    waiting: &'static consent::Queue,
    program: &'static str,
    instance: u64,
}

impl Asking {
    async fn yes(self) -> Result<(), wire::Error> {
        let Asking {
            kept,
            hosts,
            pressed,
            waiting,
            program,
            instance,
        } = self;
        let read = kept.clone();
        let allowed = rt::task::blocking_on(move || approved(read))
            .await
            .unwrap_or_default();
        if !asks(&allowed, &hosts) {
            return Ok(());
        }
        if !pressed {
            return Err(wire::Error::new(
                refusal::NEEDS_GESTURE,
                "a program's first `socket.open` to these hosts asks the person, and needs a press or key",
            ));
        }
        let refused = |message: &str| wire::Error::new(refusal::CONSENT_REFUSED, message);
        let words = consent::connect(program, &hosts);
        let Some(mut told) = consent::queue_in(waiting, program, instance, words) else {
            return Err(refused(
                "another confirmation for this view is still waiting",
            ));
        };
        consent::moved();
        if told.answer().await != Some(true) {
            return Err(refused("the person did not allow the connection"));
        }
        rt::task::blocking_on(move || approve(kept, hosts))
            .await
            .map_err(host_fault)?
            .map_err(host_fault)
    }
}

fn asks(allowed: &[String], hosts: &[String]) -> bool {
    let mut allowed = allowed.to_vec();
    let mut hosts = hosts.to_vec();
    allowed.sort_unstable();
    allowed.dedup();
    hosts.sort_unstable();
    hosts.dedup();
    allowed != hosts
}

trait Out {
    fn item(&mut self, item: Answer) -> impl Future<Output = bool> + Send + '_;
}

impl Out for Items {
    fn item(&mut self, item: Answer) -> impl Future<Output = bool> + Send + '_ {
        self.send(item)
    }
}

fn said(item: &methods::SocketItem) -> Answer {
    Ok(methods::encode(item))
}

#[cfg(not(feature = "browser"))]
fn closed(frame: Option<CloseFrame<'_>>) -> methods::SocketItem {
    match frame {
        Some(frame) => methods::SocketItem::Closed {
            code: frame.code.into(),
            reason: frame.reason.into_owned(),
        },
        None => methods::SocketItem::Closed {
            code: 1005,
            reason: String::new(),
        },
    }
}

#[cfg(not(feature = "browser"))]
async fn carry<O: Out>(
    ask: &methods::SocketOpen,
    out: &mut O,
    outgoing: Said,
    metered: crate::perf::Key,
) -> Option<Answer> {
    let request = match request(ask) {
        Ok(request) => request,
        Err(refused) => return Some(Err(refused)),
    };
    let tls = Some(tokio_tungstenite::Connector::Rustls(rt::tls::client()));
    match tokio_tungstenite::connect_async_tls_with_config(request, None, false, tls).await {
        Ok((socket, response)) => {
            let protocol = response
                .headers()
                .get("sec-websocket-protocol")
                .and_then(|chosen| chosen.to_str().ok())
                .map(str::to_owned);
            relay_tungstenite(socket, out, protocol, outgoing, metered).await
        }
        Err(error) => Some(Err(host_fault(error))),
    }
}

#[cfg(not(feature = "browser"))]
async fn relay_tungstenite<S, O>(
    socket: WebSocketStream<S>,
    out: &mut O,
    protocol: Option<String>,
    outgoing: Said,
    metered: crate::perf::Key,
) -> Option<Answer>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
    O: Out,
{
    let (sink, stream) = socket.split();
    let sink = sink.with(|body: Vec<u8>| {
        std::future::ready(Ok::<_, tokio_tungstenite::tungstenite::Error>(
            Message::Binary(body),
        ))
    });
    let heard = stream.filter_map(|message| {
        std::future::ready(match message {
            Ok(Message::Binary(body)) => Some(Ok(methods::SocketItem::Binary(body))),
            Ok(Message::Text(text)) => Some(Ok(methods::SocketItem::Text(text))),
            Ok(Message::Close(frame)) => Some(Ok(closed(frame))),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
    });
    relay(sink, heard, out, protocol, outgoing, metered).await
}

#[cfg(feature = "browser")]
async fn carry<O: Out>(
    ask: &methods::SocketOpen,
    out: &mut O,
    outgoing: Said,
    metered: crate::perf::Key,
) -> Option<Answer> {
    let socket = match rt::socket::Socket::open(&ask.url, &ask.protocols).await {
        Ok(socket) => socket,
        Err(error) => return Some(Err(host_fault(error))),
    };
    let protocol = socket.protocol();
    let sink = futures::sink::unfold(socket.sender(), |sender, body: Vec<u8>| async move {
        sender.send(&body).map(|()| sender)
    });
    let heard = socket.map(|heard| {
        Ok::<_, String>(match heard {
            rt::socket::Heard::Binary(body) => methods::SocketItem::Binary(body),
            rt::socket::Heard::Text(text) => methods::SocketItem::Text(text),
            rt::socket::Heard::Closed { code, reason } => {
                methods::SocketItem::Closed { code, reason }
            }
        })
    });
    relay(
        std::pin::pin!(sink),
        heard,
        out,
        protocol,
        outgoing,
        metered,
    )
    .await
}

async fn relay<K, H, F, O>(
    mut sink: K,
    mut heard: H,
    out: &mut O,
    protocol: Option<String>,
    mut outgoing: Said,
    metered: crate::perf::Key,
) -> Option<Answer>
where
    K: Sink<Vec<u8>> + Unpin,
    K::Error: std::fmt::Display,
    H: Stream<Item = Result<methods::SocketItem, F>> + Unpin,
    F: std::fmt::Display,
    O: Out,
{
    if !out
        .item(said(&methods::SocketItem::Opened { protocol }))
        .await
    {
        return None;
    }
    let heard = async {
        loop {
            let item = match heard.next().await {
                Some(Ok(closed @ methods::SocketItem::Closed { .. })) => {
                    return Some(said(&closed));
                }
                Some(Ok(item)) => item,
                Some(Err(error)) => return Some(Err(host_fault(error))),
                None => {
                    return Some(said(&methods::SocketItem::Closed {
                        code: 1006,
                        reason: String::new(),
                    }));
                }
            };
            crate::perf::count(metered, "socket.received_bytes", received_bytes(&item));
            if !out.item(said(&item)).await {
                return None;
            }
        }
    };
    let sent = async {
        while let Some((body, tell)) = outgoing.recv().await {
            crate::perf::count(metered, "socket.sent_bytes", body.len() as u64);
            let sent = sink.send(body).await;
            let _ = tell.send(sent.map(|()| methods::encode(&())).map_err(host_fault));
        }
        std::future::pending::<Option<Answer>>().await
    };
    futures::future::select(std::pin::pin!(heard), std::pin::pin!(sent))
        .await
        .factor_first()
        .0
}

fn received_bytes(item: &methods::SocketItem) -> u64 {
    match item {
        methods::SocketItem::Binary(body) => body.len() as u64,
        methods::SocketItem::Text(text) => text.len() as u64,
        methods::SocketItem::Opened { .. } | methods::SocketItem::Closed { .. } => 0,
    }
}

#[cfg(test)]
mod tests {
    use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

    use super::*;
    use futures::executor::block_on;

    struct Heard(tokio::sync::mpsc::UnboundedSender<Answer>);

    impl Out for Heard {
        fn item(&mut self, item: Answer) -> impl Future<Output = bool> + Send + '_ {
            let kept = self.0.send(item).is_ok();
            async move { kept }
        }
    }

    fn item(answer: Option<Answer>) -> methods::SocketItem {
        methods::decode(&answer.expect("an item").expect("not a refusal")).unwrap()
    }

    #[test]
    fn a_socket_reaches_only_a_listed_host_over_wss() {
        let hosts = vec!["venus.web.telegram.org".to_owned()];
        assert!(listed("wss://venus.web.telegram.org/apiws", &hosts).is_ok());
        assert!(listed("wss://VENUS.web.telegram.org/apiws", &hosts).is_ok());
        for refused in [
            "ws://venus.web.telegram.org/apiws",
            "https://venus.web.telegram.org/apiws",
            "wss://flora.web.telegram.org/apiws",
            "wss://venus.web.telegram.org:8443/apiws",
            "wss://someone@venus.web.telegram.org/apiws",
            "wss://venus.web.telegram.org.example/apiws",
            "venus.web.telegram.org",
            "",
        ] {
            let refusal = listed(refused, &hosts).unwrap_err();
            assert_eq!(refusal.code, refusal::UNDECLARED_HOST, "{refused}");
        }
        assert!(listed("wss://venus.web.telegram.org/apiws", &[]).is_err());
    }

    #[test]
    fn a_socket_is_open_once_and_again_once_it_closed() {
        let mut sockets = Sockets::default();
        let first = sockets.open(1).expect("opens");
        assert!(sockets.open(1).is_none(), "open twice");
        assert!(sockets.said(1).is_some());
        assert!(sockets.said(2).is_none());
        drop(first);
        assert!(sockets.said(1).is_none(), "a closed socket takes nothing");
        assert!(sockets.open(1).is_some(), "opens again once closed");
    }

    #[test]
    fn the_hosts_allowed_are_kept_on_the_device() {
        let folder = tempfile::tempdir().unwrap();
        let kept = crate::runtime::store::path(folder.path(), "duckpond#1", "telegram");
        assert!(block_on(approved(kept.clone())).is_empty());
        let hosts = vec![
            "venus.web.telegram.org".to_owned(),
            "flora.web.telegram.org".to_owned(),
        ];
        block_on(approve(kept.clone(), hosts.clone())).unwrap();
        assert_eq!(block_on(approved(kept.clone())), hosts);
        let other = crate::runtime::store::path(folder.path(), "duckpond#1", "chat");
        assert!(block_on(approved(other.clone())).is_empty());
    }

    #[test]
    fn a_changed_host_list_asks_again_and_the_old_yes_does_not_carry() {
        let hosts = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        let allowed = hosts(&["venus.web.telegram.org", "flora.web.telegram.org"]);
        assert!(!asks(
            &allowed,
            &hosts(&["flora.web.telegram.org", "venus.web.telegram.org"])
        ));
        assert!(asks(
            &allowed,
            &hosts(&[
                "venus.web.telegram.org",
                "flora.web.telegram.org",
                "pluto.web.telegram.org"
            ])
        ));
        assert!(asks(&allowed, &hosts(&["venus.web.telegram.org"])));
        assert!(asks(
            &allowed,
            &hosts(&["venus.web.telegram.org", "evil.example"])
        ));
        assert!(asks(&[], &hosts(&["venus.web.telegram.org"])));
        let folder = tempfile::tempdir().unwrap();
        let kept = crate::runtime::store::path(folder.path(), "duckpond#1", "telegram");
        block_on(approve(kept.clone(), allowed.clone())).unwrap();
        let changed = hosts(&["venus.web.telegram.org"]);
        block_on(approve(kept.clone(), changed.clone())).unwrap();
        assert_eq!(
            block_on(approved(kept.clone())),
            changed,
            "a yes to the new list replaces the old"
        );
    }

    #[test]
    fn the_card_names_the_program_and_every_host() {
        let hosts = vec![
            "venus.web.telegram.org".to_owned(),
            "flora.web.telegram.org".to_owned(),
        ];
        let words = consent::connect("telegram", &hosts);
        let id = words.id.clone().expect("the program's id");
        assert_eq!(&words.said[id], "telegram");
        assert_eq!(
            words.shown.as_deref(),
            Some("venus.web.telegram.org\nflora.web.telegram.org")
        );
        assert!(!words.described);
        assert!(
            words
                .card
                .facts
                .iter()
                .any(|fact| fact.value.contains("flora"))
        );
    }

    #[tokio::test]
    async fn a_socket_carries_both_ways_and_ends_with_the_servers_close() {
        let _counting = crate::perf::on_for_test();
        let metered = crate::perf::Key::View {
            program: "socket-tests-metered",
            instance: 3,
        };
        let (near, far) = tokio::io::duplex(1 << 16);
        let server = tokio::spawn(async move {
            let mut socket = tokio_tungstenite::accept_async(far).await.unwrap();
            socket.send(Message::Binary(vec![1, 2])).await.unwrap();
            let heard = socket.next().await.unwrap().unwrap();
            socket.send(Message::Text("ok".into())).await.unwrap();
            let bye = CloseFrame {
                code: CloseCode::Normal,
                reason: "bye".into(),
            };
            socket.close(Some(bye)).await.unwrap();
            heard
        });
        let (socket, _) =
            tokio_tungstenite::client_async("ws://venus.web.telegram.org/apiws", near)
                .await
                .unwrap();
        let (said, outgoing) = tokio::sync::mpsc::unbounded_channel();
        let (items, mut heard) = tokio::sync::mpsc::unbounded_channel();
        let relayed = tokio::spawn(async move {
            relay_tungstenite(
                socket,
                &mut Heard(items),
                Some("binary".into()),
                outgoing,
                metered,
            )
            .await
        });
        assert_eq!(
            item(heard.recv().await),
            methods::SocketItem::Opened {
                protocol: Some("binary".into())
            }
        );
        assert_eq!(
            item(heard.recv().await),
            methods::SocketItem::Binary(vec![1, 2])
        );
        let (tell, told) = tokio::sync::oneshot::channel();
        said.send((vec![9, 8], tell)).unwrap();
        assert_eq!(told.await.unwrap(), Ok(methods::encode(&())));
        assert_eq!(server.await.unwrap(), Message::Binary(vec![9, 8]));
        assert_eq!(
            item(heard.recv().await),
            methods::SocketItem::Text("ok".into())
        );
        assert_eq!(
            item(relayed.await.unwrap()),
            methods::SocketItem::Closed {
                code: 1000,
                reason: "bye".into()
            }
        );
        let seat = &crate::perf::snapshot(true)["views"]["socket-tests-metered/3"];
        assert_eq!(seat["socket.received_bytes"], 4, "{seat}");
        assert_eq!(seat["socket.sent_bytes"], 2, "{seat}");
    }
}
