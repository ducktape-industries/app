//! The notification centre: each held chain's log (`chain_log`, a journal per chain under
//! `<config>/notifications`), the device's own rows beside them, and the banner policy
//! (permission and focus) that decides what a posted notice becomes. The app keeps one.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::chain_log::{Log, message_of, program_of, read_at};
use super::settings::{Permission, Settings};
use crate::runtime::WindowKey;
use conversations::ReadPosition;
use view_wire::methods::{
    Delivery, NoticeCount, Notification, PartRead, ReadPart, ReadPlace, ReadStart, SlotItem,
};
pub use view_wire::methods::{NoticeAnswer, NoticeKind};

/// One banner as the host words it; a later one under the same non-empty
/// `tag` replaces the standing one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
    pub tag: String,
    /// The program whose notice it is (or whose notices it counts).
    pub program: String,
    /// The `duck://` link the notice opens, as the program gave it; empty
    /// for none.
    pub link: String,
    pub kind: NoticeKind,
    /// Unix seconds past which the notice is stale: never raised past it,
    /// and taken down at it ([`Center::ring_over`]). 0: none.
    pub until: u64,
    /// For a call: the `duck://` link a carrier opens when the person ends
    /// the call they answered from the system's own call screen, as the
    /// program gave it; empty for none. Never for a decline, nor for an
    /// end made in the app or by the program.
    pub end_link: String,
    pub attention: bool,
    pub answers: Vec<NoticeAnswer>,
    pub opens_on_device: bool,
    /// The chain id (`<network>#<salt>`) whose log it went into: two
    /// networks' programs may raise one tag, and each stands.
    pub chain: String,
}

impl Notice {
    /// Its id in a phone OS's list (APNs's collapse id, a local
    /// notification's identifier, Android's notification tag), whoever
    /// raises it there: the same tag and link, the same notice, which
    /// replaces itself; any other stands beside it. Always hashed: 64
    /// bytes, APNs's limit, and a header value whatever the program's tag
    /// holds.
    pub fn os_id(&self) -> String {
        use sha2::Digest as _;
        let digest = sha2::Sha256::digest(format!("{}\n{}", self.tag, self.link));
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    pub fn group(&self) -> String {
        let notice = self.kind == NoticeKind::Notice;
        match notice.then(|| message_of(&self.link)).flatten() {
            Some((conversation, _)) => format!("{}/{conversation}", self.program),
            None => self.tag.clone(),
        }
    }
}

/// One row of the centre.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Entry {
    pub id: u64,
    /// The program whose view posted (its roster name).
    pub program: String,
    /// That view's own name when it posted.
    pub view: String,
    pub title: String,
    pub body: String,
    pub tag: String,
    pub link: String,
    /// Unix seconds of the latest notice folded into the row.
    pub at: i64,
    /// Notices folded into the row under its tag.
    pub count: u32,
    pub read: bool,
    #[serde(default)]
    pub attention: bool,
    #[serde(default)]
    pub answers: Vec<NoticeAnswer>,
    #[serde(default)]
    pub waiting: bool,
    #[serde(default)]
    pub ring_until: u64,
    #[serde(default)]
    pub item: String,
    #[serde(default)]
    pub item_title: String,
    /// The thread a reply of a conversation sits in: its root's seq.
    #[serde(default)]
    pub thread: Option<u64>,
    #[serde(default)]
    pub pending_message: bool,
    /// Filed from an attribution change (`notify.change`), not posted by its program's view.
    #[serde(default)]
    pub attributed: bool,
}

/// The item a notice is about and that item's title (`notify.about`), and whether its words open
/// on the device (`notify.sealed`); empty for a `notify.post`. A notice filed from an attribution
/// change (`notify.change`) is `attributed`, names a reply's `thread`, and is `read` when the
/// person already heard of the change.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub item: String,
    pub title: String,
    pub opens_on_device: bool,
    pub thread: Option<u64>,
    pub attributed: bool,
    pub read: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnreadItem {
    pub program: String,
    pub item: String,
    pub title: String,
    pub unread: u32,
    pub posted: i64,
}

pub(super) fn ringing_until(post: &Notification) -> u64 {
    match post.kind == NoticeKind::Call && !post.tag.is_empty() {
        true => post.until,
        false => 0,
    }
}

/// The program the host's own rows are under, and the first part of its
/// banners' tags: no view's.
pub const HOST: &str = "ducktape";

const DEVICE_ROW_ID_BIT: u64 = 1 << 63;

pub(super) const CARRIED_KEPT: usize = 128;

pub(super) const WEEK: i64 = 7 * 86_400;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Filing {
    Pending,
    Posted,
    Attributed,
}

impl About {
    pub(super) fn filing(&self) -> Filing {
        match self.attributed {
            true => Filing::Attributed,
            false => Filing::Posted,
        }
    }
}

impl Entry {
    pub(super) fn filing(&self) -> Filing {
        match (self.pending_message, self.attributed) {
            (true, _) => Filing::Pending,
            (false, true) => Filing::Attributed,
            (false, false) => Filing::Posted,
        }
    }

    fn posted_by(&self, program: &str) -> bool {
        self.program == program && self.filing() == Filing::Posted
    }

    /// One of the host's own rows, the device's ([`Center::post_host`]),
    /// not a view's.
    pub fn host(&self) -> bool {
        self.id & DEVICE_ROW_ID_BIT != 0
    }

    /// The host's update notice, which opens Settings › Updates.
    pub fn opens_updates(&self) -> bool {
        self.host() & self.tag.starts_with("update")
    }
}

fn named(network: &str) -> &str {
    network.rsplit_once('#').map_or(network, |(label, _)| label)
}

pub(super) fn headline(title: &str, network: &str) -> String {
    match (title.is_empty(), named(network)) {
        (_, "") => title.to_owned(),
        (true, name) => name.to_owned(),
        (false, name) => format!("{title} ({name})"),
    }
}

pub(super) fn program_title<'a>(banner: &'a str, network: &str) -> &'a str {
    match named(network) {
        "" => banner,
        name => banner.strip_suffix(&format!(" ({name})")).unwrap_or(banner),
    }
}

fn worded_as(entry: &Entry, banner: &Notice, network: &str) -> bool {
    let titled = entry.title == banner.title || headline(&entry.title, network) == banner.title;
    titled && (&entry.body, &entry.link) == (&banner.body, &banner.link)
}

/// Which chain's rows, and how many times any log had changed: equal, the centre lists the same.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EntriesRev {
    chain: String,
    rev: u64,
}

/// The notification centre: every held chain's log by chain id, the
/// device's rows, and what the policy remembers between notices.
#[derive(Default)]
pub struct Center {
    chains: HashMap<String, Log>,
    device: Vec<Entry>,
    device_log: Option<PathBuf>,
    /// The window in front, the chain it shows, the view focused in it and the item that view shows.
    pub front: Option<(WindowKey, String, &'static str, Option<String>)>,
    /// Views that posted before the person said anything about them.
    pub asking: BTreeSet<(String, String)>,
    pub(super) not_now: BTreeSet<(String, String)>,
    pub paused_until: u64,
    moves: u64,
    rev: u64,
    heard: Option<tokio::sync::watch::Sender<u64>>,
    #[cfg(test)]
    pub(super) saves: Arc<std::sync::atomic::AtomicUsize>,
}

/// A notification centre, shared by whoever holds a clone: the app's one
/// ([`center`]), or a push recipient's or a test's own.
#[derive(Clone, Default)]
pub struct CenterHandle(Arc<Mutex<Center>>);

impl CenterHandle {
    /// A centre holding `network`'s log in memory alone.
    pub fn of(network: &str) -> Self {
        let mut center = Center::default();
        center.chains.insert(network.to_owned(), Log::default());
        Self(Arc::new(Mutex::new(center)))
    }

    pub fn lock(&self) -> MutexGuard<'_, Center> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// The app's one centre.
pub fn center() -> &'static CenterHandle {
    static CENTER: OnceLock<CenterHandle> = OnceLock::new();
    CENTER.get_or_init(CenterHandle::default)
}

/// Unix seconds now.
pub fn wall() -> i64 {
    rt::time::SystemTime::now()
        .duration_since(rt::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs() as i64)
}

impl Center {
    /// `chain`'s log held from now on, read off disk the first time.
    pub fn hold(&mut self, chain: &str) {
        if !self.holds(chain) {
            self.bring_in(chain, Log::of(chain));
        }
    }

    fn bring_in(&mut self, chain: &str, log: Log) {
        self.moves += 1;
        self.chains
            .insert(chain.to_owned(), log.moved_at(self.moves));
        self.touch();
    }

    /// `chain`'s log handed to the disk and let go: its network left the app.
    pub fn release(&mut self, chain: &str) {
        self.flush_chain(chain);
        self.chains.remove(chain);
        self.touch();
    }

    /// Whether `chain`'s log is held.
    pub fn holds(&self, chain: &str) -> bool {
        self.chains.contains_key(chain)
    }

    fn log_of(&mut self, chain: &str) -> &mut Log {
        self.hold(chain);
        self.chains.entry(chain.to_owned()).or_default()
    }

    fn rows_of(&self, chain: &str) -> impl DoubleEndedIterator<Item = &Entry> {
        (self.chains.get(chain).into_iter()).flat_map(|log| log.rows.iter())
    }

    fn touch(&mut self) {
        self.rev += 1;
        if let Some(heard) = &self.heard {
            heard.send_replace(self.rev);
        }
    }

    pub fn heard(&mut self) -> tokio::sync::watch::Receiver<u64> {
        let rev = self.rev;
        let heard = (self.heard).get_or_insert_with(|| tokio::sync::watch::channel(rev).0);
        heard.subscribe()
    }

    fn in_front(&self, chain: &str, program: &str) -> bool {
        let front = self.front.as_ref();
        front.is_some_and(|(_, shows, focused, _)| shows == chain && *focused == program)
    }

    fn attending(&self, chain: &str, program: &str, item: &str, link: &str) -> bool {
        let front = self.front.as_ref();
        let on_item = front.is_some_and(|(_, shows, focused, showing)| {
            shows == chain && *focused == program && showing.as_deref() == Some(item)
        });
        on_item && !item.is_empty() && message_of(link).is_none()
    }

    /// What to do with one notice from `program` (named `view`) on `chain`:
    /// the answer for the view, and the banner to raise, if any: the
    /// notice's own. A call rings only while no other call of its program
    /// stands, under any tag (a default the owner may veto), and also before
    /// the person said anything about its view. It stands until its `until`,
    /// `notify.seen` of its tag, or a decline on its banner
    /// ([`Center::declined`]); without a tag or an `until` it is a plain
    /// notice. A notice past its `until` is logged only, and so is this
    /// device's run of one the push server carried here: the OS showed that
    /// one already ([`Center::carried`]).
    pub fn post(
        &mut self,
        chain: &str,
        settings: &Settings,
        program: &str,
        view: &str,
        post: Notification,
        wall: i64,
    ) -> (Delivery, Option<Notice>) {
        self.post_about(chain, settings, program, view, post, About::default(), wall)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn post_about(
        &mut self,
        chain: &str,
        settings: &Settings,
        program: &str,
        view: &str,
        post: Notification,
        about: About,
        wall: i64,
    ) -> (Delivery, Option<Notice>) {
        let until = post.until;
        let kind = match until != 0 && !post.tag.is_empty() {
            true => post.kind,
            false => NoticeKind::Notice,
        };
        let seconds = u64::try_from(wall).unwrap_or(0);
        let read = about.read
            || read_at(&self.log_of(chain).places, &post.link, about.thread)
            || self.attending(chain, program, &about.item, &post.link);
        let about = About { read, ..about };
        let permission = settings.word(chain, program);
        if permission == Some(Permission::Block) {
            return (Delivery::Blocked, None);
        }
        let notice = Notice {
            title: headline(&post.title, chain),
            body: post.body.clone(),
            tag: match post.tag.is_empty() {
                true => String::new(),
                false => format!("{program}/{}", post.tag),
            },
            program: program.to_owned(),
            link: post.link.clone(),
            kind,
            until,
            end_link: post.end_link.clone(),
            attention: post.attention,
            answers: post.answers.clone(),
            opens_on_device: about.opens_on_device,
            chain: chain.to_owned(),
        };
        let shown = self.log_of(chain).log(program, view, post, about, wall);
        self.touch();
        if shown || read || (until != 0 && until <= seconds) {
            return (Delivery::Logged, None);
        }
        let call = kind == NoticeKind::Call;
        match permission {
            None => {
                self.ask(chain, program);
                if !call {
                    return (Delivery::Logged, None);
                }
            }
            Some(Permission::Silent) => return (Delivery::Logged, None),
            _ => {}
        }
        let in_front = self.in_front(chain, program);
        let paused = !call && self.paused_until > seconds;
        if !settings.banners || paused || (in_front && !settings.in_front) {
            return (Delivery::Logged, None);
        }
        let log = self.log_of(chain);
        if call {
            let standing = log.calls.get(program).and_then(|tag| log.until.get(tag));
            if standing.is_some_and(|&until| until > seconds) {
                return (Delivery::Logged, None);
            }
            log.calls.insert(program.to_owned(), notice.tag.clone());
        }
        log.raised(&notice);
        (Delivery::Banner, Some(notice))
    }

    /// The host's timer at `until` for the banner raised under `tag` on
    /// `chain` (`notify::withdraw_at`): whether that banner is still the one
    /// standing there, now taken off the list. A later banner under the
    /// tag (a call rung again), or one already taken down, is not.
    pub fn ring_over(&mut self, chain: &str, tag: &str, until: u64) -> bool {
        let Some(log) = self.chains.get_mut(chain) else {
            return false;
        };
        let over = log.until.get(tag) == Some(&until);
        if over {
            log.until.remove(tag);
        }
        over
    }

    /// The call raised under `tag` on `chain` declined on its banner (this
    /// device alone, SPEC D11): it stands no more, so its program's next
    /// call rings at once, and its timer finds nothing to take down.
    pub fn declined(&mut self, chain: &str, tag: &str) {
        let Some(log) = self.chains.get_mut(chain) else {
            return;
        };
        log.until.remove(tag);
        let rung = log.rows.first(|entry| {
            entry.ring_until != 0 && format!("{}/{}", entry.program, entry.tag) == tag
        });
        let declined = rung.and_then(|id| {
            log.rows.change(id, |rung| {
                rung.ring_until = 0;
                rung.read = true;
            })
        });
        if declined.is_some() {
            self.touch();
            self.flush_chain(chain);
        }
    }

    /// A notice its program's notifier posted for this person on a host
    /// with no screen (the push server, `crates/pushd`), which reached this
    /// device as one of the OS's own notices: `notice` as that host's centre
    /// let it through (its tag `<program>/<tag>`, as [`Center::post`] words
    /// a banner, its chain the log it goes into), shown at `at` (Unix
    /// seconds); `opened` when the person opened it there. Logged as a post
    /// is, at `at`, unless the log has it already: the row it folds into is
    /// as new or newer (an earlier read of the OS's notices, or this device's
    /// own run of the notifier since) or is unread and says the same; opened,
    /// that row is read. A blocked program's is dropped, as its post is; so
    /// is one whose link is no `duck://` link, and one under a tag that is
    /// not the program's. Written now: no view's redraw follows it. Whether
    /// the log moved.
    pub fn carried(&mut self, settings: &Settings, notice: &Notice, at: i64, opened: bool) -> bool {
        let program = notice.program.as_str();
        let chain = notice.chain.as_str();
        let permission = settings.word(chain, program);
        let linked = notice.link.is_empty() || notice.link.starts_with("duck://");
        if program.is_empty() || permission == Some(Permission::Block) || !linked {
            return false;
        }
        let tag = match notice.tag.is_empty() {
            true => Some(""),
            false => notice.tag.strip_prefix(&format!("{program}/")),
        };
        let Some(tag) = tag else {
            return false;
        };
        let title = program_title(&notice.title, chain).to_owned();
        let says = |entry: &Entry| worded_as(entry, notice, chain);
        let log = self.log_of(chain);
        let message = message_of(&notice.link).is_some();
        let row = match message {
            true => log.rows.message(program, tag, &notice.link),
            false => log.rows.last(|entry| {
                entry.posted_by(program) && entry.tag == tag && (!tag.is_empty() || says(entry))
            }),
        };
        let logged = row.filter(|&id| {
            let row = log.rows.get(id);
            message || row.is_some_and(|entry| entry.at >= at || (!entry.read && says(entry)))
        });
        match logged {
            Some(id) => {
                let unopened = log.rows.get(id).is_some_and(|entry| !entry.read);
                let opens = opened && unopened;
                if !opens {
                    return false;
                }
                log.rows.change(id, |entry| entry.read = true);
            }
            None => {
                log.expire(at);
                let folded = row
                    .filter(|_| !tag.is_empty())
                    .and_then(|id| log.rows.remove(id));
                let (id, count) = match folded {
                    Some(folded) => (folded.id, folded.count + 1),
                    None => {
                        log.next += 1;
                        (log.next, 1)
                    }
                };
                let entry = Entry {
                    id,
                    program: program.to_owned(),
                    view: program.to_owned(),
                    title: title.clone(),
                    body: notice.body.clone(),
                    tag: tag.to_owned(),
                    link: notice.link.clone(),
                    at,
                    count,
                    pending_message: message,
                    read: opened,
                    attention: notice.attention,
                    answers: notice.answers.clone(),
                    waiting: notice.attention,
                    ring_until: match notice.kind == NoticeKind::Call {
                        true => notice.until,
                        false => 0,
                    },
                    ..Entry::default()
                };
                log.carry(entry.clone());
                log.rows.add(entry);
            }
        }
        self.touch();
        self.flush_chain(chain);
        true
    }

    /// The host's own notice: a row of the device's, under `tag`, where a
    /// row there already takes its words and comes back to the top, unread
    /// (a newer release's "ready").
    /// Its banner is the shell's to raise; written now, no view's redraw
    /// writes it.
    pub fn post_host(&mut self, title: &str, body: &str, tag: &str, wall: i64) {
        let at = self.device.iter().position(|entry| entry.tag == tag);
        let id = match at {
            Some(index) => self.device.remove(index).id,
            None => {
                let last = self.device.iter().map(|entry| entry.id).max();
                last.map_or(DEVICE_ROW_ID_BIT | 1, |id| id + 1)
            }
        };
        self.device.push(Entry {
            id,
            program: HOST.to_owned(),
            view: "Ducktape".to_owned(),
            title: title.to_owned(),
            body: body.to_owned(),
            tag: tag.to_owned(),
            link: String::new(),
            at: wall,
            count: 1,
            read: false,
            ..Entry::default()
        });
        self.device_moved();
    }

    /// The host's row under `tag` taken out: what it said holds no more.
    pub fn withdraw_host(&mut self, tag: &str) {
        let before = self.device.len();
        self.device.retain(|entry| entry.tag != tag);
        if self.device.len() != before {
            self.device_moved();
        }
    }

    fn device_moved(&mut self) {
        self.touch();
        if let Some(path) = &self.device_log {
            self.save_device(path.clone(), self.device.clone());
        }
    }

    /// Newest first: `chain`'s rows and the device's, merged by when they
    /// came (each log in its own order).
    pub fn entries(&self, chain: &str) -> impl Iterator<Item = &Entry> {
        let mut chain = self.rows_of(chain).rev().peekable();
        let mut device = self.device.iter().rev().peekable();
        std::iter::from_fn(move || {
            let host = match (chain.peek(), device.peek()) {
                (Some(view), Some(host)) => host.at > view.at,
                (chain, _) => chain.is_none(),
            };
            match host {
                true => device.next(),
                false => chain.next(),
            }
        })
    }

    /// The row a view's notice on `chain` last went into.
    pub fn logged(&self, chain: &str) -> Option<u64> {
        self.chains.get(chain).and_then(|log| log.logged)
    }

    pub fn unread(&self, chain: &str) -> usize {
        let rows = self.chains.get(chain).map_or(0, |log| log.rows.unread());
        rows + self.device.iter().filter(|entry| !entry.read).count()
    }

    pub fn unread_items(&self, chain: &str) -> Vec<UnreadItem> {
        (self.chains.get(chain)).map_or_else(Vec::new, |log| log.rows.unread_items())
    }

    /// The person closed `program`'s `item` on `chain`: every notice about it is read, wherever it
    /// links. The tags and conversation groups whose banners go with them.
    pub fn read_all_of(&mut self, chain: &str, program: &str, item: &str) -> Vec<(String, String)> {
        let Some(log) = self.chains.get_mut(chain) else {
            return Vec::new();
        };
        let taken = log.rows.read_all_of(program, item);
        for (program, tag) in &taken {
            log.until.remove(&format!("{program}/{tag}"));
        }
        if !taken.is_empty() {
            self.touch();
            self.flush_chain(chain);
        }
        taken
    }

    pub fn entries_rev(&self, chain: &str) -> EntriesRev {
        EntriesRev {
            chain: chain.to_owned(),
            rev: self.rev,
        }
    }

    /// A row of `chain`'s, or the device's, picked: read now, and handed
    /// back to open.
    pub fn open(&mut self, chain: &str, id: u64) -> Option<Entry> {
        let of_chain = self.chains.get_mut(chain);
        let in_chain = of_chain.and_then(|log| log.rows.change(id, |entry| entry.read = true));
        let entry = match in_chain {
            Some(entry) => entry,
            None => {
                let entry = self.device.iter_mut().find(|entry| entry.id == id)?;
                entry.read = true;
                entry.clone()
            }
        };
        match entry.host() {
            true => self.device_moved(),
            false => {
                self.touch();
                self.flush_chain(chain);
            }
        }
        Some(entry)
    }

    /// `program` says the reader has seen what it posted under `tag` on
    /// `chain`: its rows under it are read, and no other view's, nor a row
    /// filed from an attribution change. Whether any changed. Written at the
    /// end of the view's redraw ([`Center::flush`]).
    pub fn read_tag(&mut self, chain: &str, program: &str, tag: &str) -> bool {
        let Some(log) = self.chains.get_mut(chain) else {
            return false;
        };
        log.until.remove(&format!("{program}/{tag}"));
        let changed = log.rows.update(|entry| {
            let posted = entry.posted_by(program);
            let under_tag = !tag.is_empty() && posted && entry.tag == tag;
            let unseen = !entry.read || entry.waiting;
            marked_seen(entry, under_tag && unseen)
        });
        if changed {
            self.touch();
        }
        changed
    }

    /// An attribution change under `tag` was withdrawn: every row filed from it, under whichever
    /// program, is read. The programs those rows are under, and whether any changed.
    pub fn read_change(&mut self, chain: &str, tag: &str) -> (Vec<String>, bool) {
        let Some(log) = self.chains.get_mut(chain) else {
            return (Vec::new(), false);
        };
        let mut programs = BTreeSet::new();
        let changed = log.rows.update(|entry| {
            let filed = entry.filing() == Filing::Attributed && entry.tag == tag;
            if filed {
                programs.insert(entry.program.clone());
            }
            let unseen = !entry.read || entry.waiting;
            marked_seen(entry, filed && unseen)
        });
        for program in &programs {
            log.until.remove(&format!("{program}/{tag}"));
        }
        if changed {
            self.touch();
        }
        (programs.into_iter().collect(), changed)
    }

    /// `program`'s view says the reader has seen everything it posted itself: those rows are read,
    /// and no row filed from an attribution change. The tags it read.
    pub fn read_posted(&mut self, chain: &str, program: &str) -> Vec<String> {
        let Some(log) = self.chains.get_mut(chain) else {
            return Vec::new();
        };
        let mut tags = Vec::new();
        log.rows.update(|entry| {
            let unseen = !entry.read || entry.waiting;
            let posted_unseen = entry.posted_by(program) && unseen;
            if posted_unseen {
                tags.push(entry.tag.clone());
            }
            marked_seen(entry, posted_unseen)
        });
        for tag in &tags {
            log.until.remove(&format!("{program}/{tag}"));
        }
        if !tags.is_empty() {
            self.touch();
        }
        tags
    }

    /// A view on `chain` drew `shown`: its place there moves on, never back, and the rows it
    /// passed are read. Whether either changed.
    pub fn shown(&mut self, chain: &str, shown: &ReadPlace) -> bool {
        let told = ReadPosition {
            since: shown.since,
            timeline: shown.read_to,
            threads: shown.threads.iter().copied().collect(),
        };
        self.hold(chain);
        let Center { chains, moves, .. } = self;
        let changed =
            (chains.get_mut(chain)).is_some_and(|log| log.shown(&shown.conversation, &told, moves));
        if changed {
            self.touch();
        }
        changed
    }

    pub fn start_display(&mut self, chain: &str, starts: Vec<ReadStart>) {
        let log = self.log_of(chain);
        let mut changed = false;
        for start in starts {
            changed |= log.start_display(start);
        }
        if changed {
            self.touch();
        }
    }

    pub fn read_parts(&self, chain: &str, parts: &[ReadPart]) -> Vec<PartRead> {
        let log = self.chains.get(chain);
        parts
            .iter()
            .map(|part| log.map(|log| log.part_read(part)).unwrap_or_default())
            .collect()
    }

    pub fn oldest_unread(&self, chain: &str, item: &SlotItem) -> Option<String> {
        self.chains.get(chain)?.rows.oldest_unread(item)
    }

    /// Where the reader has read `program`'s conversations on `chain` to: every place with no
    /// `after`, else only those that moved after it; and the count of moves so far, the next
    /// call's `after`.
    pub fn places(&self, chain: &str, program: &str, after: Option<u64>) -> (Vec<ReadPlace>, u64) {
        let Some(log) = self.chains.get(chain) else {
            return (Vec::new(), self.moves);
        };
        let ours = |conversation: &&String| program_of(conversation).as_deref() == Some(program);
        let conversations: Vec<&String> = match after {
            None => log.places.keys().filter(ours).collect(),
            Some(after) => (log.moved_places.range((after + 1, String::new())..))
                .map(|(_, conversation)| conversation)
                .filter(ours)
                .collect(),
        };
        let places = (conversations.into_iter())
            .filter_map(|conversation| Some((conversation, log.places.get(conversation)?)))
            .map(|(conversation, place)| ReadPlace {
                conversation: conversation.clone(),
                read_to: place.timeline,
                threads: place
                    .threads
                    .iter()
                    .map(|(root, to)| (*root, *to))
                    .collect(),
                since: place.since,
            })
            .collect();
        (places, self.moves)
    }

    pub fn counts(
        &self,
        chain: &str,
        program: &str,
        after: Option<u64>,
    ) -> (Vec<NoticeCount>, u64) {
        let Some(log) = self.chains.get(chain) else {
            return (Vec::new(), 0);
        };
        let (counts, moves) = log.rows.counts(program, after);
        let counts = (counts.into_iter())
            .map(|(conversation, unread)| NoticeCount {
                conversation,
                unread,
            })
            .collect();
        (counts, moves)
    }

    pub fn mark_all_read(&mut self, chain: &str) {
        if let Some(log) = self.chains.get_mut(chain) {
            log.rows
                .update(|entry| !std::mem::replace(&mut entry.read, true));
        }
        self.device.iter_mut().for_each(|entry| entry.read = true);
        self.touch();
        self.flush_chain(chain);
        self.device_moved();
    }

    pub fn clear_read(&mut self, chain: &str) {
        if let Some(log) = self.chains.get_mut(chain) {
            log.rows.retain(|entry| !entry.read || entry.waiting);
        }
        self.device.retain(|entry| !entry.read);
        self.touch();
        self.flush_chain(chain);
        self.device_moved();
    }

    fn ask(&mut self, chain: &str, program: &str) {
        let asked = super::settings::asked(chain, program);
        if !self.not_now.contains(&asked) {
            self.asking.insert(asked);
        }
    }

    /// Whether `program`'s window on `chain` shows the permission bar.
    #[cfg(any(test, feature = "test-support"))]
    pub fn asking(&self, chain: &str, program: &str) -> bool {
        (self.asking).contains(&super::settings::asked(chain, program))
    }

    /// `program`'s window asks, with nothing logged: the permission bar
    /// drawn without an unread count on the bell.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ask_for_test(&mut self, chain: &str, program: &str) {
        self.ask(chain, program);
    }

    /// Notices from `program` on `chain` this past week, folded ones counted.
    pub fn this_week(&self, chain: &str, program: &str, wall: i64) -> u32 {
        self.rows_of(chain)
            .filter(|entry| entry.program == program && wall - entry.at <= WEEK)
            .map(|entry| entry.count)
            .sum()
    }

    /// A notice the push server routed to this desk (`attend`): logged as
    /// [`Center::carried`] logs one, then judged as [`Center::post`] judges
    /// a banner (the person's word, the banners switch, the view in front).
    /// `None`: no banner; else the row a click on it opens, if logged.
    pub fn arrived(
        &mut self,
        settings: &Settings,
        notice: &Notice,
        at: i64,
    ) -> Option<Option<u64>> {
        self.carried(settings, notice, at, false);
        let program = notice.program.as_str();
        let chain = notice.chain.as_str();
        let call = notice.kind == NoticeKind::Call;
        let permission = settings.word(chain, program);
        let allowed = match permission {
            Some(Permission::Allow) => true,
            Some(Permission::Block | Permission::Silent) => false,
            None => {
                self.ask(chain, program);
                call
            }
        };
        let in_front = self.in_front(chain, program);
        let held_back_in_front = in_front && !settings.in_front;
        let paused = !call && self.paused_until > u64::try_from(at).unwrap_or(0);
        let shown = allowed && settings.banners && !paused && !held_back_in_front;
        if !shown {
            return None;
        }
        let log = self.log_of(chain);
        if call {
            log.calls.insert(program.to_owned(), notice.tag.clone());
        }
        log.raised(notice);
        let tag = notice
            .tag
            .strip_prefix(&format!("{program}/"))
            .unwrap_or("");
        let says = |entry: &Entry| worded_as(entry, notice, chain);
        let row = match message_of(&notice.link) {
            Some(_) => log.rows.message(program, tag, &notice.link),
            None => log
                .rows
                .last(|entry| entry.posted_by(program) && entry.tag == tag && says(entry)),
        };
        Some(row)
    }

    /// A window came to the front or left it, or its panes moved
    /// (`WindowRoot`'s activation and `Desk` observers): whether it is in
    /// front, the chain it shows and the view focused in it.
    pub fn set_front(
        &mut self,
        window: WindowKey,
        active: bool,
        chain: &str,
        focused: &'static str,
        item: Option<String>,
    ) -> bool {
        let this_window = self
            .front
            .as_ref()
            .is_some_and(|(key, _, _, _)| *key == window);
        let read = match (active, &item) {
            (true, Some(item)) => self.read_item(chain, focused, item),
            _ => false,
        };
        match active {
            true => self.front = Some((window, chain.to_owned(), focused, item)),
            false if this_window => self.front = None,
            false => {}
        }
        read
    }

    fn read_item(&mut self, chain: &str, program: &str, item: &str) -> bool {
        let log = self.chains.get_mut(chain);
        let read = log.is_some_and(|log| log.rows.read_item(program, item));
        if read {
            self.touch();
            self.flush_chain(chain);
        }
        read
    }

    #[cfg(test)]
    pub(super) fn open_log(&mut self, network: &str, path: Option<PathBuf>) {
        self.bring_in(network, Log::read(path));
    }

    /// The device's own rows off disk, as the host starts:
    /// `<config>/notifications/@device.json` (`@` is in no chain's file
    /// name, [`log_path`]).
    pub fn open_device(&mut self) {
        self.open_device_log(notifications_dir().join("@device.json"));
    }

    pub(super) fn open_device_log(&mut self, path: PathBuf) {
        (self.device, self.device_log) = match opened(&path) {
            Some(device) => (device, Some(path)),
            None => (Vec::new(), None),
        };
        self.touch();
    }

    pub fn flush(&mut self) {
        let chains: Vec<String> = self.chains.keys().cloned().collect();
        for chain in chains {
            self.flush_chain(&chain);
        }
    }

    fn flush_chain(&mut self, chain: &str) {
        let Some(save) = self.chains.get_mut(chain).and_then(Log::unsaved) else {
            return;
        };
        let name = save.path().to_string_lossy().into_owned();
        self.in_order(&name, move || save.land());
    }

    fn save_device(&self, path: PathBuf, entries: Vec<Entry>) {
        let name = path.to_string_lossy().into_owned();
        self.in_order(&name, move || {
            if let Ok(bytes) = serde_json::to_vec(&entries) {
                let _ = crate::contract::os().disk().write(&path, &bytes, false);
            }
        });
    }

    fn in_order(&self, name: &str, write: impl FnOnce() + Send + 'static) {
        #[cfg(test)]
        let saves = self.saves.clone();
        crate::runtime::kernel::in_order(name, move || {
            let _timed = crate::perf::time(crate::perf::Key::Shell, "io.notify_save");
            write();
            #[cfg(test)]
            saves.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
    }
}

fn marked_seen(entry: &mut Entry, seen: bool) -> bool {
    if seen {
        entry.read = true;
        entry.waiting = false;
    }
    seen
}

fn opened(path: &Path) -> Option<Vec<Entry>> {
    read_log(path)
        .inspect_err(|error| {
            tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "notification log unreadable, not saving over it");
        })
        .ok()
}

pub(super) fn read_log(path: &Path) -> std::io::Result<Vec<Entry>> {
    crate::backend::read_or_set_aside(path, |bytes| serde_json::from_slice(bytes))
        .map(Option::unwrap_or_default)
}

pub(super) fn notifications_dir() -> PathBuf {
    crate::backend::dirs().config.join("notifications")
}
