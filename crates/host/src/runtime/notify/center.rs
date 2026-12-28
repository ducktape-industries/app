//! The notification centre: each held chain's log (`chain_log`, a journal per chain under
//! `<config>/notifications`), the device's own rows beside them, and the banner policy
//! (permission and focus) that decides what a posted notice becomes. The app keeps one.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use super::chain_log::{
    Banners, Log, log_path, looked_at, message_of, names_another, place_of, program_of,
};
use super::reads::Subject;
use super::settings::{OpensIn, Permission, Settings};
use crate::runtime::WindowKey;
use ducktape_locale::{Phrase, Tongue, Words};
pub use view_wire::methods::NoticeKind;
use view_wire::methods::{
    Delivery, NoticeCount, Notification, PartRead, ReadMark, ReadPart, ReadPlace, ReadStart,
    ReadsOwed, ReadsTaken, SealedMark, SlotItem, Unseen,
};

/// One banner as the host words it; a later one under the same non-empty
/// `tag` replaces the standing one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    /// The network it came from, for the OS's own line for that; empty where
    /// this device knows no other ([`Center::calls`]).
    pub network: String,
    pub body: String,
    pub tag: String,
    /// The program whose notice it is (or whose notices it counts).
    pub program: String,
    /// The `duck://` link the notice opens, as the program gave it; empty
    /// for none.
    pub link: String,
    pub kind: NoticeKind,
    /// Unix seconds past which the notice is stale: never raised past it,
    /// and taken down at it ([`Center::ring_over`]). 0: never.
    pub until: u64,
    /// For a call: the `duck://` link a carrier opens when the person ends
    /// the call they answered from the system's own call screen, as the
    /// program gave it; empty for none. Never for a decline, nor for an
    /// end made in the app or by the program.
    pub end_link: String,
    pub attention: bool,
    /// The chain id (`<network>#<salt>`) whose log it went into: two
    /// networks' programs may raise one tag, and each stands.
    pub chain: String,
    pub change: Option<u64>,
    /// The place its banner has a button for ([`Center::offers`]); none for
    /// a banner that is only clicked.
    pub opens_in: Option<OpensIn>,
}

impl Notice {
    /// The id its banner stands under in an OS's list, raised by this device:
    /// the same tag and link of the same network, the same notice, which
    /// replaces itself; any other stands beside it. Always hashed, so it is
    /// one short word whatever the program's tag holds.
    pub fn os_id(&self) -> String {
        use sha2::Digest as _;
        let digest = sha2::Sha256::digest(format!("{}\n{}\n{}", self.chain, self.tag, self.link));
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Its title with its network after it, for an OS with no line for that.
    pub fn headline(&self) -> String {
        match (self.title.as_str(), self.network.as_str()) {
            (title, "") => title.to_owned(),
            ("", network) => network.to_owned(),
            (title, network) => format!("{title} ({network})"),
        }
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
    /// When what the latest notice folded into the row tells happened, in Unix seconds; when that
    /// notice came here where nobody said.
    pub at: i64,
    /// Notices folded into the row under its tag.
    pub count: u32,
    pub read: bool,
    #[serde(default)]
    pub attention: bool,
    #[serde(default)]
    pub waiting: bool,
    /// A call, not declined on this device.
    #[serde(default)]
    pub rings: bool,
    /// Unix seconds at which it goes stale. 0: never.
    #[serde(default)]
    pub until: u64,
    #[serde(default)]
    pub item: String,
    #[serde(default)]
    pub item_title: String,
    /// The thread a reply of a conversation sits in: its root's seq.
    #[serde(default)]
    pub thread: Option<u64>,
    #[serde(default)]
    pub pending_message: bool,
    #[serde(default)]
    pub attributed: bool,
    /// The host's own title and body, kept in every language the app speaks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<(Phrase, Phrase)>,
    #[serde(default)]
    pub change: Option<u64>,
}

impl Entry {
    /// Its title and body as `t` reads them: a program's as it wrote them.
    pub fn said(&self, t: Tongue) -> (Words, Words) {
        match &self.own {
            Some((title, body)) => (title.said(t), body.said(t)),
            None => (
                Words::as_is(self.title.clone()),
                Words::as_is(self.body.clone()),
            ),
        }
    }
}

impl Entry {
    /// Whether this is a call that rings at `now` (Unix seconds): nobody here read or declined it,
    /// and it isn't stale.
    pub fn ringing(&self, now: u64) -> bool {
        self.rings && !self.read && (self.until == 0 || self.until > now)
    }
}

/// The item a notice is about and that item's title; empty for a `notify.post`.
/// One about a change to what concerns the reader (`notify.filed`) names that `change` and a reply's
/// `thread`, and `at` which Unix second it happened where its network says that. It is `read` when it was
/// read before it came, `done` when the person was done with it too, and `heard` when another of their
/// devices received it, which raises no banner here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    pub item: String,
    pub title: String,
    pub thread: Option<u64>,
    pub change: Option<u64>,
    pub at: Option<i64>,
    pub read: bool,
    pub done: bool,
    pub heard: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UnreadItem {
    pub program: String,
    pub item: String,
    pub title: String,
    pub unread: u32,
    pub posted: i64,
}

/// A conversation with something unread, by its newest notice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadTalk {
    pub program: String,
    pub conversation: String,
    pub change: u64,
    /// In Unix seconds.
    pub at: i64,
}

/// Whether a notice rings: it is a call, and has a tag to be taken down by. When it goes stale is
/// its `until`'s to say, and nothing else is.
pub(super) fn rings(post: &Notification) -> bool {
    post.kind == NoticeKind::Call && !post.tag.is_empty()
}

/// The program the host's own rows are under, and the first part of its
/// banners' tags: no view's.
pub const HOST: &str = "ducktape";

/// The first part of the tag of the host's notice that an account has one key, its chain after it.
pub(crate) const ONLY_KEY: &str = "only-key/";
pub(crate) const FOUNDER_KEY: &str = "founder-key/";
pub(crate) const NODE_KEY: &str = "node-key/";
pub const UNASKED: &str = "notices-unasked";

pub(super) const DEVICE_ROW_ID_BIT: u64 = 1 << 63;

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
        match self.change {
            Some(_) => Filing::Attributed,
            None => Filing::Posted,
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

    /// The chain whose account the host's notice says has one key, which opens the making of a recovery key there.
    pub fn opens_recovery_key(&self) -> Option<&str> {
        let tag = self.host().then_some(self.tag.as_str())?;
        let only_key = tag.strip_prefix(ONLY_KEY);
        only_key.or_else(|| tag.strip_prefix(FOUNDER_KEY))
    }

    pub fn opens_node_key(&self) -> Option<(&str, &Path)> {
        let tag = self.host().then_some(self.tag.as_str())?;
        let (network, key) = tag.strip_prefix(NODE_KEY)?.split_once('/')?;
        Some((network, Path::new(key)))
    }

    /// One of the host's own about a key of one network.
    fn is_of_one_network(&self) -> bool {
        self.opens_recovery_key().is_some() || self.opens_node_key().is_some()
    }

    /// Whether it is listed on `chain`: one of the host's own about a key of one network is that
    /// network's alone, so that no other's programs learn of it.
    fn concerns(&self, chain: &str) -> bool {
        let network = chain.split_once('#').map_or(chain, |(name, _)| name);
        let its_chain = self.opens_recovery_key();
        let its_network = self.opens_node_key().map(|(name, _)| name);
        its_chain.is_none_or(|its| its == chain) && its_network.is_none_or(|its| its == network)
    }

    pub fn opens_the_question_whether_notices_show(&self) -> bool {
        self.host() & (self.tag == UNASKED)
    }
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
    device: Vec<Arc<Entry>>,
    device_log: Option<PathBuf>,
    device_kept: Arc<Mutex<Vec<Arc<Entry>>>>,
    /// The window in front, the chain it shows, the view focused in it and the item that view shows.
    pub front: Option<(WindowKey, String, &'static str, Option<String>)>,
    /// The chain the console shows, in front or not; none where notices open in no console.
    pub console: Option<String>,
    /// Views that posted before the person said anything about them.
    pub asking: BTreeSet<(String, String)>,
    pub(super) not_now: BTreeSet<(String, String)>,
    pub paused_until: u64,
    /// What a banner says it came from, by chain ([`Center::calls`]).
    names: BTreeMap<String, String>,
    moves: u64,
    rev: u64,
    heard: Option<tokio::sync::watch::Sender<u64>>,
    #[cfg(test)]
    pub(super) saves: Arc<std::sync::atomic::AtomicUsize>,
}

/// A notification centre, shared by whoever holds a clone: the app's one
/// ([`center`]), or a test's own.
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
    /// `names` are what the networks this device knows are called beside
    /// their notices from now on, by chain; one not among them says none.
    pub fn calls(&mut self, names: BTreeMap<String, String>) {
        self.names = names;
    }

    /// `chain`'s log held from now on, read off disk the first time.
    pub fn hold(&mut self, chain: &str) {
        if !self.holds(chain) {
            self.bring_in(chain, Log::of(chain, log_path(chain)));
        }
    }

    fn bring_in(&mut self, chain: &str, mut log: Log) {
        self.moves += 1;
        log.moved_at(self.moves);
        self.chains.insert(chain.to_owned(), log);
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

    fn rows_of(&self, chain: &str) -> impl DoubleEndedIterator<Item = &Arc<Entry>> {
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

    /// The place `notice`'s banner has a button for: where the person's own
    /// click would not open it, when it is of a network the console does not
    /// show. A call has its own two buttons.
    pub(super) fn offers(&self, settings: &Settings, notice: &Notice) -> Option<OpensIn> {
        let shown = self.console.as_ref()?;
        let elsewhere = *shown != notice.chain;
        let answered = notice.kind == NoticeKind::Call;
        (elsewhere & !answered).then(|| settings.other_network.other())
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
    /// the person said anything about its view. It stands until its `until`
    /// where it has one, `notify.seen` of its tag, the end of the change it
    /// was filed from ([`Center::read_change`]), or a decline on its banner
    /// ([`Center::declined`]); without a tag it is a plain
    /// notice. A notice past its `until` is logged only, and so is this
    /// device's run of one a push carried here: the OS showed that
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
        let kind = match rings(&post) {
            true => NoticeKind::Call,
            false => NoticeKind::Notice,
        };
        let seconds = u64::try_from(wall).unwrap_or(0);
        let permission = settings.word(chain, program);
        if permission == Some(Permission::Block) {
            return (Delivery::Blocked, None);
        }
        let attending = self.attending(chain, program, &about.item, &post.link);
        let log = self.log_of(chain);
        let passed = log.passed(program, &post, &about);
        let read = about.read
            || passed.read
            || attending
            || looked_at(&log.reads.places, &post.link, about.thread);
        let done = passed.done;
        if let (true, Some(seen)) = (attending, about.change) {
            log.read_here(&ReadMark::Item {
                program: program.to_owned(),
                item: about.item.clone(),
                seen,
                closed: 0,
            });
        }
        let heard = about.heard;
        let alerts = !about.read && kind == NoticeKind::Notice;
        let alert = about.change.filter(|_| alerts);
        let about = About {
            read,
            done,
            ..about
        };
        let notice = Notice {
            title: post.title.clone(),
            network: self.names.get(chain).cloned().unwrap_or_default(),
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
            chain: chain.to_owned(),
            change: about.change,
            opens_in: None,
        };
        let opens_in = self.offers(settings, &notice);
        let notice = Notice { opens_in, ..notice };
        let log = self.log_of(chain);
        let shown = log.log(program, view, post, about, wall);
        log.alert_logged(alert);
        log.message_logged(&notice.link);
        self.touch();
        let stale = until != 0 && until <= seconds;
        let raises_nothing = shown || read || heard || stale;
        if raises_nothing {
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
            if standing.is_some_and(|&until| until == 0 || until > seconds) {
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
        let rung = tag.match_indices('/').find_map(|(at, _)| {
            let (program, under) = (&tag[..at], &tag[at + 1..]);
            let rings = |entry: &&Arc<Entry>| entry.rings && entry.program == program;
            log.rows.under_tag(under).find(rings).map(|entry| entry.id)
        });
        let declined = rung.and_then(|id| {
            log.rows.change(id, |rung| {
                rung.rings = false;
                rung.read = true;
            })
        });
        if declined.is_some() {
            self.touch();
            self.flush_chain(chain);
        }
    }

    /// A notice its network's push carried to this
    /// device, one of the OS's own notices: `notice` as the OS
    /// showed it (its tag `<program>/<tag>`, as [`Center::post`] words
    /// a banner, its chain the log it goes into), shown at `at` (Unix
    /// seconds); `opened` when the person opened it there. Logged as a post
    /// is, at `at`, unless the log has it already: the row it folds into is
    /// as new or newer (an earlier read of the OS's notices, or this device's
    /// own run of the notifier since) or is unread and says the same; opened,
    /// that row is read. A blocked program's is dropped, as its post is; so
    /// is one whose link is no `duck://` link, one under a tag that is
    /// not the program's, and one not logged yet whose link is of another
    /// network than its chain: a notice carried here goes in the log of the
    /// network it came from alone, and the program's own post is what logs
    /// one that links elsewhere. Written now: no view's redraw follows it.
    /// Whether the log moved.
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
        let words = (&notice.title, &notice.body, &notice.link);
        let says = |entry: &Entry| (&entry.title, &entry.body, &entry.link) == words;
        let log = self.log_of(chain);
        let message = message_of(&notice.link).is_some();
        let row = match (message, tag.is_empty()) {
            (true, _) => log.rows.message(program, tag, &notice.link),
            (false, true) => (log.rows)
                .last(|entry| entry.posted_by(program) && entry.tag.is_empty() && says(entry)),
            (false, false) => (log.rows.under_tag(tag))
                .filter(|entry| entry.posted_by(program))
                .last()
                .map(|entry| entry.id),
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
                if let Some(read) = log.rows.change(id, |entry| entry.read = true) {
                    log.read_by_hand(&read);
                }
            }
            None if names_another(&notice.link, chain) => return false,
            None => {
                log.expire(at);
                let folded = row
                    .filter(|_| !tag.is_empty())
                    .and_then(|id| log.rows.remove(id));
                let mut entry = Entry {
                    program: program.to_owned(),
                    view: program.to_owned(),
                    title: notice.title.clone(),
                    body: notice.body.clone(),
                    tag: tag.to_owned(),
                    link: notice.link.clone(),
                    at,
                    count: folded.map_or(1, |folded| folded.count + 1),
                    pending_message: message,
                    read: opened,
                    attention: notice.attention,
                    waiting: notice.attention,
                    rings: notice.kind == NoticeKind::Call,
                    until: notice.until,
                    ..Entry::default()
                };
                entry.id = log.rows.id_of(&entry);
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
    pub fn post_host(&mut self, title: Phrase, body: Phrase, tag: &str, wall: i64) {
        let at = self.device.iter().position(|entry| entry.tag == tag);
        let id = match at {
            Some(index) => self.device.remove(index).id,
            None => {
                let last = self.device.iter().map(|entry| entry.id).max();
                last.map_or(DEVICE_ROW_ID_BIT | 1, |id| id + 1)
            }
        };
        self.device.push(Arc::new(Entry {
            id,
            program: HOST.to_owned(),
            view: "Ducktape".to_owned(),
            title: title.english().to_string(),
            body: body.english().to_string(),
            tag: tag.to_owned(),
            link: String::new(),
            at: wall,
            count: 1,
            read: false,
            own: Some((title, body)),
            ..Entry::default()
        }));
        self.device_moved();
    }

    pub fn post_host_unless_it_stands(
        &mut self,
        title: Phrase,
        body: Phrase,
        tag: &str,
        wall: i64,
    ) -> bool {
        let stands = self.host_row_stands(tag);
        if !stands {
            self.post_host(title, body, tag, wall);
        }
        !stands
    }

    pub(crate) fn host_row_stands(&self, tag: &str) -> bool {
        self.device.iter().any(|entry| entry.tag == tag)
    }

    /// The host's row under `tag` taken out: what it said holds no more.
    pub fn withdraw_host(&mut self, tag: &str) {
        self.withdraw_host_where(|entry| entry.tag == tag)
    }

    pub(crate) fn withdraw_host_where(&mut self, over: impl Fn(&Entry) -> bool) {
        let before = self.device.len();
        self.device.retain(|entry| !over(entry));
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

    fn device_of(&self, chain: &str) -> impl DoubleEndedIterator<Item = &Arc<Entry>> {
        self.device
            .iter()
            .filter(move |entry| entry.concerns(chain))
    }

    /// Newest first: `chain`'s rows and the device's that concern it, merged by their time
    /// (`Entry::at`, each log in its own order). A reader keeps a row by sharing
    /// it: one that changed is another from then on.
    pub fn entries(&self, chain: &str) -> impl Iterator<Item = &Arc<Entry>> {
        let mut device = self.device_of(chain).rev().peekable();
        let mut chain = self.rows_of(chain).rev().peekable();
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
        rows + self.device_of(chain).filter(|entry| !entry.read).count()
    }

    /// What is unread in the lists of every network held here, a notice they all have once.
    pub fn unread_everywhere(&self) -> usize {
        let rows: usize = self.chains.values().map(|log| log.rows.unread()).sum();
        let listed = |entry: &Entry| {
            !entry.is_of_one_network() || self.chains.keys().any(|chain| entry.concerns(chain))
        };
        let device = self.device.iter().filter(|entry| !entry.read);
        rows + device.filter(|entry| listed(entry)).count()
    }

    /// Whether a notice of a message of `conversation` on `chain` is unread.
    pub fn has_unread_of(&self, chain: &str, conversation: &str) -> bool {
        let log = self.chains.get(chain);
        log.is_some_and(|log| log.rows.has_unread_of(conversation))
    }

    /// Each item of `chain` with something that shows as new: an unread notice, unless it is of a message its
    /// conversation is read past.
    pub fn unread_items(&self, chain: &str) -> Vec<UnreadItem> {
        (self.chains.get(chain)).map_or_else(Vec::new, |log| log.rows.unread_items())
    }

    /// Each conversation of `chain` with something unread, among every notice up to the first of these; none while its
    /// log is not held.
    pub fn unread_talks(&self, chain: &str) -> Option<(u64, Vec<UnreadTalk>)> {
        Some(self.chains.get(chain)?.rows.unread_talks())
    }

    /// The person closed `program`'s `item` on `chain`: every notice about it is read, wherever it
    /// links. The tags and conversation groups whose banners go with them.
    pub fn read_all_of(&mut self, chain: &str, program: &str, item: &str) -> Vec<(String, String)> {
        let Some(log) = self.chains.get_mut(chain) else {
            return Vec::new();
        };
        let taken = log.rows.read_all_of(program, item);
        let closed = log.rows.newest_change((program, item), |_| true);
        if let (false, Some(closed)) = (taken.is_empty(), closed) {
            log.read_here(&ReadMark::Item {
                program: program.to_owned(),
                item: item.to_owned(),
                seen: 0,
                closed,
            });
        }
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
    /// back to open. The log is read off disk when none holds it yet: a
    /// banner's click may start the app.
    pub fn open(&mut self, chain: &str, id: u64) -> Option<Entry> {
        let entry = self.read_row(chain, id)?;
        self.moved_by_hand(chain, entry.host());
        Some(Arc::unwrap_or_clone(entry))
    }

    fn read_row(&mut self, chain: &str, id: u64) -> Option<Arc<Entry>> {
        if id & DEVICE_ROW_ID_BIT != 0 {
            let is_it = |entry: &&mut Arc<Entry>| entry.id == id && entry.concerns(chain);
            let entry = self.device.iter_mut().find(is_it)?;
            Arc::make_mut(entry).read = true;
            return Some(entry.clone());
        }
        let log = self.log_of(chain);
        let entry = log.rows.change(id, |entry| entry.read = true)?;
        log.read_by_hand(&entry);
        let of_a_change = entry.change.filter(|_| message_of(&entry.link).is_none());
        if let Some(seen) = of_a_change {
            log.read_here(&ReadMark::Notice {
                program: entry.program.clone(),
                tag: entry.tag.clone(),
                seen,
            });
        }
        Some(entry)
    }

    /// The person moved rows of `chain`'s, or of the device's too: written now.
    fn moved_by_hand(&mut self, chain: &str, of_the_device: bool) {
        self.touch();
        self.flush_chain(chain);
        if of_the_device {
            self.device_moved();
        }
    }

    /// The rows of these that are held on `chain`, read each as one picked is ([`Center::open`]).
    pub fn read_rows(&mut self, chain: &str, ids: &[u64]) -> Vec<Arc<Entry>> {
        let read: Vec<Arc<Entry>> = (ids.iter())
            .filter_map(|id| self.read_row(chain, *id))
            .collect();
        self.moved_by_hand(chain, read.iter().any(|entry| entry.host()));
        read
    }

    /// The rows of these that are held on `chain`, read and taken out.
    pub fn let_go(&mut self, chain: &str, ids: &[u64]) -> Vec<Arc<Entry>> {
        let gone: Vec<Arc<Entry>> = (ids.iter())
            .filter_map(|id| self.read_row(chain, *id))
            .collect();
        for entry in &gone {
            match entry.host() {
                true => self.device.retain(|held| held.id != entry.id),
                false => _ = self.log_of(chain).rows.remove(entry.id),
            }
        }
        self.moved_by_hand(chain, gone.iter().any(|entry| entry.host()));
        gone
    }

    /// `program` says the reader has seen what it posted under `tag` on
    /// `chain`: its rows under it are read, and no other view's, nor a row
    /// filed about a change. Whether any changed. Written at the
    /// end of the view's redraw ([`Center::flush`]).
    pub fn read_tag(&mut self, chain: &str, program: &str, tag: &str) -> bool {
        let Some(log) = self.chains.get_mut(chain) else {
            return false;
        };
        log.until.remove(&format!("{program}/{tag}"));
        let posted: Vec<u64> = (log.rows.under_tag(tag))
            .filter(|entry| entry.posted_by(program))
            .map(|entry| entry.id)
            .collect();
        let changed = log.rows.see_each(posted);
        if changed {
            self.touch();
        }
        changed
    }

    /// A change under `tag` was taken back: every row filed about it, under whichever
    /// program, is read. The programs those rows are under, and whether any changed.
    pub fn read_change(&mut self, chain: &str, tag: &str) -> (Vec<String>, bool) {
        let Some(log) = self.chains.get_mut(chain) else {
            return (Vec::new(), false);
        };
        let (programs, filed): (BTreeSet<String>, Vec<u64>) = (log.rows.under_tag(tag))
            .filter(|entry| entry.filing() == Filing::Attributed)
            .map(|entry| (entry.program.clone(), entry.id))
            .unzip();
        for row in &filed {
            log.rows.forget_alerts(*row);
        }
        let changed = log.rows.see_each(filed);
        for program in &programs {
            log.until.remove(&format!("{program}/{tag}"));
        }
        if changed {
            self.touch();
        }
        (programs.into_iter().collect(), changed)
    }

    /// `program`'s view says the reader has seen everything it posted itself: those rows are read,
    /// and no row filed about a change. The tags it read.
    pub fn read_posted(&mut self, chain: &str, program: &str) -> Vec<String> {
        let Some(log) = self.chains.get_mut(chain) else {
            return Vec::new();
        };
        let unseen = |entry: &Entry| !entry.read || entry.waiting;
        let (tags, posted): (Vec<String>, Vec<u64>) = (log.rows.iter())
            .filter(|entry| entry.posted_by(program) && unseen(entry))
            .map(|entry| (entry.tag.clone(), entry.id))
            .unzip();
        log.rows.see_each(posted);
        for tag in &tags {
            log.until.remove(&format!("{program}/{tag}"));
        }
        if !tags.is_empty() {
            self.touch();
        }
        tags
    }

    /// A view on `chain` drew `shown`: its place there moves on, never back, and the rows of what was
    /// looked at are read. The banners of those, or none where neither changed.
    pub fn shown(&mut self, chain: &str, shown: &ReadPlace) -> Option<Banners> {
        self.hold(chain);
        let Center { chains, moves, .. } = self;
        let banners = chains.get_mut(chain)?.shown(shown, moves)?;
        self.touch();
        Some(banners)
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
            None => log.reads.places.keys().filter(ours).collect(),
            Some(after) => (log.moved_places.range((after + 1, String::new())..))
                .map(|(_, conversation)| conversation)
                .filter(ours)
                .collect(),
        };
        let places = (conversations.into_iter())
            .filter_map(|conversation| Some((conversation, log.reads.places.get(conversation)?)))
            .filter(|(_, place)| !place.is_unread())
            .map(|(conversation, place)| ReadPlace {
                unseen: Unseen::default(),
                ..place_of(conversation, place)
            })
            .collect();
        (places, self.moves)
    }

    pub fn follow_reads(&mut self, chain: &str, reader: u64) -> bool {
        if !self.log_of(chain).follow_record_of(reader) {
            return false;
        }
        self.moves += 1;
        let moves = self.moves;
        let log = self.log_of(chain);
        log.moved_at(moves);
        log.show_as_new_what_is_past_each_place();
        self.touch();
        self.flush_chain(chain);
        true
    }

    fn follows(&self, chain: &str, reader: u64) -> Option<(&Log, u64)> {
        let log = self.chains.get(chain)?;
        let follows = log.reads.follows()?;
        (follows.reader == reader).then_some((log, follows.taken))
    }

    pub fn reads_owed(&self, chain: &str, reader: u64, page: usize) -> Option<ReadsOwed> {
        let (log, taken) = self.follows(chain, reader)?;
        let owed = log
            .reads
            .owed()
            .filter_map(|subject| log.reads.mark(subject));
        let marks = owed.take(page).collect();
        Some(ReadsOwed { taken, marks })
    }

    pub fn still_owed(
        &self,
        chain: &str,
        reader: u64,
        marks: Vec<SealedMark>,
    ) -> Option<(u64, Vec<SealedMark>)> {
        let (log, taken) = self.follows(chain, reader)?;
        let stands = |sealed: &SealedMark| {
            let subject = Subject::of(&sealed.mark);
            log.reads.owes(&subject) && log.reads.mark(&subject).as_ref() == Some(&sealed.mark)
        };
        Some((taken, marks.into_iter().filter(stands).collect()))
    }

    pub fn recorded(&mut self, chain: &str, reader: u64, marks: &[ReadMark]) {
        if self.follows(chain, reader).is_none() {
            return;
        }
        self.log_of(chain).recorded(marks);
        self.touch();
        self.flush_chain(chain);
    }

    pub fn take_reads(&mut self, chain: &str, reader: u64, taken: &ReadsTaken) -> Option<Banners> {
        self.follows(chain, reader)?;
        let Center { chains, moves, .. } = self;
        let banners = chains.get_mut(chain)?.take_in(taken, moves);
        self.touch();
        self.flush_chain(chain);
        Some(banners)
    }

    pub fn alerts_seen(&self, chain: &str, page: usize) -> Vec<u64> {
        let log = self.chains.get(chain);
        log.map_or_else(Vec::new, |log| log.rows.alerts_seen(page))
    }

    pub fn alerts_told(&mut self, chain: &str, changes: &[u64]) {
        if let Some(log) = self.chains.get_mut(chain) {
            log.rows.alerts_told(changes);
        }
        self.flush_chain(chain);
    }

    #[cfg(test)]
    pub(in crate::runtime) fn alert_seen_for_test(&mut self, chain: &str, change: u64) {
        self.log_of(chain).rows.file_alert(change, change);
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

    /// Every row of `chain`'s and of the device's that concerns it read. The chain's it read.
    pub fn mark_all_read(&mut self, chain: &str) -> Vec<Arc<Entry>> {
        let log = self.chains.get_mut(chain);
        let read = log.map(Log::mark_all_read).unwrap_or_default();
        let unread = |entry: &&mut Arc<Entry>| !entry.read && entry.concerns(chain);
        for entry in self.device.iter_mut().filter(unread) {
            Arc::make_mut(entry).read = true;
        }
        self.moved_by_hand(chain, true);
        read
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
        let Some(log) = self.chains.get_mut(chain) else {
            return false;
        };
        let read = log.rows.read_item(program, item);
        let of_the_item = |row: &Entry| message_of(&row.link).is_none();
        let seen = log.rows.newest_change((program, item), of_the_item);
        if let (true, Some(seen)) = (read, seen) {
            log.read_here(&ReadMark::Item {
                program: program.to_owned(),
                item: item.to_owned(),
                seen,
                closed: 0,
            });
        }
        if read {
            self.touch();
            self.flush_chain(chain);
        }
        read
    }

    #[cfg(test)]
    pub(super) fn open_log(&mut self, network: &str, path: Option<PathBuf>) {
        self.bring_in(network, Log::of(network, path));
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
        *lock(&self.device_kept) = self.device.clone();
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
        self.in_turn(&name, move || save.land());
    }

    fn save_device(&self, path: PathBuf, entries: Vec<Arc<Entry>>) {
        let name = path.to_string_lossy().into_owned();
        let device_kept = self.device_kept.clone();
        self.in_turn(&name, move || async move {
            let before = std::mem::replace(&mut *lock(&device_kept), entries.clone());
            let landing = crate::disk::change(&path, move |bytes| {
                let mut kept: Vec<Arc<Entry>> = match bytes {
                    Some(bytes) => {
                        serde_json::from_slice(bytes).map_err(crate::disk::unreadable)?
                    }
                    None => Vec::new(),
                };
                merge_device(&mut kept, &before, &entries);
                Ok(Some(serde_json::to_vec(&kept)?))
            });
            let _ = landing.await;
        });
    }

    fn in_turn<F: Future<Output = ()> + 'static>(
        &self,
        name: &str,
        write: impl FnOnce() -> F + Send + 'static,
    ) {
        #[cfg(test)]
        let saves = self.saves.clone();
        crate::runtime::kernel::in_turn(name, move || async move {
            let _timed = crate::perf::time(crate::perf::Key::Shell, "io.notify_save");
            write().await;
            #[cfg(test)]
            saves.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        });
    }
}

/// What this instance changed in the device's rows since `before`, made in the rows `kept` now holds, each found by the
/// tag it stands under.
fn merge_device(kept: &mut Vec<Arc<Entry>>, before: &[Arc<Entry>], now: &[Arc<Entry>]) {
    let stands = |entry: &Entry| now.iter().any(|row| row.tag == entry.tag);
    let withdrawn: Vec<&str> = (before.iter())
        .filter(|row| !stands(row))
        .map(|row| row.tag.as_str())
        .collect();
    kept.retain(|row| !withdrawn.contains(&row.tag.as_str()));
    for row in now.iter().filter(|row| !before.contains(row)) {
        let mut row = row.clone();
        kept.retain(|other| other.tag != row.tag);
        let taken = kept.iter().any(|other| other.id == row.id);
        if taken {
            let id = kept.iter().map(|other| other.id).max().unwrap_or(row.id) + 1;
            Arc::make_mut(&mut row).id = id;
        }
        kept.push(row);
    }
    kept.sort_by_key(|row| row.at);
}

fn lock(kept: &Mutex<Vec<Arc<Entry>>>) -> MutexGuard<'_, Vec<Arc<Entry>>> {
    kept.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn opened(path: &Path) -> Option<Vec<Arc<Entry>>> {
    read_log(path)
        .inspect_err(|error| {
            tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "notification log unreadable, not saving over it");
        })
        .ok()
}

pub(super) fn read_log(path: &Path) -> std::io::Result<Vec<Arc<Entry>>> {
    crate::backend::read_or_set_aside(path, |bytes| serde_json::from_slice(bytes))
        .map(Option::unwrap_or_default)
}

pub(super) fn notifications_dir() -> PathBuf {
    crate::backend::dirs().config.join("notifications")
}
