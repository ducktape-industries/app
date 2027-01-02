//! The one interface file: everything a shell gives the host core, and
//! everything a shell feeds it after start. An outside developer reads
//! this file and knows what a new OS must provide; nothing else in this
//! crate names an OS, a window manager or a key store.
//!
//! The seam has two directions. Shell to host: [`OsServices`] (installed
//! once, read anywhere) and [`Inbound`] (OS events after start). Host to
//! shell: what [`start`](crate::start::start) returns in
//! [`Host`](crate::start::Host): the entities to draw, `signals` (the
//! [`Signal`]s the host hands on: `Back`, `Walked`, `MemoryWarning`), and `consent`, one wake each time the consent queue
//! moves (`runtime::consent`: the shell shows the front ask and answers
//! it); and [`Boot::open`], the shell's opener for what a banner click
//! names, which `start` installs. Both are in what a shell must pass or
//! take, so none can be forgotten.
//!
//! Two impls: the desktop's (`src/os.rs` in the app binary: directories
//! by the platform's rule, the OS keyring, freedesktop / macOS banners,
//! invites minted with the node this machine runs) and the phone's
//! (`crates/phone/src/os/`). A test build with none installed runs on
//! [`testing::TestOs`].
//!
//! The view runner ([`ViewRunner`], its own trait handed to [`Boot`]
//! beside `OsServices`) runs view code: wasmtime on the desktop,
//! JavaScriptCore on iOS. Every call into a view is
//! completion-shaped: it returns at once, and its answer lands on the
//! seat's [`Landing`], before the call returns (wasmtime) or later (JSC).
//! A tick completes when its frame lands, never by a timer.

#![deny(missing_docs)]

use crate::backend::RpcClient;
pub use crate::backend::blobs::Blob;
use crate::backend::blobs::store::CacheFolder;
pub use crate::backend::blobs::store::{CodeStore, Incoming};
#[cfg(feature = "ui")]
use crate::history::Steps;
use crate::motion;
#[cfg(feature = "ui")]
use crate::runtime::notify::Opened;
use crate::runtime::notify::{Click, Notice};
use ducktape_locale::{Phrase, Tongue};
#[cfg(feature = "ui")]
use gpui_kit::{AppLifecyclePhase, Bounds, Pixels, Window, WindowInsets};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use view_wire::methods::{SealedNotice, UnsealedNotice};

/// What a shell gives the host. One impl per shell.
pub trait OsServices: Send + Sync + 'static {
    /// Where files go.
    fn dirs(&self) -> &Dirs;
    /// The device's kept files (prefs, kept records, a view's store, the
    /// notification log, socket approvals, the keyring mark), which every
    /// instance of the app here shares: `noded_client::fs::Native` on a
    /// desktop and a phone. The host changes them through `crate::disk`, from
    /// a window's thread too, which only asks: what lands is made elsewhere,
    /// and a read answers at once with what was asked so far.
    fn disk(&self) -> &dyn noded_client::fs::Disk;
    /// Where the code read from nodes is kept, apart from the person's own files: files in the cache folder, unless the
    /// OS half has another place.
    fn code(&self) -> &dyn CodeStore {
        &CacheFolder
    }
    /// Every key this device keeps for `keyring`, read in one open. A store
    /// that asks the person before a key is read (Touch ID on a Mac) asks
    /// once for the app's run, never once per network: the first read asks,
    /// and every network's read after it rides that answer until the person
    /// locks the keys ([`keys_locked`](Self::keys_locked)) or refuses. Each
    /// key signs and is never handed out. A store call that may block or
    /// prompt runs on `rt::task::blocking`, never in this call or in its
    /// future itself: the caller awaits it on the kernel's one thread.
    fn network_keys(&self, keyring: &str) -> rt::Fut<'static, Result<NetworkKeys, KeyRefusal>>;
    /// `network_keys` for a network no window shows, read once the person's
    /// answer to another one's read stands: it rides that answer and never
    /// asks. `None` where a key of its own still has to be asked for. A
    /// store that never asks reads it as any other.
    fn network_keys_unasked(
        &self,
        keyring: &str,
    ) -> rt::Fut<'static, Result<Option<NetworkKeys>, KeyRefusal>> {
        let read = self.network_keys(keyring);
        Box::pin(async move { read.await.map(Some) })
    }
    /// Whether a read of a key may ask the person for it first, and so wait
    /// for as long as they take.
    fn keys_may_ask(&self) -> bool {
        false
    }
    /// This device's ML-DSA-65 key for `keyring`, made and kept when the
    /// store keeps none, else read as `network_keys` reads it. The only key
    /// a device ever makes: a classical one is read where an earlier build
    /// kept it, never made.
    fn make_device_key(
        &self,
        keyring: &str,
    ) -> rt::Fut<'static, Result<Arc<dyn noded_client::Signer>, KeyRefusal>>;
    /// Whether [`make_device_key`](Self::make_device_key) would keep a key now, or why not: asked
    /// before work that is in vain without one. `Ok`, the default, where the store is the app's own.
    fn would_keep_a_key(&self) -> rt::Fut<'static, Result<(), KeyRefusal>> {
        Box::pin(std::future::ready(Ok(())))
    }
    /// The person locked this device's keys (Lock): a store that asks the
    /// person before a key is read asks again at the next read. Where no
    /// store asks: nothing.
    fn keys_locked(&self) {}
    /// Whether this device keeps its keys until the person removes them. A
    /// browser may clear them with the rest of what a page keeps unless it
    /// promised not to; everywhere else they are kept. Nobody is asked.
    fn keeps_keys(&self) -> rt::Fut<'static, bool> {
        Box::pin(std::future::ready(true))
    }
    /// The same once a browser was asked to promise it, which it may put to
    /// the person: sent when there is an account to keep.
    fn asked_to_keep_keys(&self) -> rt::Fut<'static, bool> {
        self.keeps_keys()
    }
    /// Where that key is kept, in the store's own words (the Settings row
    /// "Key storage").
    fn key_storage(&self, keyring: &str, kind: KeyKind) -> Result<KeyStorage, KeyRefusal>;
    /// The OS's store of views' secrets (`store.secret_get`,
    /// `store.secret_set`); `None` where this device has none, which a view
    /// hears as `no_secret_store`.
    fn secrets(&self) -> Option<&dyn Secrets>;
    /// What this device keeps of what the views lend it; `None` where it keeps nothing they lend.
    fn lending(&self) -> Option<&dyn Lending> {
        None
    }
    /// Which key that is, and whether it is linkable to the device, is the
    /// shell's call: the desktop answers a throwaway key made per process.
    /// Not in SPEC §4.2's list: §4.8 leaves the throwaway in the desktop
    /// impl, and the host's query path needs a way to reach it.
    fn reader(&self) -> Arc<dyn noded_client::Signer>;
    /// Whether a link that only reads opened this app: [`Self::reader`] is the key the link carries, whatever account
    /// this device has, and no key of the device's own opens or is made.
    fn reads_only(&self) -> bool {
        false
    }
    /// OS banners: post and withdraw. A click comes back as
    /// [`Signal::BannerClick`].
    fn banners(&self) -> &dyn Banners;
    /// What of `window` its platform lays under the safe area and the software keyboard.
    #[cfg(feature = "ui")]
    fn insets(&self, window: &Window) -> WindowInsets {
        window.insets()
    }
    /// Show the software keyboard for the focused field, its keys the kind
    /// the field names (gpui's own request names none), or hide it.
    /// Desktop: nothing.
    #[cfg(feature = "ui")]
    fn soft_keyboard(&self, _window: &Window, _want: SoftKeyboard) {}
    /// Where the focused field sits and where its text is drawn, told on
    /// every frame it is focused, for an OS whose own text view takes the
    /// touches over the field and draws its caret (iOS). Elsewhere: nothing.
    #[cfg(feature = "ui")]
    fn text_frame(&self, _window: &Window, _frame: TextFrame) {}
    /// Open `url` outside the app with no hold on the app, where the
    /// platform's own opener would give the page one; `false` leaves `url`
    /// to the platform ([`open_web_page`]).
    #[cfg(feature = "ui")]
    fn open_web_page(&self, _url: &str) -> bool {
        false
    }
    #[doc = "Where this host opens a window beside the current one, given its address."]
    #[cfg(feature = "ui")]
    fn open_window(&self, _address: &str) -> NewWindow {
        NewWindow::Os
    }
    /// One packed file of the grammars the app carries (`crate::code`), by its name: held in the app itself, the
    /// default. A page has them beside its script and asks for each as a language is first drawn.
    fn grammar(
        &self,
        file: &str,
    ) -> rt::Fut<'static, std::io::Result<std::borrow::Cow<'static, [u8]>>> {
        let held = crate::code::packed(file).ok_or(std::io::ErrorKind::NotFound.into());
        Box::pin(std::future::ready(held.map(std::borrow::Cow::Borrowed)))
    }
    /// The language the shell speaks, for words the OS half says with no window at hand.
    fn speaks(&self, _tongue: Tongue) {}
    /// The language [`speaks`](Self::speaks) handed last, for words the host says off its window.
    fn tongue(&self) -> Tongue;
    /// Facts that are constants per OS, read once.
    fn facts(&self) -> OsFacts;
    /// Values that differ by device and have a measured owner (SPEC §4.5).
    fn limits(&self) -> Limits;
    /// `invite.create`: mint with the node key of a node THIS device runs
    /// (the desktop reads it out of the node's workspace). `None` on a host
    /// that runs no node: the kernel refuses `invite_unsupported` with
    /// "Only the computer running this copy can make its invites." A mint
    /// that fails says that code only where the device runs no validator of
    /// the network, which another try leaves so, and another for what may
    /// pass.
    /// Called on the kernel's thread (`views-kernel`, one tokio
    /// current-thread runtime) inside the request's task, and the answer
    /// is awaited there: neither may block it (blocking work goes to
    /// `tokio::task::spawn_blocking`).
    fn mint_invite(&self, ask: MintInvite) -> Option<Minted>;
    /// The shell's own file dialogs, where gpui's platform has none (the
    /// phone: gpui_platform_ios answers its picker and save dialog "not yet
    /// implemented"). `None`, the default: `file.pick` and `file.save` open
    /// gpui's (the desktop).
    fn files(&self) -> Option<&dyn Files> {
        None
    }
    /// The shell's own sheet for artifact pages, where the host draws no
    /// page itself (iOS: WebKit). `None`, the default: an artifact's link
    /// line opens as any link does.
    fn artifacts(&self) -> Option<&dyn Artifacts> {
        None
    }
    /// The shell's own frames for an artifact page in a pane, where the host draws no page itself (a browser).
    fn artifact_frames(&self) -> Option<&dyn ArtifactFrames> {
        None
    }
    /// The node this computer can install for a network founded here; `None`, the default,
    /// where it runs none (a phone, a browser): setting up a node then asks for another
    /// computer's address and code.
    fn local_node(&self) -> Option<&dyn LocalNode> {
        None
    }
    /// This computer's side of ending a network here: its node, the network's keys and the app's
    /// folders for it; `None`, the default, where it keeps no node (a phone, a browser).
    fn computer(&self) -> Option<&dyn crate::teardown::Computer> {
        None
    }
    /// This computer's halo of each network it is in, run while the app is open; `None`, the
    /// default, where it runs none (a phone, a browser).
    fn halos(&self) -> Option<&dyn Halos> {
        None
    }
    /// Opening the app at login, as this computer's OS keeps it; `None`, the default, where the
    /// app opens at no login (a phone, a browser).
    fn login_item(&self) -> Option<&dyn LoginItem> {
        None
    }
    /// Hands plain text to the system share sheet, never a URL or file. Only the person chooses a destination.
    fn share_text(&self) -> Option<fn(&str)> {
        None
    }
    /// The cards on this device's lock screen; `None`, the default, where it keeps none (a computer,
    /// a browser).
    fn cards(&self) -> Option<&dyn Cards> {
        None
    }
    /// Whether this device's menu bar or system tray has the app's item, which lists some of the
    /// person's notices; `false`, the default, where it has none (a phone, a browser).
    fn menu_bar(&self) -> bool {
        false
    }
    /// The list of where the person has been that the OS keeps beside the app's own; `None`, the
    /// default, where it keeps none (a computer, a phone).
    #[cfg(feature = "ui")]
    fn tab_history(&self) -> Option<&dyn TabHistory> {
        None
    }
    /// The keys this device's security chip gives up only to its person; `None`, the default, where it makes none.
    fn person_keys(&self) -> Option<&dyn PersonKeys> {
        None
    }
    /// The shell's passkey touch; `None`, the default, where it runs none.
    fn passkeys(&self) -> Option<&dyn Passkeys> {
        None
    }
    /// The shell's player of video files; `None`, the default, where it plays none: a view's
    /// video then hears Unsupported.
    #[cfg(feature = "av")]
    fn videos(&self) -> Option<&dyn Videos> {
        None
    }
    /// The newest build starts in place of this one, from its beginning, where
    /// the shell can at a word (a page loads itself again), and `true`: the
    /// host's update notice picked (its row or its banner), or a link that only
    /// reads tried again. `false`, the default: the app's own updater says how
    /// it is updated (the desktop's Settings › Updates).
    fn starts_over(&self) -> bool {
        false
    }
    /// Whether the person can be made to feel `haptic` by this device, whatever they chose
    /// (`crate::haptics`); `false`, the default, where nothing in it moves. Any thread.
    fn feels(&self, _haptic: view_wire::methods::Haptic) -> bool {
        false
    }
    /// Has them feel `haptic` now, asked on the app's own thread and only for one
    /// [`feels`](Self::feels) says yes to. The OS's own setting for haptics has the last word.
    fn haptic(&self, _haptic: view_wire::methods::Haptic) {}
    /// The process's memory as the OS counts it, and with `regions` its
    /// breakdown by region; `None` where the shell reads none.
    fn memory(&self, _regions: bool) -> Option<crate::memory::OsMemory> {
        None
    }
    /// The most memory this process may hold, in bytes: the OS's limit on
    /// the process where it sets one, else the device's physical memory;
    /// `None` where the shell reads neither.
    fn memory_limit(&self) -> Option<u64> {
        None
    }
}

/// What the views lend this device to open notices said sealed with, for no view runs where most of them are worded:
/// with the app closed, where something here words one then, and in the notifier that files the app's own
/// (`notify.unseal`).
pub trait Lending: Send + Sync {
    /// Keeps `lent` in place of what was kept under its name, or takes that back.
    fn lend(&self, lent: Lent) -> rt::Fut<'static, Result<(), Phrase>>;
    /// What `said` on `chain` opens to; none where nothing lent here opens it.
    fn open(&self, chain: String, said: SealedNotice) -> rt::Fut<'static, Option<UnsealedNotice>>;
}

/// What opens what is said sealed to an account, in one MLS group or with the keys one program holds, and
/// signs nothing ([`Lending::lend`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lent {
    /// The network it is said on.
    pub chain: String,
    /// Whom it was lent to.
    pub account: u64,
    /// The group's MLS id, or the name of the program's keys (`mls_keys::keys_of`).
    pub group: Vec<u8>,
    /// None takes back what was lent under that name.
    pub reader: Option<Vec<u8>>,
}

/// A browser tab's list of where the person has been, with a Back and a Forward beside the app's.
/// The app's visits (`history::History`) are the one record: the list mirrors how many screens Back and
/// Forward have to go and holds nothing else, and each step the person takes in it comes back as
/// [`Signal::Walked`], which moves the app.
#[cfg(feature = "ui")]
pub trait TabHistory: Send + Sync {
    /// Back and Forward have so many screens to go from the one on screen. Nothing is told before the
    /// app knows which screen it opens on, so a tab loaded again keeps its place in its list meanwhile.
    fn stands(&self, steps: Steps);
    /// The same, told as the answer to every [`Signal::Walked`], once the app has moved.
    fn walked(&self, steps: Steps);
    /// Whether this tab was here before it was loaded, so the visits kept are its own.
    fn is_loaded_again(&self) -> bool;
}

/// A shell's player of video files ([`OsServices::videos`]): the host reads each video's bytes
/// from the network as the movie asks for them, and places, pauses and fits the movie this opens.
#[cfg(feature = "av")]
pub trait Videos: Send + Sync {
    /// A movie of the file named `name`, read through `bytes` as it plays, unless `paused`.
    fn open(
        &self,
        name: &str,
        bytes: std::sync::Arc<dyn ducktape_av::MovieBytes>,
        paused: bool,
        fit: gpui_kit::ObjectFit,
        cx: &mut gpui_kit::App,
    ) -> gpui_kit::Entity<ducktape_av::Movie>;
}

/// The one thing a card on the lock screen follows.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CardOf {
    /// The network the thing is on.
    pub chain: String,
    /// The thing's duck path there.
    pub address: String,
    /// How its program is asked how far along it is: the tags of the query and of its reply.
    pub asks: [u8; 2],
}

/// Why a card did not go up, in words for the person who pressed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CardRefused {
    /// The person lets the app show no cards.
    NotAllowed(ducktape_locale::Phrase),
    /// It could not be put up, or its network could not be asked to move it.
    Failed(ducktape_locale::Phrase),
}

/// A device's lock screen cards ([`OsServices::cards`]): each goes up at the person's press, is moved
/// by its network while the app is closed, and is down once its thing is over.
pub trait Cards: Send + Sync {
    /// Puts `card` up and enrolls it with its network; one that is up already stays.
    fn raise(&self, card: CardOf) -> rt::Fut<'static, Result<(), CardRefused>>;
    /// Takes the card of `address` on `chain` down.
    fn lower(&self, chain: &str, address: &str);
    /// The addresses of `chain` whose cards are up.
    fn up(&self, chain: &str) -> Vec<String>;
    /// Moves whenever a card goes up or down.
    fn moved(&self) -> tokio::sync::watch::Receiver<u64>;
}

/// This computer's halos, one per network: each run inside the app on a thread of its own, with a
/// node key and a workspace of its own.
pub trait Halos: Send + Sync {
    /// Has `told` hear the halo `asked` names, each step of it and its end last: the one that
    /// runs, where it stands told first, else one started for it, whose account lets it in by
    /// `lets_in`.
    fn start(
        &self,
        asked: HaloAsked,
        lets_in: LetsIn,
        told: futures::channel::mpsc::UnboundedSender<HaloTold>,
    );
    /// The halo of `network`, founded at `founded`, joined it on an earlier start.
    fn joined(&self, network: &str, founded: u64) -> bool;
    /// Ends the halo `asked` names as `end`, told to everyone hearing it.
    fn stop(&self, asked: &HaloAsked, end: HaloEnd);
    /// `told` hears the halo `asked` names no more; it ends once no one hears it.
    fn leave(&self, asked: &HaloAsked, told: &futures::channel::mpsc::UnboundedSender<HaloTold>);
    /// The log they all write, or why there is none.
    fn log(&self) -> Result<std::sync::Arc<dyn HaloLog>, ducktape_locale::Phrase>;
}

/// The lines this computer's halos wrote, those of several networks in the order they came, kept
/// across runs of the app. A line's place in it only grows and stays its own as the oldest lines go,
/// so a reader holds its place by it.
pub trait HaloLog: Send + Sync {
    /// The file the newest lines are in.
    fn path(&self) -> &std::path::Path;
    /// One read of the lines that end at `place`, oldest first: nothing, reaching no further than
    /// `place`, once none before it is kept.
    fn before(&self, place: u64) -> std::io::Result<HaloLogRead>;
    /// One read of the lines from `place` on: nothing, reaching no further, at the end.
    fn after(&self, place: u64) -> std::io::Result<HaloLogRead>;
    /// Hears where the log ends, each time it grows.
    fn grows(&self) -> tokio::sync::watch::Receiver<u64>;
}

/// What one read of a halo log answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaloLogRead {
    /// Its lines, oldest first.
    pub lines: Vec<HaloLogLine>,
    /// The place it read to, where the next one goes on from.
    pub reached: u64,
}

impl HaloLogRead {
    /// The read that finds nothing past `place`.
    pub fn nothing_at(place: u64) -> Self {
        Self {
            lines: Vec::new(),
            reached: place,
        }
    }
}

/// A line of a halo log at its place in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaloLogLine {
    /// Where it begins.
    pub place: u64,
    /// The line.
    pub line: HaloLine,
}

/// Has the account a halo is started for vouch for that halo, asked with the key of the node it
/// joins through and then its own: the proof that node lets it in by (`node_seal::reach::Proof`), as
/// written, or why there is none.
pub type Vouch = std::sync::Arc<
    dyn Fn([u8; 32], [u8; 32]) -> rt::Fut<'static, Result<Vec<u8>, String>> + Send + Sync,
>;

/// Has the account a halo is started for hold that halo's key, asked with that key, so that every computer of the
/// network lets it in, or why it does not.
pub type Holds =
    std::sync::Arc<dyn Fn([u8; 32]) -> rt::Fut<'static, Result<(), String>> + Send + Sync>;

/// How the account a halo is started for has the network let that halo in at its first join.
#[derive(Clone)]
pub struct LetsIn {
    /// By its word to the one node that access info or an address names.
    pub vouch: Vouch,
    /// By holding the halo's key, where it joins by the network's link.
    pub holds: Holds,
}

/// The halo of one network, as the host asks the shell to run it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaloAsked {
    /// The network's name, as its node's status gives it.
    pub network: String,
    /// When the network was founded, which tells it apart from another of its name.
    pub founded: u64,
    /// What a new halo joins by: the network's link where the app found the network by it, else the
    /// node the app reached it through, by its address or by its access info.
    pub join: String,
    /// The account that owns the halo and rules what runs on it.
    pub owner: u64,
    /// Its person pressed for this start: the one kind that brings back a computer its network took off the list.
    pub its_person_asks: bool,
}

/// Where a halo this computer runs serves its own HTTP.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaloServing {
    /// The node key, hex.
    pub key: String,
    /// Its HTTP address.
    pub http: String,
}

/// One step of a halo's run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HaloTold {
    /// It serves its own HTTP.
    Serving(HaloServing),
    /// Whether it holds a link to its network, told once it serves and each time that changes. Away
    /// from it, it runs on and waits for one.
    Reaches(bool),
    /// Its run ended.
    Ended(HaloEnd),
}

/// A line of a halo's log, in the parts its event was written in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HaloLine {
    /// The Unix second it was written at.
    pub at: i64,
    /// How much it matters.
    pub level: tracing::Level,
    /// The part of the halo that wrote it.
    pub target: String,
    /// What it says.
    pub message: String,
    /// The values written beside it, each under its name, in their order.
    pub fields: Vec<(String, String)>,
}

/// How a halo's run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HaloEnd {
    /// The host asked it to.
    Asked,
    /// It lost every endpoint to its network: the end its own contract runs it again on.
    EndpointLost,
    /// It stopped, for this reason.
    Stopped(HaloStop),
}

/// Why a halo stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HaloStop {
    /// Its run could not begin here (no workspace, no thread, its workspace held elsewhere): what
    /// went wrong. A join its network refused is the halo's own `Failed`.
    Unstarted(String),
    /// It stopped on an error: the halo's own sentence.
    Failed(String),
    /// It panicked: the panic's message.
    Crashed(String),
    /// It ended unasked and without an error.
    Ended,
    /// Its network did not list it, so the host ended it: the node's answer.
    Unlisted(String),
    /// Its network took this computer off the list, from whichever device: it stays out until its person asks.
    TakenOut,
}

/// The nodes this computer runs for the app, each by its workspace's own `ducktape`: the signed release a founding is
/// given, which starts apart from the app and moves itself to each core its network votes for. Core's own code gets,
/// starts, watches and stops one, for the app as for the command line and a service, and any of them may have started it.
/// The app exchanges a `ducktape` only for a node that did not start, as its person asks for that node back: a network
/// that runs keeps the core its votes chose. A node its person runs apart from the app is only looked at, until they ask
/// the app for it.
pub trait LocalNode: Send + Sync {
    /// The workspace a founding here starts its node in: one the app made whose node holds no
    /// network yet, else a new one, so no node that holds a network is started over.
    fn workspace(&self) -> rt::Fut<'static, Result<PathBuf, Phrase>>;
    /// Each workspace whose node the app runs, one it made or one it took over, with whether the person stopped it.
    fn workspaces(&self) -> rt::Fut<'static, Result<Vec<Kept>, Phrase>>;
    /// Each node on this computer that holds a network and that the app does not run: in the ducktape home itself, or
    /// in a folder the OS's service manager runs one in. One that did not read is why.
    fn apart(&self) -> rt::Fut<'static, Vec<Result<Apart, Phrase>>>;
    /// Makes the node its person runs apart in `workspace` one the app runs: exchanges its `ducktape` as `renew` does,
    /// keeps the address it answers at, and lists its folder, left where it is, with `workspaces` from then on. Until
    /// the newest is there it changes nothing. A service that keeps the node goes on keeping it.
    fn take_over(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>>;
    /// Gives `workspace`, which holds no network yet, the newest release's `ducktape`: `Held` where it has it, else
    /// fetched, checked against the signed release and `Placed`. A release the release key did not sign is refused.
    fn fetch(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>>;
    /// Gives the release's `ducktape` to each workspace that has none of its own, made when every node here ran on the
    /// one in `~/.local/bin`, and answers which it gave one. It runs from the node's next start.
    fn give_each_its_own(&self) -> rt::Fut<'static, Result<Vec<PathBuf>, Phrase>>;
    /// Exchanges the `ducktape` of `workspace`, whatever network it holds, for the release's where that is newer, and
    /// answers `Held` where it is not, or where its node serves. A node there runs it from `start_anew`, and becomes the
    /// core its network voted for all the same.
    fn renew(
        &self,
        workspace: PathBuf,
        fetching: Fetched,
    ) -> rt::Fut<'static, Result<Release, Phrase>>;
    /// Has the node in `workspace` run, by its service where one keeps it, unless it runs already: where it answers.
    fn start(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>>;
    /// As `start`, where `workspace` was just given another `ducktape`: a node that runs there without serving is ended
    /// and started on that one, and a service that keeps it runs that one from then on.
    fn start_anew(&self, workspace: PathBuf) -> rt::Fut<'static, Result<Started, Phrase>>;
    /// Where the node in `workspace` serves, once whatever is at `address` answered. A node that was started is asked
    /// before it serves and answers as it begins to, and one that never does leaves this waiting. `None` where nothing is
    /// there to answer, or something else did and the node does not say that it serves.
    fn serves(&self, workspace: PathBuf, address: String) -> rt::Fut<'static, Option<String>>;
    /// How the node in `workspace` ended, once it has.
    fn watch(&self, workspace: PathBuf) -> rt::Fut<'static, Result<NodeEnd, Phrase>>;
    /// Stops the node in `workspace`, by its service where one keeps it, so that it stays stopped until somebody starts
    /// it: answered once it has ended.
    fn stop(&self, workspace: PathBuf) -> rt::Fut<'static, Result<(), Phrase>>;
    /// Keeps that the person has yet to be told what a copy of the key of the node in `workspace`
    /// is for, or that they were.
    fn keep_key_untold(
        &self,
        workspace: PathBuf,
        untold: bool,
    ) -> rt::Fut<'static, Result<(), Phrase>>;
    /// The file that holds the key of the node in `workspace`, the one that votes for its network.
    fn node_key(&self, workspace: &std::path::Path) -> PathBuf;
    /// What the node at `address` says of the port devices come in by from outside its network, once
    /// its router answered where it is to be `settled`: `None` where it has none, or says nothing.
    fn door(&self, address: String, settled: bool) -> rt::Fut<'static, Option<Door>>;
}

/// Where a person lets a program reach their own network on a Mac: this one, or the one a node is on.
pub const LOCAL_NETWORK_ON_A_MAC: Phrase = crate::sentences::system_settings_privacy_security_local;

/// A node's port that devices come in by from outside its network, what became of its router's, and whether the
/// devices inside are kept from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Door {
    /// The node's own, which a person can have the router forward.
    pub port: u16,
    /// What its router answered.
    pub router: noded_client::wire::OnRouter,
    /// Its computer's system keeps it from the devices on that computer's own network, as macOS does
    /// until the person there allows it.
    pub kept_from_beside: bool,
}

impl Door {
    /// None where the node's router answered what this app does not read.
    pub fn said(door: noded_client::wire::HaloDoor) -> Option<Door> {
        Some(Door {
            port: door.port,
            router: door.router.read()?,
            kept_from_beside: door.kept_from_beside.0,
        })
    }
}

/// Opening the app at login, which the OS keeps: its record is the setting.
pub trait LoginItem: Send + Sync {
    /// Whether the OS opens the app at login.
    fn registered(&self) -> rt::Fut<'static, Result<bool, Phrase>>;
    /// Has the OS open the app at login, or stop opening it.
    fn register(&self, open_at_login: bool) -> rt::Fut<'static, Result<(), Phrase>>;
}

/// Told how much of the release's `ducktape` a fetch holds, in percent of its published length,
/// each time that moves.
pub type Fetched = std::sync::Arc<dyn Fn(u8) + Send + Sync>;

/// Whether a workspace had the `ducktape` it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Release {
    /// It had it, or a newer one.
    Held,
    /// It is there now, and a node running there runs an older one until it starts again.
    Placed,
}

/// A node on this computer that the app does not run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Apart {
    /// Its workspace, spelled as whoever starts it does.
    pub workspace: PathBuf,
    /// The network it holds, by its name and when it was founded.
    pub network: (String, u64),
    /// Where it answers.
    pub at: std::net::SocketAddr,
    /// Whether it runs.
    pub stands: Stands,
}

/// Whether a node the app does not run runs, by whether a process keeps its workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stands {
    /// It runs.
    Runs,
    /// A process keeps its workspace and does not serve yet.
    Starts,
    /// Nothing keeps its workspace.
    Down {
        /// What it ended on; `None` where it was asked to stop.
        said: Option<Phrase>,
        /// Its log, where one is.
        log: Option<PathBuf>,
    },
}

/// A workspace whose node the app runs, and whether the person stopped its node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// The workspace.
    pub workspace: PathBuf,
    /// The network it holds, by its name and when it was founded: `None` before one is founded
    /// there, and why where that does not read.
    pub network: Result<Option<(String, u64)>, Phrase>,
    /// Somebody stopped its node; it stays stopped until somebody starts it.
    pub stopped: bool,
    /// The URL its node answers at, while it says that it serves, whoever started it.
    pub answers: Option<String>,
    /// Its node founded the network, and the person has yet to be told to copy its key, which
    /// helps once another computer holds the network too.
    pub key_untold: bool,
}

/// A node that was started, or ran already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    /// The URL the node answers at.
    pub address: String,
    /// The code it waits under; `None` once a network is founded or joined there.
    pub setup_code: Option<String>,
    /// The workspace it runs in.
    pub workspace: PathBuf,
    /// Its process.
    pub pid: u32,
    /// `false` when a node already ran there and this is that node.
    pub started: bool,
}

/// How a node ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NodeEnd {
    /// A signal or a shutdown asked it to stop.
    Asked,
    /// It went away after it began serving, or lost what it serves on.
    Crashed,
    /// It could not start or stopped on an error.
    Failed {
        /// Why, in the node's words.
        said: String,
        /// The log it wrote.
        log: PathBuf,
    },
    /// It stopped to run the core its network's vote adopted for this protocol version, which
    /// its workspace now holds and its next start runs.
    Outdated {
        /// The protocol version.
        version: u64,
    },
}

/// A file's bytes in parts, as what reads them makes them.
pub type Parts = rt::BoxStream<'static, Result<Vec<u8>, String>>;

/// A file the person picked: its own name, its size, and a slice of it read in parts.
pub trait Picked: Send + Sync {
    /// The file's own name, never its path.
    fn name(&self) -> &str;
    /// Its size in bytes, as picked.
    fn len(&self) -> u64;
    /// Whether it holds no bytes.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// `len` bytes from `offset`, in parts; a file that changed since its pick is refused.
    fn read(&self, offset: u64, len: u64) -> Parts;
}

/// What a pick answers: the files picked, `None` when the person cancelled, or what went wrong.
pub type PickDone = Box<dyn FnOnce(Result<Option<Vec<Box<dyn Picked>>>, String>) + Send>;

/// What a keep answers ([`Files::keep`]): whether the person kept the
/// file, `false` when they cancelled, or what went wrong. Called once,
/// from any thread.
pub type KeepDone = Box<dyn FnOnce(Result<bool, String>) + Send>;

/// What a keep hands back ([`Files::keep`]): called once the host no longer wants the file shown;
/// a keep the OS shows nothing of yet then never shows, and answers `false`.
pub type Unkeep = Box<dyn FnOnce() + Send>;

/// A shell's own file dialogs ([`OsServices::files`]). Each is called on
/// the window thread or the kernel's and only hands on: the dialog opens on
/// the OS's own thread, and `done` answers when the person is through.
pub trait Files: Send + Sync {
    /// The system's picker of files (on a phone, its photos too), answering a handle for each file picked.
    fn pick(&self, multiple: bool, done: PickDone);
    /// A file named `name` made of `parts`, handed to the OS for the person to keep where they choose.
    fn keep(&self, name: &str, parts: Parts, done: KeepDone) -> Unkeep;
    /// Open an ordered native preview at selected; answer and release files after dismissal.
    fn preview(&self, files: Vec<(String, Parts)>, selected: u32, done: KeepDone) -> Unkeep {
        let _ = (files, selected);
        done(Err("This device has no native file viewer.".into()));
        Box::new(|| {})
    }
    /// The files a drop or a paste delivered as `paths` where the shell holds them; `None` opens them
    /// from disk.
    fn dropped(&self, paths: &[PathBuf]) -> Option<Result<Vec<Box<dyn Picked>>, Phrase>> {
        let _ = paths;
        None
    }
    /// A picture off the clipboard, where the shell keeps its bytes itself; `None` has a file on the
    /// disk hold them.
    fn hold(&self, name: &str, bytes: &[u8]) -> Option<Result<Box<dyn Picked>, String>> {
        let _ = (name, bytes);
        None
    }
}

/// A shell's own sheet for an artifact page ([`OsServices::artifacts`]):
/// the page at a `duck://` address `runtime::artifact` serves, full screen
/// in the OS's web view behind the artifact fence. Called on the window
/// thread; it only hands on.
pub trait Artifacts: Send + Sync {
    /// Shows the page at `address` until the person goes back.
    fn show(&self, address: &str);
}

/// A shell's frames for artifact pages ([`OsServices::artifact_frames`]).
pub trait ArtifactFrames: Send + Sync {
    /// A frame showing the page at `address`, hidden until placed; dropped, it closes.
    fn open(&self, address: &str) -> Box<dyn ArtifactFrame>;
}

/// Where a framed page is, each `[x, y, width, height]` of the window in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FramedAt {
    /// The room it takes.
    pub bounds: [f32; 4],
    /// What of it is seen: the rest is scrolled or cut off where it stands.
    pub within: [f32; 4],
}

/// One artifact page a shell frames.
pub trait ArtifactFrame {
    /// Shows it there, or hides it with `None`; shown again, it is where it was scrolled to.
    fn place(&self, at: Option<FramedAt>);
    /// Loads its page again.
    fn reload(&self);
}

/// How a device checks whether whoever holds it is its person, and keys that its security chip makes, never lets out, and
/// signs with only once it did ([`OsServices::person_keys`]).
pub trait PersonKeys: Send + Sync {
    /// How it checks them now, with none of the keys made here.
    fn now(&self) -> rt::Fut<'static, CheckHere>;
    /// Keeps what they chose of it.
    fn choose(&self, chosen: CheckChosen) -> rt::Fut<'static, ()>;
    /// A new key, which asks nobody. `by_passcode`: the device's passcode opens it too, and so does a face or a finger
    /// enrolled later; else one enrolled by now alone does.
    fn make(&self, by_passcode: bool) -> rt::Fut<'static, Result<PersonKey, Unchecked>>;
    /// Asks the person, and signs with `key` for as long as the signer is held.
    fn checked(
        &self,
        key: &PersonKey,
        question: Question,
    ) -> rt::Fut<'static, Result<Arc<dyn noded_client::Signer>, Unchecked>>;
    /// Asks the person, for nothing to sign.
    fn finds(&self, question: Question) -> rt::Fut<'static, Result<(), Unchecked>>;
}

/// How a device checks its person. It is the device's alone: no network and no view is told any of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckHere {
    /// The ways it has of checking them now, the one it takes unless they choose first. Empty where it has none.
    pub ways: Vec<CheckWay>,
    /// It would have some, once it is given a passcode in its own settings.
    pub wants_passcode: bool,
    /// What its maker calls a device of this kind, whose passcode goes by that name: `iPhone`, `Mac`. Empty in a browser.
    pub device: String,
    /// How it checks them now.
    pub chosen: CheckChosen,
    /// Whether the person said so themselves. `chosen` is what the app does by itself until then.
    pub is_chosen: bool,
    /// Whether it found somebody once. Whoever holds it from then on may be another.
    pub has_found: bool,
    /// The keys it made for the account in front, which sign only after the check.
    pub keys: Vec<CheckedKey>,
}

impl CheckHere {
    /// Whether the device checks its person itself, now or once it has a passcode again: one that may have made keys.
    pub fn is_by_the_device(&self) -> bool {
        self.wants_passcode || self.ways.iter().any(|way| *way != CheckWay::Passkey)
    }

    /// The device's own key that `key` is.
    pub fn own(&self, key: &[u8]) -> Option<&CheckedKey> {
        self.keys.iter().find(|own| own.key == key)
    }

    /// Whether the device signs with `key` once it checked its person: a key of its own that it has a way to open now, or
    /// a passkey of the account.
    pub fn signs_with(&self, key: &[u8], is_a_passkey: bool) -> bool {
        self.own(key).is_some_and(|own| own.opens)
            || (is_a_passkey && self.ways.contains(&CheckWay::Passkey))
    }
}

/// How a device checks its person, as they chose it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CheckChosen {
    /// What it asks for first. By a face or a finger it goes on to the passcode where that one fails.
    pub way: CheckWay,
    /// Whether the passcode opens the keys that approve, too. Off, a face or a finger alone does; always on where `way`
    /// is the passcode.
    pub passcode_approves: bool,
    /// Whether it asks each time the app is opened. `None` where the app has no such lock to turn on or off.
    pub at_open: Option<bool>,
}

/// A way a device has of checking who holds it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CheckWay {
    /// Face ID.
    Face,
    /// Touch ID.
    Finger,
    /// What unlocks the device itself: a phone's passcode, a computer's login password.
    #[default]
    Passcode,
    /// By a passkey of the account, in a browser: such a device makes no key of its own.
    Passkey,
}

impl CheckWay {
    /// The name its maker gives it, which is the same in every language. The others have none.
    pub fn name(self) -> Option<&'static str> {
        match self {
            Self::Face => Some("Face ID"),
            Self::Finger => Some("Touch ID"),
            Self::Passcode | Self::Passkey => None,
        }
    }
}

/// A key of a device that signs only once its person was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckedKey {
    /// Its public half.
    pub key: Vec<u8>,
    /// Whether the device's passcode opens it, too. Of its own kind for good: another choice makes another key.
    pub by_passcode: bool,
    /// Whether one of the ways the device has now opens it. A key of a face alone is shut while the system has no face to
    /// look for, or keeps the app from looking.
    pub opens: bool,
}

/// What a device asks of its person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Question {
    /// Said in it.
    pub why: String,
    /// The passcode straight away, where it does: no face and no finger is looked at.
    pub by_passcode: bool,
    /// A check no older than this answers it, and nobody is asked.
    pub stands: std::time::Duration,
}

/// Why a key of [`PersonKeys`] was not made or did not sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unchecked {
    /// Whoever was asked is not its person.
    Refused,
    /// Whoever was asked let it be.
    LetBe,
    /// After too many tries the device checks nobody until its passcode was given.
    LockedOut,
    /// The chip has the key no more: a face or a finger was enrolled since.
    Gone,
    /// The system ended the question before anybody answered it, as a call that comes in does.
    CutShort,
    /// The system's own words.
    Failed(String),
}

/// A key of [`PersonKeys`] as the app keeps it.
#[derive(Clone, Debug, PartialEq, Eq, borsh::BorshSerialize, borsh::BorshDeserialize)]
pub struct PersonKey {
    /// What it signs under: ML-DSA-65, or P-256 where the chip makes no such key.
    pub scheme: abi::Scheme,
    /// As identity keeps the key.
    pub public: Vec<u8>,
    /// What the chip that made it, and no other, reads the key from.
    pub sealed: Vec<u8>,
    /// Whether the device's passcode opens it, as it was made.
    pub by_passcode: bool,
}

/// A shell's passkey touch ([`OsServices::passkeys`]): one WebAuthn ceremony on the auth page's RP ID a call
/// (`backend::passkey` chains them into its flows).
pub trait Passkeys: Send + Sync {
    /// Whether a passkey can be made and used where the shell runs now, or why not as a sentence for the person.
    fn here(&self) -> rt::Fut<'static, Result<(), Phrase>> {
        Box::pin(std::future::ready(Ok(())))
    }
    /// Runs `touch`, answering what the passkey gave, or why it gave nothing as a sentence for the person.
    fn touch(
        &self,
        touch: crate::backend::passkey::Touch,
    ) -> rt::Fut<'static, Result<crate::backend::passkey::Answer, Phrase>>;
}

/// Where the host keeps files. `cache` the OS may purge; `config` and
/// `data` it keeps; `remotes` holds the keyring directories
/// (`noded_client::keyring::bind`, one per genesis); `runtime`
/// is a directory that EXISTS and that only this user or app can enter:
/// every `OsServices` impl makes it so before `install` (the desktop:
/// `$XDG_RUNTIME_DIR/ducktape`, else one it creates mode 0700), because
/// the AX door file's token, and anything else written there, is written
/// plainly and relies on it. The host never creates that directory, so an
/// impl that forgets gets an error, not a world-readable default.
#[derive(Clone, Debug)]
pub struct Dirs {
    /// What the OS may purge: fetched blobs, compiled view code.
    pub cache: PathBuf,
    /// What the person set: `prefs.json`.
    pub config: PathBuf,
    /// What the app keeps: the notification centre's log, view stores.
    pub data: PathBuf,
    /// The keyring directories, one per chain. The ONE source: the
    /// desktop's key files resolve under it too.
    pub remotes: PathBuf,
    /// The private directory the AX door's file goes in (see above).
    pub runtime: PathBuf,
    /// A view developer's directory of view files, if any.
    pub views_override: Option<PathBuf>,
}

/// Where a device key is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyStorage {
    /// The seed never leaves hardware (Secure Enclave, StrongBox).
    pub sealed: bool,
    /// Which store holds it.
    pub level: KeyLevel,
}

/// Which of the keys a device may keep for a network: the ML-DSA-65 one it
/// joins or founds with, or the classical one an earlier build joined with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum KeyKind {
    /// The classical key an earlier build made; no build makes one now.
    Ed25519,
    /// The post-quantum key (identity scheme tag 5).
    MlDsa65,
}

/// The keys a device keeps for one network, read in one open.
#[derive(Clone, Default)]
pub struct NetworkKeys {
    /// The classical key an earlier build made, when the store keeps one.
    pub classical: Option<Arc<dyn noded_client::Signer>>,
    /// The ML-DSA-65 key, when the store keeps one.
    pub moved: Option<Arc<dyn noded_client::Signer>>,
    /// A classical key from before keys moved into the OS is here under a
    /// password and the store keeps none: the shell asks for the password
    /// and seats it itself (the desktop's `shell::sign_in`).
    pub password_locked: bool,
}

/// The store a device key is kept in (the mobile `DeviceKeyStore`'s
/// `storage` levels, `Keychain` shared with the Mac, plus the desktop's
/// two).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyLevel {
    /// iOS: a seed sealed by the Secure Enclave.
    SecureEnclave,
    /// Apple: a this-device-only item in the data protection Keychain (on
    /// macOS read only after Touch ID or the login password).
    Keychain,
    /// The desktop OS keyring (Secret Service, Credential Manager; on
    /// macOS the file keychain, for a build without the keychain
    /// entitlement).
    OsKeyring,
    /// A file, where no keyring is reachable.
    File,
    /// A browser's WebCrypto key, kept in its IndexedDB and not extractable.
    Browser,
}

/// Why a device key was not opened. Each carries the sentence the key
/// screen shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyRefusal {
    /// No store to keep one in (no keyring daemon on a headless Linux).
    NoStore(Phrase),
    /// The store refused: locked, a prompt dismissed, two entries.
    Denied(Phrase),
    /// The store answered with something that is not a key.
    Broken(Phrase),
}

impl KeyRefusal {
    /// The sentence the key screen shows.
    pub fn sentence(&self) -> Phrase {
        match self {
            Self::NoStore(s) | Self::Denied(s) | Self::Broken(s) => s.clone(),
        }
    }
}

/// The OS's own store of secrets, which keeps a view's (`runtime::secret`)
/// and the host's own, asked from a window's thread too. A store call that
/// may block or prompt runs on `rt::task::blocking`, never in this call or in
/// its future itself. The caller asks of one name one after another.
pub trait Secrets: Send + Sync {
    /// The secret kept under `name`, whichever instance of the app kept it,
    /// or `None` where none is. One that is there and does not open is a
    /// refusal, never `None`.
    fn get(&self, name: &str) -> rt::Fut<'static, Result<Option<Vec<u8>>, KeyRefusal>>;
    /// Keeps `value` under `name`, or removes what is kept there with
    /// `None`; answered once the device keeps it so.
    fn set(&self, name: &str, value: Option<Vec<u8>>) -> rt::Fut<'static, Result<(), KeyRefusal>>;
}

/// Raises the notice a banner waited for ([`Banners::read_first`]), as [`Banners::post`] raises one that waits for
/// nothing.
pub type Raise = Box<dyn FnOnce(&Notice, Option<Click>) -> bool + Send>;

/// OS banners. `post`, a [`Raise`] and `withdraw` block on the OS: a view's run
/// through `notify::in_order`, the host's own on a thread of their own.
pub trait Banners: Send + Sync {
    /// Reads what the OS shows of `notice` beside its words, such as the face of who said it, and answers what then
    /// raises it. `None`, the default, for one that goes up at once, by `post`. It may take as long as a network does, so
    /// each notice is read by itself, outside the queue that orders what goes up and comes down, and holds up no other.
    /// Any thread, a window's too.
    fn read_first(&self, _notice: &Notice) -> Option<rt::Fut<'static, Raise>> {
        None
    }

    /// Raises `notice`; a click on it comes back as `click` through
    /// [`Signal::BannerClick`]. Whether it went up. A banner stands under
    /// its chain and tag ([`Notice::chain`]): two listed networks'
    /// programs may raise one tag.
    fn post(&self, notice: &Notice, click: Option<Click>) -> bool;
    /// Takes down the banners standing under each of `tags` on `chain`: one question to an OS that
    /// answers with every notice it shows, however many tags.
    fn withdraw(&self, chain: &str, tags: &[String]);
}

/// The software keyboard a focused field wants.
#[cfg(feature = "ui")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoftKeyboard {
    /// Up, for a field configured so.
    Show(Keyboard),
    /// Down.
    Hide,
}

/// Where a focused field sits on screen and where its text is drawn, in
/// window coordinates: the text's box moves with the field's own scroll.
#[cfg(feature = "ui")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextFrame {
    /// The field's box.
    pub field: Bounds<Pixels>,
    /// The box its text is drawn in, scrolled.
    pub text: Bounds<Pixels>,
}

/// The keyboard a field asks for: the keys it opens with, whether what is
/// typed is a secret, which a phone keeps from suggestions and other
/// keyboards, and what the OS's edit menu may paste there. The shell tells
/// its OS all three (iOS: `gpui_platform_ios::ios::set_keyboard`).
#[cfg(feature = "ui")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keyboard {
    /// The keys: text, digits, an address.
    pub kind: view_wire::VirtualKeyboard,
    /// The field is masked.
    pub secure: bool,
    /// A copied picture pastes there too: the view claims the paste key and
    /// asks for the clipboard itself, where a field alone takes only text.
    pub takes_pictures: bool,
}

/// An edit the person picks in the OS's own edit menu ([`Signal::Edit`]),
/// which reaches the focused field as the key that asks the same
/// ([`EditAction::chord`]).
#[cfg(feature = "ui")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditAction {
    /// Cut the selection to the clipboard.
    Cut,
    /// Copy the selection to the clipboard.
    Copy,
    /// Paste the clipboard over the selection.
    Paste,
}

#[cfg(feature = "ui")]
impl EditAction {
    /// The key a keyboard asks this edit with, by the OS's own modifier.
    pub fn chord(self) -> gpui_kit::Keystroke {
        let key = match self {
            Self::Cut => "x",
            Self::Copy => "c",
            Self::Paste => "v",
        };
        let command = os().facts().mac_modifiers;
        gpui_kit::Keystroke {
            modifiers: gpui_kit::Modifiers {
                platform: command,
                control: !command,
                ..Default::default()
            },
            key: key.into(),
            key_char: None,
        }
    }
}

/// What the host made of a window the shell asked it to open
/// ([`OsServices::open_window`]).
#[cfg(feature = "ui")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewWindow {
    /// An OS window of its own, which the shell opens.
    Os,
    #[doc = "The shell draws the addressed dialog over its current window."]
    OverCurrent,
    /// The host showed the window's address itself; the shell keeps no window for it.
    Shown,
}

/// Constants per OS.
#[derive(Clone, Debug)]
pub struct OsFacts {
    /// Whether a view's key claims, and every `secondary` key the host
    /// reads (`render::key_os`), take the Command key as the primary
    /// modifier (macOS) or Control (everywhere else).
    pub mac_modifiers: bool,
    /// Touch is the primary pointer: targets, long presses, no hover.
    pub touch_first: bool,
    /// The OS's own text interaction owns touch editing in the focused
    /// field: its selection, handles, loupe and edit menu (iOS's
    /// `UITextInteraction`); the input engine still draws the caret with the
    /// text. Where it does not, the input engine draws the selection and its
    /// handles, and a touch-first shell shows no edit menu.
    pub os_edits_touched_text: bool,
    /// The OS says where its software keyboard will stand as the keyboard sets out for there (iOS), so what stands on
    /// it is brought there with it. Elsewhere [`OsServices::insets`] says what the keyboard covers by now, and what
    /// stands on it is there at once.
    pub tells_the_keyboard_ahead: bool,
    /// What this device's key is labelled on the account it joins
    /// (`identity::DeviceKey.label`): "Desktop", "iPhone", ...
    pub device_label: &'static str,
    /// What the person calls this device in a sentence ("this phone's
    /// network"): "phone", "computer".
    pub device_noun: Phrase,
    /// Where the person lets this app reach their own network, where the
    /// system asks for that (iOS, macOS): its settings page, by its path.
    pub local_network_page: Option<Phrase>,
    /// A view's pane can leave for a window of its own (`host.float`):
    /// the desktop's. A phone shows one full-screen window, and its views
    /// are refused `host.float`, `host.unfloat` and `host.placement` as
    /// unknown requests; without it no layout of separate windows is
    /// offered either (`backend::layouts`). A browser's tab is one window.
    pub floats: bool,
    /// The app draws the strip at the top of its windows, under the buttons
    /// the system puts there (macOS), so a press there is the app's to
    /// answer, and moving the window by it too.
    pub draws_the_title_bar: bool,
    /// How this OS moves a stack's screens and a sheet: [`motion::IOS`] or
    /// the desktop's [`motion::POINTER`], which moves only the pages a view
    /// marks under a pointer itself.
    pub motion: motion::Idiom,
    /// The OS asks the person once whether the app may show notices at all
    /// (a phone's own prompt or macOS's, and its Settings switch after), and no
    /// permission bar asks per program: a program they said nothing of
    /// here shows its banners, as the OS shows its pushed notices while
    /// the app is closed (`notify::Settings::unasked`). Linux
    /// asks nobody, so there the app asks per program.
    pub os_asks_notices: bool,
    /// Notices show with the app in front too until the person says otherwise
    /// (`notify::Settings::in_front`): a desktop's windows stand beside others,
    /// where a phone's one screen, or a page's, is the app's alone.
    pub notices_show_in_front: bool,
    /// A view's node feeds (`program.changes`, `chain.heads`) begin once its pane is first shown: a
    /// phone's, which seats every program ahead of its opening (`Preload::Seat`). The phone's own lock
    /// over it delays none of them, so what somebody came for is there as it opens. Begun, they go on
    /// while the pane is covered. A notifier, on no screen, begins at once.
    pub feeds_wait_to_be_shown: bool,
}

/// Values that differ by device and have a measured owner (SPEC §4.5).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Threads that load views: a load holds one while it fetches and reads its code, and leaves
    /// it to wait for the runner, which says how much it prepares at once. Desktop:
    /// `available_parallelism`. Phone: 1. The browser: `hardwareConcurrency`. The loads of seats
    /// no pane holds run one at a time whatever this says, and none while a pane is looked at that
    /// has not come yet.
    pub loaders: usize,
    /// What a roster read does for a program nobody opened (SPEC §4.7).
    /// Read by `View::load`.
    pub preload: Preload,
    /// Whether a seated view's state is kept to revive it from (SPEC §6.5):
    /// a snapshot once the view ticked on what the person did (`view/kept.rs`
    /// says which events those are), so an instance whose page dies is
    /// revived from it as a swap is. False where an instance cannot die without the app (the
    /// desktop: wasmtime runs in this process); true for the iPhone's JSC page.
    pub revives: bool,
    /// Whether a pane's view snapshot is kept on disk as the pane leaves, beside its program's
    /// store, for the next pane opened on its route in the same run of the app to restore; a start
    /// clears what a former run left. What stands open as the app goes is kept sealed for the next
    /// start (`runtime::left`).
    pub snapshot_to_disk: bool,
}

/// What a roster read does for a program nobody opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preload {
    /// Compile every roster program opened on this device, instantiate none,
    /// and list the others from their manifests (the desktop).
    Compile,
    /// Seat every roster program at connect, `in_front = false`.
    Seat,
}

/// `invite.create` goes to the validator this computer runs on the view's network.
pub struct MintInvite {
    /// The node whose status names the validator set.
    pub client: RpcClient,
    /// The asking view's network, which the node must still be serving.
    pub network: String,
    /// Ask the person once, with the public key that would sign.
    pub confirm: ConfirmInvite,
}

/// Give the host the validator's public key. Only the person's yes gives back the lifetime in days to sign for.
pub type ConfirmInvite =
    Box<dyn FnOnce([u8; 32]) -> rt::Fut<'static, Result<u64, view_wire::Error>> + Send>;

/// The invite minted, or its refusal; the kernel writes either to the view.
pub type Minted = rt::Fut<'static, Result<view_wire::methods::Invite, view_wire::Error>>;

/// Everything the shell feeds the host after [`start`](crate::start::start):
/// one sender, any thread; one foreground task drains it on the GPUI
/// thread into the entities. An OS event from another thread reaches host
/// state through it (a shell's own GPUI-thread channels, such as the
/// desktop tray's appearance pick, call the entities directly).
#[cfg(feature = "ui")]
#[derive(Clone)]
pub struct Inbound(async_channel::Sender<Signal>);

#[cfg(feature = "ui")]
impl Inbound {
    pub(crate) fn channel() -> (Self, async_channel::Receiver<Signal>) {
        let (sender, receiver) = async_channel::unbounded();
        (Self(sender), receiver)
    }

    /// Never blocks; a signal after the host is gone is dropped.
    pub fn send(&self, signal: Signal) {
        let _ = self.0.try_send(signal);
    }
}

/// One OS event for the host.
#[cfg(feature = "ui")]
#[derive(Clone, Debug)]
pub enum Signal {
    /// gpui's phase. `Background` stops the status poll (and, with the
    /// runner cut, every tick); `Foreground` resumes them.
    Lifecycle(AppLifecyclePhase),
    /// iOS `didReceiveMemoryWarning`.
    MemoryWarning,
    /// The OS's own way back outside the app's screens: VoiceOver's
    /// two-finger scrub.
    Back,
    /// The person went through the tab's own list ([`TabHistory`]), by its Back or Forward button, a key
    /// or a swipe.
    Walked {
        /// How many screens: back when negative, else forward.
        by: isize,
        /// Whether the browser has drawn the way there itself, as it does under a finger.
        drawn: bool,
    },
    /// A sideways swipe under way: iOS's swipe back (from the left edge,
    /// or from anywhere the shell lets one begin), the screen on top
    /// following it; or the tabs' at a tab root.
    Swipe {
        /// How far its finger is, in points to the right (negative to the
        /// left), from where it started.
        x: f32,
        /// How fast it moves, in points per second to the right.
        speed: f32,
    },
    /// That swipe let go where and as fast as its last `Swipe` says: the
    /// shell judges whether it goes back, or which tab it lands on.
    SwipeLetGo,
    /// That swipe ended without going on: the OS cancelled its touch, or
    /// a controller the shell does not draw (iOS: a link's Safari view)
    /// was presented over the screen.
    SwipeCancelled,
    /// Two fingers part or close over something that hears it: a phone's
    /// gpui hears the first finger alone.
    Pinch {
        /// Their middle, in the window's points, from its left edge.
        x: f32,
        /// And from its top.
        y: f32,
        /// How much further apart they are, as gpui's `PinchEvent` has it.
        delta: f32,
        /// Whether they start, move or let go.
        phase: gpui_kit::TouchPhase,
    },
    /// A banner the host raised was clicked: the centre opens what it
    /// names, through [`Boot::open`].
    BannerClick(Click, Option<String>),
    /// The person picked an edit action in the OS's own text interaction
    /// (`OsFacts::os_edits_touched_text`), which the host applies to the
    /// focused field, a view's or the shell's own.
    Edit(EditAction),
}

/// What a shell hands [`start`](crate::start::start).
#[cfg(feature = "ui")]
pub struct Boot {
    /// The shell's services; `start` installs them.
    pub os: Arc<dyn OsServices>,
    /// What runs view code; `start` installs it.
    pub runner: Arc<dyn ViewRunner>,
    /// What opens what a banner click names (a `duck://` link, Settings ›
    /// Updates) in the shell's windows. Called on the GPUI thread.
    pub open: fn(Opened, Option<String>),
    /// What this build is and where it leaves word of a crash.
    pub run: crate::crash::Run,
}

static OS: OnceLock<Arc<dyn OsServices>> = OnceLock::new();
static RUNNER: OnceLock<Arc<dyn ViewRunner>> = OnceLock::new();

/// The shell's view runner, installed once, before the first load (`start`
/// installs its `Boot`'s). A second, different instance is a bug.
pub fn install_runner(runner: Arc<dyn ViewRunner>) {
    let installed = RUNNER.get_or_init(|| runner.clone());
    assert!(
        Arc::ptr_eq(installed, &runner),
        "the shell's ViewRunner is installed once"
    );
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_runner() -> &'static Arc<crate::runner::WasmtimeRunner> {
    static HERE: OnceLock<Arc<crate::runner::WasmtimeRunner>> = OnceLock::new();
    HERE.get_or_init(|| {
        Arc::new(crate::runner::WasmtimeRunner::new(RunnerConfig {
            cache_dir: Some(os().dirs().cache.join("view-code")),
            compile_apart: None,
        }))
    })
}

/// The installed view runner. A test build with none installed runs
/// each call in place on wasmtime (`WasmtimeRunner::new`).
pub fn runner() -> &'static Arc<dyn ViewRunner> {
    #[cfg(any(test, feature = "test-support"))]
    {
        RUNNER.get_or_init(|| test_runner().clone())
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        RUNNER
            .get()
            .expect("the shell installs its ViewRunner before the first load")
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use view_runner::code_dir::CodeDir;
pub use view_runner::trace;
pub use view_runner::{
    Code, CodeSource, Describer, Entries, Failure, Fault, FrameBytes, Here, KeptModule, Landed,
    Landing, Prepared, SLICE, SeatId, Unanswered, ViewInstance, ViewRunner, Watch,
};

/// How a shell configures its runner.
#[derive(Clone, Debug)]
pub struct RunnerConfig {
    /// Where compiled code is kept across launches; `None` keeps none.
    pub cache_dir: Option<PathBuf>,
    /// This binary, run as a child ([`crate::runner::COMPILE_APART`]) for
    /// each compile of code that lies in a file ([`Code::file`]): it reads
    /// the code there and lands the compile in `cache_dir` for this process
    /// to read. A compile's peak (up to 1 GB on 24 cores) then leaves with the child,
    /// where the allocator would keep it here on threads that go idle.
    /// Needs `cache_dir`. `None` compiles in this process (the phone), as
    /// does code held in memory only.
    pub compile_apart: Option<PathBuf>,
}

/// The shell's services, installed before the host reads anything
/// (`start` installs its `Boot`'s; a shell that needs them earlier, or
/// runs no host, installs the same instance itself). A second, different
/// instance is a bug.
pub fn install(os: Arc<dyn OsServices>) {
    let installed = OS.get_or_init(|| os.clone());
    assert!(
        Arc::ptr_eq(installed, &os),
        "the shell's OsServices are installed once"
    );
}

/// What Ducktape keeps about a person, where, and how to have it removed.
pub use publisher::PRIVACY_POLICY;

/// Opens a web page, or an email address in the mail app, outside the app: by
/// the installed services where they open it, else by the platform.
#[cfg(feature = "ui")]
pub fn open_web_page(url: &str, cx: &gpui_kit::App) {
    let opened_by_the_services = os().open_web_page(url);
    if !opened_by_the_services {
        cx.open_url(url);
    }
}

/// The installed services. A test build with none installed runs on
/// [`testing::TestOs`]: files under a directory of the test thread's own,
/// no banners, no node. A binary never reaches that fallback: every shell
/// installs its services before its first read (`main.rs`).
pub fn os() -> &'static Arc<dyn OsServices> {
    #[cfg(any(test, feature = "test-support"))]
    {
        OS.get_or_init(|| Arc::new(testing::TestOs::new()))
    }
    #[cfg(not(any(test, feature = "test-support")))]
    {
        OS.get()
            .expect("the shell installs its OsServices before the host runs")
    }
}

/// The services a test runs on when its harness installs none.
#[cfg(any(test, feature = "test-support"))]
pub mod testing {
    use super::*;
    use crate::teardown::{
        Chain, Computer, Counted, Ended, Found, Over, Place, Step, Tells, Told, What, Why,
        Workspace,
    };
    use noded_client::fs::{self, Disk, Native};
    use std::collections::VecDeque;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};

    static ACTIVE: AtomicBool = AtomicBool::new(false);

    /// Whether the test services are the installed ones: what the host's
    /// per-test-thread state (the consent queue) keys on. Never true in a
    /// shell's binary, which installs its own.
    pub fn active() -> bool {
        ACTIVE.load(Ordering::Relaxed)
    }

    /// Files under one directory per test thread (the tests share the
    /// process; one thread's prefs are not another's), no banners, a reader
    /// key of its own, a device key per keyring made in memory, no node to
    /// mint invites with. The directories of test processes that are gone
    /// are removed as a new one starts.
    pub struct TestOs {
        reader: Arc<dyn noded_client::Signer>,
    }

    fn root_of(pid: u32) -> PathBuf {
        std::env::temp_dir().join(format!("ducktape-test-{pid}"))
    }

    /// The roots earlier test processes left: each is named by its pid,
    /// and a pid no process holds is a run that ended.
    fn remove_stale_roots() {
        let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(pid) = name
                .to_str()
                .and_then(|name| name.strip_prefix("ducktape-test-"))
                .and_then(|pid| pid.parse::<u32>().ok())
            else {
                continue;
            };
            // SAFETY: `kill` with signal 0 sends nothing; it only answers
            // whether `pid` names a process.
            let alive = pid == std::process::id() || unsafe { libc::kill(pid as i32, 0) } == 0;
            if !alive {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }

    impl TestOs {
        /// The test services, made active (see [`active`]).
        pub fn new() -> Self {
            remove_stale_roots();
            ACTIVE.store(true, Ordering::Relaxed);
            Self {
                reader: Arc::new(FakeKey([7; 32])),
            }
        }
    }

    impl Default for TestOs {
        fn default() -> Self {
            Self::new()
        }
    }

    /// A key whose public half is its seed and whose signature is fixed
    /// bytes: the tests read a frame's shape, not its proof.
    pub struct FakeKey(pub [u8; 32]);

    impl noded_client::Signer for FakeKey {
        fn scheme(&self) -> abi::Scheme {
            abi::Scheme::Ed25519
        }

        fn public_key(&self) -> Vec<u8> {
            self.0.to_vec()
        }

        fn sign<'a>(
            &'a self,
            _: &'a [u8],
            _: &'a [u8],
        ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
            Box::pin(std::future::ready(Ok(vec![8; 64])))
        }
    }

    /// [`FakeKey`]'s ML-DSA-65 twin: a public half and a signature of the
    /// scheme's lengths, both from its seed.
    pub struct FakeMlDsaKey(pub [u8; 32]);

    impl noded_client::Signer for FakeMlDsaKey {
        fn scheme(&self) -> abi::Scheme {
            abi::Scheme::MlDsa65
        }

        fn public_key(&self) -> Vec<u8> {
            self.0.repeat(61)
        }

        fn sign<'a>(
            &'a self,
            _: &'a [u8],
            _: &'a [u8],
        ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
            Box::pin(std::future::ready(Ok(vec![9; 3309])))
        }
    }

    /// Banners that go nowhere: each one asked for is kept, for a test to
    /// read ([`banners_asked`]), and none is raised.
    pub struct NoBanners;

    #[cfg(test)]
    type Reads = std::collections::HashMap<String, tokio::sync::oneshot::Receiver<()>>;

    #[cfg(test)]
    static READS: std::sync::LazyLock<std::sync::Mutex<Reads>> =
        std::sync::LazyLock::new(Default::default);

    /// The next notice titled `title` is read first, until what this answers is dropped.
    #[cfg(test)]
    pub(crate) fn banner_reads(title: &str) -> tokio::sync::oneshot::Sender<()> {
        let (reads, read) = tokio::sync::oneshot::channel();
        READS.lock().unwrap().insert(title.to_owned(), read);
        reads
    }

    static ASKED: std::sync::Mutex<Vec<Notice>> = std::sync::Mutex::new(Vec::new());

    #[cfg(test)]
    static POSTED: std::sync::Condvar = std::sync::Condvar::new();

    #[cfg(test)]
    pub(crate) fn wait_for_banners(done: impl Fn(&[Notice]) -> bool) {
        let asked = ASKED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        drop(
            POSTED
                .wait_while(asked, |asked| !done(asked))
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        );
    }

    /// Every banner the host asked for so far, by every test.
    pub fn banners_asked() -> Vec<Notice> {
        ASKED
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    static WITHDRAWN: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());

    /// Every banner the host took down so far, by every test: its chain
    /// and tag.
    pub fn banners_withdrawn() -> Vec<(String, String)> {
        WITHDRAWN
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    impl Banners for NoBanners {
        #[cfg(test)]
        fn read_first(&self, notice: &Notice) -> Option<rt::Fut<'static, Raise>> {
            let read = READS.lock().unwrap().remove(&notice.title)?;
            Some(Box::pin(async move {
                let _ = read.await;
                let raise: Raise = Box::new(|notice, click| NoBanners.post(notice, click));
                raise
            }))
        }

        fn post(&self, notice: &Notice, _: Option<Click>) -> bool {
            ASKED
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(notice.clone());
            #[cfg(test)]
            POSTED.notify_all();
            false
        }

        fn withdraw(&self, chain: &str, tags: &[String]) {
            let withdrawn = tags.iter().map(|tag| (chain.to_owned(), tag.clone()));
            WITHDRAWN
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .extend(withdrawn);
        }
    }

    static SECRETS: std::sync::Mutex<std::collections::BTreeMap<String, Vec<u8>>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());

    static SECRET_REFUSALS: std::sync::Mutex<Vec<(String, KeyRefusal)>> =
        std::sync::Mutex::new(Vec::new());

    /// Every secret the test key store keeps now, by name, from every test.
    pub fn secrets_kept() -> std::collections::BTreeMap<String, Vec<u8>> {
        SECRETS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// From now on the test key store refuses every secret whose name holds
    /// `part`, with `refusal`.
    pub fn refuse_secrets(part: &str, refusal: KeyRefusal) {
        SECRET_REFUSALS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push((part.to_owned(), refusal));
    }

    /// The file system, on which a path nobody holds is held at once: no thread then wakes a gpui test for it.
    struct TestDisk;

    impl Disk for TestDisk {
        fn read(&self, path: &Path) -> std::io::Result<fs::Bytes> {
            Native.read(path)
        }

        fn latest(&self, path: &Path) -> fs::Answer<fs::Bytes> {
            Native.latest(path)
        }

        fn change(&self, path: &Path, private: bool, change: fs::Change) -> fs::Answer<bool> {
            Native.change(path, private, change)
        }

        fn append(&self, path: &Path, bytes: Vec<u8>) -> fs::Answer<bool> {
            Native.append(path, bytes)
        }

        fn hold(&self, path: &Path) -> fs::Answer<Box<dyn Send>> {
            match fs::held_if_free(path) {
                Ok(Some(held)) => Box::pin(std::future::ready(Ok(held))),
                Ok(None) | Err(_) => Native.hold(path),
            }
        }

        fn hold_if_free(&self, path: &Path) -> fs::Answer<Option<Box<dyn Send>>> {
            Box::pin(std::future::ready(fs::held_if_free(path)))
        }
    }

    /// The test services' key store: secrets in memory, shared by every test.
    pub struct TestSecrets;

    fn secret_refusal(name: &str) -> Result<(), KeyRefusal> {
        let refusals = SECRET_REFUSALS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match refusals
            .iter()
            .find(|(part, _)| name.contains(part.as_str()))
        {
            Some((_, refusal)) => Err(refusal.clone()),
            None => Ok(()),
        }
    }

    impl Secrets for TestSecrets {
        fn get(&self, name: &str) -> rt::Fut<'static, Result<Option<Vec<u8>>, KeyRefusal>> {
            let kept = secret_refusal(name).map(|()| secrets_kept().get(name).cloned());
            Box::pin(std::future::ready(kept))
        }

        fn set(
            &self,
            name: &str,
            value: Option<Vec<u8>>,
        ) -> rt::Fut<'static, Result<(), KeyRefusal>> {
            let refused = secret_refusal(name);
            if refused.is_ok() {
                let mut kept = SECRETS
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                match value {
                    Some(value) => kept.insert(name.to_owned(), value),
                    None => kept.remove(name),
                };
            }
            Box::pin(std::future::ready(refused))
        }
    }

    thread_local! {
        /// This test thread's `Limits::revives`: the desktop's `false`
        /// unless a test keeps a death replay ([`revives_for_test`]).
        static REVIVES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    thread_local! {
        static READS_ONLY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// [`OsServices::reads_only`] on this test thread from now on.
    pub fn reads_only_for_test(reads_only: bool) {
        READS_ONLY.set(reads_only);
    }

    thread_local! {
        static HERE: std::cell::RefCell<Vec<Here>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    pub(crate) fn person_is_here(here: Here) {
        HERE.with_borrow_mut(|told| told.push(here));
    }

    /// What the test runner was told of a person on this test thread since this was last asked.
    pub fn told_of_a_person() -> Vec<Here> {
        HERE.take()
    }

    /// `Limits::revives` on this test thread from now on.
    pub fn revives_for_test(revives: bool) {
        REVIVES.set(revives);
    }

    thread_local! {
        static SNAPSHOT_TO_DISK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `Limits::snapshot_to_disk` on this test thread from now on.
    pub fn snapshot_to_disk_for_test(kept: bool) {
        SNAPSHOT_TO_DISK.set(kept);
    }

    thread_local! {
        /// This test thread's `OsFacts::touch_first`: the desktop's `false`
        /// unless a test draws for a finger ([`touch_first_for_test`]).
        static TOUCH_FIRST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `OsFacts::touch_first` on this test thread from now on.
    pub fn touch_first_for_test(touch: bool) {
        TOUCH_FIRST.set(touch);
    }

    thread_local! {
        /// This test thread's `OsFacts::floats`: the desktop's unless a
        /// test plays a device of one window ([`floats_for_test`]).
        static FLOATS: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    }

    /// `OsFacts::floats` on this test thread from now on.
    pub fn floats_for_test(floats: bool) {
        FLOATS.set(floats);
    }

    thread_local! {
        /// This test thread's `OsFacts::draws_the_title_bar`: `false` unless
        /// a test plays a Mac's windows ([`draws_the_title_bar_for_test`]).
        static DRAWS_THE_TITLE_BAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `OsFacts::draws_the_title_bar` on this test thread from now on.
    pub fn draws_the_title_bar_for_test(draws: bool) {
        DRAWS_THE_TITLE_BAR.set(draws);
    }

    thread_local! {
        /// This test thread's `OsFacts::os_edits_touched_text`: `false`
        /// unless a test plays iOS ([`os_edits_touched_text_for_test`]).
        static OS_EDITS_TOUCHED_TEXT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `OsFacts::os_edits_touched_text` on this test thread from now on.
    pub fn os_edits_touched_text_for_test(edits: bool) {
        OS_EDITS_TOUCHED_TEXT.set(edits);
    }

    thread_local! {
        /// This test thread's `OsFacts::tells_the_keyboard_ahead`: `false`
        /// unless a test plays iOS ([`tells_the_keyboard_ahead_for_test`]).
        static TELLS_THE_KEYBOARD_AHEAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `OsFacts::tells_the_keyboard_ahead` on this test thread from now on.
    pub fn tells_the_keyboard_ahead_for_test(tells: bool) {
        TELLS_THE_KEYBOARD_AHEAD.set(tells);
    }

    thread_local! {
        /// This test thread's `OsFacts::motion`: the phone's IOS, which the
        /// screen tests play, unless a test draws a pointer window's.
        static MOTION: std::cell::Cell<crate::motion::Idiom> =
            const { std::cell::Cell::new(crate::motion::IOS) };
    }

    thread_local! {
        static KEEPS_KEYS: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(Some(true)) };
    }

    /// What `keeps_keys` answers on this test thread from now on; `None`:
    /// nothing yet.
    pub fn keeps_keys_for_test(keeps: Option<bool>) {
        KEEPS_KEYS.set(keeps);
    }

    thread_local! {
        static PASSKEYS_HERE: std::cell::RefCell<Option<Result<(), Phrase>>> =
            const { std::cell::RefCell::new(None) };
    }

    /// What `Passkeys::here` answers on this test thread from now on; `None`: the shell runs none.
    pub fn passkeys_for_test(here: Option<Result<(), Phrase>>) {
        PASSKEYS_HERE.set(here);
    }

    thread_local! {
        static LOGIN_ITEM_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Whether this test thread's computer opens apps at login from now on.
    pub fn login_item_for_test(here: bool) {
        LOGIN_ITEM_HERE.set(here);
    }

    thread_local! {
        static LOCAL_NODE: std::cell::Cell<Option<&'static dyn LocalNode>> =
            const { std::cell::Cell::new(None) };
    }

    /// The node this test thread's computer can install from now on; `None`: it runs none.
    pub fn local_node_for_test(local: Option<&'static dyn LocalNode>) {
        LOCAL_NODE.set(local);
    }

    fn dismissed() -> KeyRefusal {
        KeyRefusal::Denied(phrase!(dismissed))
    }

    /// The test host's login item, which opens nothing.
    struct TestLoginItem;

    impl LoginItem for TestLoginItem {
        fn registered(&self) -> rt::Fut<'static, Result<bool, Phrase>> {
            Box::pin(std::future::ready(Ok(false)))
        }

        fn register(&self, _: bool) -> rt::Fut<'static, Result<(), Phrase>> {
            Box::pin(std::future::ready(Ok(())))
        }
    }

    struct Person {
        now: CheckHere,
        /// How the next questions end, and how each after them does.
        next: VecDeque<Result<(), Unchecked>>,
        ends: Result<(), Unchecked>,
        asked: Vec<Question>,
        found: Option<std::time::Instant>,
    }

    /// Whom the test host's security chip checks, for as long as a test holds this; no other test's meanwhile.
    pub struct TestPerson {
        _alone: std::sync::MutexGuard<'static, ()>,
    }

    fn person() -> std::sync::MutexGuard<'static, Option<Person>> {
        static PERSON: std::sync::Mutex<Option<Person>> = std::sync::Mutex::new(None);
        PERSON.lock().unwrap_or_else(|gone| gone.into_inner())
    }

    thread_local! {
        static HOLDS_A_PERSON: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Whether this thread is a test's that holds no [`TestPerson`]. Of the tests that run at once one alone holds
    /// somebody, and the others find nobody on their own threads, which carry a test's path for a name; the kernel's
    /// threads work for whichever test holds one.
    pub(crate) fn holds_nobody() -> bool {
        let thread = std::thread::current();
        let is_a_tests = thread.name().is_some_and(|name| name.contains("::"));
        is_a_tests && !HOLDS_A_PERSON.get()
    }

    /// Asks the person there is.
    fn them<T>(asks: impl FnOnce(&mut Person) -> T) -> Option<T> {
        person().as_mut().filter(|_| !holds_nobody()).map(asks)
    }

    impl TestPerson {
        /// An iPhone whose chip checks them so, or by its passcode, and finds that it is them.
        pub fn checked_by(way: CheckWay) -> Self {
            static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
            let alone = ALONE.lock().unwrap_or_else(|gone| gone.into_inner());
            *person() = Some(Person {
                now: CheckHere {
                    device: "iPhone".into(),
                    chosen: CheckChosen {
                        way,
                        passcode_approves: true,
                        at_open: Some(true),
                    },
                    ..CheckHere::default()
                },
                next: VecDeque::new(),
                ends: Ok(()),
                asked: Vec::new(),
                found: None,
            });
            HOLDS_A_PERSON.set(true);
            let this = Self { _alone: alone };
            this.enrolls(Some(way));
            this
        }

        /// What each question so far asked them for.
        pub fn asked(&self) -> Vec<String> {
            self.questions()
                .into_iter()
                .map(|asked| asked.why)
                .collect()
        }

        /// Those questions, whole.
        pub fn questions(&self) -> Vec<Question> {
            (person().as_ref()).map_or_else(Vec::new, |person| person.asked.clone())
        }

        /// The system's settings have a face or a finger enrolled for the chip to check from now on, or nothing but
        /// the passcode, or not even that.
        pub fn enrolls(&self, way: Option<CheckWay>) {
            if let Some(person) = &mut *person() {
                let here = &mut person.now;
                here.ways = way.into_iter().collect();
                here.wants_passcode = way.is_none();
                if way.is_some_and(|way| way != CheckWay::Passcode) {
                    here.ways.push(CheckWay::Passcode);
                }
                here.chosen.way = way.unwrap_or_default();
            }
        }

        /// What they chose, before anybody asks here.
        pub fn chose(&self, chosen: CheckChosen) {
            if let Some(person) = &mut *person() {
                person.now.chosen = chosen;
                person.now.is_chosen = true;
            }
        }

        /// How each question ends from now on.
        pub fn ends(&self, ended: Result<(), Unchecked>) {
            if let Some(person) = &mut *person() {
                person.ends = ended;
            }
        }

        /// How the next ones end before that, one after the other.
        pub fn ends_first(&self, ended: impl IntoIterator<Item = Result<(), Unchecked>>) {
            if let Some(person) = &mut *person() {
                person.next = ended.into_iter().collect();
            }
        }

        /// The lock over the app found them just now.
        pub fn opens_the_app(&self) {
            if let Some(person) = &mut *person() {
                person.found = Some(std::time::Instant::now());
                person.now.has_found = true;
            }
        }

        /// They were found here once, longer ago than any check stands.
        pub fn was_found_long_ago(&self) {
            if let Some(person) = &mut *person() {
                person.now.has_found = true;
            }
        }

        /// What stands chosen here, by them or by itself.
        pub fn chosen(&self) -> Option<CheckChosen> {
            person().as_ref().map(|person| person.now.chosen.clone())
        }
    }

    impl Drop for TestPerson {
        fn drop(&mut self) {
            *person() = None;
            HOLDS_A_PERSON.set(false);
        }
    }

    /// A key of the test host's chip: its signature is what it was asked to sign.
    struct TestPersonKey(Vec<u8>);

    impl noded_client::Signer for TestPersonKey {
        fn scheme(&self) -> abi::Scheme {
            abi::Scheme::Ed25519
        }

        fn public_key(&self) -> Vec<u8> {
            self.0.clone()
        }

        fn sign<'a>(
            &'a self,
            namespace: &'a [u8],
            message: &'a [u8],
        ) -> rt::Fut<'a, Result<Vec<u8>, noded_client::SignError>> {
            Box::pin(std::future::ready(Ok([namespace, message].concat())))
        }
    }

    struct TestPersonKeys;

    impl PersonKeys for TestPersonKeys {
        fn now(&self) -> rt::Fut<'static, CheckHere> {
            let now = them(|person| person.now.clone());
            Box::pin(std::future::ready(now.unwrap_or_default()))
        }

        fn choose(&self, chosen: CheckChosen) -> rt::Fut<'static, ()> {
            them(|person| {
                person.now.chosen = chosen;
                person.now.is_chosen = true;
            });
            Box::pin(std::future::ready(()))
        }

        fn make(&self, by_passcode: bool) -> rt::Fut<'static, Result<PersonKey, Unchecked>> {
            let public = rand::random::<[u8; 32]>().to_vec();
            let key = PersonKey {
                scheme: abi::Scheme::Ed25519,
                sealed: public.clone(),
                public,
                by_passcode,
            };
            Box::pin(std::future::ready(Ok(key)))
        }

        fn checked(
            &self,
            key: &PersonKey,
            question: Question,
        ) -> rt::Fut<'static, Result<Arc<dyn noded_client::Signer>, Unchecked>> {
            let signer: Arc<dyn noded_client::Signer> = Arc::new(TestPersonKey(key.sealed.clone()));
            let found = self.finds(question);
            Box::pin(async move { found.await.map(|()| signer) })
        }

        fn finds(&self, question: Question) -> rt::Fut<'static, Result<(), Unchecked>> {
            let ended = them(|person| {
                let stands = |found: std::time::Instant| found.elapsed() <= question.stands;
                if person.found.is_some_and(stands) {
                    return Ok(());
                }
                person.asked.push(question);
                let ended = person.next.pop_front();
                ended.unwrap_or_else(|| person.ends.clone()).map(|()| {
                    person.found = Some(std::time::Instant::now());
                    person.now.has_found = true;
                })
            });
            let ended = ended.unwrap_or(Err(Unchecked::Refused));
            Box::pin(std::future::ready(ended))
        }
    }

    /// The test host's passkeys, whose every touch is refused.
    struct TestPasskeys;

    impl Passkeys for TestPasskeys {
        fn here(&self) -> rt::Fut<'static, Result<(), Phrase>> {
            let here = PASSKEYS_HERE.with_borrow(Clone::clone);
            Box::pin(std::future::ready(here.unwrap_or(Ok(()))))
        }

        fn touch(
            &self,
            _: crate::backend::passkey::Touch,
        ) -> rt::Fut<'static, Result<crate::backend::passkey::Answer, Phrase>> {
            let refused = crate::backend::passkey::refusal("NotAllowedError");
            Box::pin(std::future::ready(Err(refused)))
        }
    }

    /// `OsFacts::motion` on this test thread from now on.
    pub fn motion_for_test(idiom: crate::motion::Idiom) {
        MOTION.set(idiom);
    }

    /// Which host this test thread's `open_window` plays ([`host_for_test`]).
    #[cfg(feature = "ui")]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum TestHost {
        /// A desktop: a new window is an OS window of its own.
        Desktop,
        #[doc = "A host requesting a dialog in the current window."]
        OverCurrent,
        /// A browser page: a new window is a tab of its own.
        Web,
    }

    #[cfg(feature = "ui")]
    thread_local! {
        static HOST: std::cell::Cell<TestHost> = const { std::cell::Cell::new(TestHost::Desktop) };
        static WINDOWS_ASKED: std::cell::RefCell<Vec<(TestHost, String)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// The host this test thread's `open_window` plays from now on.
    #[cfg(feature = "ui")]
    pub fn host_for_test(host: TestHost) {
        HOST.set(host);
    }

    /// The windows this test thread's shell asked its host to open since the
    /// last read, each with the host that was asked.
    #[cfg(feature = "ui")]
    pub fn windows_asked_for_test() -> Vec<(TestHost, String)> {
        WINDOWS_ASKED.take()
    }

    #[cfg(feature = "ui")]
    thread_local! {
        static INSETS: std::cell::RefCell<WindowInsets> = std::cell::RefCell::default();
    }

    /// The safe area and the keyboard this test thread's windows have from now on.
    #[cfg(feature = "ui")]
    pub fn insets_for_test(insets: WindowInsets) {
        INSETS.set(insets);
    }

    #[cfg(feature = "ui")]
    thread_local! {
        static SOFT_KEYBOARD: std::cell::RefCell<Vec<SoftKeyboard>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    #[cfg(all(test, feature = "ui"))]
    pub(crate) fn soft_keyboard_asked_for_test() -> Vec<&'static str> {
        keyboards_asked_for_test()
            .into_iter()
            .map(|asked| match asked {
                SoftKeyboard::Show(_) => "show",
                SoftKeyboard::Hide => "hide",
            })
            .collect()
    }

    /// The keyboards this test thread's fields asked the OS for since the last read.
    #[cfg(feature = "ui")]
    pub fn keyboards_asked_for_test() -> Vec<SoftKeyboard> {
        SOFT_KEYBOARD.take()
    }

    thread_local! {
        static HAPTICS: std::cell::RefCell<Vec<view_wire::methods::Haptic>> = const { std::cell::RefCell::new(Vec::new()) };
        static STILL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The haptics this device played since the last call, oldest first.
    pub fn haptics_played_for_test() -> Vec<view_wire::methods::Haptic> {
        HAPTICS.take()
    }

    /// Whether this device is one that can play no haptic.
    pub fn still_for_test(is_still: bool) {
        STILL.set(is_still);
    }

    #[cfg(feature = "ui")]
    thread_local! {
        static TEXT_FRAMES: std::cell::RefCell<Vec<TextFrame>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// The person picks `action` in the OS's own edit menu, as a shell's [`Signal::Edit`] says it.
    #[cfg(feature = "ui")]
    pub fn edit_picked_for_test(action: EditAction, cx: &mut gpui_kit::App) {
        crate::text_input::picked_by_the_os(action, cx)
    }

    /// The text frames this test thread's focused fields told the OS since the last read.
    #[cfg(feature = "ui")]
    pub fn text_frames_told_for_test() -> Vec<TextFrame> {
        TEXT_FRAMES.take()
    }

    thread_local! {
        static HELD_KEYS: std::cell::RefCell<std::collections::BTreeSet<(String, KeyKind)>> =
            const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
    }

    /// This test thread's store keeps a classical key for `keyring`, as an earlier build left it.
    pub fn keep_classical_key_for_test(keyring: &str) -> Arc<dyn noded_client::Signer> {
        HELD_KEYS.with_borrow_mut(|held| held.insert((keyring.to_owned(), KeyKind::Ed25519)));
        fake_key(keyring, KeyKind::Ed25519)
    }

    /// Whether this test thread's store keeps a key of `kind` for `keyring`.
    pub fn held_key_for_test(keyring: &str, kind: KeyKind) -> bool {
        HELD_KEYS.with_borrow(|held| held.contains(&(keyring.to_owned(), kind)))
    }

    thread_local! {
        static NETWORK_KEY_READS: std::cell::RefCell<std::collections::BTreeMap<String, usize>> =
            const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
    }

    /// How many times this test thread's `network_keys` read `keyring`.
    pub fn network_key_reads_for_test(keyring: &str) -> usize {
        NETWORK_KEY_READS.with_borrow(|reads| reads.get(keyring).copied().unwrap_or(0))
    }

    thread_local! {
        static KEYS_ASKED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
        static REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        static EACH_ASKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// The keyrings whose read asked this test thread's person, in order.
    pub fn keys_asked_for_test() -> Vec<String> {
        KEYS_ASKED.with_borrow(Vec::clone)
    }

    /// The person refuses each read that asks from now on.
    pub fn refuse_keys_for_test(refused: bool) {
        REFUSED.set(refused);
    }

    /// Each key asks for itself from now on, as one an earlier build kept behind Touch ID does.
    pub fn each_key_asks_for_test(each: bool) {
        EACH_ASKS.set(each);
    }

    fn read_keys(keyring: &str) -> NetworkKeys {
        NETWORK_KEY_READS.with_borrow_mut(|reads| {
            *reads.entry(keyring.to_owned()).or_default() += 1;
        });
        let kept = |kind| held_key_for_test(keyring, kind).then(|| fake_key(keyring, kind));
        NetworkKeys {
            classical: kept(KeyKind::Ed25519),
            moved: kept(KeyKind::MlDsa65),
            password_locked: false,
        }
    }

    thread_local! {
        static KEYS_LOCKED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// How many times this test thread told the OS its keys were locked.
    pub fn keys_locked_for_test() -> usize {
        KEYS_LOCKED.get()
    }

    fn fake_key(keyring: &str, kind: KeyKind) -> Arc<dyn noded_client::Signer> {
        let mut seed = [0u8; 32];
        let name = keyring.as_bytes();
        let n = name.len().min(32);
        seed[..n].copy_from_slice(&name[..n]);
        match kind {
            KeyKind::Ed25519 => Arc::new(FakeKey(seed)),
            KeyKind::MlDsa65 => Arc::new(FakeMlDsaKey(seed)),
        }
    }

    thread_local! {
        static TEST_COMPUTER: std::cell::Cell<Option<&'static TestComputer>> = const { std::cell::Cell::new(None) };
        static SHARE_TEXT: std::cell::Cell<Option<fn(&str)>> = const { std::cell::Cell::new(None) };
        static TEST_CARDS: std::cell::Cell<Option<&'static TestCards>> = const { std::cell::Cell::new(None) };
        static TEST_TAB: std::cell::Cell<Option<&'static TestTab>> = const { std::cell::Cell::new(None) };
        static TEST_FRAMES: std::cell::Cell<Option<&'static TestFrames>> = const { std::cell::Cell::new(None) };
    }

    #[cfg(all(test, feature = "av"))]
    thread_local! {
        static TEST_VIDEOS: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    }

    #[cfg(all(test, feature = "av"))]
    pub(crate) struct CountVideos(Option<usize>);

    #[cfg(all(test, feature = "av"))]
    pub(crate) fn videos_for_test() -> CountVideos {
        CountVideos(TEST_VIDEOS.replace(Some(0)))
    }

    #[cfg(all(test, feature = "av"))]
    impl CountVideos {
        pub(crate) fn opened(&self) -> usize {
            TEST_VIDEOS.get().unwrap()
        }
    }

    #[cfg(all(test, feature = "av"))]
    impl Drop for CountVideos {
        fn drop(&mut self) {
            TEST_VIDEOS.set(self.0);
        }
    }

    #[cfg(all(test, feature = "av"))]
    struct TestVideos;

    #[cfg(all(test, feature = "av"))]
    impl Videos for TestVideos {
        fn open(
            &self,
            name: &str,
            bytes: Arc<dyn ducktape_av::MovieBytes>,
            paused: bool,
            fit: gpui_kit::ObjectFit,
            cx: &mut gpui_kit::App,
        ) -> gpui_kit::Entity<ducktape_av::Movie> {
            use gpui_kit::AppContext as _;
            TEST_VIDEOS.set(TEST_VIDEOS.get().map(|opened| opened + 1));
            cx.new(|cx| ducktape_av::Movie::new(bytes, name, paused, fit, cx))
        }
    }

    /// The callback that plays the system share sheet for this test thread.
    pub fn share_text_with(share: fn(&str)) {
        SHARE_TEXT.set(Some(share));
    }

    type Lies = Arc<std::sync::Mutex<Option<FramedAt>>>;

    /// A test's shell that frames an artifact's page itself, as a browser's does.
    #[derive(Default)]
    pub struct TestFrames(std::sync::Mutex<Vec<(String, Lies)>>);

    impl TestFrames {
        /// Gives this test thread's OS such frames.
        pub fn kept() -> &'static TestFrames {
            let frames: &'static TestFrames = Box::leak(Box::default());
            TEST_FRAMES.set(Some(frames));
            frames
        }

        /// Where the page framed last lies, `None` where it is out of sight; and its address.
        pub fn last(&self) -> Option<(String, Option<FramedAt>)> {
            let frames = self.0.lock().expect("the frames");
            let (address, lies) = frames.last()?;
            Some((address.clone(), *lies.lock().expect("where it lies")))
        }
    }

    impl ArtifactFrames for TestFrames {
        fn open(&self, address: &str) -> Box<dyn ArtifactFrame> {
            let lies = Lies::default();
            let mut frames = self.0.lock().expect("the frames");
            frames.push((address.to_owned(), lies.clone()));
            Box::new(TestFrame(lies))
        }
    }

    struct TestFrame(Lies);

    impl ArtifactFrame for TestFrame {
        fn place(&self, at: Option<FramedAt>) {
            *self.0.lock().expect("where it lies") = at;
        }

        fn reload(&self) {}
    }

    /// A test's browser tab: what the app told it, in order.
    pub struct TestTab {
        /// The counts told as they changed.
        pub stood: std::sync::Mutex<Vec<Steps>>,
        /// The answer to each `Signal::Walked`.
        pub walked: std::sync::Mutex<Vec<Steps>>,
        is_loaded_again: bool,
    }

    impl TestTab {
        /// Puts this test thread's app in a tab.
        pub fn kept(is_loaded_again: bool) -> &'static TestTab {
            let tab: &'static TestTab = Box::leak(Box::new(TestTab {
                stood: std::sync::Mutex::default(),
                walked: std::sync::Mutex::default(),
                is_loaded_again,
            }));
            TEST_TAB.set(Some(tab));
            tab
        }
    }

    impl TabHistory for TestTab {
        fn stands(&self, steps: Steps) {
            self.stood.lock().expect("the counts").push(steps);
        }

        fn walked(&self, steps: Steps) {
            self.walked.lock().expect("the answers").push(steps);
        }

        fn is_loaded_again(&self) -> bool {
            self.is_loaded_again
        }
    }

    /// A test's lock screen: its cards as they were put up.
    pub struct TestCards {
        /// The cards that are up.
        pub up: std::sync::Mutex<Vec<CardOf>>,
        /// What the next card is refused with.
        pub refuses: std::sync::Mutex<Option<CardRefused>>,
        moved: tokio::sync::watch::Sender<u64>,
    }

    impl TestCards {
        /// Gives this test thread's OS a lock screen.
        pub fn kept() -> &'static TestCards {
            let cards: &'static TestCards = Box::leak(Box::new(TestCards {
                up: std::sync::Mutex::default(),
                refuses: std::sync::Mutex::default(),
                moved: tokio::sync::watch::channel(0).0,
            }));
            TEST_CARDS.set(Some(cards));
            cards
        }
    }

    impl Cards for TestCards {
        fn raise(&self, card: CardOf) -> rt::Fut<'static, Result<(), CardRefused>> {
            let refused = self.refuses.lock().expect("the refusal").clone();
            if refused.is_none() {
                self.up.lock().expect("the cards").push(card);
                self.moved.send_modify(|moves| *moves += 1);
            }
            Box::pin(std::future::ready(refused.map_or(Ok(()), Err)))
        }

        fn lower(&self, chain: &str, address: &str) {
            let mut up = self.up.lock().expect("the cards");
            up.retain(|card| (card.chain.as_str(), card.address.as_str()) != (chain, address));
            drop(up);
            self.moved.send_modify(|moves| *moves += 1);
        }

        fn up(&self, chain: &str) -> Vec<String> {
            let up = self.up.lock().expect("the cards");
            let here = up.iter().filter(|card| card.chain == chain);
            here.map(|card| card.address.clone()).collect()
        }

        fn moved(&self) -> tokio::sync::watch::Receiver<u64> {
            self.moved.subscribe()
        }
    }

    /// Told off the test's own thread, so each test reads those of its own chain.
    static LENT: std::sync::Mutex<Vec<Lent>> = std::sync::Mutex::new(Vec::new());

    /// The chain [`Lending::lend`] refuses here.
    pub const LENDS_NOTHING: &str = "locked#01";

    /// What [`Lending::lend`] was told of `chain`, in the order it was.
    pub fn lent_for_test(chain: &str) -> Vec<Lent> {
        let lent = LENT.lock().expect("what was lent");
        (lent.iter())
            .filter(|lent| lent.chain == chain)
            .cloned()
            .collect()
    }

    /// The test services' keeping of what views lend: what [`lent_for_test`] lists, which opens nothing. A notice says
    /// how it opens itself: its form is who wrote it, where the network knows no such account, and its message the words.
    pub struct TestLending;

    impl Lending for TestLending {
        fn lend(&self, lent: Lent) -> rt::Fut<'static, Result<(), Phrase>> {
            if lent.chain == LENDS_NOTHING {
                let locked = Phrase::as_is("The phone is locked.");
                return Box::pin(std::future::ready(Err(locked)));
            }
            LENT.lock().expect("what was lent").push(lent);
            Box::pin(std::future::ready(Ok(())))
        }

        fn open(&self, _: String, said: SealedNotice) -> rt::Fut<'static, Option<UnsealedNotice>> {
            let text = String::from_utf8(said.message).ok();
            let by = said.by.is_none().then_some(said.form);
            Box::pin(std::future::ready(
                text.map(|text| UnsealedNotice { by, text }),
            ))
        }
    }

    /// A computer whose node workspace, for every chain, is the one a test names, holding the
    /// places it names, counted by the network as it names, and taking each off or away.
    pub struct TestComputer {
        node: Option<Workspace>,
        places: Vec<What>,
        counted: Counted,
        refused: bool,
        silent: bool,
        still_deleting: bool,
        removed: std::sync::Mutex<Vec<Step>>,
    }

    impl Default for TestComputer {
        fn default() -> TestComputer {
            TestComputer {
                node: None,
                places: Vec::new(),
                counted: Counted::Out,
                refused: false,
                silent: false,
                still_deleting: false,
                removed: std::sync::Mutex::default(),
            }
        }
    }

    /// This test thread's services answer `computer()` with one running `node` and holding
    /// `places` from now on.
    pub fn computer_for_test(node: Option<Workspace>, places: Vec<What>) -> &'static TestComputer {
        serve(TestComputer {
            node,
            places,
            ..TestComputer::default()
        })
    }

    /// As [`computer_for_test`], one the network counts as `counted`.
    pub fn computer_counted(
        counted: Counted,
        node: Option<Workspace>,
        places: Vec<What>,
    ) -> &'static TestComputer {
        serve(TestComputer {
            node,
            places,
            counted,
            ..TestComputer::default()
        })
    }

    /// As [`computer_for_test`], with a node that does not go off it.
    pub fn computer_that_keeps_its_node() -> &'static TestComputer {
        serve(TestComputer {
            refused: true,
            ..TestComputer::default()
        })
    }

    /// As [`computer_for_test`], beside a network that never answers its leave.
    pub fn computer_beside_a_silent_network() -> &'static TestComputer {
        serve(TestComputer {
            silent: true,
            ..TestComputer::default()
        })
    }

    /// As [`computer_for_test`], one that never comes to the end of deleting its node.
    pub fn computer_still_deleting_its_node() -> &'static TestComputer {
        serve(TestComputer {
            still_deleting: true,
            ..TestComputer::default()
        })
    }

    fn serve(computer: TestComputer) -> &'static TestComputer {
        let computer: &'static TestComputer = Box::leak(Box::new(computer));
        TEST_COMPUTER.set(Some(computer));
        computer
    }

    impl TestComputer {
        /// The nodes and places that went so far, in the order they did.
        pub fn removed(&self) -> Vec<Step> {
            self.removed.lock().expect("the removed list").clone()
        }

        fn gone(&self, step: Step) -> rt::Fut<'static, Result<Ended, Why>> {
            self.removed.lock().expect("the removed list").push(step);
            Box::pin(std::future::ready(Ok(Ended::Done)))
        }
    }

    impl Computer for TestComputer {
        fn workspace(&self, _: &Chain) -> rt::Fut<'static, Result<Found, Phrase>> {
            let found = match &self.node {
                Some(node) => Found::Here(node.path.clone()),
                None => Found::Nowhere,
            };
            Box::pin(std::future::ready(Ok(found)))
        }

        fn sized(&self, path: PathBuf) -> rt::Fut<'static, Workspace> {
            let unnamed = Workspace {
                path,
                bytes: 0,
                stays: false,
            };
            let named = self.node.clone();
            Box::pin(std::future::ready(named.unwrap_or(unnamed)))
        }

        fn places(&self, _: &Chain) -> rt::Fut<'static, Vec<Result<Place, Phrase>>> {
            let places = self.places.iter().cloned().map(|what| {
                Ok(Place {
                    what,
                    present: true,
                    bytes: 0,
                })
            });
            Box::pin(std::future::ready(places.collect()))
        }

        fn counted(&self, _: &Chain, _: Option<PathBuf>) -> rt::Fut<'static, Result<Counted, Why>> {
            Box::pin(std::future::ready(Ok(self.counted)))
        }

        fn leave(&self, _: &Chain, _: Option<PathBuf>) -> rt::Fut<'static, Result<(), Why>> {
            match self.silent {
                true => Box::pin(std::future::pending()),
                false => Box::pin(std::future::ready(Ok(()))),
            }
        }

        fn take_off(
            &self,
            node: PathBuf,
            _: Over,
            tells: Tells,
        ) -> rt::Fut<'static, Result<Ended, Why>> {
            if self.refused {
                return Box::pin(std::future::ready(Err(Why::Logged)));
            }
            let _ = tells.unbounded_send(Told::LetGo);
            match self.still_deleting {
                true => Box::pin(std::future::pending()),
                false => self.gone(Step::Node(node)),
            }
        }

        fn remove(&self, what: What) -> rt::Fut<'static, Result<Ended, Why>> {
            self.gone(Step::Place(what))
        }
    }

    impl OsServices for TestOs {
        fn computer(&self) -> Option<&dyn Computer> {
            let computer: &dyn Computer = TEST_COMPUTER.with(std::cell::Cell::get)?;
            Some(computer)
        }

        fn share_text(&self) -> Option<fn(&str)> {
            SHARE_TEXT.get()
        }

        fn cards(&self) -> Option<&dyn Cards> {
            let cards: &dyn Cards = TEST_CARDS.with(std::cell::Cell::get)?;
            Some(cards)
        }

        fn tab_history(&self) -> Option<&dyn TabHistory> {
            let tab: &dyn TabHistory = TEST_TAB.with(std::cell::Cell::get)?;
            Some(tab)
        }

        fn artifact_frames(&self) -> Option<&dyn ArtifactFrames> {
            let frames: &dyn ArtifactFrames = TEST_FRAMES.with(std::cell::Cell::get)?;
            Some(frames)
        }

        #[cfg(all(test, feature = "av"))]
        fn videos(&self) -> Option<&dyn Videos> {
            TEST_VIDEOS.get()?;
            Some(&TestVideos)
        }

        fn dirs(&self) -> &Dirs {
            thread_local! {
                static DIRS: &'static Dirs = {
                    let thread = format!("{:?}", std::thread::current().id());
                    let thread = thread.trim_start_matches("ThreadId(").trim_end_matches(')');
                    let root = root_of(std::process::id()).join(thread);
                    // The rule `Dirs` sets every impl: `runtime` exists and
                    // is private before anything writes there.
                    let runtime = root.join("runtime");
                    {
                        use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
                        std::fs::DirBuilder::new()
                            .recursive(true)
                            .mode(0o700)
                            .create(&runtime)
                            .and_then(|()| {
                                std::fs::set_permissions(
                                    &runtime,
                                    std::fs::Permissions::from_mode(0o700),
                                )
                            })
                            .expect("the test runtime directory is made private");
                    }
                    Box::leak(Box::new(Dirs {
                        cache: root.join("cache"),
                        config: root.join("config"),
                        data: root.join("data"),
                        remotes: root.join("remotes"),
                        runtime,
                        views_override: None,
                    }))
                };
            }
            DIRS.with(|dirs| *dirs)
        }

        fn disk(&self) -> &dyn noded_client::fs::Disk {
            &TestDisk
        }

        fn memory_limit(&self) -> Option<u64> {
            Some(64 << 20)
        }

        fn network_keys(&self, keyring: &str) -> rt::Fut<'static, Result<NetworkKeys, KeyRefusal>> {
            KEYS_ASKED.with_borrow_mut(|asked| asked.push(keyring.to_owned()));
            let read = (!REFUSED.get()).then(|| read_keys(keyring));
            Box::pin(std::future::ready(read.ok_or_else(dismissed)))
        }

        fn network_keys_unasked(
            &self,
            keyring: &str,
        ) -> rt::Fut<'static, Result<Option<NetworkKeys>, KeyRefusal>> {
            let read = (!EACH_ASKS.get()).then(|| read_keys(keyring));
            Box::pin(std::future::ready(Ok(read)))
        }

        fn keys_may_ask(&self) -> bool {
            EACH_ASKS.get()
        }

        fn make_device_key(
            &self,
            keyring: &str,
        ) -> rt::Fut<'static, Result<Arc<dyn noded_client::Signer>, KeyRefusal>> {
            HELD_KEYS.with_borrow_mut(|held| held.insert((keyring.to_owned(), KeyKind::MlDsa65)));
            Box::pin(std::future::ready(Ok(fake_key(keyring, KeyKind::MlDsa65))))
        }

        fn would_keep_a_key(&self) -> rt::Fut<'static, Result<(), KeyRefusal>> {
            let refused = REFUSED.get().then(dismissed);
            Box::pin(std::future::ready(refused.map_or(Ok(()), Err)))
        }

        fn keys_locked(&self) {
            KEYS_LOCKED.set(KEYS_LOCKED.get() + 1);
        }

        fn keeps_keys(&self) -> rt::Fut<'static, bool> {
            match KEEPS_KEYS.get() {
                Some(keeps) => Box::pin(std::future::ready(keeps)),
                None => Box::pin(std::future::pending()),
            }
        }

        fn person_keys(&self) -> Option<&dyn PersonKeys> {
            Some(&TestPersonKeys)
        }

        fn passkeys(&self) -> Option<&dyn Passkeys> {
            let runs_them = PASSKEYS_HERE.with_borrow(Option::is_some);
            runs_them.then_some(&TestPasskeys as &dyn Passkeys)
        }

        fn local_node(&self) -> Option<&dyn LocalNode> {
            LOCAL_NODE.get()
        }

        fn login_item(&self) -> Option<&dyn LoginItem> {
            LOGIN_ITEM_HERE
                .get()
                .then_some(&TestLoginItem as &dyn LoginItem)
        }

        fn key_storage(&self, _: &str, _: KeyKind) -> Result<KeyStorage, KeyRefusal> {
            Ok(KeyStorage {
                sealed: false,
                level: KeyLevel::File,
            })
        }

        fn secrets(&self) -> Option<&dyn Secrets> {
            Some(&TestSecrets)
        }

        fn lending(&self) -> Option<&dyn Lending> {
            Some(&TestLending)
        }

        fn reader(&self) -> Arc<dyn noded_client::Signer> {
            self.reader.clone()
        }

        fn reads_only(&self) -> bool {
            READS_ONLY.get()
        }

        fn banners(&self) -> &dyn Banners {
            &NoBanners
        }

        #[cfg(feature = "ui")]
        fn insets(&self, _: &Window) -> WindowInsets {
            INSETS.with_borrow(WindowInsets::clone)
        }

        #[cfg(feature = "ui")]
        fn soft_keyboard(&self, _: &Window, want: SoftKeyboard) {
            SOFT_KEYBOARD.with_borrow_mut(|asked| asked.push(want));
        }

        fn feels(&self, _: view_wire::methods::Haptic) -> bool {
            !STILL.get()
        }

        fn haptic(&self, haptic: view_wire::methods::Haptic) {
            HAPTICS.with_borrow_mut(|played| played.push(haptic));
        }

        #[cfg(feature = "ui")]
        fn text_frame(&self, _: &Window, frame: TextFrame) {
            TEXT_FRAMES.with_borrow_mut(|told| told.push(frame));
        }

        #[cfg(feature = "ui")]
        fn open_window(&self, address: &str) -> NewWindow {
            let host = HOST.get();
            WINDOWS_ASKED.with_borrow_mut(|asked| asked.push((host, address.to_owned())));
            match host {
                TestHost::Desktop => NewWindow::Os,
                TestHost::OverCurrent => NewWindow::OverCurrent,
                TestHost::Web => NewWindow::Shown,
            }
        }

        fn tongue(&self) -> Tongue {
            Tongue::ENGLISH
        }

        fn facts(&self) -> OsFacts {
            OsFacts {
                mac_modifiers: false,
                touch_first: TOUCH_FIRST.get(),
                os_edits_touched_text: OS_EDITS_TOUCHED_TEXT.get(),
                tells_the_keyboard_ahead: TELLS_THE_KEYBOARD_AHEAD.get(),
                device_label: "Test",
                device_noun: crate::sentences::computer,
                local_network_page: Some(Phrase::as_is("Settings > Local Network")),
                floats: FLOATS.get(),
                draws_the_title_bar: DRAWS_THE_TITLE_BAR.get(),
                motion: MOTION.get(),
                os_asks_notices: false,
                notices_show_in_front: true,
                // the phone's, which the screen tests play
                feeds_wait_to_be_shown: true,
            }
        }

        fn limits(&self) -> Limits {
            Limits {
                loaders: std::thread::available_parallelism()
                    .map_or(1, std::num::NonZeroUsize::get),
                preload: Preload::Compile,
                revives: REVIVES.get(),
                snapshot_to_disk: SNAPSHOT_TO_DISK.get(),
            }
        }

        fn mint_invite(&self, _: MintInvite) -> Option<Minted> {
            None
        }
    }

    /// `TestOs` keeps the rule `Dirs` sets every impl: its runtime
    /// directory exists and only this user can enter it.
    #[cfg(test)]
    #[test]
    fn the_test_runtime_directory_exists_and_is_private() {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&TestOs::new().dirs().runtime)
            .expect("the runtime directory exists")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}
