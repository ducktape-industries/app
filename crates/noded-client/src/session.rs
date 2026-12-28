//! What this process keeps to a node, whichever clients ask: the connections its requests go over, and the one
//! session (`/v1/session`). Every follow, every lane listened on and every reader of the heads is on the session,
//! it is opened once for all that wait, and it is open while any of them reads. A node that serves no follows on a
//! session says so once to all that wait, each then on its own socket.
use std::collections::HashMap;
use std::future::poll_fn;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use ducktape_locale::{Both, Phrase, Tongue};
use futures::channel::oneshot;
use futures::future::{Either, FutureExt as _, Shared, WeakShared, select};
use futures::{Stream, StreamExt as _};
use tokio::sync::watch;

use crate::capabilities::{Capabilities, SESSION_FOLLOWS};
use crate::net::{self, Duplex, Lost, Net};
use crate::wire::follows::{Ended, Following, Follows, Heads, Listening};
use crate::wire::{Head, Pushed, route};
use crate::words::own;
use crate::{Client, Error, READ_CONNECT, READ_IDLE, Result, refusal, ws};

pub(crate) struct Session {
    stands: Mutex<Stands>,
    lost: Arc<Lost>,
    pub(crate) block_time_ms: watch::Sender<Option<u64>>,
    pub(crate) http: Net,
    pub(crate) reads: Net,
}

#[derive(Default)]
struct Stands {
    open: Option<Open>,
    opening: Option<WeakShared<Opening>>,
}

/// The session as it stands, with what its node named when it was opened.
struct Open {
    follows: Follows,
    loss: Loss,
    capabilities: Capabilities,
    /// Its reader until something asks on it, since a session nobody reads is over.
    unasked: Option<Heads>,
}

/// What everyone who waits for the session is told, held by them alone: it is given up with the last of them.
type Opening = oneshot::Receiver<Result<Opened>>;

#[derive(Clone)]
enum Opened {
    Stands,
    ServesNone(Capabilities),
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
    let session = Session::over(|deadlines| net::of(deadlines, base));
    sessions.insert(base.to_owned(), Arc::downgrade(&session));
    session
}

impl Session {
    pub(crate) fn over(net: impl Fn(Option<(Duration, Duration)>) -> Net) -> Arc<Session> {
        let lost = Arc::<Lost>::default();
        Arc::new(Session {
            stands: Mutex::default(),
            block_time_ms: watch::Sender::new(None),
            http: net(None).told_by(&lost),
            reads: net(Some((READ_CONNECT, READ_IDLE))).told_by(&lost),
            lost,
        })
    }

    pub(crate) fn connects_anew(&self) {
        self.http.connects_anew();
        self.reads.connects_anew();
    }

    pub(crate) fn way_lost(&self) {
        self.connects_anew();
        self.lost.tell();
    }

    /// What `ask` holds on the session: the one that stands, with nothing asked of its node, else the one
    /// everyone who finds none waits for together, opened once the node has said what it serves, which
    /// `client` then knows too. A node that does not say is that error to all of them, never a node that
    /// serves no follows.
    pub(crate) async fn on<Held>(
        &self,
        client: &Client,
        ask: impl Fn(&Follows, &Capabilities) -> Option<Held>,
    ) -> Result<On<Held>> {
        let holds = |open: &mut Open| {
            let held = ask(&open.follows, &open.capabilities)?;
            open.unasked = None;
            client.heard_capabilities(open.capabilities.clone());
            Some(On::Session(held, open.loss.clone()))
        };
        let opening = {
            let mut stands = self.stands();
            if let Some(held) = stands.open.as_mut().and_then(holds) {
                return Ok(held);
            }
            stands.opening(client)
        };
        let closed = || Error::Transport(CLOSED.into());
        let opened = opening.await;
        match opened.unwrap_or_else(|oneshot::Canceled| Err(closed()))? {
            Opened::Stands => {
                let held = self.stands().open.as_mut().and_then(holds);
                held.ok_or_else(closed)
            }
            Opened::ServesNone(capabilities) => {
                client.heard_capabilities(capabilities.clone());
                Ok(On::Socket(capabilities))
            }
        }
    }

    fn stands(&self) -> MutexGuard<'_, Stands> {
        self.stands.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Stands {
    /// The opening under way, or one begun here: one that has told its end is not joined.
    fn opening(&mut self, client: &Client) -> Shared<Opening> {
        let under_way = self.opening.as_ref().and_then(WeakShared::upgrade);
        if let Some(opening) = under_way.filter(|opening| opening.peek().is_none()) {
            return opening;
        }
        let (tell, opening) = oneshot::channel();
        let opening = opening.shared();
        self.opening = opening.downgrade();
        drop(rt::task::spawn(opens(client.clone(), tell)));
        opening
    }
}

/// Opens the session for everyone who waits for it, unless the last of them is gone or the way to the node is
/// told gone, which ends what is opening over it as it ends what is open.
async fn opens(client: Client, mut tell: oneshot::Sender<Result<Opened>>) {
    let gone = pin!(client.session.lost.next());
    let opening = pin!(opened(&client));
    let told = match select(opening, select(gone, tell.cancellation())).await {
        Either::Left((told, _)) => told,
        Either::Right(_) => return,
    };
    drop(tell.send(told));
}

/// Which way leads to the node is settled anew before it is asked, as for any socket, so an address that
/// moved to something else is not asked alone.
async fn opened(client: &Client) -> Result<Opened> {
    client.http().lost(client.endpoint());
    let capabilities = client.capabilities().await?;
    if !capabilities.serves(SESSION_FOLLOWS) {
        return Ok(Opened::ServesNone(capabilities));
    }
    let url = ws(&client.url(route::SESSION));
    let node = client.http().duplex(&url, None).await?;
    let (follows, loss) = (Follows::default(), Loss::default());
    let open = Open {
        unasked: follows.heads(),
        follows: follows.clone(),
        loss: loss.clone(),
        capabilities,
    };
    let session = Arc::downgrade(&client.session);
    drop(rt::task::spawn(driven(session, node, follows, loss)));
    client.session.stands().open = Some(open);
    Ok(Opened::Stands)
}

async fn driven(session: Weak<Session>, (node, mut told): Duplex, follows: Follows, loss: Loss) {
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
                Some(Err(error)) => {
                    if let Some(session) = session.upgrade() {
                        session.connects_anew();
                    }
                    return loss.told(&follows, why(error));
                }
                None => return loss.told(&follows, CLOSED.into()),
            }
        }
    };
    match select(std::pin::pin!(asking), std::pin::pin!(hearing)).await {
        Either::Left(((), _)) | Either::Right(((), _)) => {}
    }
}

const CLOSED: Both<&str> = Both::new("the node closed the session", "노드가 연결을 닫았습니다");
const FINISHED: Both<&str> = Both::new("the node ended the follow", "노드가 따라가기를 끝냈습니다");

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
            Ended::Finished => Error::Transport(FINISHED.into()),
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

/// What the far end of a lane says, as the node carries it here. That the session ended is an error instead, since
/// it says nothing of the far end.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaneSaid {
    /// Bytes in the order they were written, cut anywhere.
    Bytes(Vec<u8>),
    /// The far end finished its stream: the last thing said.
    Finished,
    /// The way from the node to the far end broke first, in the node's words: the last thing said.
    Broken(String),
}

/// What a lane is told, holding the session as [`pushes`] does.
pub(crate) fn said(
    session: Arc<Session>,
    listening: Listening,
    loss: Loss,
) -> impl Stream<Item = Result<LaneSaid>> {
    futures::stream::unfold(
        (session, listening, loss),
        |(session, mut listening, loss)| async move {
            let told = poll_fn(|cx| listening.poll_next(cx)).await?;
            let said = match told {
                Ok(bytes) => Ok(LaneSaid::Bytes(bytes)),
                Err(Ended::Finished) => Ok(LaneSaid::Finished),
                Err(Ended::Cut(why)) => Ok(LaneSaid::Broken(why)),
                Err(ended) => Err(loss.ended(ended)),
            };
            Some((said, (session, listening, loss)))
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
