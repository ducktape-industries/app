//! The notification centre: the log of the chain in hand (one JSON file
//! per chain under `<config>/notifications`), the device's own rows beside
//! it (the host's, [`HOST`], one file there too: they show whichever chain
//! is in hand, and before any is) and the banner policy — permission
//! and focus — that decides what a posted notice
//! becomes. The app keeps one, reached through [`center`]; a test builds
//! its own.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::settings::{Permission, Settings};
use crate::runtime::WindowKey;
use conversations::ReadPosition;
use view_wire::methods::{Delivery, Notification, ReadPlace};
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
    /// The chain id (`<network>#<salt>`) whose centre let it through: two
    /// listed networks' programs may raise one tag, and each stands.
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

fn ringing_until(post: &Notification) -> u64 {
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

impl Entry {
    /// One of the host's own rows, the device's ([`Center::post_host`]),
    /// not a view's.
    pub fn host(&self) -> bool {
        self.id & DEVICE_ROW_ID_BIT != 0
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

/// The notification centre: the log of the network in hand, and what the
/// policy remembers between notices.
#[derive(Default)]
pub struct Center {
    network: String,
    log: Option<PathBuf>,
    entries: Vec<Entry>,
    next: u64,
    device: Vec<Entry>,
    device_log: Option<PathBuf>,
    /// The window in front and the view focused in it.
    pub front: Option<(WindowKey, &'static str)>,
    /// Views that posted before the person said anything about them.
    pub asking: BTreeSet<String>,
    pub(super) not_now: BTreeSet<String>,
    pub paused_until: u64,
    until: HashMap<String, u64>,
    calls: HashMap<String, String>,
    carried: Vec<Entry>,
    carried_moved: bool,
    places: BTreeMap<String, ReadPosition>,
    places_moved: bool,
    moves: u64,
    place_moves: BTreeMap<String, u64>,
    rev: u64,
    saved: u64,
    #[cfg(test)]
    pub(super) saves: Arc<std::sync::atomic::AtomicUsize>,
}

/// A notification centre, shared by whoever holds a clone: the app's one
/// ([`center`]), which its views post into and its windows draw, or a
/// test's own.
#[derive(Clone, Default)]
pub struct CenterHandle(Arc<Mutex<Center>>);

impl CenterHandle {
    pub fn of(network: &str) -> Self {
        Self(Arc::new(Mutex::new(Center {
            network: network.to_owned(),
            ..Center::default()
        })))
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
    /// What to do with one notice from `program` (named `view`): the answer
    /// for the view, and the banner to raise, if any: the notice's own. A call
    /// rings only while no
    /// other call of its program stands, under any tag (a default the owner
    /// may veto), and also before the person said anything about its view.
    /// It stands until its `until`, `notify.seen` of its tag, or a decline
    /// on its banner ([`Center::declined`]); without a tag or an `until` it
    /// is a plain notice. A notice past its `until` is logged only, and so
    /// is this device's run of one the push server carried here: the OS
    /// showed that one already ([`Center::carried`]).
    pub fn post(
        &mut self,
        settings: &Settings,
        program: &str,
        view: &str,
        post: Notification,
        wall: i64,
    ) -> (Delivery, Option<Notice>) {
        self.post_about(settings, program, view, post, About::default(), wall)
    }

    pub fn post_about(
        &mut self,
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
        let read = about.read || read_at(&self.places, &post.link, about.thread);
        let about = About { read, ..about };
        let permission = settings.views.get(program).copied().or(settings.unasked);
        if permission == Some(Permission::Block) {
            return (Delivery::Blocked, None);
        }
        let notice = Notice {
            title: headline(&post.title, &self.network),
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
            chain: self.network.clone(),
        };
        let shown = self.log(program, view, post, about, wall);
        if shown || read || (until != 0 && until <= seconds) {
            return (Delivery::Logged, None);
        }
        let call = kind == NoticeKind::Call;
        match permission {
            None => {
                if !self.not_now.contains(program) {
                    self.asking.insert(program.to_owned());
                }
                if !call {
                    return (Delivery::Logged, None);
                }
            }
            Some(Permission::Silent) => return (Delivery::Logged, None),
            _ => {}
        }
        let in_front = self.front.is_some_and(|(_, focused)| focused == program);
        let paused = !call && self.paused_until > seconds;
        if !settings.banners || paused || (in_front && !settings.in_front) {
            return (Delivery::Logged, None);
        }
        if call {
            let standing = self.calls.get(program).and_then(|tag| self.until.get(tag));
            if standing.is_some_and(|&until| until > seconds) {
                return (Delivery::Logged, None);
            }
            self.calls.insert(program.to_owned(), notice.tag.clone());
            self.raised(&notice);
            return (Delivery::Banner, Some(notice));
        }
        self.raised(&notice);
        (Delivery::Banner, Some(notice))
    }

    fn raised(&mut self, notice: &Notice) {
        if notice.tag.is_empty() {
            return;
        }
        match notice.until {
            0 => self.until.remove(&notice.tag),
            until => self.until.insert(notice.tag.clone(), until),
        };
    }

    /// The host's timer at `until` for the banner raised under `tag`
    /// (`notify::withdraw_at`): whether that banner is still the one
    /// standing there, now taken off the list. A later banner under the
    /// tag (a call rung again), or one already taken down, is not.
    pub fn ring_over(&mut self, tag: &str, until: u64) -> bool {
        let over = self.until.get(tag) == Some(&until);
        if over {
            self.until.remove(tag);
        }
        over
    }

    /// The call raised under `tag` declined on its banner (this device
    /// alone, SPEC D11): it stands no more, so its program's next call
    /// rings at once, and its timer finds nothing to take down.
    pub fn declined(&mut self, tag: &str) {
        self.until.remove(tag);
        let rung = self.entries.iter_mut().find(|entry| {
            entry.ring_until != 0 && format!("{}/{}", entry.program, entry.tag) == tag
        });
        if let Some(rung) = rung {
            rung.ring_until = 0;
            rung.read = true;
            self.rev += 1;
            self.flush();
        }
    }

    fn log(
        &mut self,
        program: &str,
        view: &str,
        post: Notification,
        about: About,
        wall: i64,
    ) -> bool {
        let ring_until = ringing_until(&post);
        let twin = self.carried.iter().position(|copy| {
            copy.program == program
                && copy.tag == post.tag
                && (&copy.title, &copy.body, &copy.link) == (&post.title, &post.body, &post.link)
        });
        if let Some(twin) = twin {
            self.carried.remove(twin);
            let row = self
                .entries
                .iter_mut()
                .rfind(|entry| entry.program == program && entry.tag == post.tag);
            if let Some(row) = row {
                row.ring_until = ring_until;
                row.waiting = post.attention;
                row.attention = post.attention;
                row.answers = post.answers;
            }
            (self.carried_moved, self.rev) = (true, self.rev + 1);
            return true;
        }
        let folded = (!post.tag.is_empty())
            .then(|| {
                self.entries.iter().position(|entry| {
                    entry.program == program
                        && entry.tag == post.tag
                        && entry.attributed == about.attributed
                })
            })
            .flatten();
        let entry = match folded {
            Some(index) => {
                let mut entry = self.entries.remove(index);
                entry.count += 1;
                entry.read = about.read;
                entry.thread = about.thread;
                entry.title = post.title;
                entry.body = post.body;
                entry.link = post.link;
                entry.view = view.to_owned();
                entry.at = wall;
                entry.ring_until = ring_until;
                entry.waiting = post.attention;
                entry.attention = post.attention;
                entry.answers = post.answers;
                entry.item = about.item;
                entry.item_title = about.title;
                entry
            }
            None => {
                self.next += 1;
                Entry {
                    id: self.next,
                    program: program.to_owned(),
                    view: view.to_owned(),
                    title: post.title,
                    body: post.body,
                    tag: post.tag,
                    link: post.link,
                    at: wall,
                    count: 1,
                    read: about.read,
                    thread: about.thread,
                    attributed: about.attributed,
                    attention: post.attention,
                    answers: post.answers,
                    waiting: post.attention,
                    ring_until,
                    item: about.item,
                    item_title: about.title,
                }
            }
        };
        self.entries.push(entry);
        self.rev += 1;
        false
    }

    /// A notice its program's notifier posted for this person on a host
    /// with no screen (the push server, `crates/pushd`), which reached this
    /// device as one of the OS's own notices: `notice` as that host's centre
    /// let it through (its tag `<program>/<tag>`, as [`Center::post`] words
    /// a banner), shown at `at` (Unix seconds); `opened` when the person
    /// opened it there. Logged as a post is, at `at`, unless the log has it
    /// already: the row it folds into is as new or newer (an earlier read
    /// of the OS's notices, or this device's own run of the notifier since)
    /// or is unread and says the same; opened, that row is read. A blocked
    /// program's is dropped, as its post is; so is one whose link is no
    /// `duck://` link, and one under a tag that is not the program's. Written now: no view's redraw
    /// follows it. Whether the log moved.
    pub fn carried(&mut self, settings: &Settings, notice: &Notice, at: i64, opened: bool) -> bool {
        let program = notice.program.as_str();
        let permission = settings.views.get(program).copied().or(settings.unasked);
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
        let title = program_title(&notice.title, &self.network).to_owned();
        let says = |entry: &Entry| worded_as(entry, notice, &self.network);
        let row = self.entries.iter().rposition(|entry| {
            entry.program == program && entry.tag == tag && (!tag.is_empty() || says(entry))
        });
        let logged = row.filter(|&index| {
            let entry = &self.entries[index];
            entry.at >= at || (!entry.read && says(entry))
        });
        match logged {
            Some(index) => {
                let entry = &mut self.entries[index];
                if !opened || entry.read {
                    return false;
                }
                entry.read = true;
            }
            None => {
                let folded = row
                    .filter(|_| !tag.is_empty())
                    .map(|index| self.entries.remove(index));
                let (id, count) = match folded {
                    Some(folded) => (folded.id, folded.count + 1),
                    None => {
                        self.next += 1;
                        (self.next, 1)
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
                self.carried.push(entry.clone());
                if self.carried.len() > CARRIED_KEPT {
                    self.carried.remove(0);
                }
                self.carried_moved = true;
                let place = self
                    .entries
                    .iter()
                    .rposition(|row| row.at <= at)
                    .map_or(0, |index| index + 1);
                self.entries.insert(place, entry);
            }
        }
        self.rev += 1;
        self.flush();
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
        let clean = self.saved == self.rev;
        self.rev += 1;
        if clean {
            self.saved = self.rev;
        }
        if let Some(path) = &self.device_log {
            self.save(path.clone(), self.device.clone());
        }
    }

    /// Newest first: the chain's rows and the device's, merged by when
    /// they came (each log in its own order).
    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        let mut chain = self.entries.iter().rev().peekable();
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

    /// The row a view's notice last went into.
    pub fn logged(&self) -> Option<u64> {
        self.entries.last().map(|entry| entry.id)
    }

    pub fn unread(&self) -> usize {
        self.rows().filter(|entry| !entry.read).count()
    }

    pub fn row_count(&self) -> usize {
        self.entries.len() + self.device.len()
    }

    fn rows(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().chain(&self.device)
    }

    /// How many times the log changed: equal, it lists what it listed.
    pub fn rev(&self) -> u64 {
        self.rev
    }

    /// A row picked: read now, and handed back to open.
    pub fn open(&mut self, id: u64) -> Option<Entry> {
        let entry =
            (self.entries.iter_mut().chain(&mut self.device)).find(|entry| entry.id == id)?;
        entry.read = true;
        let entry = entry.clone();
        match entry.host() {
            true => self.device_moved(),
            false => {
                self.rev += 1;
                self.flush();
            }
        }
        Some(entry)
    }

    /// `program` says the reader has seen what it posted under `tag`: its
    /// rows under it are read, and no other view's, nor a row filed from an
    /// attribution change. Whether any changed. Written at the end of the
    /// view's redraw ([`Center::flush`]).
    pub fn read_tag(&mut self, program: &str, tag: &str) -> bool {
        self.until.remove(&format!("{program}/{tag}"));
        let mut changed = false;
        for entry in &mut self.entries {
            let posted = entry.program == program && !entry.attributed;
            if !tag.is_empty() && posted && entry.tag == tag {
                changed |= !entry.read || entry.waiting;
                entry.read = true;
                entry.waiting = false;
            }
        }
        if changed {
            self.rev += 1;
        }
        changed
    }

    /// An attribution change under `tag` was withdrawn: every row filed from it, under whichever
    /// program, is read. The programs those rows are under, and whether any changed.
    pub fn read_change(&mut self, tag: &str) -> (Vec<String>, bool) {
        let mut programs = BTreeSet::new();
        let mut changed = false;
        for entry in &mut self.entries {
            if entry.attributed && entry.tag == tag {
                changed |= !entry.read || entry.waiting;
                entry.read = true;
                entry.waiting = false;
                programs.insert(entry.program.clone());
            }
        }
        for program in &programs {
            self.until.remove(&format!("{program}/{tag}"));
        }
        if changed {
            self.rev += 1;
        }
        (programs.into_iter().collect(), changed)
    }

    /// `program`'s view says the reader has seen everything it posted itself: those rows are read,
    /// and no row filed from an attribution change. The tags it read.
    pub fn read_posted(&mut self, program: &str) -> Vec<String> {
        let mut tags = Vec::new();
        for entry in &mut self.entries {
            let unseen = !entry.read || entry.waiting;
            if entry.program == program && !entry.attributed && unseen {
                entry.read = true;
                entry.waiting = false;
                tags.push(entry.tag.clone());
            }
        }
        for tag in &tags {
            self.until.remove(&format!("{program}/{tag}"));
        }
        if !tags.is_empty() {
            self.rev += 1;
        }
        tags
    }

    pub fn shown(&mut self, shown: &ReadPlace) -> bool {
        let told = ReadPosition {
            since: shown.since,
            timeline: shown.read_to,
            threads: shown.threads.iter().copied().collect(),
        };
        let conversation = shown.conversation.as_str();
        let place = self.places.entry(conversation.to_owned()).or_default();
        let before = place.clone();
        place.join(&told);
        let moved = *place != before;
        let place = place.clone();
        if moved {
            self.moves += 1;
            (self.place_moves).insert(conversation.to_owned(), self.moves);
        }
        let mut read = false;
        for entry in &mut self.entries {
            let passed = message_of(&entry.link)
                .is_some_and(|(at, seq)| at == conversation && seq <= place.cursor(entry.thread));
            if passed && !entry.read {
                entry.read = true;
                read = true;
            }
        }
        self.places_moved |= moved;
        if moved || read {
            self.rev += 1;
        }
        moved || read
    }

    /// Where the reader has read `program`'s conversations to: every place with no `after`, else
    /// only those that moved after it; and the count of moves so far, the next call's `after`.
    pub fn places(&self, program: &str, after: Option<u64>) -> (Vec<ReadPlace>, u64) {
        let moved = |conversation: &String| match after {
            None => true,
            Some(after) => (self.place_moves.get(conversation)).is_some_and(|at| *at > after),
        };
        let places = (self.places.iter())
            .filter(|(conversation, _)| program_of(conversation).as_deref() == Some(program))
            .filter(|(conversation, _)| moved(conversation))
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

    pub fn mark_all_read(&mut self) {
        for entry in self.entries.iter_mut().chain(&mut self.device) {
            entry.read = true;
        }
        self.rev += 1;
        self.flush();
        self.device_moved();
    }

    pub fn clear_read(&mut self) {
        self.entries.retain(|entry| !entry.read || entry.waiting);
        self.device.retain(|entry| !entry.read);
        self.rev += 1;
        self.flush();
        self.device_moved();
    }

    /// Whether `program`'s window shows the permission bar.
    #[cfg(any(test, feature = "test-support"))]
    pub fn asking(&self, program: &str) -> bool {
        self.asking.contains(program)
    }

    /// `program`'s window asks, with nothing logged: the permission bar
    /// drawn without an unread count on the bell.
    #[cfg(any(test, feature = "test-support"))]
    pub fn ask_for_test(&mut self, program: &str) {
        self.asking.insert(program.to_owned());
    }

    /// Notices from `program` this past week, folded ones counted.
    pub fn this_week(&self, program: &str, wall: i64) -> u32 {
        self.entries
            .iter()
            .filter(|entry| entry.program == program && wall - entry.at <= 7 * 86_400)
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
        let call = notice.kind == NoticeKind::Call;
        let permission = settings.views.get(program).copied().or(settings.unasked);
        let allowed = match permission {
            Some(Permission::Allow) => true,
            Some(Permission::Block | Permission::Silent) => false,
            None => {
                if !self.not_now.contains(program) {
                    self.asking.insert(program.to_owned());
                }
                call
            }
        };
        let in_front = self.front.is_some_and(|(_, focused)| focused == program);
        let held_back_in_front = in_front && !settings.in_front;
        let paused = !call && self.paused_until > u64::try_from(at).unwrap_or(0);
        let shown = allowed && settings.banners && !paused && !held_back_in_front;
        if !shown {
            return None;
        }
        if call {
            self.calls.insert(program.to_owned(), notice.tag.clone());
        }
        self.raised(notice);
        let tag = notice
            .tag
            .strip_prefix(&format!("{program}/"))
            .unwrap_or("");
        let says = |entry: &Entry| worded_as(entry, notice, &self.network);
        let row = self
            .entries
            .iter()
            .rev()
            .find(|entry| entry.program == program && entry.tag == tag && says(entry))
            .map(|entry| entry.id);
        Some(row)
    }

    /// A window came to the front or left it, or its panes moved
    /// (`WindowRoot`'s activation and `Desk` observers): whether it is in
    /// front, and the view focused in it.
    pub fn set_front(&mut self, window: WindowKey, active: bool, focused: &'static str) {
        match active {
            true => self.front = Some((window, focused)),
            false if self.front.is_some_and(|(key, _)| key == window) => self.front = None,
            false => {}
        }
    }

    /// The chain whose log this is; empty with none (the Connect screen, a
    /// followed set whose chain was taken up in hand).
    pub fn network(&self) -> &str {
        &self.network
    }

    #[cfg(test)]
    pub(super) fn open_log(&mut self, network: &str, path: Option<PathBuf>) {
        self.put_log(Log::read(network, path));
    }

    pub(crate) fn take_log(&mut self) -> Log {
        self.flush();
        let log = Log {
            network: std::mem::take(&mut self.network),
            log: self.log.take(),
            entries: std::mem::take(&mut self.entries),
            next: std::mem::take(&mut self.next),
            carried: std::mem::take(&mut self.carried),
            places: std::mem::take(&mut self.places),
            until: std::mem::take(&mut self.until),
            calls: std::mem::take(&mut self.calls),
        };
        self.rev += 1;
        self.saved = self.rev;
        log
    }

    pub(crate) fn put_log(&mut self, log: Log) -> Log {
        let left = self.take_log();
        let moves = self.moves + 1;
        let place_moves = (log.places.keys()).map(|conversation| (conversation.clone(), moves));
        let place_moves = place_moves.collect();
        *self = Center {
            moves,
            place_moves,
            network: log.network,
            log: log.log,
            entries: log.entries,
            next: log.next,
            carried: log.carried,
            places: log.places,
            until: log.until,
            calls: log.calls,
            front: self.front,
            rev: self.rev + 1,
            saved: self.rev + 1,
            device: std::mem::take(&mut self.device),
            device_log: self.device_log.take(),
            #[cfg(test)]
            saves: self.saves.clone(),
            ..Center::default()
        };
        left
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
        let saved = self.saved == self.rev;
        self.rev += 1;
        if saved {
            self.saved = self.rev;
        }
    }

    /// The chain's log handed to the disk if it moved since it last was:
    /// once per person's action here (open, mark all read, clear read), and
    /// once at the end of each view redraw for whatever its requests logged
    /// (`View::redraw`), never per post. (The device's rows go as they
    /// move.) Written whole through
    /// `noded_client::fs::atomic_write` on the blocking pool, one write after
    /// another (`kernel::in_order` under the log's path).
    pub fn flush(&mut self) {
        if self.saved == self.rev {
            return;
        }
        self.saved = self.rev;
        if let Some(path) = &self.log {
            self.save(path.clone(), self.entries.clone());
            if std::mem::take(&mut self.carried_moved) {
                self.save(pending_carried_copies_path(path), self.carried.clone());
            }
            if std::mem::take(&mut self.places_moved) {
                self.save(read_places_path(path), self.places.clone());
            }
        }
    }

    fn save<T: serde::Serialize + Send + 'static>(&self, path: PathBuf, entries: T) {
        let name = path.to_string_lossy().into_owned();
        #[cfg(test)]
        let saves = self.saves.clone();
        crate::runtime::kernel::in_order(&name, move || {
            let _timed = crate::perf::time(crate::perf::Key::Shell, "io.notify_save");
            if let Ok(bytes) = serde_json::to_vec(&entries) {
                let _ = crate::contract::os().disk().write(&path, &bytes, false);
            }
            #[cfg(test)]
            saves.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
    }
}

#[derive(Default)]
pub(crate) struct Log {
    network: String,
    log: Option<PathBuf>,
    entries: Vec<Entry>,
    next: u64,
    carried: Vec<Entry>,
    places: BTreeMap<String, ReadPosition>,
    until: HashMap<String, u64>,
    calls: HashMap<String, String>,
}

impl Log {
    pub(crate) fn of(network: &str) -> Self {
        Self::read(network, log_path(network))
    }

    pub(crate) fn read(network: &str, path: Option<PathBuf>) -> Self {
        let mut log = Log {
            network: network.to_owned(),
            ..Log::default()
        };
        if let Some((entries, path)) = path.and_then(|path| Some((opened(&path)?, path))) {
            log.carried = opened(&pending_carried_copies_path(&path)).unwrap_or_default();
            log.places = read_places(&read_places_path(&path));
            (log.entries, log.log) = (entries, Some(path));
        }
        log.next = log.entries.iter().map(|entry| entry.id).max().unwrap_or(0);
        log
    }

    pub(crate) fn file(&self) -> Option<&Path> {
        self.log.as_deref()
    }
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

pub(crate) fn log_path(network: &str) -> Option<PathBuf> {
    if network.is_empty() {
        return None;
    }
    let file: String = network
        .chars()
        .map(
            |letter| match letter.is_ascii_alphanumeric() || "-_.".contains(letter) {
                true => letter,
                false => '_',
            },
        )
        .collect();
    Some(notifications_dir().join(format!("{file}.json")))
}

fn pending_carried_copies_path(log: &Path) -> PathBuf {
    let chain = log.file_stem().unwrap_or_default().to_string_lossy();
    log.with_file_name(format!("{chain}@carried.json"))
}

fn message_of(link: &str) -> Option<(String, u64)> {
    let link = ducklink::Link::parse(link).ok()?;
    if link.program != conversations::PROGRAM {
        return None;
    }
    let tail: Vec<&str> = link.tail.iter().map(String::as_str).collect();
    let (at, seq) = conversations::link::of(&tail)?;
    Some((conversations::link::path(&at, None).join("/"), seq?))
}

fn read_at(places: &BTreeMap<String, ReadPosition>, link: &str, thread: Option<u64>) -> bool {
    message_of(link)
        .is_some_and(|(at, seq)| (places.get(&at)).is_some_and(|place| seq <= place.cursor(thread)))
}

fn program_of(conversation: &str) -> Option<String> {
    let path: Vec<&str> = conversation.split('/').collect();
    let (at, _) = conversations::link::of(&path)?;
    Some(at.resource.program)
}

fn read_places_path(log: &Path) -> PathBuf {
    let chain = log.file_stem().unwrap_or_default().to_string_lossy();
    log.with_file_name(format!("{chain}@read.json"))
}

fn read_places(path: &Path) -> BTreeMap<String, ReadPosition> {
    crate::backend::read_or_set_aside(path, |bytes| serde_json::from_slice(bytes))
        .ok()
        .flatten()
        .unwrap_or_default()
}

fn notifications_dir() -> PathBuf {
    crate::backend::dirs().config.join("notifications")
}
