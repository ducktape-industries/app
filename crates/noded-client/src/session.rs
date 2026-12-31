//! What this process keeps to a node, whichever clients ask: the connections its requests go over, what the node last
//! said of itself (`crate::known`), and the one session (`/v1/session`). Every follow, every lane listened on and every
//! reader of the heads is on the session, it is opened once for all that wait, and it is open while any of them reads.
//! A node that serves no follows on a session says so once to all that wait, each then on its own socket. Where another
//! way leads to the node than the one it was opened by (`crate::ways`), it goes on as another opened there, and the
//! first is let go once nobody reads it.
use std::collections::HashMap;
use std::future::poll_fn;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::task::Poll;
use std::time::Duration;

use ducktape_locale::Phrase;
use futures::channel::oneshot;
use futures::future::{Either, FutureExt as _, Shared, WeakShared, select};
use futures::{Stream, StreamExt as _};
use tokio::sync::watch;

use crate::capabilities::{Capabilities, SESSION_FOLLOWS};
use crate::known::Known;
use crate::net::{self, Duplex, Leaves, Lost, Net};
use crate::wire::follows::{Ended, Following, Follows, Heads, Listening};
use crate::wire::{Head, Pushed, route};
use crate::words::own;
use crate::{Client, Error, READ_CONNECT, READ_IDLE, Result, refusal, ws};

pub(crate) struct Session {
    stands: Mutex<Stands>,
    known: Mutex<Known>,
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
pub(crate) enum Opened {
    Stands,
    ServesNone(Capabilities),
}

/// Where a node of this session tells what is asked of it.
pub(crate) enum On<Held> {
    Session(Held, Loss),
    /// A node that names no follows on a session: a socket each.
    Socket(Capabilities),
}

type Sessions = Mutex<HashMap<String, Weak<Session>>>;

#[cfg(not(any(test, feature = "test-support")))]
fn sessions() -> &'static Sessions {
    static SESSIONS: OnceLock<Sessions> = OnceLock::new();
    SESSIONS.get_or_init(Sessions::default)
}

/// A test's sessions are its own thread's, as what it reaches is: tests run at once in one process, and two at one address
/// would otherwise wait for one ask, the one that carried it waking the other from its own thread.
#[cfg(any(test, feature = "test-support"))]
fn sessions() -> &'static Sessions {
    thread_local! {
        static SESSIONS: &'static Sessions = Box::leak(Box::default());
    }
    SESSIONS.with(|sessions| *sessions)
}

pub(crate) fn of(base: &str) -> Arc<Session> {
    let mut sessions = sessions().lock().unwrap_or_else(PoisonError::into_inner);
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
            known: Mutex::default(),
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
    /// everyone who finds none waits for together, opened as the node says what it serves. A node that does not
    /// say is that error to all of them, never a node that serves no follows.
    pub(crate) async fn on<Held>(
        &self,
        client: &Client,
        ask: impl Fn(&Follows, &Capabilities) -> Option<Held>,
    ) -> Result<On<Held>> {
        let holds = |open: &mut Open| {
            let held = ask(&open.follows, &open.capabilities)?;
            open.unasked = None;
            Some(On::Session(held, open.loss.clone()))
        };
        let opening = {
            let mut stands = self.stands();
            if let Some(held) = stands.open.as_mut().and_then(holds) {
                return Ok(held);
            }
            stands.opening(client)
        };
        let closed = || Error::Transport(CLOSED);
        let opened = opening.await;
        match opened.unwrap_or_else(|oneshot::Canceled| Err(closed()))? {
            Opened::Stands => {
                let held = self.stands().open.as_mut().and_then(holds);
                held.ok_or_else(closed)
            }
            Opened::ServesNone(capabilities) => Ok(On::Socket(capabilities)),
        }
    }

    /// The opening of the session where none stands, for whoever makes the pass it asks with there meanwhile.
    pub(crate) fn opens(&self, client: &Client) -> Option<Shared<Opening>> {
        let mut stands = self.stands();
        let is_open = (stands.open.as_ref()).is_some_and(|open| open.follows.heads().is_some());
        (!is_open).then(|| stands.opening(client))
    }

    pub(crate) fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads the heads on the session that stands now.
    fn heads(&self) -> Option<(Heads, Loss)> {
        let mut stands = self.stands();
        let open = stands.open.as_mut()?;
        let heads = open.follows.heads()?;
        open.unasked = None;
        Some((heads, open.loss.clone()))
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

/// Whether the address leads to the node is settled anew before it is asked, as for any socket, so one that
/// moved to something else is not asked alone. The socket is asked for beside what the node serves, so that a session
/// takes one round and not two, except of a node that is known to serve none. That is a start ahead and no more: one
/// that did not come, or is to be left by the time the node has said, is asked for as if it had not been.
async fn opened(client: &Client) -> Result<Opened> {
    client.http().doubts_address(client.endpoint());
    let known = client.session.known().capabilities.clone();
    let may_serve = known.is_none_or(|known| known.serves(SESSION_FOLLOWS));
    let url = ws(&client.url(route::SESSION));
    let dials = || client.http().duplex_that_leaves(&url);
    let mut socket = pin!(dials());
    let mut beside = None;
    let capabilities = {
        let mut serves = pin!(client.capabilities());
        let asked = poll_fn(|cx| {
            if may_serve
                && beside.is_none()
                && let Poll::Ready(socket) = socket.as_mut().poll(cx)
            {
                beside = Some(socket);
            }
            serves.as_mut().poll(cx)
        });
        asked.await?
    };
    if !capabilities.serves(SESSION_FOLLOWS) {
        return Ok(Opened::ServesNone(capabilities));
    }
    let mut ahead = match beside {
        Some(socket) => socket.ok(),
        None => Some(socket.await?),
    };
    let left = ahead
        .as_mut()
        .and_then(|(_, leaves)| leaves.next().now_or_never());
    let (node, leaves) = match ahead.filter(|_| left.is_none()) {
        Some(ahead) => ahead,
        None => dials().await?,
    };
    let (follows, loss) = (Follows::default(), Loss::default());
    let open = Open {
        unasked: follows.heads(),
        follows: follows.clone(),
        loss: loss.clone(),
        capabilities,
    };
    let session = Arc::downgrade(&client.session);
    let goes_on = goes_on(
        session.clone(),
        client.endpoint().to_owned(),
        leaves,
        loss.clone(),
    );
    drop(rt::task::spawn(driven(
        session, node, goes_on, follows, loss,
    )));
    client.session.stands().open = Some(open);
    Ok(Opened::Stands)
}

/// Opens the session once more, as whoever finds none does, each time it is to leave the way it was opened by, and has
/// what is read on this one go on there. One that does not open leaves this one as it stands.
async fn goes_on(session: Weak<Session>, base: String, mut leaves: Leaves, loss: Loss) {
    while leaves.next().await.is_some() {
        let Some(session) = session.upgrade() else {
            return;
        };
        let client = Client::on(base.clone(), session);
        let opening = client.session.stands().opening(&client);
        let stands_elsewhere = matches!(opening.await, Ok(Ok(Opened::Stands)));
        if stands_elsewhere {
            return loss.goes_on();
        }
    }
}

async fn driven(
    session: Weak<Session>,
    (node, mut told): Duplex,
    goes_on: impl Future<Output = ()>,
    follows: Follows,
    loss: Loss,
) {
    let asking = async {
        while let Some(ask) = poll_fn(|cx| follows.poll_ask(cx)).await {
            if node.unbounded_send(ask).is_err() {
                return loss.told(&follows, CLOSED);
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
                None => return loss.told(&follows, CLOSED),
            }
        }
    };
    let goes_on = goes_on.then(|()| std::future::pending::<()>());
    let asking = pin!(asking);
    let hearing = pin!(hearing);
    let goes_on = pin!(goes_on);
    match select(select(asking, hearing), goes_on).await {
        Either::Left(_) | Either::Right(_) => {}
    }
}

const CLOSED: Phrase = crate::sentences::node_closed_session;
const FINISHED: Phrase = crate::sentences::node_ended_follow;
const GOES_ON: Phrase = crate::sentences::session_goes_on_elsewhere;

fn why(error: Error) -> Phrase {
    match error {
        Error::Unreachable(why) | Error::Transport(why) | Error::Offline(why) => why,
        error => error.said(),
    }
}

/// Why this side says the session ended. `Follows` hands its readers one text, so what was said is kept here
/// as a sentence, and a reader told that text gets it; what the node said stays in the node's words. Its readers
/// hear here too that the session goes on as another, which ends nothing on this one.
#[derive(Clone, Default)]
pub(crate) struct Loss {
    why: Arc<OnceLock<Phrase>>,
    goes_on: Arc<watch::Sender<bool>>,
}

impl Loss {
    fn told(&self, follows: &Follows, why: Phrase) {
        follows.lost(&self.why.get_or_init(|| why).english());
    }

    fn goes_on(&self) {
        self.goes_on.send_replace(true);
    }

    /// What `told` comes to, or none once the session goes on as another.
    async fn unless_it_goes_on<T>(&self, told: impl Future<Output = T>) -> Option<T> {
        let mut goes_on = self.goes_on.subscribe();
        let goes_on = async move {
            let _ = goes_on.wait_for(|goes_on| *goes_on).await;
        };
        match select(pin!(told), pin!(goes_on)).await {
            Either::Left((told, _)) => Some(told),
            Either::Right(_) => None,
        }
    }

    pub(crate) fn ended(&self, ended: Ended) -> Error {
        let said = |told: &str| {
            let said = self.why.get()?;
            (said.english().as_str() == told).then(|| said.clone())
        };
        match ended {
            Ended::Refused { status, body } => refusal(status, true, &body),
            Ended::Finished => Error::Transport(FINISHED),
            Ended::Cut(why) => Error::Transport(own(why)),
            Ended::Lost(why) => Error::Transport(said(&why).unwrap_or_else(|| own(why))),
        }
    }
}

/// `told` until its session goes on as another, which ends it as the session's loss does: whoever follows it
/// asks again, and finds that one.
pub(crate) fn until_it_goes_on<T>(
    told: impl Stream<Item = Result<T>> + Unpin,
    loss: Loss,
) -> impl Stream<Item = Result<T>> {
    futures::stream::unfold(Some((told, loss)), |told| async move {
        let (mut told, loss) = told?;
        let next = loss.unless_it_goes_on(told.next()).await;
        match next {
            Some(item) => Some((item?, Some((told, loss)))),
            None => Some((Err(Error::Transport(GOES_ON)), None)),
        }
    })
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

/// The heads, holding the session as [`pushes`] does, and going on with it: the newest is the same on either.
pub(crate) fn heads(
    session: Arc<Session>,
    heads: Heads,
    loss: Loss,
) -> impl Stream<Item = Result<Head>> {
    futures::stream::unfold(
        (session, heads, loss),
        |(session, mut heads, mut loss)| async move {
            let head = loop {
                let next = poll_fn(|cx| heads.poll_next(cx));
                let head = loss.unless_it_goes_on(next).await;
                match head {
                    Some(head) => break head?,
                    None => (heads, loss) = session.heads()?,
                }
            };
            Some((
                head.map_err(|ended| loss.ended(ended)),
                (session, heads, loss),
            ))
        },
    )
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests;
