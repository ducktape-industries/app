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
//! One runs per program the network in hand lists, whatever panes are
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
//!   the app leaves the network ([`disconnected`]), and when the person
//!   blocks its program's notices ([`permission_moved`]); one let through
//!   again starts.
//! - What it asks the app to move (a badge, a notice posted) reaches the
//!   window thread over [`intents`], to `Seats`.
//!
//! A host with no screen (`crates/pushd`) runs the same notifiers for the
//! accounts it carries notices for: each a [`Recipient`] ([`notify_for`]),
//! whose notifiers have that account's session, store, centre, channel and
//! reader key where the app's have the person's at this device. A notifier
//! whose manifest declares `recipient` runs once per program for all of
//! them ([`notify_fanned`], a [`Fanout`]): it reads each change once and
//! asks in each account's name (`recipient.call`), answered as that
//! account's own notifier would be; [`notify_unfanned`] leaves those out of
//! an account's own set. The program still decides every notice; the
//! recipient only says whose they are and where they go. Such a host starts
//! no notifier that declares `socket`: the session its socket carries stays
//! on the person's own devices.
//!
//! The desktop runs every other listed network's notifiers too, beside the
//! network in hand's: a followed set per chain ([`follow`]).
use super::*;
use crate::backend::views::Program;
use crate::contract::{Banners, Entries};
use notify::{CenterHandle, Permission, Settings};

mod follow;
#[cfg(any(test, feature = "test-support"))]
pub use follow::follow_for_test;
pub use follow::{
    Followed, Membership, STATUS_EVERY, chain_named, chain_of, follow, followed_membership,
    followed_url, lock_followed, take_up,
};
pub(super) use follow::{flush_sets, holding};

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

/// A busy notifier's next turn, as a busy view's (`seat/entity.rs`).
const BUSY_TURN: Duration = Duration::from_millis(16);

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

/// Whom a set of notifiers runs for when it is not the person at this
/// device: an account a host with no screen carries notices for
/// (`crates/pushd`). Each field is what the app keeps once per process for
/// the person in front of it; the kernel reads it off each of the set's
/// notifiers ([`View::recipient`]).
pub struct Recipient {
    /// The session its notifiers are handed (`host.session`), as
    /// [`props`](super::props) encodes it; the app's is the one `Seats`
    /// hands every pane.
    pub session: tokio::sync::watch::Sender<Option<Vec<u8>>>,
    /// Where its notifiers' store files go, `<store>/<chain>/<key>/<program>.borsh`
    /// for the key its session seats (`<store>/<chain>/<program>.borsh` for none);
    /// the app's are under `<config>/store`.
    pub store: PathBuf,
    /// Its notification centre: the fold by tag.
    pub center: CenterHandle,
    /// Its word on notices, as the prefs hold the person's; `None`: the
    /// person's own, read as each notice is (a followed set's).
    pub settings: Option<Settings>,
    /// Where a notice its centre lets through goes; the app's go to the OS.
    pub banners: Arc<dyn Banners>,
    /// What its notifiers ask the host to move (a badge), each with its
    /// program; the app's go to `Seats` ([`intents`]).
    pub said: Said,
    /// The key its notifiers' queries are signed with: a reader key, which
    /// identity says reads as the account and signs nothing. `None`: the
    /// device's own (`backend::query_signer`).
    pub reader: Option<Arc<dyn noded_client::Signer>>,
}

/// The accounts one notifier per program tells at once ([`notify_fanned`]),
/// each its [`Recipient`] by account; the host moves it as they come and go.
pub type Fanout = tokio::sync::watch::Sender<std::collections::BTreeMap<u64, Arc<Recipient>>>;

/// A notifier's seat in a [`Fanout`]: the `recipient.list` streams it holds
/// open and the recipients it was told last.
pub(crate) struct FanoutSeat {
    fanout: Arc<Fanout>,
    pub(crate) lists: Vec<u64>,
    sent: Option<Vec<wire::methods::Session>>,
}

impl FanoutSeat {
    pub(crate) fn new(fanout: Arc<Fanout>) -> Self {
        Self {
            fanout,
            lists: Vec::new(),
            sent: None,
        }
    }

    pub(crate) fn fanout(&self) -> Arc<Fanout> {
        self.fanout.clone()
    }
}

/// Which notifiers a set runs: all of them, only those that tell many
/// accounts at once (`recipient` in the manifest), or only the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Runs {
    #[default]
    Every,
    Fanned,
    Unfanned,
}

impl Runs {
    fn takes(self, capabilities: &[Capability]) -> bool {
        let fanned = capabilities.contains(&Capability::Recipient);
        match self {
            Runs::Every => true,
            Runs::Fanned => fanned,
            Runs::Unfanned => !fanned,
        }
    }
}

/// The notifiers running for one recipient (`None`: the person at this
/// device), by program.
#[derive(Default)]
pub(super) struct Notifiers {
    running: Mutex<HashMap<&'static str, Running>>,
    recipient: Option<Arc<Recipient>>,
    fanout: Option<Arc<Fanout>>,
    runs: Runs,
}

/// The app's notifiers: the person's at this device.
pub(super) fn notifiers() -> &'static Notifiers {
    static NOTIFIERS: OnceLock<Notifiers> = OnceLock::new();
    NOTIFIERS.get_or_init(Notifiers::default)
}

/// The notifiers of each recipient a host carries notices for.
fn recipients() -> std::sync::MutexGuard<'static, Vec<Arc<Notifiers>>> {
    static RECIPIENTS: OnceLock<Mutex<Vec<Arc<Notifiers>>>> = OnceLock::new();
    lock(RECIPIENTS.get_or_init(Mutex::default))
}

/// Every listed program's notifier runs for `recipient` too, as for the
/// person at this device, but each that tells many accounts at once:
/// [`notify_fanned`] runs those once for every account. Started by each
/// roster read (now, when the network in hand was read), stopped and started
/// again with a connect, for as long as the [`Carried`] handed back lives.
pub fn notify_unfanned(recipient: Recipient) -> Carried {
    carry(Notifiers {
        recipient: Some(Arc::new(recipient)),
        runs: Runs::Unfanned,
        ..Notifiers::default()
    })
}

/// One notifier per listed program whose manifest declares `recipient`,
/// run for `shared` (its session, store, log and the queries it asks in no
/// one's name) and telling each account `fanout` holds in that account's
/// name, as long as the [`Carried`] handed back lives.
pub fn notify_fanned(shared: Recipient, fanout: Arc<Fanout>) -> Carried {
    carry(Notifiers {
        recipient: Some(Arc::new(shared)),
        fanout: Some(fanout),
        runs: Runs::Fanned,
        ..Notifiers::default()
    })
}

fn carry(notifiers: Notifiers) -> Carried {
    let notifiers = Arc::new(notifiers);
    recipients().push(notifiers.clone());
    let asked_of = connection().lock().expect("views rpc").clone();
    if asked_of.client.is_some() {
        let programs = roster().lock().clone();
        notifiers.reconcile(&asked_of, &programs);
    }
    Carried(notifiers)
}

/// A recipient's notifiers, running while this lives: dropped (the
/// account's last device left), every one of them stops and no roster read
/// starts them again.
pub struct Carried(Arc<Notifiers>);

impl Drop for Carried {
    fn drop(&mut self) {
        recipients().retain(|set| !Arc::ptr_eq(set, &self.0));
        self.0.stop_all();
    }
}

/// After a roster read on `asked_of`: the person's notifiers, unless this
/// host has no one at it (`Preload::Headless`), and every recipient's.
pub(super) fn reconcile_all(asked_of: &Connection, programs: &[Program]) {
    if crate::contract::os().limits().preload != crate::contract::Preload::Headless {
        notifiers().reconcile(asked_of, programs);
    }
    let sets = recipients().clone();
    for set in sets {
        set.reconcile(asked_of, programs);
    }
}

/// Every notifier stopped, the person's and every recipient's.
pub(super) fn stop_every() {
    notifiers().stop_all();
    let sets = recipients().clone();
    for set in sets {
        set.stop_all();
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
        let settings = self.recipient.as_ref().and_then(|r| r.settings.as_ref());
        let blocked = match settings {
            Some(settings) => blocked_in(settings),
            None => blocked(),
        };
        let wanted = wanted(programs, &blocked);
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
            let set = (self.recipient.clone(), self.fanout.clone(), self.runs);
            start(starting, asked_of.clone(), set);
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

/// Whether a notifier declaring `capabilities` would open a socket on a
/// host with no one at it (pushd): its session is the person's own device's.
fn opens_a_socket_on_a_host_with_no_one_at_it(
    capabilities: &[Capability],
    no_one_at_the_host: bool,
) -> bool {
    let opens_a_socket = capabilities.contains(&Capability::Socket);
    opens_a_socket && no_one_at_the_host
}

/// The programs whose notices the person blocked.
fn blocked() -> Vec<String> {
    blocked_in(&Settings::kept())
}

/// The programs `settings` block.
fn blocked_in(settings: &Settings) -> Vec<String> {
    settings
        .views
        .iter()
        .filter(|(_, permission)| **permission == Permission::Block)
        .map(|(program, _)| program.clone())
        .collect()
}

/// The app left the network: every notifier stops.
pub(crate) fn disconnected() {
    stop_every();
}

/// The person's word on `program`'s notices: blocked stops its notifier,
/// on every network, anything else starts it where a network lists the
/// program (in hand, on the views' connection and roster; followed, on the
/// set's own).
pub(crate) fn permission_moved(program: &str, permission: Permission) {
    if permission == Permission::Block {
        notifiers().stop(program);
    } else {
        let network = roster::notified_network();
        let asked_of = lock(&network.connection).clone();
        if asked_of.client.is_some() {
            let programs = network.roster.lock().clone();
            notifiers().reconcile(&asked_of, &programs);
        }
    }
    follow::permission_moved(program, permission);
}

/// Each of `programs`' notifiers out of its code, for `recipient` (none:
/// the person at this device), each on a thread of its own until its stop.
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
    (recipient, fanout, runs): (Option<Arc<Recipient>>, Option<Arc<Fanout>>, Runs),
) {
    let loading = Loading::new();
    // a test's prefs are its own thread's (`backend::prefs`): the notifier
    // it starts reads the same
    #[cfg(any(test, feature = "test-support"))]
    let prefs = crate::backend::read_prefs().unwrap_or_default();
    let found = async move {
        #[cfg(any(test, feature = "test-support"))]
        crate::backend::edit_prefs(|kept| *kept = prefs.clone());
        if let Some(components) = &asked_of.components {
            let codes = programs
                .iter()
                .filter(|(_, _, _, stopped)| !*stopped.borrow())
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
            let Some(mut notifier) = load(program, &code, bare, &asked_of, runs).await else {
                continue;
            };
            let session = match &recipient {
                Some(recipient) => recipient.session.subscribe(),
                None => props().subscribe(),
            };
            notifier.recipient = recipient.clone();
            notifier.fanout = fanout.clone().map(FanoutSeat::new);
            #[cfg(any(test, feature = "test-support"))]
            let prefs = prefs.clone();
            let spawned = rt::task::worker(&format!("notifier {program}"), async move {
                #[cfg(any(test, feature = "test-support"))]
                crate::backend::edit_prefs(|kept| *kept = prefs);
                drive(notifier, stopped, session).await;
            });
            if let Err(error) = spawned {
                tracing::warn!(target: "ducktape::app", program, %error, "no thread to run the notifier on");
            }
        }
        drop(loading);
    };
    if let Err(error) = rt::task::worker("notifiers", found) {
        tracing::warn!(target: "ducktape::app", %error, "no thread to find the notifiers on");
    }
}

/// Notifier loads under way in the process, each a fetch and a compile:
/// a followed set's first read waits for none to be left ([`follow`]), so
/// sets started one after another never load at once.
fn loads() -> &'static tokio::sync::watch::Sender<usize> {
    static LOADS: OnceLock<tokio::sync::watch::Sender<usize>> = OnceLock::new();
    LOADS.get_or_init(|| tokio::sync::watch::channel(0).0)
}

/// One load counted while it lives.
struct Loading;

impl Loading {
    fn new() -> Self {
        loads().send_modify(|loads| *loads += 1);
        Loading
    }
}

impl Drop for Loading {
    fn drop(&mut self) {
        loads().send_modify(|loads| *loads -= 1);
    }
}

/// The notifier `code` carries ([`carried`]), started (`init`): none when
/// it carries none, or it does not load, which app.log says. One code
/// loads at a time ([`loading`]): started for many recipients at once, it
/// is fetched and compiled once, and the rest take it from the caches
/// (the section cache, the runner's compiled code, which a pane's view of
/// the same module shares).
async fn load(
    program: &'static str,
    code: &abi::BlobId,
    bare: bool,
    asked_of: &Connection,
    runs: Runs,
) -> Option<View> {
    asked_of.client.as_ref()?;
    let gate = loading(code);
    let _loading = gate.lock().await;
    let refused = |reason: String| {
        tracing::warn!(target: "ducktape::app", program, reason = %reason, "notifier not started");
    };
    let (blob, entries) = match carried(code, bare, asked_of).await {
        Ok(Some(found)) => found,
        Ok(None) => return None,
        Err(error) => {
            refused(error.to_string());
            return None;
        }
    };
    let shown = format!("{program} notifier");
    let capabilities = match listing(blob.code().bytes, entries, &shown) {
        Ok((listed, _)) => listed.capabilities,
        Err(reason) => {
            refused(reason);
            return None;
        }
    };
    if !runs.takes(&capabilities) {
        return None;
    }
    let notifier = View::notifier(program, blob.code(), entries, asked_of).await;
    if let Err(reason) = &notifier {
        refused(reason.clone());
    }
    notifier.ok()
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
) -> Result<Option<(crate::backend::views::Blob, Entries)>, crate::backend::views::Fetch> {
    use crate::backend::views::{Component, section};
    let view = component(code, bare, Component::View, asked_of).await?;
    let in_view = |view: &crate::backend::views::Blob| {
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
) -> Result<Option<crate::backend::views::Blob>, crate::backend::views::Fetch> {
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
    }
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
                hosts: view_wire::manifest::read_notifier_hosts(bytes),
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
    /// front of it ([`UNATTENDED`]), or a socket on a host with no one at it,
    /// else checked and prepared as a view's
    /// is (its manifest, its wire), seated by the shell's runner on
    /// `connection` by `entries` and `init`ed.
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
        let no_one_at_the_host =
            crate::contract::os().limits().preload == crate::contract::Preload::Headless;
        if opens_a_socket_on_a_host_with_no_one_at_it(&listing.capabilities, no_one_at_the_host) {
            return Err(format!(
                "{shown}: it opens a socket, whose session stays on the person's own devices"
            ));
        }
        let runner = crate::contract::runner();
        // held until the instance holds the code itself
        let (code, _held) =
            Self::prepare(&**runner, code, &shown).map_err(|failure| failure.to_string())?;
        let mut notifier = Self::seated(
            program,
            INSTANCE,
            runner,
            code,
            &shown,
            connection.clone(),
            Some(entries),
        )
        .await?;
        // nothing snapshots a notifier: no replay is kept for it
        notifier.kept = None;
        notifier.name = listing.name;
        notifier.capabilities = listing.capabilities;
        notifier.hosts = listing.hosts;
        notifier.wire = listing.wire;
        notifier.inited(&shown).await?;
        Ok(notifier)
    }
}

/// Turns `notifier` until its stop: on its first turn, each answer, each
/// session move, each clock item due, and again soon while it says busy.
/// A trap ends it, as one ends a view.
async fn drive(
    mut notifier: View,
    mut stopped: tokio::sync::watch::Receiver<bool>,
    mut session: tokio::sync::watch::Receiver<Option<Vec<u8>>>,
) {
    let mut answered = notifier.replies.changes();
    let mut seated = session.borrow().clone();
    let name = match &notifier.recipient {
        Some(_) => format!("{} on {}", notifier.program, notifier.connection.network),
        None => notifier.program.to_owned(),
    };
    let gauge = crate::memory::track(crate::memory::Group::Notifier, name, notifier.hash);
    let mut fanned = (notifier.fanout.as_ref()).map(|seat| seat.fanout().subscribe());
    loop {
        if *stopped.borrow_and_update() {
            return;
        }
        answered.borrow_and_update();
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
                        reason = %reason, "notifier not started again under the new key");
                    return;
                }
            }
        }
        seated.clone_from(&current);
        tell_recipients(&mut notifier);
        let again = redrawn(&mut notifier, &current).await;
        gauge.set(notifier.memory_bytes() as u64, notifier.memory_resident());
        for intent in std::mem::take(&mut notifier.intents) {
            match &notifier.recipient {
                Some(recipient) => {
                    let _ = recipient.said.unbounded_send((notifier.program, intent));
                }
                None => said(notifier.program, intent),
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
                rt::time::sleep(BUSY_TURN).await;
            }
            continue;
        }
        tokio::select! {
            _ = answered.changed() => {}
            _ = session.changed() => {}
            _ = stopped.changed() => {}
            _ = sleep_until(due) => {}
            _ = recipients_moved(&mut fanned) => {}
        }
    }
}

type Recipients = tokio::sync::watch::Receiver<std::collections::BTreeMap<u64, Arc<Recipient>>>;

/// Until the accounts a fanned notifier tells move, or never.
async fn recipients_moved(fanned: &mut Option<Recipients>) {
    match fanned {
        Some(fanned) => {
            if fanned.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
        None => std::future::pending().await,
    }
}

/// `recipient.list`: the accounts `view` tells at once, an item now and one
/// each time they move ([`tell_recipients`]).
pub(super) fn list_recipients(view: &mut View, id: u64, payload: &[u8]) {
    if !payload.is_empty() {
        view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "recipients subscription takes no payload",
        );
        return;
    }
    if let Some(seat) = &mut view.fanout {
        seat.lists.push(id);
        seat.sent = None;
    }
    tell_recipients(view);
}

/// Each open `recipient.list` told the recipients' sessions, if they moved
/// since it was told last.
fn tell_recipients(view: &mut View) {
    let Some(seat) = &mut view.fanout else {
        return;
    };
    if seat.lists.is_empty() {
        return;
    }
    let sessions: Vec<wire::methods::Session> = (seat.fanout.borrow().values())
        .filter_map(|recipient| {
            let props = recipient.session.borrow().clone()?;
            wire::methods::decode(&props).ok()
        })
        .collect();
    if seat.sent.as_ref() == Some(&sessions) {
        return;
    }
    let item = wire::methods::encode(&sessions);
    let lists = seat.lists.clone();
    seat.sent = Some(sessions);
    for id in lists {
        view.stream_item(id, item.clone());
    }
}

/// `recipient.call`: the request it carries, answered as the named
/// account's own notifier is answered: that account's session, store,
/// centre, channel and reader key for the one request, and what it asks
/// the host to move (a badge, a notice told) on that account's channel.
pub(super) fn call_for_recipient(view: &mut View, id: u64, payload: &[u8]) {
    use wire::methods::Method as _;
    let addressed = match wire::methods::RecipientCall::decode_request(payload) {
        Ok(addressed) => addressed,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let nested = Capability::of_kind(&addressed.kind)
        .is_some_and(|(capability, _)| capability == Capability::Recipient);
    if nested {
        return view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            "a recipient's request is never another recipient.*",
        );
    }
    let found = (view.fanout.as_ref())
        .and_then(|seat| seat.fanout.borrow().get(&addressed.account).cloned());
    let Some(recipient) = found else {
        return view.refuse(
            id,
            refusal::MALFORMED_REQUEST,
            format!(
                "account {} is not one this notifier tells",
                addressed.account
            ),
        );
    };
    let props = recipient.session.borrow().clone();
    let shared = view.recipient.replace(recipient.clone());
    let intents = view.intents.len();
    let request = wire::Request {
        id,
        kind: addressed.kind,
        payload: addressed.payload,
    };
    view.answer(request, &props);
    view.recipient = shared;
    for intent in view.intents.split_off(intents) {
        let _ = recipient.said.unbounded_send((view.program, intent));
    }
    recipient.center.lock().flush();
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

/// The session every view gets as its props, as `Seats` last encoded it:
/// a notifier is handed the same.
pub(crate) fn props() -> &'static tokio::sync::watch::Sender<Option<Vec<u8>>> {
    static PROPS: OnceLock<tokio::sync::watch::Sender<Option<Vec<u8>>>> = OnceLock::new();
    PROPS.get_or_init(|| tokio::sync::watch::channel(None).0)
}

/// `Seats` hands the notifiers the session it hands every seat.
pub(crate) fn set_props(session: Vec<u8>) {
    props().send_if_modified(|props| {
        let moved = props.as_ref() != Some(&session);
        *props = Some(session);
        moved
    });
}

/// Where a set of notifiers' intents go, each with its program.
pub type Said = futures::channel::mpsc::UnboundedSender<(&'static str, Intent)>;

#[cfg(not(any(test, feature = "test-support")))]
static HEARD: Mutex<Option<Said>> = Mutex::new(None);

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Each test's `Seats` is its thread's own: one test's never replaces,
    /// and so never drops, another's (a drop wakes that test's task from
    /// this thread, which its scheduler refuses). A notifier a test starts
    /// runs on a thread of its own and so routes nothing.
    static HEARD: std::cell::RefCell<Option<Said>> = const { std::cell::RefCell::new(None) };
}

/// `change` on where the notifiers' intents go.
fn heard<R>(change: impl FnOnce(&mut Option<Said>) -> R) -> R {
    #[cfg(not(any(test, feature = "test-support")))]
    return change(&mut lock(&HEARD));
    #[cfg(any(test, feature = "test-support"))]
    HEARD.with(|heard| change(&mut heard.borrow_mut()))
}

/// What the notifiers ask the app to move, each with its program, for the
/// window thread (`Seats` routes it as a pane's). Installing it replaces
/// the one before; the app installs one.
pub(crate) fn intents() -> futures::channel::mpsc::UnboundedReceiver<(&'static str, Intent)> {
    let (send, receive) = futures::channel::mpsc::unbounded();
    heard(|heard| *heard = Some(send));
    receive
}

pub(crate) fn said(program: &'static str, intent: Intent) {
    heard(|heard| {
        if let Some(send) = heard {
            let _ = send.unbounded_send((program, intent));
        }
    });
}

/// A turn's answers as a notifier takes them: the borsh of the answers and
/// stream items, the only events a notifier hears (it has no tree, no
/// theme, no pane).
pub(super) fn answers(events: Vec<wire::Event>) -> Vec<u8> {
    let answers: Vec<wire::notifier::Answer> = events
        .into_iter()
        .filter_map(|event| match event {
            wire::Event::Response { id, result, done } => {
                Some(wire::notifier::Answer { id, result, done })
            }
            _ => None,
        })
        .collect();
    borsh::to_vec(&answers).expect("answers encode")
}

/// A notifier's turn, as the frame a view would have answered with nothing
/// drawn: its requests, its cancels and whether it is busy.
pub(super) fn turn(bytes: &[u8]) -> Result<(wire::Frame, wire::SanitizeReport), String> {
    let turn: wire::notifier::Turn = borsh::from_slice(bytes).map_err(|error| error.to_string())?;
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
