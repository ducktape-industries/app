//! Desktop notices. VIEWS ASK, THE HOST DECIDES: a view hands the host a
//! notice (`notify.post`) and the host records
//! it in its notification centre (its chain's log, on this device) and decides
//! whether a banner reaches the screen:
//!
//! - the person's word on the view: none yet → logged, its newest few
//!   rows only, and the view's window asks them (the permission bar); a
//!   call still rings;
//!   Block → dropped, not even logged; Silent → logged only; Allow → on
//!   to the rest;
//! - banners off for the device (`desktop_notifications`) → logged only;
//!
//! A non-empty `tag` replaces the view's standing banner under it, and
//! folds the centre's rows under it into one with a count.
//!
//! A view that knows the reader has seen what it posted under a tag says so
//! (`notify.seen`): its own rows under the tag read, its standing banner
//! under it taken down. Another view's rows are never touched.
//!
//! A notice about a change to the reader's relations (`notify.told`, or `notify.change` from a view
//! that takes received for read) is taken only once attribution answers that change as the
//! reader's. An added one is filed under what the change
//! names, as conversations labels it (its program, or a message's conversation's program; its tag,
//! link and a reply's thread), with only its words from the view, and read already when the person
//! read it or its message, on any of their devices; one another device only received stays unread and
//! raises no banner. A withdrawn one reads away the rows filed from it under
//! whichever program. Those rows are no view's: `notify.seen` never reads them, and a view's
//! `notify.seen_all` reads only what that view posted itself.
//!
//! How far the person read is one record for all their devices, kept by the notifications role and
//! carried to and from here by the one notifier that follows what is owed (`kernel/reads.rs`). What
//! they do here (a message shown, an item in front, a notice opened, an item closed, all marked
//! read) is owed to it, and what another device told reads the same notices here
//! ([`center::Center::take_reads`]). A call declined, a notice taken back and one filed read as it
//! came are no reads of theirs, and are not told.
//!
//! A notice with an `until` is never raised past it, and its banner is
//! taken down at it by a timer of the host's ([`withdraw_at`]). A call
//! ([`NoticeKind::Call`]) is the OS's call banner (Answer opens its row as
//! a click does; Decline takes it down), whether it has an `until` or not:
//! one without rings until its program says it is over.
//!
//! A click on a banner opens its row, the way the centre's row does:
//! freedesktop's `ActionInvoked` on the banner's default action, and on
//! macOS the notification centre's delegate hearing the default action on a
//! banner that names its row (in its `userInfo`). A row of a network the
//! console does not show opens where the person's setting says
//! ([`Settings::other_network`], read as they click), and its banner has a
//! button for the other place ([`Notice::opens_in`]), which opens there
//! whatever the setting says by then.
//!
//! The host posts notices of its own: the self-update's "ready" and
//! "installed". What is a notice is decided by whoever owns it: the host
//! owns its update notices, as each program owns its own. They are no
//! view's, so no view's word; only the device's banners
//! switch decides the banner (the shell's `post_host`), and a click on it
//! opens Settings › Updates. Each gets a row in the centre
//! ([`center::Center::post_host`]), the program [`HOST`]'s: a row of the
//! device's own, not a chain's, so it shows beside every network's rows
//! and before any is. "ready" and "installed" stand under tags of their
//! own: under one, a newer notice takes the row's place (a newer release's
//! "ready"); "installed", and a "ready" withdrawn (the release dropped or
//! rolled back, or none staged as the app starts), take "ready"'s row out
//! ([`center::Center::withdraw_host`]) and leave "installed"'s. A click on
//! the row opens Settings › Updates, as the banner's does.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use super::kernel::{Reads, in_order, spawn_reads, spawn_reply};
use super::wire::methods::{self, Capability, Delivery, Method as _, Notification, refusal};
use super::wire::{self, Error};
use super::{Intent, Props, View};

mod alerts;
mod center;
mod chain_log;
mod reads;
mod settings;
#[cfg(test)]
mod tests;

pub use center::{
    CenterHandle, EntriesRev, Entry, HOST, Notice, NoticeAnswer, NoticeKind, UnreadItem, center,
    wall,
};
#[cfg(feature = "ui")]
pub(crate) use center::{FOUNDER_KEY, NODE_KEY, ONLY_KEY};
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
    let answers_without_a_link = !post.answers.is_empty() && post.link.is_empty();
    if answers_without_a_link {
        return Err("a notice offering answers has the link they are answered at");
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
        (Capability::Notify, "change") => change(view, id, payload),
        (Capability::Notify, "told") => told(view, id, payload),
        (Capability::Notify, "seen_all") => seen_all(view, id, payload),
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
    let posting = Posting::of(view);
    let settings = Settings::kept();
    let parts = (view.program, view.listing.name.as_str());
    let about = center::About::default();
    let Some((posted, raised)) = deliver(&posting, center, &settings, parts, post, about) else {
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
        in_order(&queue_of(program), move || {
            let click = entry.map(|row| Click::Row {
                chain: notice.chain.clone(),
                row,
                opens_in: None,
            });
            let _ = tell.send(banners().post(&notice, click));
        });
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
    let group = chain_log::program_of(conversation);
    let group = group.map(|program| (program, conversation.to_owned()));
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

const NOT_THE_READERS: &str = "the change is not one to the reader";

const NO_CHANGE: &str = "attribution did not answer its Change query with a change";

const NAMED_BY_THE_HOST: &str = "a change's notice leaves its tag and link to the host";

const NOT_NAMED: &str = "conversations names nothing the change is about";

const UNREAD: &str = "conversations answered what its reply does not read as";

fn change(view: &mut View, id: u64, payload: &[u8]) {
    match wire::decode_asked::<methods::NoticeOfChange>(payload) {
        Ok(change) => file(
            view,
            id,
            methods::NoticeTold {
                seq: change.seq,
                news: match change.fresh {
                    true => methods::NoticeNews::New,
                    false => methods::NoticeNews::Past,
                },
                notice: change.notice,
                item: change.item,
                title: change.title,
            },
        ),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn told(view: &mut View, id: u64, payload: &[u8]) {
    match methods::NotifyTold::decode_request(payload) {
        Ok(told) => file(view, id, told),
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

fn file(view: &mut View, id: u64, told: methods::NoticeTold) {
    let methods::NoticeTold {
        seq,
        news,
        notice,
        item,
        title,
    } = told;
    if !notice.tag.is_empty() || !notice.link.is_empty() {
        return view.refuse(id, refusal::MALFORMED_REQUEST, NAMED_BY_THE_HOST);
    }
    let Some((reader, chain)) = reader_of(view) else {
        return view.refuse(id, refusal::NO_READER, NO_READER);
    };
    let posting = Posting::of(view);
    let center = center().clone();
    let settings = Settings::kept();
    let name = view.listing.name.clone();
    let redraw = redraw_of(view);
    let stage = "host_call.notify.told";
    spawn_reads(view, id, stage, move |reads| {
        Box::pin(async move {
            let change = reader_change(&reads, seq, reader).await?;
            let object = &change.source.object;
            let reaction = conversations::attributed::REACTION;
            let reacted = change.reason == attribution::Reason::Defined(reaction.into());
            let tag = format!("{}/{}", object.kind(), object.id());
            let stale = || Error::new(refusal::STALE_CONNECTION, STALE);
            let posted = match change.kind {
                attribution::Kind::Added | attribution::Kind::TransferredIn { .. } => {
                    let named = named(&reads, &chain, &change.source).await?;
                    let notice = Notification {
                        tag,
                        link: named.link,
                        ..notice
                    };
                    let notice = checked(notice)
                        .map_err(|error| Error::new(refusal::MALFORMED_REQUEST, error))?;
                    let about = center::About {
                        item,
                        title,
                        thread: named.thread,
                        change: Some(seq),
                        read: news == methods::NoticeNews::Past || reacted,
                        heard: news == methods::NoticeNews::Received,
                        ..center::About::default()
                    };
                    let parts = (named.program.as_str(), name.as_str());
                    let delivering = deliver(&posting, &center, &settings, parts, notice, about);
                    let (posted, raised) = delivering.ok_or_else(stale)?;
                    redraw();
                    delivered(posted, raised).await
                }
                attribution::Kind::Withdrawn | attribution::Kind::TransferredOut { .. } => {
                    if withdrawn(&posting, &center, &tag).ok_or_else(stale)? {
                        redraw();
                    }
                    Delivery::Logged
                }
            };
            center.lock().flush();
            Ok(wire::encode(&posted))
        })
    });
}

async fn reader_change(reads: &Reads, seq: u64, reader: u64) -> Result<attribution::Change, Error> {
    let asked = abi::encode(&attribution::Query::Change { seq });
    let answered = reads.read(attribution::PROGRAM, asked).await?;
    match abi::decode::<attribution::Reply>(&answered) {
        Ok(attribution::Reply::Change(Some(change))) if change.recipient == reader => Ok(change),
        Ok(attribution::Reply::Change(_)) => {
            Err(Error::new(refusal::MALFORMED_REQUEST, NOT_THE_READERS))
        }
        _ => Err(Error::new(refusal::NODE_FAILED, NO_CHANGE)),
    }
}

/// What a change is filed under, as conversations labels its source: the program (a message's
/// conversation's), the link, and a reply's thread.
struct Named {
    program: String,
    link: String,
    thread: Option<u64>,
}

async fn named(reads: &Reads, chain: &str, source: &attribution::Source) -> Result<Named, Error> {
    let not_named = || Error::new(refusal::MALFORMED_REQUEST, NOT_NAMED);
    let unread = || Error::new(refusal::NODE_FAILED, UNREAD);
    let program = source.program.to_string();
    let object = &source.object;
    let a_message =
        program == conversations::PROGRAM && object.kind() == conversations::attributed::MESSAGE;
    let label = async {
        let resource = conversations::Resource::new(&program, object.kind(), object.id());
        let asked = abi::encode(&conversations::Query::Label { resource });
        let answered = reads.read(conversations::PROGRAM, asked).await?;
        match abi::decode::<conversations::Reply>(&answered) {
            Ok(conversations::Reply::Label(Some(label))) => Ok(label),
            Ok(_) => Err(not_named()),
            Err(_) => Err(unread()),
        }
    };
    let thread = async {
        if !a_message {
            return Ok(None);
        }
        let message_id = object.id().to_owned();
        let asked = abi::encode(&conversations::Query::MessageById { message_id });
        let answered = reads.read(conversations::PROGRAM, asked).await?;
        match abi::decode::<conversations::Reply>(&answered) {
            Ok(conversations::Reply::Message(row)) => Ok(row.and_then(|row| row.thread)),
            _ => Err(unread()),
        }
    };
    let (label, thread) = futures::try_join!(label, thread)?;
    let path: Vec<&str> = label.path.iter().map(String::as_str).collect();
    let link = ducklink::mint(chain, &program, &path).ok_or_else(not_named)?;
    let program = match a_message {
        true => {
            let (at, _) = conversations::link::of(&path).ok_or_else(not_named)?;
            at.resource.program
        }
        false => program,
    };
    Ok(Named {
        program,
        link,
        thread,
    })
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

fn redraw_of(view: &View) -> impl Fn() + rt::MaybeSend + 'static {
    let program = view.program;
    let network = super::roster::of_chain(&view.connection.chain);
    move || {
        if let Some(network) = &network {
            network.said(program, Intent::Notified);
        }
    }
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
/// sound (the Mac and iPhone apps' resources, Android's `res/raw`, a file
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

/// What a row of `chain`'s log opens: the host's update notice Settings ›
/// Updates, its notices of an only key the making of another and of a
/// node's key the saving of a copy, its other rows nothing; a view's row
/// its link (or its view's seat) on that chain's network.
pub fn row_opens(chain: String, entry: Entry, opens_in: Option<OpensIn>) -> Option<Opened> {
    if let Some(chain) = entry.opens_recovery_key() {
        let chain = chain.to_owned();
        return Some(Opened::RecoveryKey { chain, opens_in });
    }
    if let Some((network, key)) = entry.opens_node_key() {
        let (network, key) = (network.to_owned(), key.to_owned());
        return Some(Opened::NodeKey { network, key });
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
/// runs the program.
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
