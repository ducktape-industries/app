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
//! - the view is the window the person is looking at → logged only, unless
//!   they asked to see banners in front too.
//!
//! A non-empty `tag` replaces the view's standing banner under it, and
//! folds the centre's rows under it into one with a count.
//!
//! A view that knows the reader has seen what it posted under a tag says so
//! (`notify.seen`): its own rows under the tag read, its standing banner
//! under it taken down. Another view's rows are never touched.
//!
//! A notice about a change to the reader's relations (`notify.change`) is taken only once
//! attribution answers that change as the reader's. An added one is filed under what the change
//! names, as conversations labels it (its program, or a message's conversation's program; its tag,
//! link and a reply's thread), with only its words from the view, and read already when the person
//! heard of it or read its message; a withdrawn one reads away the rows filed from it under
//! whichever program. Those rows are no view's: `notify.seen` never reads them, and a view's
//! `notify.seen_all` reads only what that view posted itself.
//!
//! A notice the push server carried here marked to open on this device is
//! worded by its program's notifier here before it is raised
//! (`notify.opening`, `notify.opened`); with none here, it is raised as it
//! came.
//!
//! A notice with an `until` is never raised past it, and its banner is
//! taken down at it by a timer of the host's ([`withdraw_at`]). A call
//! ([`NoticeKind::Call`]) is the OS's call banner (Answer opens its row as
//! a click does; Decline takes it down).
//!
//! A click on a banner opens its row, the way the centre's row does:
//! freedesktop's `ActionInvoked` on the banner's default action, and on
//! macOS the notification centre's delegate hearing the default action on a
//! banner that names its row (in its `userInfo`).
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

use std::sync::{Arc, OnceLock};

use super::kernel::{Reads, in_order, spawn_reads, spawn_reply};
use super::notifier::Recipient;
use super::wire::Error;
use super::wire::methods::{self, Capability, Delivery, Notification, refusal};
use super::{Intent, View};

#[cfg(all(feature = "sockets", not(feature = "browser")))]
pub mod attend;
mod center;
mod chain_log;
#[cfg(all(feature = "sockets", not(feature = "browser")))]
mod opening;
mod settings;
#[cfg(test)]
mod tests;

pub use center::{
    CenterHandle, Entry, HOST, Notice, NoticeAnswer, NoticeKind, UnreadItem, center, wall,
};
pub use settings::{
    Permission, Settings, carry_permissions, not_now, save_banners, save_in_front, set_permission,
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
    #[cfg(all(feature = "sockets", not(feature = "browser")))]
    attend::paused(until);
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
        (Capability::Notify, "post") => {
            let center = view.center().clone();
            post(view, &center, id, payload, Posted::Plain)
        }
        (Capability::Notify, "about") => {
            let center = view.center().clone();
            post(view, &center, id, payload, Posted::About)
        }
        (Capability::Notify, "sealed") => {
            let center = view.center().clone();
            post(view, &center, id, payload, Posted::Sealed)
        }
        (Capability::Notify, "seen") => seen(view, id, payload),
        (Capability::Notify, "change") => change(view, id, payload),
        (Capability::Notify, "seen_all") => seen_all(view, id, payload),
        #[cfg(all(feature = "sockets", not(feature = "browser")))]
        (Capability::Notify, "opening") => opening::opening(view, id),
        #[cfg(all(feature = "sockets", not(feature = "browser")))]
        (Capability::Notify, "opened") => opening::opened(view, id, payload),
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
    recipient: Option<Arc<Recipient>>,
    chain: String,
}

impl Posting {
    fn of(view: &View) -> Self {
        Self {
            stale: view.connection.stale(),
            recipient: view.recipient.clone(),
            chain: view.connection.chain.clone(),
        }
    }

    fn too_late(&self) -> bool {
        self.stale
    }
}

pub(super) const STALE: &str = "view belongs to an older connection of its network";

/// Which kind posted a notice: `notify.post`, or `notify.about` naming its item.
#[derive(Clone, Copy)]
enum Posted {
    /// `notify.post`.
    Plain,
    /// `notify.about`.
    About,
    /// `notify.sealed`: `notify.about` of a notice whose words open on the device.
    Sealed,
}

/// `notify.post` into `center` (the view's, [`View::center`]), in its
/// chain's log: judged by the settings as last read ([`Settings::kept`]),
/// not a prefs read per post, or by its recipient's; the log is written at
/// the end of the redraw ([`center::Center::flush`]). Refused for a view of
/// an older connection.
fn post(view: &mut View, center: &CenterHandle, id: u64, payload: &[u8], posted: Posted) {
    let decoded = match posted {
        Posted::Plain => {
            methods::decode::<Notification>(payload).map(|post| (post, center::About::default()))
        }
        Posted::About | Posted::Sealed => {
            methods::decode::<methods::NoticeAbout>(payload).map(|about| {
                let item = center::About {
                    item: about.item,
                    title: about.title,
                    opens_on_device: matches!(posted, Posted::Sealed),
                    ..center::About::default()
                };
                (about.notice, item)
            })
        }
    };
    let post = decoded.and_then(|(post, about)| {
        checked(post)
            .map(|post| (post, about))
            .map_err(str::to_owned)
    });
    let (post, about) = match post {
        Ok(post) => post,
        Err(error) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, error);
            return;
        }
    };
    let posting = Posting::of(view);
    let settings = settings_of(view);
    let parts = (view.program, view.name.as_str());
    let Some((posted, raised)) = deliver(&posting, center, &settings, parts, post, about) else {
        return view.refuse(id, refusal::STALE_CONNECTION, STALE);
    };
    view.intents.push(Intent::Notified);
    spawn_reply(view, id, async move {
        Ok(methods::encode(&delivered(posted, raised).await))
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
    let routed_by_the_push_server =
        posting.recipient.is_none() && carried_by_the_push_server(&posting.chain);
    let raised = banner.filter(|_| !routed_by_the_push_server).map(|notice| {
        if notice.until != 0 {
            withdraw_at(
                center.clone(),
                posting.recipient.clone(),
                program.to_owned(),
                (notice.chain.clone(), notice.tag.clone()),
                notice.until,
            );
        }
        let (tell, told) = tokio::sync::oneshot::channel();
        let recipient = posting.recipient.clone();
        in_order(&queue_of(program, recipient.as_deref()), move || {
            let banners = banners_of(recipient.as_deref());
            let click = entry.map(|row| Click::Row {
                chain: notice.chain.clone(),
                row,
            });
            let _ = tell.send(banners.post(&notice, click));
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

fn settings_of(view: &View) -> Settings {
    view.recipient
        .as_ref()
        .and_then(|recipient| recipient.settings.clone())
        .unwrap_or_else(Settings::kept)
}

/// `notify.seen`: the view's rows under the tag read, and its standing
/// banner under it down, queued behind the banners it already raised.
/// Refused for a view of an older connection.
fn seen(view: &mut View, id: u64, payload: &[u8]) {
    let tag = match methods::decode::<String>(payload) {
        Ok(tag) => tag,
        Err(error) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, error);
            return;
        }
    };
    let center = view.center().clone();
    let Some(read) = taken_down(&Posting::of(view), &center, view.program, &tag) else {
        return view.refuse(id, refusal::STALE_CONNECTION, STALE);
    };
    if read {
        view.intents.push(Intent::Notified);
    }
    view.reply(id, Ok(methods::encode(&())));
}

fn taken_down(posting: &Posting, center: &CenterHandle, program: &str, tag: &str) -> Option<bool> {
    let read = {
        let mut center = center.lock();
        (!posting.too_late()).then(|| center.read_tag(&posting.chain, program, tag))?
    };
    take_down(posting, program, tag, read);
    Some(read)
}

fn take_down(posting: &Posting, program: &str, tag: &str, read: bool) {
    if tag.is_empty() {
        return;
    }
    let tag = format!("{program}/{tag}");
    let chain = posting.chain.clone();
    let recipient = posting.recipient.clone();
    if recipient.is_none() && read {
        told_seen(&chain, &tag);
    }
    in_order(&queue_of(program, recipient.as_deref()), move || {
        banners_of(recipient.as_deref()).withdraw(&chain, &tag)
    });
}

pub(super) fn conversation_read(view: &View, conversation: &str) {
    if let Some(program) = chain_log::program_of(conversation) {
        take_down(&Posting::of(view), &program, conversation, true);
    }
}

/// `slot.close` of `program`'s `item`: its notices read and their banners down on every device.
pub(super) fn item_closed(view: &mut View, program: &str, item: &str) {
    let posting = Posting::of(view);
    let center = view.center().clone();
    let taken = {
        let mut center = center.lock();
        (!posting.too_late()).then(|| center.read_all_of(&posting.chain, program, item))
    };
    let taken = taken.unwrap_or_default();
    for (program, tag) in &taken {
        take_down(&posting, program, tag, true);
    }
    if !taken.is_empty() {
        view.intents.push(Intent::Notified);
    }
}

/// `notify.seen_all`: every row the view's program posted itself read, and their banners down.
fn seen_all(view: &mut View, id: u64, payload: &[u8]) {
    if let Err(error) = methods::decode::<()>(payload) {
        return view.refuse(id, refusal::MALFORMED_REQUEST, error);
    }
    let posting = Posting::of(view);
    let center = view.center().clone();
    let tags = {
        let mut center = center.lock();
        (!posting.too_late()).then(|| center.read_posted(&posting.chain, view.program))
    };
    let Some(tags) = tags else {
        return view.refuse(id, refusal::STALE_CONNECTION, STALE);
    };
    for tag in &tags {
        take_down(&posting, view.program, tag, true);
    }
    if !tags.is_empty() {
        view.intents.push(Intent::Notified);
    }
    view.reply(id, Ok(methods::encode(&())));
}

fn withdrawn(posting: &Posting, center: &CenterHandle, tag: &str) -> Option<bool> {
    let (programs, read) = {
        let mut center = center.lock();
        (!posting.too_late()).then(|| center.read_change(&posting.chain, tag))?
    };
    for program in &programs {
        take_down(posting, program, tag, read);
    }
    Some(read)
}

const NO_READER: &str = "the session names no account the change could be to";

const NOT_THE_READERS: &str = "the change is not one to the reader";

const NO_CHANGE: &str = "attribution did not answer its Change query with a change";

const NAMED_BY_THE_HOST: &str = "a change's notice leaves its tag and link to the host";

const NOT_NAMED: &str = "conversations names nothing the change is about";

const UNREAD: &str = "conversations answered what its reply does not read as";

fn change(view: &mut View, id: u64, payload: &[u8]) {
    let change = match methods::decode::<methods::NoticeOfChange>(payload) {
        Ok(change) => change,
        Err(error) => return view.refuse(id, refusal::MALFORMED_REQUEST, error),
    };
    let methods::NoticeOfChange {
        seq,
        fresh,
        notice,
        item,
        title,
    } = change;
    if !notice.tag.is_empty() || !notice.link.is_empty() {
        return view.refuse(id, refusal::MALFORMED_REQUEST, NAMED_BY_THE_HOST);
    }
    let Some((reader, chain)) = reader_of(view) else {
        return view.refuse(id, refusal::NO_SESSION, NO_READER);
    };
    let posting = Posting::of(view);
    let center = view.center().clone();
    let settings = settings_of(view);
    let name = view.name.clone();
    let redraw = redraw_of(view);
    let stage = "host_call.notify.change";
    spawn_reads(view, id, stage, move |reads| {
        Box::pin(async move {
            let change = reader_change(&reads, seq, reader).await?;
            let object = &change.source.object;
            let reaction = conversations::attributed::REACTION;
            let reacted = change.reason == attribution::Reason::Defined(reaction.into());
            let tag = format!("{}/{}", object.kind, object.id);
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
                        attributed: true,
                        read: !fresh || reacted,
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
            Ok(methods::encode(&posted))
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
    let resource = conversations::Resource::new(&program, &object.kind, &object.id);
    let asked = abi::encode(&conversations::Query::Label { resource });
    let answered = reads.read(conversations::PROGRAM, asked).await?;
    let label = match abi::decode::<conversations::Reply>(&answered) {
        Ok(conversations::Reply::Label(Some(label))) => label,
        Ok(_) => return Err(not_named()),
        Err(_) => return Err(unread()),
    };
    let path: Vec<&str> = label.path.iter().map(String::as_str).collect();
    let link = ducklink::mint(chain, &program, &path).ok_or_else(not_named)?;
    let a_message =
        program == conversations::PROGRAM && object.kind == conversations::attributed::MESSAGE;
    if !a_message {
        let thread = None;
        return Ok(Named {
            program,
            link,
            thread,
        });
    }
    let (at, _) = conversations::link::of(&path).ok_or_else(not_named)?;
    let message_id = object.id.clone();
    let asked = abi::encode(&conversations::Query::MessageById { message_id });
    let answered = reads.read(conversations::PROGRAM, asked).await?;
    let thread = match abi::decode::<conversations::Reply>(&answered) {
        Ok(conversations::Reply::Message(row)) => row.and_then(|row| row.thread),
        _ => return Err(unread()),
    };
    Ok(Named {
        program: at.resource.program,
        link,
        thread,
    })
}

fn reader_of(view: &View) -> Option<(u64, String)> {
    let session = match &view.recipient {
        Some(recipient) => recipient.session.borrow().clone(),
        None => super::roster::of_chain(&view.connection.chain)?
            .props
            .borrow()
            .clone(),
    }?;
    let session = methods::decode::<methods::Session>(&session).ok()?;
    Some((session.account?, session.chain_id))
}

fn redraw_of(view: &View) -> impl Fn() + rt::MaybeSend + 'static {
    let program = view.program;
    let said = (view.recipient.as_ref()).map(|recipient| recipient.said.clone());
    let network = super::roster::of_chain(&view.connection.chain);
    move || match (&said, &network) {
        (Some(said), _) => {
            let _ = said.unbounded_send((program, Intent::Notified));
        }
        (None, Some(network)) => network.said(program, Intent::Notified),
        (None, None) => {}
    }
}

/// The person declined the call raised under `tag` on `chain`'s banner:
/// that chain's log lets its program ring again
/// ([`center::Center::declined`]). From the OS's own thread.
pub fn declined(chain: &str, tag: &str) {
    center().lock().declined(chain, tag);
}

/// The banner raised under `tag` on `chain` taken down at `until` (Unix
/// seconds), from where it went (`recipient`'s channel, or the OS's),
/// queued behind `program`'s other banners, unless a later one stands there
/// by then or it was taken down already ([`Center::ring_over`]), asked of
/// `center`, the one posted into. A banner with no tag has nothing to take
/// it down by: it stays.
pub(super) fn withdraw_at(
    center: CenterHandle,
    recipient: Option<Arc<Recipient>>,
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
            in_order(&queue_of(&program, recipient.as_deref()), move || {
                banners_of(recipient.as_deref()).withdraw(&chain, &tag)
            });
        }
    })
}

/// The sound an ordinary notice plays, by its file's name (a call keeps
/// the ring its OS gives it): `assets/sounds/quack.wav`, which `quack.py`
/// beside it makes. Each app carries it where its OS finds a notice's
/// sound (the Mac and iPhone apps' resources, Android's `res/raw`, a file
/// the Linux app keeps for its notification daemon), and pushd's alerts to
/// an iPhone name it.
pub const SOUND: &str = "quack.wav";

/// What a click on a banner opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    /// A centre row, as if picked in the centre: `row` of `chain`'s log.
    Row { chain: String, row: u64 },
    /// Settings › Updates: the host's own update notice.
    Updates,
    /// A pushed notice's own `duck://` link: a browser's push, whose row is no centre's here.
    Link(String),
}

/// What a click asks the shell to open.
pub enum Opened {
    /// A `duck://` link, for `Windows::open_link`: in the window showing
    /// `chain` when the click names one, else in the window in front.
    Link { chain: Option<String>, link: String },
    /// Settings › Updates.
    Updates,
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
/// `duck://` link opened (the view's seat, when it carried none), in the
/// window showing its chain.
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
        Click::Row { chain, row } => {
            let entry = center().lock().open(&chain, row)?;
            row_opened(&chain, &entry);
            row_opens(chain, entry)
        }
        Click::Updates => Some(Opened::Updates),
        Click::Link(link) => Some(Opened::Link { chain: None, link }),
    }
}

/// What a row of `chain`'s log opens: the host's update notice Settings ›
/// Updates, its other rows nothing; a view's row its link (or its view's
/// seat) in that chain's window.
pub fn row_opens(chain: String, entry: Entry) -> Option<Opened> {
    match (entry.opens_updates(), entry.host()) {
        (true, _) => Some(Opened::Updates),
        (false, true) => None,
        (false, false) => {
            let link = match entry.link.is_empty() {
                true => format!("duck://{}", entry.program),
                false => entry.link,
            };
            let chain = Some(chain).filter(|chain| !chain.is_empty());
            Some(Opened::Link { chain, link })
        }
    }
}

/// Where a read of the person at this device goes beyond it: to the push
/// server, through what carries this device's word there (a desk's
/// connection, [`attend`]; a phone's registrar).
static SEEN: OnceLock<fn(&str, &str)> = OnceLock::new();

/// `seen` installed: each `notify.seen` of a view of the person at this
/// device reaches it with its chain and tag (`<program>/<tag>`). The first
/// one stays.
pub fn on_seen(seen: fn(&str, &str)) {
    let _ = SEEN.set(seen);
}

/// The session in hand as this device signs for the push server: its chain,
/// the account and the seated key (hex) there.
pub(crate) struct Signing {
    pub(crate) chain: String,
    pub(crate) account: u64,
    pub(crate) key: String,
}

/// `props` (the session every view gets) as a [`Signing`]: none until it
/// is connected with an account and a key.
pub(crate) fn signing(props: &[u8]) -> Option<Signing> {
    let session = methods::decode::<methods::Session>(props).ok()?;
    let account = session.account?;
    let ready = session.connected && !session.signer.is_empty();
    ready.then_some(Signing {
        chain: session.chain_id,
        account,
        key: session.signer,
    })
}

/// Unix milliseconds now, as the push server's messages carry them.
pub(crate) fn now_ms() -> u64 {
    rt::time::SystemTime::now()
        .duration_since(rt::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as u64)
}

/// A [`Seen`](crate::push::Seen) of `tag` on `chain`, signed by the key
/// seated for that chain's network: what a phone posts to the push
/// server; none with no session there or its key locked.
pub async fn signed_seen(chain: &str, tag: &str) -> Option<crate::push::Seen> {
    let network = super::roster::of_chain(chain)?;
    let seat = network.seat()?;
    let props = network.props.borrow().clone()?;
    let signing = signing(&props).filter(|signing| signing.chain == chain)?;
    let key = noded_client::hex::hex_decode(&signing.key).ok()?;
    let scheme = seat.seats().seated_scheme_of(&key).ok()?;
    let mut seen = crate::push::Seen {
        chain: signing.chain,
        account: signing.account,
        key: signing.key,
        scheme: crate::push::KeyScheme::of(scheme)?,
        tag: tag.to_owned(),
        at: now_ms(),
        sig: String::new(),
    };
    let preimage = seen.preimage();
    let signature = (seat.seats())
        .seated_sign(&key, crate::push::SEEN_NAMESPACE, &preimage)
        .await;
    seen.sig = noded_client::hex::hex_encode(&signature.ok()?);
    Some(seen)
}

fn told_seen(chain: &str, tag: &str) {
    if let Some(tell) = SEEN.get() {
        tell(chain, tag);
    }
}

/// A row of `chain`'s centre opened at this device (its bell, its banner):
/// what it was about is seen, and the push server takes it down on the
/// account's other devices.
pub fn row_opened(chain: &str, entry: &Entry) {
    if entry.tag.is_empty() || entry.host() {
        return;
    }
    told_seen(chain, &format!("{}/{}", entry.program, entry.tag));
}

/// Whether the push server routes `chain`'s notices for this device, so
/// its own run of the notifiers raises no banner.
fn carried_by_the_push_server(chain: &str) -> bool {
    #[cfg(all(feature = "sockets", not(feature = "browser")))]
    return attend::carries(chain);
    #[cfg(not(all(feature = "sockets", not(feature = "browser"))))]
    {
        let _ = chain;
        false
    }
}

/// The shell's banners (`OsServices::banners`).
fn banners() -> &'static dyn crate::contract::Banners {
    crate::contract::os().banners()
}

/// The queue a program's banners run through in order, so a later banner
/// under a tag never lands before the one it replaces: named by the program
/// and the store its notifier keeps, so one per account on a host with no
/// screen, where a post is a call to a push service and one account's slow
/// call must hold up no other's, and one for the person at this device,
/// whichever network runs the program.
pub(super) fn queue_of(program: &str, recipient: Option<&Recipient>) -> String {
    format!("{program}@{}", super::store::store_of(recipient).display())
}

/// Where a notice of `recipient`'s goes: its banners, or the shell's for
/// the person at this device.
fn banners_of(recipient: Option<&Recipient>) -> &dyn crate::contract::Banners {
    match recipient {
        Some(recipient) => &*recipient.banners,
        None => banners(),
    }
}

impl View {
    /// The centre this view's notices go into: its recipient's, or the
    /// app's ([`center`]).
    pub(super) fn center(&self) -> &CenterHandle {
        self.recipient
            .as_ref()
            .map_or(center(), |recipient| &recipient.center)
    }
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
