//! Each program's NOTIFIER: the headless half of its view, which the view's
//! own module carries beside the view (its `ducktape.notify.manifest`
//! section and `notify_init`/`notify_tick`), or, in code packed before that,
//! a module of its own, the `ducktape.notify` section of the code blob
//! (`backend::views::NOTIFY_SECTION`); which one, and so the entries it is
//! seated by, is decided here alone ([`carried`]). The programs SDK's
//! `view::Notifier`. The program decides there what becomes
//! a notice, for whom, in what words, under what tag and link, and when it
//! is taken down; the app runs it and carries what it asks, as it does a
//! view's. No program is named here, and no notice is judged here.
//!
//! One runs per program each network lists, whatever panes are
//! open, on a thread of its own: never on the window thread, never on the
//! kernel's runtime. It is a [`View`] with no tree (`View::notifier`),
//! seated by the shell's runner as a view is, by the entries [`carried`]
//! names (`contract::ViewInstance`: no `snapshot`/`restore`, its tick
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
//! - What it asks the app to move (a badge, a notice posted) reaches the
//!   window thread over its network's intents, to that network's `Seats`.
use super::*;
use crate::backend::views::Program;
use crate::contract::Entries;
use notify::{Permission, Settings};
use roster::Network;

/// The instance a notifier's requests and perf samples go under: no pane's.
pub(crate) const INSTANCE: u64 = u64::MAX;

/// What a notifier may not declare: it runs with no one in front of it, so
/// nothing a person's press or yes admits (`link.open`, the clipboard, an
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

/// One running notifier: the code it runs, the connection it runs on, and
/// its stop.
struct Running {
    code: abi::BlobId,
    rev: u64,
    stop: tokio::sync::watch::Sender<bool>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.send_replace(true);
    }
}

/// The notifiers running on one network, by program.
#[derive(Default)]
pub(super) struct Notifiers {
    running: Mutex<HashMap<&'static str, Running>>,
}

impl Network {
    /// Its `Seats` hands the notifiers the session it hands every seat.
    pub(crate) fn set_props(&self, session: Vec<u8>) {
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
        if !starting.is_empty() {
            start(starting, asked_of.clone());
        }
    }

    /// Every notifier stopped.
    pub(super) fn stop_all(&self) {
        lock(&self.running).clear();
    }

    fn stop(&self, program: &str) {
        lock(&self.running).remove(program);
    }

    /// The programs a notifier runs for now.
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

/// Each of `programs`' notifiers out of its code, each on a thread of its own until its stop.
/// They are found and loaded one after another on one thread, so a set's
/// first read holds one blob's pieces at a time, on one thread, whatever
/// the roster lists.
fn start(
    programs: Vec<(
        &'static str,
        abi::BlobId,
        bool,
        tokio::sync::watch::Receiver<bool>,
    )>,
    asked_of: Connection,
) {
    // a test's prefs are its own thread's (`backend::prefs`): the notifier
    // it starts reads the same
    #[cfg(any(test, feature = "test-support"))]
    let prefs = crate::backend::read_prefs().unwrap_or_default();
    let found = async move {
        #[cfg(any(test, feature = "test-support"))]
        {
            let prefs = prefs.clone();
            crate::backend::edit_prefs(move |kept| *kept = prefs.clone());
        }
        if let Some(components) = &asked_of.components {
            let codes = programs
                .iter()
                .filter(|(_, _, _, stopped)| !*stopped.borrow())
                .filter(|(_, code, ..)| view_may_notify(components, code))
                .map(|(_, code, bare, _)| (*code, *bare))
                .collect::<Vec<_>>();
            components
                .prefetch(&codes, crate::backend::views::Component::View)
                .await;
        }
        for (program, code, bare, stopped) in programs {
            if *stopped.borrow() {
                continue;
            }
            let loaded = load(program, &code, bare, &asked_of);
            let Some(Some(notifier)) = until_stopped(stopped.clone(), loaded).await else {
                continue;
            };
            let Some(network) = asked_of.on.get() else {
                continue;
            };
            let (session, key) = (network.props.subscribe(), network.key.subscribe());
            #[cfg(any(test, feature = "test-support"))]
            let prefs = prefs.clone();
            let spawned = rt::task::worker(&format!("notifier {program}"), async move {
                #[cfg(any(test, feature = "test-support"))]
                crate::backend::edit_prefs(move |kept| *kept = prefs.clone());
                let _stopped = until_stopped(stopped, drive(notifier, session, key)).await;
            });
            if let Err(error) = spawned {
                tracing::warn!(target: "ducktape::app", program, %error, "no thread to run the notifier on");
            }
        }
    };
    if let Err(error) = rt::task::worker("notifiers", found) {
        tracing::warn!(target: "ducktape::app", %error, "no thread to find the notifiers on");
    }
}

/// The notifier `code` carries ([`carried`]), seated, nothing run in it: none when
/// it carries none, or it does not load, which app.log says. One code
/// loads at a time ([`loading`]): started on many networks at once, it
/// is fetched and compiled once, and the rest take it from the caches
/// (the section cache, the runner's compiled code, which a pane's view of
/// the same module shares).
async fn load(
    program: &'static str,
    code: &abi::BlobId,
    bare: bool,
    asked_of: &Connection,
) -> Option<View> {
    asked_of.client.as_ref()?;
    let gate = loading(code);
    let _loading = gate.lock().await;
    let (blob, entries) = match carried(code, bare, asked_of).await {
        Ok(Some(found)) => found,
        Ok(None) => return None,
        Err(error) => {
            refused(program, &error.to_string());
            return None;
        }
    };
    let notifier = View::notifier(program, blob.code(), entries, asked_of).await;
    if let Err(reason) = &notifier {
        refused(program, reason);
    }
    notifier.ok()
}

fn refused(program: &str, reason: &str) {
    tracing::warn!(target: "ducktape::app", program, reason, "notifier not started");
}

/// Where `code` carries its notifier, with the entries it is seated by: in
/// its view's own module when that holds the notifier's manifest
/// (`Entries::Notifier`), else in the module of its own that code packed
/// before carries as the `ducktape.notify` section (`Entries::View`); none
/// when it carries neither. Code carrying both runs the view's.
async fn carried(
    code: &abi::BlobId,
    bare: bool,
    asked_of: &Connection,
) -> Result<Option<(crate::backend::blobs::Blob, Entries)>, crate::backend::blobs::Fetch> {
    use crate::backend::views::{Component, section};
    let components = asked_of.components.as_ref();
    let in_its_view = components.is_none_or(|components| view_may_notify(components, code));
    let view = match in_its_view {
        true => component(code, bare, Component::View, asked_of).await?,
        false => None,
    };
    let in_view = |view: &crate::backend::blobs::Blob| {
        section(view, view_wire::manifest::NOTIFIER_MANIFEST_SECTION).is_some()
    };
    if let Some(view) = view.filter(in_view) {
        return Ok(Some((view, Entries::Notifier)));
    }
    let apart = component(code, false, Component::Notifier, asked_of).await?;
    Ok(apart.map(|module| (module, Entries::View)))
}

/// `kind` out of `code`, from the connection's section reader when it has
/// one, else out of the whole blob.
async fn component(
    code: &abi::BlobId,
    bare: bool,
    kind: crate::backend::views::Component,
    asked_of: &Connection,
) -> Result<Option<crate::backend::blobs::Blob>, crate::backend::blobs::Fetch> {
    use crate::backend::views::{Component, notifier_of, view_of};
    if let Some(components) = &asked_of.components {
        let read = components.one(*code, bare, kind, |_| {}).await?;
        return Ok(read.map(|(blob, _)| blob));
    }
    let Some(client) = &asked_of.client else {
        return Ok(None);
    };
    match kind {
        Component::View => Ok(view_of(client, code, bare, || {})
            .await?
            .map(|(blob, _)| blob)),
        Component::Notifier => notifier_of(client, code).await,
        Component::Schema | Component::Describe | Component::Warning | Component::Face => Ok(None),
    }
}

fn view_may_notify(components: &crate::backend::views::Components, code: &abi::BlobId) -> bool {
    components.lifted(code).is_none_or(|lifted| lifted.notifies)
}

/// What a notifier's manifest says, and the capabilities it names that this
/// app does not know: the notifier's own in a view's module
/// (`ducktape.notify.manifest`), refused when it cannot be read, else its
/// module's, which `prepare` reads and refuses.
fn listing(bytes: &[u8], entries: Entries, shown: &str) -> Result<(Listing, Vec<String>), String> {
    match entries {
        Entries::View => Ok((manifest_of(bytes), Vec::new())),
        Entries::Notifier => {
            let (manifest, unknown) = crate::backend::views::section(
                bytes,
                view_wire::manifest::NOTIFIER_MANIFEST_SECTION,
            )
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
    }
}

/// The load of `code`'s notifier, one at a time.
fn loading(code: &abi::BlobId) -> Arc<tokio::sync::Mutex<()>> {
    type Gates = HashMap<abi::BlobId, std::sync::Weak<tokio::sync::Mutex<()>>>;
    static GATES: OnceLock<Mutex<Gates>> = OnceLock::new();
    let mut gates = lock(GATES.get_or_init(Mutex::default));
    if let Some(gate) = gates.get(code).and_then(std::sync::Weak::upgrade) {
        return gate;
    }
    gates.retain(|_, gate| gate.strong_count() > 0);
    let gate = Arc::new(tokio::sync::Mutex::new(()));
    gates.insert(*code, Arc::downgrade(&gate));
    gate
}

impl View {
    /// A notifier refused when its manifest declares what needs a person in
    /// front of it ([`UNATTENDED`]), else checked and prepared as a view's
    /// is (its manifest, its wire), seated by the shell's runner on
    /// `connection` by `entries`; its own worker starts it ([`drive`]).
    pub(super) async fn notifier(
        program: &'static str,
        code: Code<'_>,
        entries: Entries,
        connection: &Connection,
    ) -> Result<Self, String> {
        let shown = format!("{program} notifier");
        let (listing, unknown) = listing(code.bytes, entries, &shown)?;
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
            Some(entries),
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
    mut session: tokio::sync::watch::Receiver<Option<Vec<u8>>>,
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
        if super::seat::rekeyed(seated.as_deref(), current.as_deref()) {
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
async fn redrawn(notifier: &mut View, props: &Option<Vec<u8>>) -> bool {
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
