//! Each program's NOTIFIER: the headless half of its view, which the view's
//! own module carries beside the view (its `ducktape.notify.manifest`
//! section and `notify_init`/`notify_tick`). The programs SDK's
//! `view::Notifier`. The program decides there what becomes
//! a notice, for whom, in what words, under what tag and link, and when it
//! is taken down; the app runs it and carries what it asks, as it does a
//! view's. No program is named here, and no notice is judged here.
//!
//! One runs per program each network lists, whatever panes are
//! open, on a thread of its own: never on the window thread, never on the
//! kernel's runtime. It is a [`View`] with no tree (`View::notifier`),
//! seated by the shell's runner as a view is, by `Entries::Notifier`
//! (`contract::ViewInstance`: no `snapshot`/`restore`, its tick
//! answering a turn): a
//! view's manifest and memory budget, its requests routed as
//! a view's (`View::answer`, the kernel contract), its props the session
//! every view gets. Its manifest may not declare what needs the person in
//! front of it ([`UNATTENDED`]): it is refused before it starts.
//!
//! - A roster read starts one for each listed program whose code carries a
//!   notifier, and replaces one whose program's code moved. A view-only
//!   entry's blob is its view, which carries it the same way.
//! - It stops when its program leaves the roster, on a connect (the read
//!   after it starts each again, on the new node: what came meanwhile is
//!   the notifier's to catch up on, from what it keeps in its store), when
//!   the app leaves the network, and when the person blocks its program's
//!   notices ([`permission_moved`]); one let through again starts.
//! - One whose code could not be read is not kept as started: the next read of
//!   the roster starts it, and where no node could be asked the next block
//!   brings that read, as it does for a view.
//! - One that ended by itself (its code did not load, or trapped) is held off,
//!   since the same code would end again at every read: until other code is
//!   listed, a connect, or the views start over ([`Notifiers::start_over`]).
//!   One that runs is left running there: what it follows is the network's to
//!   open again (`kernel::node`'s standing questions), not a view's that a
//!   person looks at.
//! - What it asks the app to move (a badge, a notice posted) reaches the
//!   window thread over its network's intents, to that network's `Seats`.
use super::*;
use crate::backend::views::Program;
use notify::{Permission, Settings};
use roster::Network;

/// The instance a notifier's requests and perf samples go under: no pane's.
pub(crate) const INSTANCE: u64 = u64::MAX;

/// What a notifier may not declare: it runs with no one in front of it, so
/// nothing a person's press or yes admits (`link.visit`, the clipboard, an
/// op, an invite), and it draws nothing (`web`, `artifact`) and opens no page (`browse`).
const UNATTENDED: [Capability; 7] = [
    Capability::Op,
    Capability::Invite,
    Capability::Link,
    Capability::Clipboard,
    Capability::Web,
    Capability::Browse,
    Capability::Artifact,
];

/// One notifier started: the code it is of, the connection it was started on, and
/// its stop, whose receiver its run holds for as long as it goes on.
struct Running {
    code: abi::BlobId,
    rev: u64,
    stop: tokio::sync::watch::Sender<bool>,
}

impl Running {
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
}

impl Notifiers {
    /// After a roster read on `asked_of`: one notifier for each of
    /// `programs` the person has not blocked, on that connection, running
    /// the code listed now. A program blocked or gone, a code moved and an
    /// older connection stop theirs. The ones to start are found one after
    /// another on one thread ([`start`]): a program that ships none costs a
    /// read of its blob and no thread.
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
        let wanted = wanted(programs, &Settings::kept().blocked(&asked_of.chain));
        let mut running = lock(&self.running);
        running.retain(|program, run| {
            let listed = wanted.get(program).map(|(code, _)| code);
            run.rev == asked_of.rev && listed == Some(&run.code)
        });
        let mut starting = Vec::new();
        for (program, (code, bare)) in wanted {
            if !running.contains_key(program) {
                let (stop, stopped) = tokio::sync::watch::channel(false);
                let rev = asked_of.rev;
                running.insert(program, Running { code, rev, stop });
                starting.push((program, code, bare, stopped));
            }
        }
        (!starting.is_empty()).then(|| start(starting, asked_of.clone()))
    }

    /// Every notifier stopped.
    pub(super) fn stop_all(&self) {
        lock(&self.running).clear();
    }

    fn stop(&self, program: &str) {
        lock(&self.running).remove(program);
    }

    /// The views start over (`Network::views_start_over`): each one that ended is let go, for the
    /// roster read that follows to start.
    pub(super) fn start_over(&self) {
        lock(&self.running).retain(|_, run| !run.ended());
    }

    /// The code of `program`'s notifier, the one `stopped` stops, could not be read.
    fn unread(&self, program: &str, stopped: &tokio::sync::watch::Receiver<bool>) {
        let mut running = lock(&self.running);
        let started_again_since = *stopped.borrow();
        if !started_again_since {
            running.remove(program);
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

/// The notifiers `programs` want run, by program, with the code each runs
/// and whether that code is the view itself (a view-only entry's): every
/// listed entry's, but those `blocked` names.
fn wanted(programs: &[Program], blocked: &[String]) -> HashMap<&'static str, (abi::BlobId, bool)> {
    programs
        .iter()
        .filter(|program| !blocked.contains(&program.name))
        .map(|program| (intern(&program.name), (program.code, program.bare)))
        .collect()
}

/// The person's word on the notices of `chain`'s `program`: blocked stops
/// its notifier there, anything else starts it if the network lists the
/// program, on that network's connection and roster.
pub(crate) fn permission_moved(chain: &str, program: &str, permission: Permission) {
    let on_chain = |network: &std::sync::Arc<roster::Network>| network.chain() == Some(chain);
    for network in roster::networks().into_iter().filter(on_chain) {
        if permission == Permission::Block {
            network.notifiers.stop(program);
            continue;
        }
        let asked_of = lock(&network.connection).clone();
        if asked_of.client.is_some() {
            let programs = network.roster.lock().clone();
            network.notifiers.reconcile(&asked_of, &programs);
        }
    }
}

/// A test's prefs are its own thread's (`backend::prefs`): `run`, polled on another, reads the same.
#[cfg(any(test, feature = "test-support"))]
fn with_this_threads_prefs<R: Future>(run: R) -> impl Future<Output = R::Output> {
    let prefs = crate::backend::read_prefs().unwrap_or_default();
    async move {
        crate::backend::edit_prefs(move |kept| *kept = prefs.clone());
        run.await
    }
}

/// Each of `programs`' notifiers out of its code, each on a thread of its own until its stop.
/// They are found and loaded one after another on one thread, so a set's
/// first read holds one blob's pieces at a time, on one thread, whatever
/// the roster lists.
async fn start(
    programs: Vec<(
        &'static str,
        abi::BlobId,
        bool,
        tokio::sync::watch::Receiver<bool>,
    )>,
    asked_of: Connection,
) {
    let codes = (programs.iter())
        .filter(|(.., stopped)| !*stopped.borrow())
        .map(|(_, code, bare, _)| (*code, *bare))
        .collect();
    let ahead = read_ahead(codes, &asked_of).await;
    for (program, code, bare, stopped) in programs {
        if *stopped.borrow() {
            continue;
        }
        let loaded = load(program, &code, bare, ahead.as_ref(), &asked_of);
        let Some(loaded) = until_stopped(stopped.clone(), loaded).await else {
            continue;
        };
        let Some(network) = asked_of.on.get() else {
            continue;
        };
        let notifier = match loaded {
            Ok(Some(notifier)) => notifier,
            Ok(None) => continue,
            Err(error) => {
                refused(program, &error.to_string());
                network.notifiers.unread(program, &stopped);
                if super::seat::Failure::of(error).asks_again_by_itself() {
                    network.roster.asks_at_the_next_block();
                }
                continue;
            }
        };
        let (session, key) = (network.props.subscribe(), network.key.subscribe());
        let run = async move {
            let _stopped = until_stopped(stopped, drive(notifier, session, key)).await;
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

/// The notifier `code` carries ([`carried`]), seated, nothing run in it: none when
/// it carries none, or it does not load, which app.log says; why its code could not be
/// read otherwise.
async fn load(
    program: &'static str,
    code: &abi::BlobId,
    bare: bool,
    ahead: Option<&ReadAhead>,
    asked_of: &Connection,
) -> Result<Option<View>, crate::backend::blobs::Fetch> {
    let Some(view) = carried(code, bare, ahead, asked_of).await? else {
        return Ok(None);
    };
    if let Some(components) = &asked_of.components {
        use sha2::Digest as _;
        components.prepares(code, &sha2::Sha256::digest(&*view).into());
    }
    let notifier = View::notifier(program, view.code(), asked_of).await;
    if let Err(reason) = &notifier {
        refused(program, reason);
    }
    Ok(notifier.ok())
}

fn refused(program: &str, reason: &str) {
    tracing::warn!(target: "ducktape::app", program, reason, "notifier not started");
}

/// The view's module of `code` that carries its notifier, by the notifier's manifest in it; none when
/// `code` holds no view, or one with none.
async fn carried(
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
        .filter(|view| section(view, view_wire::manifest::NOTIFIER_MANIFEST_SECTION).is_some()))
}

fn view_may_notify(components: &crate::backend::views::Components, code: &abi::BlobId) -> bool {
    components.lifted(code).is_none_or(|lifted| lifted.notifies)
}

/// What the notifier's own manifest in a view's module says
/// (`ducktape.notify.manifest`), and the capabilities it names that this
/// app does not know: refused when it cannot be read.
fn listing(bytes: &[u8], shown: &str) -> Result<(Listing, Vec<String>), String> {
    let (manifest, unknown) =
        crate::backend::views::section(bytes, view_wire::manifest::NOTIFIER_MANIFEST_SECTION)
            .and_then(|text| std::str::from_utf8(text).ok())
            .and_then(view_wire::manifest::Manifest::parse_noting)
            .ok_or_else(|| format!("{shown}: the notifier's manifest cannot be read"))?;
    let listing = Listing {
        name: manifest.name,
        capabilities: manifest.capabilities,
        wire: manifest.wire_id,
        ..Listing::default()
    };
    Ok((listing, unknown))
}

impl View {
    /// A notifier refused when its manifest declares what needs a person in
    /// front of it ([`UNATTENDED`]), else checked and prepared as a view's
    /// is (its manifest, its wire), seated by the shell's runner on
    /// `connection`; its own worker starts it ([`drive`]).
    pub(super) async fn notifier(
        program: &'static str,
        code: Code<'_>,
        connection: &Connection,
    ) -> Result<Self, String> {
        let shown = format!("{program} notifier");
        let (listing, unknown) = listing(code.bytes, &shown)?;
        if !unknown.is_empty() {
            tracing::warn!(target: "ducktape::app", reason = "capability_unknown",
                "{shown}: the notifier declares {unknown:?}, which this app does not know");
        }
        if let Some(capability) = listing
            .capabilities
            .iter()
            .find(|capability| UNATTENDED.contains(capability))
        {
            return Err(format!(
                "{shown}: a notifier runs with no one in front of it, and declares `{}`",
                capability.as_str()
            ));
        }
        let runner = crate::contract::runner();
        // held until the instance holds the code itself
        let (code, _held) = Self::prepare(&**runner, code, &shown)
            .await
            .map_err(|failure| failure.to_string())?;
        let mut notifier = Self::seated(
            crate::contract::SeatId(program, INSTANCE),
            runner,
            code,
            listing,
            &shown,
            connection.clone(),
            true,
        )
        .await
        .map_err(|why| why.of(ducktape_locale::Tongue::English).to_string())?;
        // nothing snapshots a notifier: no replay is kept for it
        notifier.kept = None;
        Ok(notifier)
    }
}

/// `run`, or `None` at the notifier's stop, wherever `run` waits: dropping it drops the view, which ends a call that never returns.
async fn until_stopped<T>(
    mut stopped: tokio::sync::watch::Receiver<bool>,
    run: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = stopped.wait_for(|stopped| *stopped) => None,
        ran = run => Some(ran),
    }
}

/// Starts `notifier` (`init`) and turns it: on its first turn, each answer, each
/// session move, each clock item due, and again soon while it says busy.
/// A trap ends it, as one ends a view.
async fn drive(
    mut notifier: View,
    mut session: tokio::sync::watch::Receiver<Option<Props>>,
    mut key: tokio::sync::watch::Receiver<Option<Vec<u8>>>,
) {
    if let Err(reason) = notifier
        .inited(&format!("{} notifier", notifier.program))
        .await
    {
        return refused(
            notifier.program,
            reason.of(ducktape_locale::Tongue::English),
        );
    }
    let mut answered = notifier.replies.changes();
    let mut seated = session.borrow().clone();
    let name = notifier.program.to_owned();
    let gauge = crate::memory::track(crate::memory::Group::Notifier, name, notifier.hash);
    loop {
        answered.borrow_and_update();
        let key_now = key.borrow_and_update().clone();
        let current = session.borrow_and_update().clone();
        if super::seat::rekeyed(seated.as_ref(), current.as_ref()) {
            let shown = format!("{} notifier", notifier.program);
            match notifier.restarted(&shown).await {
                Ok(fresh) => {
                    notifier = fresh;
                    answered = notifier.replies.changes();
                }
                Err(reason) => {
                    tracing::warn!(target: "ducktape::app", program = notifier.program,
                        reason = %reason.of(ducktape_locale::Tongue::English), "notifier not started again under the new key");
                    return;
                }
            }
        }
        seated.clone_from(&current);
        notifier.set_key(key_now);
        let again = redrawn(&mut notifier, &current).await;
        gauge.set(notifier.memory_bytes() as u64, notifier.memory_resident());
        let network = notifier.connection.on.get();
        for intent in std::mem::take(&mut notifier.intents) {
            if let Some(network) = &network {
                network.said(notifier.program, intent);
            }
        }
        if let Some(fault) = &notifier.fault {
            tracing::warn!(target: "ducktape::app", program = notifier.program,
                reason = "notifier_trapped", error = %fault, "notifier ended");
            return;
        }
        let busy = notifier.frame.busy;
        let due = kernel::next_tick(&notifier.clocks);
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
