//! The one session (`/v1/session`) this process keeps to a node, whichever clients ask: every follow and
//! every reader of the heads is on it, and it is open while any of them reads. A node that serves no
//! follows on a session is not asked for one, and each follow of it is a socket of its own.
use std::collections::HashMap;
use std::future::poll_fn;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use ducktape_locale::{Both, Phrase, Tongue};
use futures::future::{Either, select};
use futures::{Stream, StreamExt as _};

use crate::capabilities::{Capabilities, SESSION_FOLLOWS};
use crate::net::{Duplex, Lost};
use crate::wire::follows::{Ended, Following, Follows, Heads};
use crate::wire::{Head, Pushed, route};
use crate::words::own;
use crate::{Client, Error, Result, refusal, ws};

#[derive(Default)]
pub(crate) struct Session {
    open: futures::lock::Mutex<Option<Open>>,
    pub(crate) lost: Arc<Lost>,
}

/// The session as it stands, with what its node named when it was opened.
struct Open {
    follows: Follows,
    loss: Loss,
    capabilities: Capabilities,
}

/// Where a node of this session tells what is asked of it.
pub(crate) enum On<Held> {
    Session(Held, Loss),
    /// A node that names no follows on a session: a socket each.
    Socket(Capabilities),
}

pub(crate) fn of(base: &str) -> Arc<Session> {
    static SESSIONS: OnceLock<Mutex<HashMap<String, Weak<Session>>>> = OnceLock::new();
    let mut sessions = SESSIONS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(session) = sessions.get(base).and_then(Weak::upgrade) {
        return session;
    }
    sessions.retain(|_, session| session.strong_count() > 0);
    let session = Arc::new(Session::default());
    sessions.insert(base.to_owned(), Arc::downgrade(&session));
    session
}

impl Session {
    /// What `ask` holds on the session: the one that stands, with nothing asked of its node, else one opened
    /// here once the node has said what it serves, which `client` then knows too. A node that does not say
    /// is that error, never a node that serves no follows. Which way leads to the node is settled anew
    /// before it is asked, as for any socket, so an address that moved to something else is not asked alone.
    pub(crate) async fn on<Held>(
        &self,
        client: &Client,
        ask: impl Fn(&Follows, &Capabilities) -> Option<Held>,
    ) -> Result<On<Held>> {
        let holds = |open: &Open| {
            let held = ask(&open.follows, &open.capabilities)?;
            client.heard_capabilities(open.capabilities.clone());
            Some(On::Session(held, open.loss.clone()))
        };
        if let Some(held) = self.open.lock().await.as_ref().and_then(holds) {
            return Ok(held);
        }
        client.http().lost(client.endpoint());
        let capabilities = client.capabilities().await?;
        if !capabilities.serves(SESSION_FOLLOWS) {
            return Ok(On::Socket(capabilities));
        }
        let mut open = self.open.lock().await;
        if let Some(held) = open.as_ref().and_then(holds) {
            return Ok(held);
        }
        *open = None;
        let url = ws(&client.url(route::SESSION));
        let node = client.http().duplex(&url, None).await?;
        let opened = Open {
            follows: Follows::default(),
            loss: Loss::default(),
            capabilities,
        };
        let held = holds(&opened).ok_or_else(|| Error::Transport(CLOSED.into()))?;
        drop(rt::task::spawn(driven(
            node,
            opened.follows.clone(),
            opened.loss.clone(),
        )));
        *open = Some(opened);
        Ok(held)
    }
}

async fn driven((node, mut told): Duplex, follows: Follows, loss: Loss) {
    let asking = async {
        while let Some(ask) = poll_fn(|cx| follows.poll_ask(cx)).await {
            if node.unbounded_send(ask).is_err() {
                return loss.told(&follows, CLOSED.into());
            }
        }
    };
    let hearing = async {
        loop {
            match told.next().await {
                Some(Ok(told)) => follows.heard(&told),
                Some(Err(error)) => return loss.told(&follows, why(error)),
                None => return loss.told(&follows, CLOSED.into()),
            }
        }
    };
    match select(std::pin::pin!(asking), std::pin::pin!(hearing)).await {
        Either::Left(((), _)) | Either::Right(((), _)) => {}
    }
}

const CLOSED: Both<&str> = Both::new("the node closed the session", "노드가 연결을 닫았습니다");

fn why(error: Error) -> Phrase {
    match error {
        Error::Unreachable(why) | Error::Transport(why) | Error::Offline(why) => why,
        error => error.said(),
    }
}

/// Why this side says the session ended. `Follows` hands its readers one text, so what was said is kept here
/// in both languages, and a reader told that text gets it; what the node said stays in the node's words.
#[derive(Clone, Default)]
pub(crate) struct Loss(Arc<OnceLock<Phrase>>);

impl Loss {
    fn told(&self, follows: &Follows, why: Phrase) {
        follows.lost(self.0.get_or_init(|| why).of(Tongue::English));
    }

    pub(crate) fn ended(&self, ended: Ended) -> Error {
        let said = |told: &str| {
            let said = self.0.get()?;
            (said.of(Tongue::English).as_str() == told).then(|| said.clone())
        };
        match ended {
            Ended::Refused { status, body } => refusal(status, true, &body),
            Ended::Cut(why) => Error::Transport(own(why)),
            Ended::Lost(why) => Error::Transport(said(&why).unwrap_or_else(|| own(why))),
        }
    }
}

/// What a follow is told. It holds the session, so a client made while it is read finds that one.
pub(crate) fn pushes(
    session: Arc<Session>,
    following: Following,
    loss: Loss,
) -> impl Stream<Item = Result<Pushed>> {
    futures::stream::unfold(
        (session, following, loss),
        |(session, mut following, loss)| async move {
            let pushed = poll_fn(|cx| following.poll_next(cx)).await?;
            Some((
                pushed.map_err(|ended| loss.ended(ended)),
                (session, following, loss),
            ))
        },
    )
}

/// The heads, holding the session as [`pushes`] does.
pub(crate) fn heads(
    session: Arc<Session>,
    heads: Heads,
    loss: Loss,
) -> impl Stream<Item = Result<Head>> {
    futures::stream::unfold(
        (session, heads, loss),
        |(session, mut heads, loss)| async move {
            let head = poll_fn(|cx| heads.poll_next(cx)).await?;
            Some((
                head.map_err(|ended| loss.ended(ended)),
                (session, heads, loss),
            ))
        },
    )
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
