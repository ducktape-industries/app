//! The desk's side of the push server's routing (`crate::push`): while the
//! app is open it holds one connection to the server for each network the
//! shell hands it ([`attend`]), opened by an attend that network's seated key signs, and says on each
//! activation whether one of its windows is in front. The server routes each
//! notice to one place; one routed here is logged and raised ([`raise`]),
//! one marked to open on this device once its notifier here words it,
//! a withdraw takes its banner down, and a read here goes up as a seen.
//! While the server carries a chain for this desk ([`carries`]), this
//! device's own run of the notifiers logs rows and badges only.
//!
//! The desk is focused while one of its windows is in front and the screen
//! is not locked. It (re)connects on events only: the session moving, the
//! desk being focused, and a connection that was attending being lost; a
//! try that is not taken waits for the next of the first two. While no
//! connection is up, this device raises its own banners again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use futures::{SinkExt as _, StreamExt as _};
use tokio::sync::{mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

use super::super::kernel::in_order;
use super::super::{Intent, roster};
use super::{Click, HOST, Settings, Signing, banners, center, now_ms, queue_of, signing, wall};
use crate::push::{ATTEND_NAMESPACE, ATTEND_ROUTE, Attend, Carried, Down, Up};

static IN_FRONT: AtomicBool = AtomicBool::new(false);
static LOCKED: AtomicBool = AtomicBool::new(false);
static FOCUSED: AtomicBool = AtomicBool::new(false);
static PAUSED: AtomicU64 = AtomicU64::new(0);

#[derive(Default)]
struct State {
    up: HashMap<String, mpsc::UnboundedSender<Up>>,
}

fn state() -> std::sync::MutexGuard<'static, State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn tries() -> &'static watch::Sender<u64> {
    static TRIES: OnceLock<watch::Sender<u64>> = OnceLock::new();
    TRIES.get_or_init(|| watch::channel(0).0)
}

/// Whether the push server carries `chain`'s notices for this desk: it took
/// this desk's attend there, and the connection is up.
pub fn carries(chain: &str) -> bool {
    state().up.contains_key(chain)
}

/// A read here goes up as a seen from now on: the desktop shell's, once.
pub fn start() {
    super::on_seen(seen);
}

/// `network`'s connection to the server kept for as long as the network
/// lives: the desktop shell hands each network it makes.
pub fn attend(network: &roster::Network) {
    rt::task::handle().spawn(run(network.props.subscribe()));
}

/// One of the desk's windows is in front now, or none is.
pub fn front(in_front: bool) {
    IN_FRONT.store(in_front, Ordering::SeqCst);
    presence_moved();
}

pub fn paused(until: u64) {
    PAUSED.store(until, Ordering::SeqCst);
    for up in state().up.values() {
        let _ = up.send(Up::Paused { until });
    }
}

fn standing_pause(until: u64, now: i64) -> Option<Up> {
    (until > u64::try_from(now).unwrap_or(0)).then_some(Up::Paused { until })
}

/// The screen was locked, or unlocked: a locked desk is in front of no one.
pub fn locked(locked: bool) {
    LOCKED.store(locked, Ordering::SeqCst);
    presence_moved();
}

/// The desk is focused while a window is in front and the screen is not
/// locked: each connection's server hears each move, and a network with no
/// connection tries again on being focused.
fn presence_moved() {
    let focused = IN_FRONT.load(Ordering::SeqCst) && !LOCKED.load(Ordering::SeqCst);
    if FOCUSED.swap(focused, Ordering::SeqCst) == focused {
        return;
    }
    for up in state().up.values() {
        let _ = up.send(Up::Focused(focused));
    }
    if focused {
        tries().send_modify(|tries| *tries += 1);
    }
}

/// The person read what was posted under `tag` on `chain`: the server takes
/// it down on the other devices.
fn seen(chain: &str, tag: &str) {
    if let Some(up) = state().up.get(chain) {
        let _ = up.send(Up::Seen {
            tag: tag.to_owned(),
        });
    }
}

enum Ended {
    SessionMoved,
    Lost { was_attending: bool },
}

async fn run(mut session: watch::Receiver<Option<Vec<u8>>>) {
    let mut tried = tries().subscribe();
    loop {
        let wanted = session.borrow_and_update().as_deref().and_then(signing);
        let ended = match wanted {
            Some(wanted) => serve(&wanted, &mut session).await,
            None => Ended::Lost {
                was_attending: false,
            },
        };
        match ended {
            Ended::SessionMoved => continue,
            Ended::Lost {
                was_attending: true,
            } => continue,
            Ended::Lost {
                was_attending: false,
            } => {}
        }
        tried.borrow_and_update();
        tokio::select! {
            moved = session.changed() => if moved.is_err() { return },
            _ = tried.changed() => {}
        }
    }
}

async fn serve(wanted: &Signing, session: &mut watch::Receiver<Option<Vec<u8>>>) -> Ended {
    let lost = Ended::Lost {
        was_attending: false,
    };
    let Ok(key) = noded_client::hex::hex_decode(&wanted.key) else {
        return lost;
    };
    let held = crate::runtime::roster::of_chain(&wanted.chain);
    let Some(seat) = held.and_then(|network| network.seat()) else {
        return lost;
    };
    let seated = seat.seats().seated_scheme_of(&key).ok();
    let Some(scheme) = seated.and_then(crate::push::KeyScheme::of) else {
        return lost;
    };
    let mut hello = Attend {
        chain: wanted.chain.clone(),
        account: wanted.account,
        key: wanted.key.clone(),
        scheme,
        at: now_ms(),
        sig: String::new(),
    };
    let signed = (seat.seats())
        .seated_sign(&key, ATTEND_NAMESPACE, &hello.preimage())
        .await;
    let Ok(signature) = signed else {
        return lost;
    };
    hello.sig = noded_client::hex::hex_encode(&signature);
    let server = crate::push::server();
    let url = match server.strip_prefix("http") {
        Some(rest) => format!("ws{rest}{ATTEND_ROUTE}"),
        None => return lost,
    };
    let tls = Some(tokio_tungstenite::Connector::Rustls(rt::tls::client()));
    let opening = tokio_tungstenite::connect_async_tls_with_config(url.as_str(), None, false, tls);
    let connected = tokio::select! {
        connected = opening => connected,
        _ = session.changed() => return Ended::SessionMoved,
    };
    let mut socket = match connected {
        Ok((socket, _)) => socket,
        Err(error) => {
            tracing::info!(target: "ducktape::app", server, %error, "the push server was not reached");
            return lost;
        }
    };
    let Ok(hello) = serde_json::to_string(&hello) else {
        return lost;
    };
    if socket.send(Message::Text(hello)).await.is_err() {
        return lost;
    }
    let answer = tokio::select! {
        answer = socket.next() => answer,
        _ = session.changed() => return Ended::SessionMoved,
    };
    let attending = match &answer {
        Some(Ok(Message::Text(text))) => serde_json::from_str::<Down>(text).ok(),
        _ => None,
    };
    if attending != Some(Down::Attending) {
        tracing::info!(target: "ducktape::app", chain = wanted.chain, ?answer, "the push server did not take this desk");
        return lost;
    }
    tracing::info!(target: "ducktape::app", chain = wanted.chain, "the push server carries this desk's notices");
    let (up, mut ups) = mpsc::unbounded_channel();
    let _ = up.send(Up::Focused(FOCUSED.load(Ordering::SeqCst)));
    if let Some(paused) = standing_pause(PAUSED.load(Ordering::SeqCst), wall()) {
        let _ = up.send(paused);
    }
    state().up.insert(wanted.chain.clone(), up);
    let ended = loop {
        tokio::select! {
            _ = session.changed() => break Ended::SessionMoved,
            up = ups.recv() => {
                let line = up.and_then(|up| serde_json::to_string(&up).ok());
                let Some(line) = line else { continue };
                if socket.send(Message::Text(line)).await.is_err() {
                    break Ended::Lost { was_attending: true };
                }
            }
            message = socket.next() => match message {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<Down>(&text) {
                    Ok(Down::Notice(notice)) => arrived(&wanted.chain, notice),
                    Ok(Down::Withdraw { tag }) => withdrawn(&wanted.chain, tag),
                    Ok(Down::Attending) | Err(_) => {}
                },
                Some(Ok(_)) => {}
                Some(Err(_)) | None => break Ended::Lost { was_attending: true },
            },
        }
    };
    state().up.remove(&wanted.chain);
    let _ = socket.close(None).await;
    tracing::info!(target: "ducktape::app", chain = wanted.chain, "the push server's connection ended");
    ended
}

fn arrived(chain: &str, carried: Carried) {
    if let Some(carried) = super::opening::hand(chain, carried) {
        raise(chain, carried);
    }
}

/// A notice the server routed here: logged in its chain's centre, folded
/// with this device's own run of it, and raised as a banner unless the
/// person's word or the view in front holds it back.
pub(super) fn raise(chain: &str, carried: Carried) {
    let notice = carried.notice(chain);
    let raised = center().lock().arrived(&Settings::kept(), &notice, wall());
    if let Some(network) = roster::of_chain(chain) {
        network.said(HOST, Intent::Notified);
    }
    let Some(row) = raised else {
        return;
    };
    let click = row.map(|row| Click::Row {
        chain: chain.to_owned(),
        row,
    });
    in_order(&queue_of(&notice.program, None), move || {
        banners().post(&notice, click);
    });
}

/// The server took down what stands under `tag` on `chain`.
fn withdrawn(chain: &str, tag: String) {
    let program = tag.split('/').next().unwrap_or_default().to_owned();
    let chain = chain.to_owned();
    in_order(&queue_of(&program, None), move || {
        banners().withdraw(&chain, &tag);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_desk_attends_only_a_connected_session_with_an_account_and_a_key() {
        let props = |connected, signer: &str, account| {
            crate::runtime::props(
                connected,
                "testkit#0a1b2c3d",
                signer,
                account,
                "http://node",
            )
        };
        let ready = signing(&props(true, "ab", Some(15))).unwrap();
        assert_eq!(
            (ready.chain.as_str(), ready.account, ready.key.as_str()),
            ("testkit#0a1b2c3d", 15, "ab")
        );
        assert!(signing(&props(false, "ab", Some(15))).is_none());
        assert!(signing(&props(true, "", Some(15))).is_none());
        assert!(signing(&props(true, "ab", None)).is_none());
    }

    #[test]
    fn an_attend_tells_only_a_pause_that_still_stands() {
        assert_eq!(
            super::standing_pause(0, 100),
            None,
            "a desk that never paused clears no one's pause"
        );
        assert_eq!(super::standing_pause(100, 100), None);
        assert_eq!(
            super::standing_pause(200, 100),
            Some(Up::Paused { until: 200 })
        );
        assert_eq!(
            super::standing_pause(u64::MAX, 100),
            Some(Up::Paused { until: u64::MAX })
        );
    }
}
