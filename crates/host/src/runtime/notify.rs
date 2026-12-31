//! Notices: what a view asks the host to tell the person, and the host's own, each filed in the
//! device's notice centre and, where the person lets it, raised as a banner whose click opens its
//! row. Who decides what is in `ARCHITECTURE.md`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::kernel::{in_order, spawn_reply};
use super::wire::methods::{self, Capability, Delivery, Method as _, Notification, refusal};
use super::{Intent, Props, View, slot, wire};
use crate::contract::Lending;

mod alerts;
mod center;
mod chain_log;
mod held;
mod reads;
mod settings;
#[cfg(test)]
mod tests;

#[cfg(any(test, feature = "test-support"))]
pub use center::{About, Center};
pub use center::{
    CenterHandle, EntriesRev, Entry, HOST, Notice, NoticeKind, UNASKED, UnreadItem, UnreadTalk,
    center, wall,
};
#[cfg(feature = "ui")]
pub(crate) use center::{FOUNDER_KEY, NODE_KEY, ONLY_KEY};
pub use held::{menu_of, seat_list, unseat_list};
pub(super) use held::{picks, tells};
pub use settings::{
    OpensIn, Permission, Settings, carry_permissions, not_now, save_banners, save_in_front,
    save_other_network, set_permission,
};

pub fn pause(until: u64) {
    settings::save_pause(until);
    paused(until);
}

pub fn restore_pause() -> u64 {
    let until = settings::saved_pause();
    paused(until);
    until
}

fn paused(until: u64) {
    center().lock().paused_until = until;
}

/// A notice with words, and links that are `duck://` links or nothing.
fn checked(post: Notification) -> Result<Notification, &'static str> {
    if post.title.is_empty() && post.body.is_empty() {
        return Err("a notice carries neither a title nor a body");
    }
    if !post.link.is_empty() && !post.link.starts_with("duck://") {
        return Err("a notice's link is a duck:// link");
    }
    if !post.end_link.is_empty() && !post.end_link.starts_with("duck://") {
        return Err("a call's end link is a duck:// link");
    }
    Ok(post)
}

pub(super) fn answer(
    view: &mut View,
    capability: Capability,
    operation: &str,
    id: u64,
    payload: &[u8],
) -> bool {
    match (capability, operation) {
        (Capability::Notify, "post") => post(view, center(), id, payload),
        (Capability::Notify, "seen") => seen(view, id, payload),
        (Capability::Notify, "filed") if slot::finds(view) => filed(view, id, payload),
        (Capability::Notify, "unfiled") if slot::finds(view) => unfiled(view, id, payload),
        (Capability::Notify, "unseal") if slot::finds(view) => {
            let Some(lending) = crate::contract::os().lending() else {
                return false;
            };
            unseal(view, lending, id, payload);
        }
        (Capability::Notify, "told") if slot::finds(view) => {
            told(view, id, methods::NotifyTold::decode_request(payload))
        }
        (Capability::Notify, "change") if slot::finds(view) => told(view, id, told_before(payload)),
        (Capability::Notify, "seen_all") => seen_all(view, id, payload),
        (Capability::Notify, "held") if held::tells(view) => held::follow(view, id, payload),
        (Capability::Notify, "open") if held::tells(view) => held::open(view, id, payload),
        (Capability::Notify, "read") if held::tells(view) => held::read(view, id, payload),
        (Capability::Notify, "clear") if held::tells(view) => held::clear(view, id, payload),
        (Capability::Notify, "menu") if held::picks(view) => held::pick(view, id, payload),
        _ => return false,
    }
    true
}

/// Whether `view`'s notices are too late: it is of an older connection of
/// its network.
pub(super) fn stale(view: &View) -> bool {
    Posting::of(view).too_late()
}

struct Posting {
    stale: bool,
    chain: String,
}

impl Posting {
    fn of(view: &View) -> Self {
        Self {
            stale: view.connection.stale(),
            chain: view.connection.chain.clone(),
        }
    }

    fn too_late(&self) -> bool {
        self.stale
    }
}

pub(super) const STALE: &str = "view belongs to an older connection of its network";

/// `notify.post` into `center`, in its
/// chain's log: judged by the settings as last read ([`Settings::kept`]),
/// not a prefs read per post; the log is written at
/// the end of the redraw ([`center::Center::flush`]). Refused for a view of
/// an older connection.
fn post(view: &mut View, center: &CenterHandle, id: u64, payload: &[u8]) {
    let decoded = wire::decode_asked::<Notification>(payload);
    let post = match decoded.and_then(|post| checked(post).map_err(str::to_owned)) {
        Ok(post) => post,
        Err(error) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, error);
            return;
        }
    };
    file_in(
        view,
        center,
        id,
        view.program,
        post,
        center::About::default(),
    );
}

fn file(view: &mut View, id: u64, program: &str, notice: Notification, about: center::About) {
    file_in(view, center(), id, program, notice, about);
}

fn file_in(
    view: &mut View,
    center: &CenterHandle,
    id: u64,
    program: &str,
    notice: Notification,
    about: center::About,
) {
    let posting = Posting::of(view);
    let settings = Settings::kept();
    let name = view.listing.name.english();
    let parts = (program, name.as_str());
    let Some((posted, raised)) = deliver(&posting, center, &settings, parts, notice, about) else {
        return view.refuse(id, refusal::STALE_CONNECTION, STALE);
    };
    view.intents.push(Intent::Notified);
    spawn_reply(view, id, async move {
        Ok(wire::encode(&delivered(posted, raised).await))
    });
}

type Raised = Option<tokio::sync::oneshot::Receiver<bool>>;

fn deliver(
    posting: &Posting,
    center: &CenterHandle,
    settings: &Settings,
    (program, view): (&str, &str),
    post: Notification,
    about: center::About,
) -> Option<(Delivery, Raised)> {
    let (posted, banner, entry) = {
        let mut center = center.lock();
        if posting.too_late() {
            return None;
        }
        let chain = &posting.chain;
        let (posted, banner) =
            center.post_about(chain, settings, program, view, post, about, wall());
        let entry = (posted == Delivery::Banner)
            .then(|| center.logged(chain))
            .flatten();
        (posted, banner, entry)
    };
    let raised = banner.map(|notice| {
        if notice.until != 0 {
            withdraw_at(
                center.clone(),
                program.to_owned(),
                (notice.chain.clone(), notice.tag.clone()),
                notice.until,
            );
        }
        let (tell, told) = tokio::sync::oneshot::channel();
        let queue = queue_of(program);
        let click = entry.map(|row| Click::Row {
            chain: notice.chain.clone(),
            row,
            opens_in: None,
        });
        match banners().read_first(&notice) {
            None => in_order(&queue, move || {
                let _ = tell.send(banners().post(&notice, click));
            }),
            Some(read) => {
                let center = center.clone();
                drop(rt::task::spawn(async move {
                    let raise = read.await;
                    in_order(&queue, move || {
                        let tells = |row| center.lock().still_tells(row, &notice, wall());
                        let _ = tell.send(entry.is_some_and(tells) && raise(&notice, click));
                    });
                }));
            }
        }
        told
    });
    Some((posted, raised))
}

async fn delivered(posted: Delivery, raised: Raised) -> Delivery {
    let raised = match raised {
        None => false,
        Some(told) => told.await.unwrap_or(false),
    };
    match posted {
        Delivery::Banner if !raised => Delivery::Logged,
        posted => posted,
    }
}

/// `notify.seen`: the view's rows under the tag read, and its standing
/// banner under it down, queued behind the banners it already raised.
/// Refused for a view of an older connection.
fn seen(view: &mut View, id: u64, payload: &[u8]) {
    let tag = match wire::decode_asked::<String>(payload) {
        Ok(tag) => tag,
        Err(error) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, error);
            return;
        }
    };
    let Some(read) = taken_down(&Posting::of(view), view.program, &tag) else {
        return view.refuse(id, refusal::STALE_CONNECTION, STALE);
    };
    if read {
        view.intents.push(Intent::Notified);
    }
    view.done(id);
}

fn taken_down(posting: &Posting, program: &str, tag: &str) -> Option<bool> {
    let read = {
        let mut center = center().lock();
        (!posting.too_late()).then(|| center.read_tag(&posting.chain, program, tag))?
    };
    take_down(posting, [(program.to_owned(), tag.to_owned())]);
    Some(read)
}

/// The banners under each program's tag down: the OS is asked once of a program's, however many
/// they are.
fn take_down(posting: &Posting, under: impl IntoIterator<Item = (String, String)>) {
    let mut tags_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (program, tag) in under.into_iter().filter(|(_, tag)| !tag.is_empty()) {
        let banner = format!("{program}/{tag}");
        tags_of.entry(program).or_default().push(banner);
    }
    for (program, tags) in tags_of {
        let chain = posting.chain.clone();
        in_order(&queue_of(&program), move || {
            banners().withdraw(&chain, &tags)
        });
    }
}

pub(super) fn conversation_read(view: &View, conversation: &str, banners: chain_log::Banners) {
    let has_unread = center()
        .lock()
        .has_unread_of(&view.connection.chain, conversation);
    let program = chain_log::program_of(conversation).filter(|_| !has_unread);
    let group = program.map(|program| (program, conversation.to_owned()));
    take_down(&Posting::of(view), banners.into_iter().chain(group));
}

pub(super) fn session_moved(chain: &str, session: &Props) {
    let Some((reader, _)) = reader_in(session).filter(|(_, on)| on == chain) else {
        return;
    };
    let another = {
        let mut center = center().lock();
        center.holds(chain) && center.follow_reads(chain, reader)
    };
    if another {
        super::kernel::reads::places_moved(chain);
    }
}

pub(super) fn reads_taken(view: &mut View, reader: u64, taken: &methods::ReadsTaken) -> Option<()> {
    let posting = Posting::of(view);
    let banners = (center().lock()).take_reads(&posting.chain, reader, taken)?;
    take_down(&posting, banners);
    view.intents.push(Intent::Notified);
    Some(())
}

/// `slot.close` of `program`'s `item`: its notices read and their banners down.
pub(super) fn item_closed(view: &mut View, program: &str, item: &str) {
    let posting = Posting::of(view);
    let taken = {
        let mut center = center().lock();
        (!posting.too_late()).then(|| center.read_all_of(&posting.chain, program, item))
    };
    let taken = taken.unwrap_or_default();
    if !taken.is_empty() {
        view.intents.push(Intent::Notified);
    }
    take_down(&posting, taken);
}

/// `notify.seen_all`: every row the view's program posted itself read, and their banners down.
fn seen_all(view: &mut View, id: u64, payload: &[u8]) {
    if let Err(error) = wire::decode_asked::<()>(payload) {
        return view.refuse(id, refusal::MALFORMED_REQUEST, error);
    }
    let posting = Posting::of(view);
    let tags = {
        let mut center = center().lock();
        (!posting.too_late()).then(|| center.read_posted(&posting.chain, view.program))
    };
    let Some(tags) = tags else {
        return view.refuse(id, refusal::STALE_CONNECTION, STALE);
    };
    if !tags.is_empty() {
        view.intents.push(Intent::Notified);
    }
    let program = view.program;
    take_down(
        &posting,
        tags.into_iter().map(|tag| (program.to_owned(), tag)),
    );
    view.done(id);
}

fn withdrawn(posting: &Posting, center: &CenterHandle, tag: &str) -> Option<bool> {
    let (programs, read) = {
        let mut center = center.lock();
        (!posting.too_late()).then(|| center.read_change(&posting.chain, tag))?
    };
    let under = programs
        .into_iter()
        .map(|program| (program, tag.to_owned()));
    take_down(posting, under);
    Some(read)
}

pub(super) const NO_READER: &str = "the session names no account the change could be to";

/// `notify.filed`: a notice of a change, in words its sender finished, under the program it names. From
/// the notifier of the program in the network's `sidebar` role alone, since it may name any, and since
/// the change's number is taken at its word: how far the person has read goes by it.
fn filed(view: &mut View, id: u64, payload: &[u8]) {
    let filed = methods::NotifyFiled::decode_request(payload);
    let filed = filed.and_then(|filed| {
        let notice = checked(filed.notice).map_err(str::to_owned)?;
        Ok(methods::FiledNotice { notice, ..filed })
    });
    let filed = match filed {
        Ok(filed) => filed,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if reader_of(view).is_none_or(|(reader, _)| reader != filed.account) {
        return view.refuse(id, refusal::NO_READER, NO_READER);
    }
    let about = center::About {
        item: filed.item,
        title: filed.title,
        thread: filed.thread,
        at: filed.at.and_then(|at| i64::try_from(at).ok()),
        ..change(filed.seq, filed.news)
    };
    file(view, id, &filed.program, filed.notice, about);
}

fn unfiled(view: &mut View, id: u64, payload: &[u8]) {
    let unfiled = match methods::NotifyUnfiled::decode_request(payload) {
        Ok(unfiled) => unfiled,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if reader_of(view).is_none_or(|(reader, _)| reader != unfiled.account) {
        return view.refuse(id, refusal::NO_READER, NO_READER);
    }
    match withdrawn(&Posting::of(view), center(), &unfiled.tag) {
        None => view.refuse(id, refusal::STALE_CONNECTION, STALE),
        Some(read) => {
            if read {
                view.intents.push(Intent::Notified);
            }
            view.done(id);
        }
    }
}

/// `notify.unseal`: what a notice says sealed, in words, to the notifier that finishes them all.
fn unseal(view: &mut View, lending: &dyn Lending, id: u64, payload: &[u8]) {
    let said = match methods::NotifyUnseal::decode_request(payload) {
        Ok(said) => said,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if reader_of(view).is_none_or(|(reader, _)| reader != said.account) {
        return view.refuse(id, refusal::NO_READER, NO_READER);
    }
    let opened = lending.open(view.connection.chain.clone(), said);
    spawn_reply(view, id, async move {
        Ok(methods::NotifyUnseal::encode_reply(&opened.await))
    });
}

/// `notify.told` and `notify.change`, as the same notifier from before `notify.filed` tells a change: its
/// words alone, under its own program, since what they are about stands nowhere in them. One taken
/// back comes with no words, and the row it is of stays until read.
fn told(view: &mut View, id: u64, told: Result<methods::NoticeTold, String>) {
    let told = match told {
        Ok(told) => told,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    if reader_of(view).is_none() {
        return view.refuse(id, refusal::NO_READER, NO_READER);
    }
    let words = Notification {
        tag: String::new(),
        link: String::new(),
        ..told.notice
    };
    match checked(words) {
        Ok(words) => file(view, id, view.program, words, change(told.seq, told.news)),
        Err(_) => view.reply(id, Ok(wire::encode(&Delivery::Logged))),
    }
}

fn told_before(payload: &[u8]) -> Result<methods::NoticeTold, String> {
    let change = wire::decode_asked::<methods::NoticeOfChange>(payload)?;
    Ok(methods::NoticeTold {
        seq: change.seq,
        news: match change.fresh {
            true => methods::NoticeNews::New,
            false => methods::NoticeNews::Past,
        },
        notice: change.notice,
        item: change.item,
        title: change.title,
    })
}

fn change(seq: u64, news: methods::NoticeNews) -> center::About {
    center::About {
        change: Some(seq),
        read: news == methods::NoticeNews::Past,
        heard: news == methods::NoticeNews::Received,
        ..center::About::default()
    }
}

pub(super) fn reader_of(view: &View) -> Option<(u64, String)> {
    let network = super::roster::of_chain(&view.connection.chain)?;
    let session = network.props.borrow().clone()?;
    reader_in(&session)
}

fn reader_in(props: &Props) -> Option<(u64, String)> {
    let session = props.session();
    Some((session.account?, session.chain_id.clone()))
}

/// The person declined the call raised under `tag` on `chain`'s banner:
/// that chain's log lets its program ring again
/// ([`center::Center::declined`]). From the OS's own thread.
pub fn declined(chain: &str, tag: &str) {
    center().lock().declined(chain, tag);
}

/// The banner raised under `tag` on `chain` taken down at `until` (Unix
/// seconds), queued behind `program`'s other banners, unless a later one stands there
/// by then or it was taken down already ([`Center::ring_over`]), asked of
/// `center`, the one posted into. A banner with no tag has nothing to take
/// it down by: it stays.
pub(super) fn withdraw_at(
    center: CenterHandle,
    program: impl Into<String>,
    (chain, tag): (String, String),
    until: u64,
) -> rt::task::Task {
    let program: String = program.into();
    rt::task::spawn(async move {
        // an `until` past any time the clock can name: no timer (adding it
        // would panic, and a phone's panic aborts the app)
        let Some(at) = rt::time::UNIX_EPOCH.checked_add(std::time::Duration::from_secs(until))
        else {
            return;
        };
        if let Ok(left) = at.duration_since(rt::time::SystemTime::now()) {
            rt::time::sleep(left).await;
        }
        let over = || center.lock().ring_over(&chain, &tag, until);
        if !tag.is_empty() && over() {
            in_order(&queue_of(&program), move || {
                banners().withdraw(&chain, &[tag])
            });
        }
    })
}

/// The sound an ordinary notice plays, by its file's name (a call keeps
/// the ring its OS gives it): `assets/sounds/quack.wav`, which `quack.py`
/// beside it makes. Each app carries it where its OS finds a notice's
/// sound (the Mac and iPhone apps' resources, a file
/// the Linux app keeps for its notification daemon), and the alerts pushed
/// to an iPhone name it.
pub const SOUND: &str = "quack.wav";

/// What a click on a banner opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    /// A centre row, as if picked in the centre: `row` of `chain`'s log,
    /// in the place the pressed button named; none for the banner itself,
    /// which the person's setting decides.
    Row {
        chain: String,
        row: u64,
        opens_in: Option<OpensIn>,
    },
    /// Settings › Updates: the host's own update notice.
    Updates,
    /// A pushed notice's own `duck://` link: a browser's push, whose row is no centre's here.
    Link(String),
}

impl Click {
    /// This click, made on the banner's button that names `place`.
    pub fn opened_in(self, place: OpensIn) -> Self {
        match self {
            Self::Row { chain, row, .. } => Self::Row {
                chain,
                row,
                opens_in: Some(place),
            },
            opens_nowhere_else => opens_nowhere_else,
        }
    }
}

/// What a click asks the shell to open.
pub enum Opened {
    /// A `duck://` link, for `Windows::open_in`: on `chain`'s network when
    /// the click names one, else on the one in front; where `opens_in`
    /// names, else where the person's setting says.
    Link {
        chain: Option<String>,
        link: String,
        opens_in: Option<OpensIn>,
    },
    /// Settings › Updates.
    Updates,
    /// The making of a recovery key for this device's account on `chain`,
    /// that network shown where a link's is.
    RecoveryKey {
        chain: String,
        opens_in: Option<OpensIn>,
    },
    NodeKey {
        network: String,
        key: std::path::PathBuf,
    },
    /// The device's own question whether notices show, asked by `push::Registrar::allow` within the press.
    WhetherNoticesShow,
}

/// What opens what a banner click names: the shell's `Boot::open`, which
/// `start` installs ([`on_open`]) so this layer never calls up into it.
static OPEN: OnceLock<fn(Opened, Option<String>)> = OnceLock::new();

/// `Boot::open` installed: how what a banner click opens reaches the
/// shell's windows. The first one stays.
pub(crate) fn on_open(open: fn(Opened, Option<String>)) {
    let _ = OPEN.set(open);
}

/// A banner clicked: `start`'s drain calls this for each
/// `Signal::BannerClick` the shell's `Banners` impl sends through
/// `Inbound`. A row opens as if picked in the centre — read now, and its
/// `duck://` link opened (the view's seat, when it carried none), on its
/// chain's network.
pub(crate) fn clicked(click: Click, activation: Option<String>) {
    tracing::info!(target: "ducktape::app", ?click, "a banner was clicked");
    let Some(opened) = opened(click) else {
        tracing::info!(target: "ducktape::app", reason = "opens_nothing", "a clicked banner's row is gone or opens nothing");
        return;
    };
    if let Opened::Link { link, .. } = &opened {
        tracing::info!(target: "ducktape::app", %link, "a clicked banner opens its link");
    }
    match OPEN.get() {
        Some(open) => open(opened, activation),
        None => {
            tracing::error!(target: "ducktape::app", reason = "no_link_opener", "a banner's link could not be opened")
        }
    }
}

/// What `click` opens: a row of its chain's log read now ([`row_opens`]);
/// none for a row gone.
pub fn opened(click: Click) -> Option<Opened> {
    match click {
        Click::Row {
            chain,
            row,
            opens_in,
        } => {
            let entry = center().lock().open(&chain, row)?;
            row_opens(chain, entry, opens_in)
        }
        Click::Updates => Some(Opened::Updates),
        Click::Link(link) => Some(Opened::Link {
            chain: None,
            link,
            opens_in: None,
        }),
    }
}

pub fn row_opens(chain: String, entry: Entry, opens_in: Option<OpensIn>) -> Option<Opened> {
    if let Some(chain) = entry.opens_recovery_key() {
        let chain = chain.to_owned();
        return Some(Opened::RecoveryKey { chain, opens_in });
    }
    if let Some((network, key)) = entry.opens_node_key() {
        let (network, key) = (network.to_owned(), key.to_owned());
        return Some(Opened::NodeKey { network, key });
    }
    if entry.opens_the_question_whether_notices_show() {
        return Some(Opened::WhetherNoticesShow);
    }
    match (entry.opens_updates(), entry.host()) {
        (true, _) => Some(Opened::Updates),
        (false, true) => None,
        (false, false) => {
            let link = match entry.link.is_empty() {
                true => to_the_program(&chain, &entry.program),
                false => entry.link,
            };
            let chain = Some(chain).filter(|chain| !chain.is_empty());
            Some(Opened::Link {
                chain,
                link,
                opens_in,
            })
        }
    }
}

fn to_the_program(chain: &str, program: &str) -> String {
    ducklink::mint(chain, program, &[])
        .unwrap_or_else(|| format!("duck://{}", super::roster::named(program)))
}

/// The shell's banners (`OsServices::banners`).
fn banners() -> &'static dyn crate::contract::Banners {
    crate::contract::os().banners()
}

/// The queue a program's banners run through in order, so a later banner
/// under a tag never lands before the one it replaces, whichever network
/// runs the program. The OS alone is asked in it: what a banner reads first
/// ([`Banners::read_first`](crate::contract::Banners::read_first)) is read
/// before it is queued.
fn queue_of(program: &str) -> String {
    format!("{program}@banners")
}

/// A banner request's identifier, new across processes and not only within
/// one: macOS replaces a delivered banner when a new request carries its
/// identifier, so one that restarts with every process takes down, unseen,
/// a banner an earlier process left standing. This process's token, then a
/// count within it. For a shell's `Banners` impl whose OS keys banners by
/// such an identifier.
pub fn request_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static PROCESS: OnceLock<String> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let process =
        PROCESS.get_or_init(|| process_token(rt::process::id(), rt::time::SystemTime::now()));
    format!(
        "ducktape-{process}-{}",
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// A process told apart from every other: its pid and when it started (a
/// pid alone is reused).
fn process_token(pid: u32, started: rt::time::SystemTime) -> String {
    let nanos = started
        .duration_since(rt::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!("{pid:x}-{nanos:x}")
}
