//! Desks: the desktop apps open now, each holding one WebSocket to the door
//! (`ducktape_host::push::ATTEND_ROUTE`), and what a device's seen does.
//!
//! The door checks a desk's [`Attend`] as it checks a registration (its
//! key's signature, its `at` near now and newer than the key's last, the
//! chain's identity program saying the key acts as the account), then hands
//! the connection to the process that runs the network's notifiers, over
//! that network's socket (`<data>/<network>/attend.sock`): first an
//! [`Opened`] line, answered [`Seated`]: the process seats a desk only for
//! an account a phone gave pushd a reader key of, as pushd reads no other
//! account's notices, and lets it go once that key is gone (the seat reads
//! the key under the lock the let-go takes, so one of the two sees a key
//! that goes meanwhile); the door closes
//! a desk not seated, which then raises its own banners. Then each [`Up`]
//! the desk sends, one JSON line each, and each [`Down`] back. A [`Seen`] a phone posts goes the same way, as
//! a connection that is no desk, and so does each registration the door
//! took, as an [`Opened`] that says `registered` ([`told`]): the process
//! reads the registry again then, and at no other time. The door pings each desk
//! ([`PING_EVERY`]) and lets go of one that did not answer the last ping.
//!
//! In that process [`Desks`] is who is connected and whether in front:
//! `Push` sends a notice to a focused desk, else to the phones, else to a
//! desk out of focus; a withdraw goes to every desk too.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ducktape_host::push::{ATTEND_NAMESPACE, Attend, Carried, Down, SEEN_NAMESPACE, Seen, Up};
use ducktape_host::runtime::notify::Notice;
use futures::{SinkExt as _, StreamExt as _};
use http_body_util::Full;
use hyper::body::Bytes;
use hyper::{Request, Response};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncWrite, AsyncWriteExt as _, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc::UnboundedSender;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::protocol::{CloseFrame, Role};

use crate::registry::{Devices, Door, Followed, Refused, reply, signed_by};

/// How often the door pings a desk: half of the 100 seconds of quiet after
/// which Cloudflare's proxy, in front of the door, closes a WebSocket.
pub const PING_EVERY: Duration = Duration::from_secs(50);

/// The socket a network's notifiers take desks and seens on, in its data
/// folder.
pub fn socket(home: &Path) -> PathBuf {
    home.join("attend.sock")
}

/// What the door writes first on a network's socket: whose connection it is.
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Opened {
    pub account: u64,
    /// The key it signed with, hex.
    pub key: String,
    /// A desk's connection, which stays; false for one seen.
    pub desk: bool,
    #[serde(default)]
    pub registered: bool,
}

/// The process's answer to a desk's [`Opened`], before any [`Down`].
#[derive(Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Seated {
    /// Seated: its notices go down this line.
    Carried,
    /// Not seated: no phone of the account gave pushd a reader key, so pushd reads none of its
    /// notices.
    Unread,
}

struct Desk {
    id: u64,
    account: u64,
    focused: bool,
    down: UnboundedSender<String>,
}

/// The desks connected to one network's notifiers now.
#[derive(Default)]
pub struct Desks {
    desks: Mutex<Vec<Desk>>,
    paused: Mutex<HashMap<u64, u64>>,
    next: AtomicU64,
}

impl Desks {
    fn desks(&self) -> std::sync::MutexGuard<'_, Vec<Desk>> {
        self.desks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A desk of `account`, whose lines go to `down`, seated only if `reads` says pushd reads
    /// the account: its id. `reads` is asked under the lock [`Desks::let_go_unread`] takes, so
    /// a last key that goes while a desk is seated is seen by the seat or by the let-go after.
    pub fn seat_if(
        &self,
        account: u64,
        down: UnboundedSender<String>,
        reads: impl FnOnce(u64) -> bool,
    ) -> Option<u64> {
        let mut desks = self.desks();
        if !reads(account) {
            return None;
        }
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        desks.push(Desk {
            id,
            account,
            focused: false,
            down,
        });
        Some(id)
    }

    #[cfg(test)]
    pub fn seat(&self, account: u64, down: UnboundedSender<String>) -> u64 {
        self.seat_if(account, down, |_| true).unwrap_or_default()
    }

    /// Desk `id` gone.
    pub fn leave(&self, id: u64) {
        self.desks().retain(|desk| desk.id != id);
    }

    /// Each desk of an account `devices` holds no reader key of, let go: its line ends, and the
    /// desk raises its own banners again.
    pub fn let_go_unread(&self, devices: &Devices) {
        self.desks()
            .retain(|desk| devices.reader(desk.account).is_some());
    }

    pub fn pause(&self, account: u64, until: u64) {
        let mut paused = self
            .paused
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match until {
            0 => paused.remove(&account),
            until => paused.insert(account, until),
        };
    }

    pub fn paused(&self, account: u64, now: u64) -> bool {
        self.paused
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&account)
            .is_some_and(|&until| until > now)
    }

    /// Desk `id` came to the front, or left it.
    pub fn focus(&self, id: u64, focused: bool) {
        for desk in self.desks().iter_mut().filter(|desk| desk.id == id) {
            desk.focused = focused;
        }
    }

    fn send(&self, account: u64, only_focused: bool, down: &Down) -> bool {
        let Ok(line) = serde_json::to_string(down) else {
            return false;
        };
        let mut sent = false;
        for desk in self.desks().iter().filter(|desk| desk.account == account) {
            let wanted = desk.focused || !only_focused;
            if wanted {
                sent |= desk.down.send(line.clone()).is_ok();
            }
        }
        sent
    }

    /// `notice` down each of `account`'s desks in front: whether one took it.
    pub fn to_focused(&self, account: u64, notice: &Notice) -> bool {
        self.send(account, true, &Down::Notice(Carried::of(notice)))
    }

    /// `notice` down each of `account`'s desks: whether one took it.
    pub fn to_every(&self, account: u64, notice: &Notice) -> bool {
        self.send(account, false, &Down::Notice(Carried::of(notice)))
    }

    /// What stands under `tag` taken down on each of `account`'s desks.
    pub fn withdraw(&self, account: u64, tag: &str) {
        let tag = tag.to_owned();
        self.send(account, false, &Down::Withdraw { tag });
    }

    /// Each account with a desk.
    #[cfg(test)]
    pub fn accounts(&self) -> Vec<u64> {
        let mut accounts: Vec<u64> = self.desks().iter().map(|desk| desk.account).collect();
        accounts.sort();
        accounts.dedup();
        accounts
    }
}

/// What a seen does in a network's process: `account`'s notices under the
/// tag taken down wherever they went. It blocks on the push services.
pub type Withdraw = Arc<dyn Fn(u64, String) + Send + Sync>;

/// The network's socket at `path` taken, its connections served on the
/// runtime for as long as it runs.
pub fn listen(
    path: &Path,
    desks: Arc<Desks>,
    devices: Arc<Devices>,
    withdraw: Withdraw,
) -> Result<(), String> {
    let _ = std::fs::remove_file(path);
    let handle = rt::task::handle();
    let listener = handle
        .block_on(async { tokio::net::UnixListener::bind(path) })
        .map_err(|error| format!("{}: {error}", path.display()))?;
    handle.spawn(async move {
        loop {
            match listener.accept().await {
                Ok((stream, _)) => {
                    let devices = devices.clone();
                    tokio::spawn(served(stream, desks.clone(), devices, withdraw.clone()));
                }
                Err(error) => {
                    tracing::warn!(target: "pushd", %error, "the desks' socket stopped");
                    return;
                }
            }
        }
    });
    Ok(())
}

async fn served<S>(stream: S, desks: Arc<Desks>, devices: Arc<Devices>, withdraw: Withdraw)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (read, mut write) = tokio::io::split(stream);
    let mut lines = BufReader::new(read).lines();
    let Ok(Some(first)) = lines.next_line().await else {
        return;
    };
    let Ok(opened) = serde_json::from_str::<Opened>(&first) else {
        return;
    };
    if opened.registered {
        devices.written_elsewhere();
        return;
    }
    let desk = if opened.desk {
        let (down, mut queued) = tokio::sync::mpsc::unbounded_channel::<String>();
        let _ = down.send(serde_json::to_string(&Seated::Carried).unwrap_or_default());
        let reads = |account: u64| devices.reader(account).is_some();
        let Some(id) = desks.seat_if(opened.account, down, reads) else {
            let unread = serde_json::to_string(&Seated::Unread).unwrap_or_default();
            let _ = write.write_all(format!("{unread}\n").as_bytes()).await;
            return;
        };
        tokio::spawn(async move {
            while let Some(line) = queued.recv().await {
                if write
                    .write_all(format!("{line}\n").as_bytes())
                    .await
                    .is_err()
                {
                    return;
                }
            }
            let _ = write.shutdown().await;
        });
        Some(id)
    } else {
        None
    };
    while let Ok(Some(line)) = lines.next_line().await {
        match (serde_json::from_str::<Up>(&line), desk) {
            (Ok(Up::Focused(focused)), Some(id)) => desks.focus(id, focused),
            (Ok(Up::Seen { tag }), _) => {
                let (withdraw, account) = (withdraw.clone(), opened.account);
                let _ = tokio::task::spawn_blocking(move || withdraw(account, tag)).await;
            }
            (Ok(Up::Focused(_)), None) => {}
            (Ok(Up::Paused { until }), Some(_)) => desks.pause(opened.account, until),
            (Ok(Up::Paused { .. }), None) => {}
            (Err(error), _) => tracing::debug!(target: "pushd", %error, "not a desk's line"),
        }
    }
    if let Some(id) = desk {
        desks.leave(id);
    }
}

pub async fn told(socket: &Path) -> std::io::Result<()> {
    let opened = Opened {
        account: 0,
        key: String::new(),
        desk: false,
        registered: true,
    };
    let line = serde_json::to_string(&opened).unwrap_or_default();
    let mut stream = UnixStream::connect(socket).await?;
    stream.write_all(format!("{line}\n").as_bytes()).await
}

/// `GET /v1/attend`: the WebSocket taken, and served once upgraded.
pub fn upgrade(
    door: Arc<Door>,
    mut request: Request<hyper::body::Incoming>,
) -> Response<Full<Bytes>> {
    let headers = request.headers();
    let is_websocket = headers
        .get(hyper::header::UPGRADE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"));
    let Some(key) = headers.get(hyper::header::SEC_WEBSOCKET_KEY) else {
        return reply(400, "an attend is a WebSocket\n".into());
    };
    if !is_websocket {
        return reply(400, "an attend is a WebSocket\n".into());
    }
    let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes());
    let upgrading = hyper::upgrade::on(&mut request);
    tokio::spawn(async move {
        match upgrading.await {
            Ok(upgraded) => {
                let io = hyper_util::rt::TokioIo::new(upgraded);
                let socket = WebSocketStream::from_raw_socket(io, Role::Server, None).await;
                attended(door, socket).await;
            }
            Err(error) => tracing::warn!(target: "pushd", %error, "an attend was not upgraded"),
        }
    });
    Response::builder()
        .status(hyper::StatusCode::SWITCHING_PROTOCOLS)
        .header(hyper::header::CONNECTION, "upgrade")
        .header(hyper::header::UPGRADE, "websocket")
        .header(hyper::header::SEC_WEBSOCKET_ACCEPT, accept)
        .body(Full::default())
        .unwrap_or_default()
}

/// `attend`'s network, once the door takes it, or why not.
async fn admitted(door: &Door, attend: &Attend) -> Result<Arc<Followed>, Refused> {
    let key = signed_by(
        &attend.key,
        attend.scheme,
        &attend.sig,
        (ATTEND_NAMESPACE, &attend.preimage()),
        attend.at,
        crate::push::now_ms(),
    )?;
    let network = door.acting(&attend.chain, key, attend.account).await?;
    if !door.attended(&attend.key, attend.at) {
        return Err(Refused(400, "an older attend of this key".into()));
    }
    Ok(network)
}

async fn attended<S>(door: Arc<Door>, mut socket: WebSocketStream<S>)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let hello = tokio::time::timeout(door.deadline(), socket.next()).await;
    let Ok(Some(Ok(Message::Text(hello)))) = hello else {
        return;
    };
    let attend: Result<Attend, _> = serde_json::from_str(&hello);
    let taken = match attend {
        Ok(attend) => admitted(&door, &attend)
            .await
            .map(|network| (network, attend)),
        Err(error) => Err(Refused(400, format!("not an attend: {error}"))),
    };
    let (network, attend) = match taken {
        Ok(taken) => taken,
        Err(Refused(status, reason)) => {
            tracing::info!(target: "pushd", status, reason, "attend refused");
            let _ = socket
                .close(Some(CloseFrame {
                    code: CloseCode::Policy,
                    reason: format!("{status} {reason}").into(),
                }))
                .await;
            return;
        }
    };
    let opened = Opened {
        account: attend.account,
        key: attend.key.clone(),
        desk: true,
        registered: false,
    };
    let stream = match UnixStream::connect(&network.attend).await {
        Ok(stream) => stream,
        Err(error) => {
            tracing::warn!(target: "pushd", network = network.name, %error, "the notifiers' socket did not answer");
            let _ = socket
                .close(Some(CloseFrame {
                    code: CloseCode::Again,
                    reason: "503 the network's notifiers are not running".into(),
                }))
                .await;
            return;
        }
    };
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read).lines();
    let first = serde_json::to_string(&opened).unwrap_or_default();
    let seated = match write.write_all(format!("{first}\n").as_bytes()).await {
        Ok(()) => lines.next_line().await.ok().flatten(),
        Err(_) => None,
    };
    let refused = match seated.and_then(|line| serde_json::from_str::<Seated>(&line).ok()) {
        Some(Seated::Carried) => None,
        Some(Seated::Unread) => Some((CloseCode::Policy, "403 no reader key of this account")),
        None => Some((
            CloseCode::Again,
            "503 the network's notifiers did not answer",
        )),
    };
    if let Some((code, reason)) = refused {
        tracing::info!(target: "pushd", account = attend.account, reason, "attend refused");
        let _ = socket
            .close(Some(CloseFrame {
                code,
                reason: reason.into(),
            }))
            .await;
        return;
    }
    tracing::info!(target: "pushd", chain = attend.chain, account = attend.account, "desk attending");
    let attending = serde_json::to_string(&Down::Attending).unwrap_or_default();
    if socket.send(Message::Text(attending)).await.is_err() {
        return;
    }
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.tick().await;
    let mut answered = true;
    loop {
        tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) => {
                    if socket.send(Message::Text(line)).await.is_err() {
                        break;
                    }
                }
                _ => break,
            },
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) => {
                    let Ok(up) = serde_json::from_str::<Up>(&text) else {
                        continue;
                    };
                    let line = serde_json::to_string(&up).unwrap_or_default();
                    if write.write_all(format!("{line}\n").as_bytes()).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Pong(_))) => answered = true,
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            _ = ping.tick() => {
                if !answered {
                    break;
                }
                answered = false;
                if socket.send(Message::Ping(Vec::new())).await.is_err() {
                    break;
                }
            }
        }
    }
    tracing::info!(target: "pushd", chain = attend.chain, account = attend.account, "desk gone");
}

/// `POST /v1/seen`: `seen` checked, and handed to its network's notifiers.
pub async fn seen(door: &Door, seen: Seen) -> Result<(), Refused> {
    let key = signed_by(
        &seen.key,
        seen.scheme,
        &seen.sig,
        (SEEN_NAMESPACE, &seen.preimage()),
        seen.at,
        crate::push::now_ms(),
    )?;
    let network = door.acting(&seen.chain, key, seen.account).await?;
    let unreached = |error: std::io::Error| {
        tracing::warn!(target: "pushd", network = network.name, %error, "the notifiers' socket did not answer");
        Refused(503, "the network's notifiers are not running".into())
    };
    let mut stream = UnixStream::connect(&network.attend)
        .await
        .map_err(unreached)?;
    let opened = Opened {
        account: seen.account,
        key: seen.key,
        desk: false,
        registered: false,
    };
    let lines = format!(
        "{}\n{}\n",
        serde_json::to_string(&opened).unwrap_or_default(),
        serde_json::to_string(&Up::Seen { tag: seen.tag }).unwrap_or_default(),
    );
    stream
        .write_all(lines.as_bytes())
        .await
        .map_err(unreached)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(tag: &str) -> Notice {
        Notice {
            title: "ada".into(),
            tag: tag.into(),
            program: "chat".into(),
            ..Notice::default()
        }
    }

    fn heard(queued: &mut tokio::sync::mpsc::UnboundedReceiver<String>) -> Vec<Down> {
        std::iter::from_fn(|| queued.try_recv().ok())
            .map(|line| serde_json::from_str(&line).unwrap())
            .collect()
    }

    #[test]
    fn a_notice_goes_to_the_desks_in_front_and_a_withdraw_to_every_desk() {
        let desks = Desks::default();
        let (front, mut at_front) = tokio::sync::mpsc::unbounded_channel();
        let (back, mut at_back) = tokio::sync::mpsc::unbounded_channel();
        let focused = desks.seat(2, front);
        desks.seat(2, back);
        assert!(!desks.to_focused(2, &notice("chat/#a")));
        desks.focus(focused, true);
        assert!(desks.to_focused(2, &notice("chat/#a")));
        assert!(!desks.to_focused(3, &notice("chat/#a")));
        desks.withdraw(2, "chat/#a");
        let withdrawn = Down::Withdraw {
            tag: "chat/#a".into(),
        };
        assert_eq!(
            heard(&mut at_front),
            vec![
                Down::Notice(Carried::of(&notice("chat/#a"))),
                withdrawn.clone()
            ]
        );
        assert_eq!(heard(&mut at_back), vec![withdrawn]);
        assert_eq!(desks.accounts(), vec![2]);
        desks.leave(focused);
        assert!(!desks.to_focused(2, &notice("chat/#a")));
        assert!(desks.to_every(2, &notice("chat/#a")));
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_desk_says_where_it_is_and_a_seen_withdraws_on_its_socket() {
        let home = tempfile::tempdir().unwrap();
        let path = socket(home.path());
        let desks = Arc::new(Desks::default());
        let (said, mut withdrawn) = tokio::sync::mpsc::unbounded_channel();
        let withdraw: Withdraw = Arc::new(move |account, tag| {
            let _ = said.send((account, tag));
        });
        let devices = reading(2);
        listen(&path, desks.clone(), devices.clone(), withdraw).unwrap();
        rt::task::handle().block_on(async {
            let desk = UnixStream::connect(&path).await.unwrap();
            let (read, mut write) = desk.into_split();
            let opened = Opened {
                account: 2,
                key: "aa".into(),
                desk: true,
                registered: false,
            };
            let focused = serde_json::to_string(&Up::Focused(true)).unwrap();
            let first = serde_json::to_string(&opened).unwrap();
            write
                .write_all(format!("{first}\n{focused}\n").as_bytes())
                .await
                .unwrap();
            let seen = Seen {
                chain: String::new(),
                account: 2,
                key: "cc".into(),
                scheme: Default::default(),
                tag: "chat/#a".into(),
                at: 0,
                sig: String::new(),
            };
            let phone = Opened {
                account: 2,
                key: seen.key.clone(),
                desk: false,
                registered: false,
            };
            let mut other = UnixStream::connect(&path).await.unwrap();
            let up = serde_json::to_string(&Up::Seen { tag: seen.tag }).unwrap();
            let phone = serde_json::to_string(&phone).unwrap();
            other
                .write_all(format!("{phone}\n{up}\n").as_bytes())
                .await
                .unwrap();
            assert_eq!(withdrawn.recv().await, Some((2, "chat/#a".into())));
            let mut lines = BufReader::new(read).lines();
            let seated = lines.next_line().await.unwrap().unwrap();
            assert_eq!(
                serde_json::from_str::<Seated>(&seated).unwrap(),
                Seated::Carried
            );
            while !desks.to_focused(2, &notice("chat/#b")) {
                tokio::task::yield_now().await;
            }
            let line = lines.next_line().await.unwrap().unwrap();
            assert_eq!(
                serde_json::from_str::<Down>(&line).unwrap(),
                Down::Notice(Carried::of(&notice("chat/#b")))
            );
            told(&path).await.unwrap();
            devices.moved().await;
            drop(write);
            drop(lines);
        });
    }

    fn reading(account: u64) -> Arc<Devices> {
        let devices = Arc::new(Devices::default());
        let row = crate::registry::Row {
            account,
            key: "cc".repeat(32),
            kind: "fcm".into(),
            token: format!("t{account}"),
            env: String::new(),
            at: 1,
            reader: "11".repeat(32),
        };
        devices.put(row).unwrap();
        let _ = futures::FutureExt::now_or_never(devices.moved());
        devices
    }

    type DoorEnd = (
        tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>,
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
    );

    async fn a_desk_of(account: u64, desks: &Arc<Desks>, devices: &Arc<Devices>) -> DoorEnd {
        let (door, process) = tokio::io::duplex(1024);
        let withdraw: Withdraw = Arc::new(|_, _| {});
        tokio::spawn(served(process, desks.clone(), devices.clone(), withdraw));
        let (read, mut write) = tokio::io::split(door);
        let opened = Opened {
            account,
            key: "aa".into(),
            desk: true,
            registered: false,
        };
        let line = serde_json::to_string(&opened).unwrap();
        write
            .write_all(format!("{line}\n").as_bytes())
            .await
            .unwrap();
        (BufReader::new(read).lines(), write)
    }

    async fn answered(end: &mut DoorEnd) -> Option<Seated> {
        let line = end.0.next_line().await.unwrap()?;
        Some(serde_json::from_str(&line).unwrap())
    }

    /// A desk is seated only for an account pushd reads as, by the reader key one of its phones
    /// gave: one of an account with none is answered unread and never seated, so it keeps its
    /// own banners, and a seated one is let go once its account's key is gone.
    #[test]
    fn a_desk_is_carried_only_while_pushd_reads_its_account() {
        let desks = Arc::new(Desks::default());
        let devices = reading(2);
        rt::task::handle().block_on(async {
            let mut unread = a_desk_of(3, &desks, &devices).await;
            assert_eq!(answered(&mut unread).await, Some(Seated::Unread));
            assert_eq!(answered(&mut unread).await, None, "an unread desk was held");
            assert!(desks.accounts().is_empty());
            let mut carried = a_desk_of(2, &desks, &devices).await;
            assert_eq!(answered(&mut carried).await, Some(Seated::Carried));
            assert_eq!(desks.accounts(), vec![2]);
            assert!(devices.drop_token("fcm", "t2").unwrap());
            desks.let_go_unread(&devices);
            assert!(desks.accounts().is_empty());
            assert_eq!(answered(&mut carried).await, None, "a desk let go was held");
        });
    }

    /// A desk seated as its account's last key goes, the key gone after the seat read it: the
    /// seat reads under the lock the let-go takes, so the let-go that follows the key's going
    /// comes after the seat, lets the desk go, and its line ends.
    #[test]
    fn a_desk_seated_as_its_last_key_goes_is_let_go_by_the_cleanup_after() {
        let desks = Desks::default();
        let devices = reading(2);
        let (down, mut line) = tokio::sync::mpsc::unbounded_channel();
        let seated = desks.seat_if(2, down, |account| {
            let read = devices.reader(account).is_some();
            assert!(
                desks.desks.try_lock().is_err(),
                "the seat read its key outside the let-go's lock"
            );
            assert!(devices.drop_token("fcm", "t2").unwrap());
            read
        });
        assert!(seated.is_some());
        desks.let_go_unread(&devices);
        assert!(desks.accounts().is_empty());
        let ended = line.try_recv();
        assert!(
            matches!(
                ended,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected)
            ),
            "a desk let go was held: {ended:?}"
        );
    }

    /// While one reader key of the account stands, its desk stays seated and takes notices.
    #[test]
    fn a_desk_stays_while_one_key_of_its_account_remains() {
        let desks = Desks::default();
        let devices = reading(2);
        let another = crate::registry::Row {
            account: 2,
            key: "dd".repeat(32),
            kind: "apns".into(),
            token: "aa11".into(),
            env: "production".into(),
            at: 1,
            reader: "22".repeat(32),
        };
        devices.put(another).unwrap();
        let (down, mut line) = tokio::sync::mpsc::unbounded_channel();
        let reads = |account: u64| devices.reader(account).is_some();
        assert!(desks.seat_if(2, down, reads).is_some());
        assert!(devices.drop_token("fcm", "t2").unwrap());
        desks.let_go_unread(&devices);
        assert!(desks.to_every(2, &notice("chat/#a")));
        assert_eq!(
            heard(&mut line),
            vec![Down::Notice(Carried::of(&notice("chat/#a")))]
        );
    }
}
