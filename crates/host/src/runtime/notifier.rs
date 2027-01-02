//! The one notifier each listed program's view may carry, a [`View`] with no tree on a thread of its own:
//! started and stopped with the roster and the connection, and answered as a view is. It decides what
//! becomes a notice, and what it asks the window thread reaches its network's `Seats`.
use super::*;
use crate::backend::views::Program;
use crate::contract::{Entries, Preparation};
use roster::Network;

/// The instance a notifier's requests and perf samples go under: no pane's.
pub(crate) const INSTANCE: u64 = u64::MAX;

pub(crate) fn is_a_panes(instance: u64) -> bool {
    ![INSTANCE, super::answers::INSTANCE].contains(&instance)
}

/// A part of a view's module that runs alone: how it is entered, the instance it goes under, the section its own
/// manifest is in, the memory it is counted as and what the log calls it.
pub(super) struct Part {
    pub(super) entries: Entries,
    pub(super) instance: u64,
    pub(super) manifest: &'static str,
    pub(super) memory: crate::memory::Group,
    pub(super) called: &'static str,
}

pub(super) const NOTIFIER: &Part = &Part {
    entries: Entries::Notifier,
    instance: INSTANCE,
    manifest: view_wire::manifest::NOTIFIER_MANIFEST_SECTION,
    memory: crate::memory::Group::Notifier,
    called: "notifier",
};

const UNATTENDED: [Capability; 7] = [
    Capability::Op,
    Capability::Invite,
    Capability::Link,
    Capability::Clipboard,
    Capability::Web,
    Capability::Browse,
    Capability::Artifact,
];

/// One part started: the code it is of, the connection it was started on, and
/// its stop, whose receiver its run holds for as long as it goes on.
pub(super) struct Running {
    code: abi::BlobId,
    rev: u64,
    stop: tokio::sync::watch::Sender<bool>,
}

impl Running {
    pub(super) fn started(
        code: abi::BlobId,
        rev: u64,
    ) -> (Self, tokio::sync::watch::Receiver<bool>) {
        let (stop, stopped) = tokio::sync::watch::channel(false);
        (Self { code, rev, stop }, stopped)
    }

    pub(super) fn goes_on(&self, listed: Option<&(abi::BlobId, bool)>, rev: u64) -> bool {
        self.rev == rev && listed.map(|(code, _)| code) == Some(&self.code)
    }

    /// Its run is over: the code carries none, did not load, or trapped.
    fn ended(&self) -> bool {
        self.stop.is_closed()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.send_replace(true);
    }
}

/// The notifiers of one network, by program: each that runs, and each that [`ended`](Running::ended)
/// and so is not started again by the reads that list the same code.
#[derive(Default)]
pub(super) struct Notifiers {
    running: Mutex<HashMap<&'static str, Running>>,
    /// How many hold that the one that finds ([`slot::finds`]) is on its way: until it listens, or none will.
    to_come: tokio::sync::watch::Sender<usize>,
    /// Held while it waits for a read to start it: from a connect until the network's programs are read,
    /// and from a read of its code that no node answered until the next.
    awaits_a_read: Mutex<Option<ToCome>>,
}

/// Held by whoever brings the one that finds, one start's beside the next one's.
pub(super) struct ToCome(tokio::sync::watch::Sender<usize>);

impl ToCome {
    fn new(held: &tokio::sync::watch::Sender<usize>) -> Self {
        held.send_if_modified(|held| {
            *held += 1;
            *held == 1
        });
        Self(held.clone())
    }
}

impl Drop for ToCome {
    fn drop(&mut self) {
        self.0.send_if_modified(|held| {
            *held -= 1;
            *held == 0
        });
    }
}

/// One notifier to start: its program, the code it is in and whether that is the view itself, what stops
/// it, and, of the one that finds, that it is on its way.
struct Starting {
    program: &'static str,
    code: abi::BlobId,
    bare: bool,
    stopped: tokio::sync::watch::Receiver<bool>,
    to_come: Option<ToCome>,
}

impl Network {
    /// Its `Seats` hands the notifiers the session it hands every seat.
    pub(crate) fn set_props(&self, session: Props) {
        if let Some(chain) = self.chain() {
            super::notify::session_moved(chain, &session);
        }
        self.props.send_if_modified(|props| {
            let moved = props.as_ref() != Some(&session);
            *props = Some(session);
            moved
        });
    }

    pub(crate) fn set_key(&self, key: Vec<u8>) {
        self.key.send_if_modified(|held| {
            let moved = held.as_ref() != Some(&key);
            *held = Some(key);
            moved
        });
    }

    pub(crate) fn set_reader_to_come(&self, to_come: bool) {
        self.reader_to_come
            .send_if_modified(|held| std::mem::replace(held, to_come) != to_come);
    }

    /// What its notifiers ask the app to move, each with its program, for
    /// the window thread (its `Seats` routes it as a pane's). Installing it
    /// replaces the one before.
    pub(crate) fn intents(
        &self,
    ) -> futures::channel::mpsc::UnboundedReceiver<(&'static str, Intent)> {
        let (send, receive) = futures::channel::mpsc::unbounded();
        *lock(&self.said) = Some(send);
        receive
    }

    pub(crate) fn said(&self, program: &'static str, intent: Intent) {
        if let Some(send) = &*lock(&self.said) {
            let _ = send.unbounded_send((program, intent));
        }
    }

    /// More than none while the notifier that finds here is on its way: what is typed is still looked for.
    pub(crate) fn finders_to_come(&self) -> tokio::sync::watch::Receiver<usize> {
        self.notifiers.to_come.subscribe()
    }

    /// Over once the notifier that finds here listens, or none will.
    pub fn finder_settles(&self) -> impl Future<Output = ()> + use<> {
        let mut to_come = self.finders_to_come();
        async move {
            let _ = to_come.wait_for(|held| *held == 0).await;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn finder_to_come_for_test(&self) -> impl Sized + use<> {
        ToCome::new(&self.notifiers.to_come)
    }
}

impl Notifiers {
    /// A node was reached, whose programs are read next.
    pub(super) fn reached(&self) {
        let to_come = ToCome::new(&self.to_come);
        *lock(&self.awaits_a_read) = Some(to_come);
    }

    /// A read of the network's programs failed: the one that finds is still to come only where another
    /// read follows by itself, or a later connection's does.
    pub(super) fn unlisted(&self, asked_of: &Connection, failure: &super::seat::Failure) {
        let mut awaits_a_read = lock(&self.awaits_a_read);
        if !failure.asks_again_by_itself() && !asked_of.stale() {
            *awaits_a_read = None;
        }
    }

    pub(super) fn reconcile(&self, asked_of: &Connection, programs: &[Program]) {
        let Some(starting) = self.starting(asked_of, programs) else {
            return;
        };
        #[cfg(any(test, feature = "test-support"))]
        let starting = with_this_threads_prefs(starting);
        if let Err(error) = rt::task::worker("notifiers", starting) {
            tracing::warn!(target: "ducktape::app", %error, "no thread to find the notifiers on");
        }
    }

    /// What [`Self::reconcile`] has to start; `None` where every one listed was started before.
    pub(super) fn starting(
        &self,
        asked_of: &Connection,
        programs: &[Program],
    ) -> Option<impl Future<Output = ()> + use<>> {
        let wanted = wanted(programs);
        let finds = asked_of.on.roster().slotted();
        let mut running = lock(&self.running);
        running.retain(|program, run| run.goes_on(wanted.get(program), asked_of.rev));
        let mut starting = Vec::new();
        for (program, (code, bare)) in wanted {
            if !running.contains_key(program) {
                let (run, stopped) = Running::started(code, asked_of.rev);
                running.insert(program, run);
                let to_come = (finds == Some(program)).then(|| ToCome::new(&self.to_come));
                starting.push(Starting {
                    program,
                    code,
                    bare,
                    stopped,
                    to_come,
                });
            }
        }
        *lock(&self.awaits_a_read) = None;
        (!starting.is_empty()).then(|| start(starting, asked_of.clone()))
    }

    /// Every notifier stopped.
    pub(super) fn stop_all(&self) {
        lock(&self.running).clear();
        *lock(&self.awaits_a_read) = None;
    }

    /// The views start over (`Network::views_start_over`): each one that ended is let go, for the
    /// roster read that follows to start.
    pub(super) fn start_over(&self) {
        lock(&self.running).retain(|_, run| !run.ended());
    }

    /// The code of `program`'s notifier, the one `stopped` stops, could not be read, so the next read that
    /// lists it starts it: the one that finds is `to_come` where a read follows by itself.
    fn unread(
        &self,
        program: &str,
        stopped: &tokio::sync::watch::Receiver<bool>,
        to_come: Option<ToCome>,
    ) {
        let mut running = lock(&self.running);
        let started_again_since = *stopped.borrow();
        if !started_again_since {
            running.remove(program);
            if to_come.is_some() {
                *lock(&self.awaits_a_read) = to_come;
            }
        }
    }

    /// The programs a notifier was started for.
    #[cfg(test)]
    pub(super) fn running(&self) -> Vec<&'static str> {
        let mut running: Vec<_> = lock(&self.running).keys().copied().collect();
        running.sort();
        running
    }
}

pub(super) fn wanted(programs: &[Program]) -> HashMap<&'static str, (abi::BlobId, bool)> {
    programs
        .iter()
        .map(|program| (intern(&program.name), (program.code, program.bare)))
        .collect()
}

/// A test's prefs are its own thread's (`backend::prefs`): `run`, polled on another, reads the same.
#[cfg(any(test, feature = "test-support"))]
pub(super) fn with_this_threads_prefs<R: Future>(run: R) -> impl Future<Output = R::Output> {
    let prefs = crate::backend::read_prefs().unwrap_or_default();
    async move {
        crate::backend::edit_prefs(move |kept| *kept = prefs.clone());
        run.await
    }
}

async fn start(programs: Vec<Starting>, asked_of: Connection) {
    let (first, rest): (Vec<_>, Vec<_>) = programs
        .into_iter()
        .partition(|starting| starting.to_come.is_some());
    start_each(first, &asked_of).await;
    let (mut here, mut at_the_node) = (Vec::new(), Vec::new());
    for starting in rest {
        match needs_the_node(&starting, &asked_of).await {
            true => at_the_node.push(starting),
            false => here.push(starting),
        }
    }
    start_each(here, &asked_of).await;
    for starting in at_the_node {
        let panes = super::seat::every_pane_has_its_code(&asked_of.on);
        let _stopped = until_stopped(starting.stopped.clone(), panes).await;
        start_each(vec![starting], &asked_of).await;
    }
}

async fn needs_the_node(starting: &Starting, asked_of: &Connection) -> bool {
    let Starting { code, bare, .. } = starting;
    match &asked_of.components {
        Some(components) if view_may_notify(components, code) => {
            let view = crate::backend::views::Component::View;
            !components.is_here(*code, *bare, view).await
        }
        _ => false,
    }
}

/// Each of `programs`' notifiers out of its code, each on a thread of its own until its stop.
/// They are found and loaded one after another on one thread, so a set's
/// first read holds one blob's pieces at a time, on one thread, whatever
/// the roster lists.
async fn start_each(programs: Vec<Starting>, asked_of: &Connection) {
    let codes = (programs.iter())
        .filter(|starting| !*starting.stopped.borrow())
        .map(|starting| (starting.code, starting.bare))
        .collect();
    let ahead = read_ahead(codes, asked_of).await;
    for starting in programs {
        let Starting {
            program,
            code,
            bare,
            stopped,
            to_come,
        } = starting;
        if *stopped.borrow() {
            continue;
        }
        let preparation = match to_come.is_some() {
            true => Preparation::Needed,
            false => Preparation::Ahead,
        };
        let loaded = NOTIFIER.load(program, &code, bare, ahead.as_ref(), asked_of, preparation);
        let Some(loaded) = until_stopped(stopped.clone(), loaded).await else {
            continue;
        };
        let Some(network) = asked_of.on.get() else {
            continue;
        };
        let notifier = match loaded {
            Ok(Some(Ok(notifier))) => notifier,
            Ok(Some(Err(reason))) => {
                NOTIFIER.refused(program, &reason);
                continue;
            }
            Ok(None) => continue,
            Err(error) => {
                NOTIFIER.refused(program, &error.to_string());
                let is_asked_again = super::seat::Failure::of(error).asks_again_by_itself();
                let to_come = to_come.filter(|_| is_asked_again);
                network.notifiers.unread(program, &stopped, to_come);
                if is_asked_again {
                    network.roster.asks_at_the_next_block();
                }
                continue;
            }
        };
        let (session, key) = (network.props.subscribe(), network.key.subscribe());
        let run = async move {
            let _stopped =
                until_stopped(stopped, NOTIFIER.drive(notifier, session, key, to_come)).await;
        };
        #[cfg(any(test, feature = "test-support"))]
        let run = with_this_threads_prefs(run);
        if let Err(error) = rt::task::worker(&format!("notifier {program}"), run) {
            tracing::warn!(target: "ducktape::app", program, %error, "no thread to run the notifier on");
        }
    }
}

/// What each view a start read came to, by its code and whether that is the view itself.
type ReadAhead = std::collections::BTreeMap<(abi::BlobId, bool), crate::backend::views::Read>;

async fn read_ahead(codes: Vec<(abi::BlobId, bool)>, asked_of: &Connection) -> Option<ReadAhead> {
    let components = asked_of.components.as_ref()?;
    let may_notify = codes
        .into_iter()
        .filter(|(code, _)| view_may_notify(components, code))
        .collect::<Vec<_>>();
    let view = crate::backend::views::Component::View;
    Some(components.prefetch(&may_notify, view).await)
}

fn view_may_notify(components: &crate::backend::views::Components, code: &abi::BlobId) -> bool {
    components.lifted(code).is_none_or(|lifted| lifted.notifies)
}

impl Part {
    pub(super) async fn load(
        &self,
        program: &'static str,
        code: &abi::BlobId,
        bare: bool,
        ahead: Option<&ReadAhead>,
        asked_of: &Connection,
        preparation: Preparation,
    ) -> Result<Option<Result<View, String>>, crate::backend::blobs::Fetch> {
        let Some(view) = self.carried(code, bare, ahead, asked_of).await? else {
            return Ok(None);
        };
        if let Some(components) = &asked_of.components {
            components.prepares(code, &view.sha256());
        }
        Ok(Some(
            self.seated(program, &view, asked_of, preparation).await,
        ))
    }

    pub(super) fn refused(&self, program: &str, reason: &str) {
        let part = self.called;
        tracing::warn!(target: "ducktape::app", program, part, reason, "part of a view not started");
    }

    fn shown(&self, program: &str) -> String {
        format!("{program} {}", self.called)
    }

    async fn carried(
        &self,
        code: &abi::BlobId,
        bare: bool,
        ahead: Option<&ReadAhead>,
        asked_of: &Connection,
    ) -> Result<Option<crate::backend::blobs::Blob>, crate::backend::blobs::Fetch> {
        use crate::backend::views::{section, view_of};
        let read = match (ahead, &asked_of.client) {
            (Some(ahead), _) => (ahead.get(&(*code, bare)).cloned()).transpose()?.flatten(),
            (None, Some(client)) => view_of(client, code, bare, || {}).await?,
            (None, None) => None,
        };
        Ok(read
            .map(|(view, _)| view)
            .filter(|view| section(view, self.manifest).is_some()))
    }

    fn listing(&self, bytes: &[u8], shown: &str) -> Result<(Listing, Vec<String>), String> {
        let (manifest, unknown) = crate::backend::views::section(bytes, self.manifest)
            .and_then(|text| std::str::from_utf8(text).ok())
            .and_then(view_wire::manifest::Manifest::parse_noting)
            .ok_or_else(|| format!("{shown}: its manifest cannot be read"))?;
        let listing = Listing {
            name: Phrase::as_is(manifest.name),
            capabilities: manifest.capabilities,
            wire: manifest.wire_id,
            ..Listing::default()
        };
        Ok((listing, unknown))
    }

    pub(super) async fn seated(
        &self,
        program: &'static str,
        view: &crate::backend::blobs::Blob,
        connection: &Connection,
        preparation: Preparation,
    ) -> Result<View, String> {
        let shown = self.shown(program);
        let (listing, unknown) = self.listing(view, &shown)?;
        if !unknown.is_empty() {
            tracing::warn!(target: "ducktape::app", reason = "capability_unknown",
                "{shown}: it declares {unknown:?}, which this app does not know");
        }
        if let Some(capability) = listing
            .capabilities
            .iter()
            .find(|capability| UNATTENDED.contains(capability))
        {
            return Err(format!(
                "{shown}: it runs with no one in front of it, and declares `{}`",
                capability.as_str()
            ));
        }
        let runner = crate::contract::runner();
        // held until the instance holds the code itself
        let code = view.sha256();
        let _held = View::prepare(&**runner, code, view.code(), &shown, preparation)
            .await
            .map_err(|failure| failure.to_string())?;
        let mut part = View::seated(
            crate::contract::SeatId(program, self.instance),
            runner,
            code,
            listing,
            &shown,
            connection.clone(),
            self.entries,
        )
        .await
        .map_err(|why| why.english().to_string())?;
        part.kept = None;
        Ok(part)
    }

    pub(super) async fn drive(
        &self,
        mut running: View,
        mut session: tokio::sync::watch::Receiver<Option<Props>>,
        mut key: tokio::sync::watch::Receiver<Option<Vec<u8>>>,
        mut to_come: Option<ToCome>,
    ) {
        let program = running.program;
        let shown = self.shown(program);
        if let Err(reason) = running.inited(&shown).await {
            return self.refused(program, &reason.english());
        }
        let mut answered = running.replies.changes();
        let mut seated = session.borrow().clone();
        let gauge = crate::memory::track(self.memory, program.to_owned(), running.hash);
        loop {
            answered.borrow_and_update();
            let key_now = key.borrow_and_update().clone();
            let current = session.borrow_and_update().clone();
            if super::seat::rekeyed(seated.as_ref(), current.as_ref()) {
                match running.restarted(&shown).await {
                    Ok(fresh) => {
                        running = fresh;
                        answered = running.replies.changes();
                    }
                    Err(reason) => {
                        let reason = format!("not again under the new key: {}", reason.english());
                        return self.refused(program, &reason);
                    }
                }
            }
            seated.clone_from(&current);
            running.set_key(key_now);
            let again = redrawn(&mut running, &current).await;
            drop(to_come.take());
            gauge.set(running.memory_bytes() as u64, running.memory_resident());
            let network = running.connection.on.get();
            for intent in std::mem::take(&mut running.intents) {
                if let Some(network) = &network {
                    network.said(program, intent);
                }
            }
            if let Some(fault) = &running.fault {
                let part = self.called;
                tracing::warn!(target: "ducktape::app", program, part,
                    reason = "notifier_trapped", error = %fault, "part of a view ended");
                return;
            }
            let busy = running.frame.busy;
            let due = kernel::next_tick(&running.clocks);
            if again {
                if busy {
                    tokio::task::yield_now().await;
                }
                continue;
            }
            tokio::select! {
                _ = answered.changed() => {}
                _ = session.changed() => {}
                _ = key_moved(&mut key) => {}
                _ = sleep_until(due) => {}
            }
        }
    }
}

pub(super) async fn until_stopped<T>(
    mut stopped: tokio::sync::watch::Receiver<bool>,
    run: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = stopped.wait_for(|stopped| *stopped) => None,
        ran = run => Some(ran),
    }
}

async fn key_moved(key: &mut tokio::sync::watch::Receiver<Option<Vec<u8>>>) {
    if key.changed().await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// One redraw of `notifier`, its tick's answer awaited on this thread (it
/// lands at once where the runner runs calls in place, later on a view's
/// own thread or JSC): whether it is due again at
/// once.
async fn redrawn(notifier: &mut View, props: &Option<Props>) -> bool {
    match notifier.begin_redraw(props) {
        Redraw::Quiet => return false,
        Redraw::Ready => {}
        Redraw::Ticking => {
            let landing = notifier.landing();
            let landed = view::next(&landing).await;
            notifier.redraw_landed(landed);
        }
    }
    notifier.finish_redraw(props)
}

/// Until `due`, or never.
async fn sleep_until(due: Option<rt::time::Instant>) {
    match due {
        Some(due) => rt::time::sleep_until(due).await,
        None => std::future::pending().await,
    }
}

/// Where a network's notifiers' intents go, each with its program.
pub type Said = futures::channel::mpsc::UnboundedSender<(&'static str, Intent)>;

/// A turn's answers as a notifier built at `level` takes them: the answers
/// and stream items, the only events a notifier hears (it has no tree, no
/// theme, no pane), in the wire's codec, or in borsh below `BODIES_LEVEL`.
pub(super) fn answers(events: Vec<wire::Event>, level: u32) -> Vec<u8> {
    let answers: Vec<wire::notifier::Answer> = events
        .into_iter()
        .filter_map(|event| match event {
            wire::Event::Response { id, result, done } => {
                Some(wire::notifier::Answer { id, result, done })
            }
            _ => None,
        })
        .collect();
    match level < wire::BODIES_LEVEL {
        true => borsh::to_vec(&answers).expect("answers encode"),
        false => wire::encode(&answers),
    }
}

/// A notifier's turn, as the frame a view would have answered with nothing
/// drawn: its requests, its cancels and whether it is busy.
pub(super) fn turn(
    bytes: &[u8],
    level: u32,
) -> Result<(wire::Frame, wire::SanitizeReport), String> {
    let turn: wire::notifier::Turn = match level < wire::BODIES_LEVEL {
        true => borsh::from_slice(bytes).map_err(|error| error.to_string())?,
        false => wire::decode(bytes)?,
    };
    let frame = wire::Frame {
        requests: turn.requests,
        cancels: turn.cancels,
        busy: turn.busy,
        unchanged: true,
        ..wire::Frame::default()
    };
    Ok((frame, Default::default()))
}

#[cfg(test)]
pub(crate) mod tests;
