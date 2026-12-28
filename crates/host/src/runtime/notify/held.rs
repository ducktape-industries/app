//! What this device holds for the person on a network, said to the view that lists it there
//! (`notify.held`): each row whole as it came or changed, and which went. What a press in that view
//! does with them, and the rows of the computer's menu bar, which the network's notifier picks.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use ducktape_locale::Tongue;
use tokio::sync::watch;

use super::center::Entry;
use super::{Opened, Posting, center, row_opens, take_down, wall};
use crate::runtime::kernel::{slot, spawn_host_subscription};
use crate::runtime::wire::methods::{
    self, HeldNotice, HeldNotices, HeldRead, Method as _, NoticeMenu, SlotFace, SlotRail, refusal,
};
use crate::runtime::{Intent, View, wire};

/// Where the app seats the views that list what is held, and what the menu bar lists on each chain.
#[derive(Default)]
struct Places {
    lists: BTreeSet<(&'static str, u64)>,
    menus: HashMap<String, watch::Sender<NoticeMenu>>,
    /// The chains whose notifier hears what is held, by which hearing of it picks the menu's rows.
    pick: HashMap<String, u64>,
    heard: u64,
}

fn places() -> MutexGuard<'static, Places> {
    static PLACES: OnceLock<Mutex<Places>> = OnceLock::new();
    let places = PLACES.get_or_init(Mutex::default).lock();
    places.unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Places {
    fn menu(&mut self, chain: &str) -> &watch::Sender<NoticeMenu> {
        self.menus.entry(chain.to_owned()).or_default()
    }
}

/// The view seated as `instance` lists what is held, from here on: the shell puts it where its
/// person looks for their notices.
pub fn seat_list(program: &'static str, instance: u64) {
    places().lists.insert((program, instance));
}

pub fn unseat_list(program: &'static str, instance: u64) {
    places().lists.remove(&(program, instance));
}

/// Whether `view` hears what is held, and may act on it: the list the shell seats, and the notifier
/// of the program in the network's `sidebar` slot. No other view does, that program's own among them.
pub(in crate::runtime) fn tells(view: &View) -> bool {
    let lists = || places().lists.contains(&(view.program, view.instance));
    slot::finds(view) || lists()
}

/// Whether `view` picks what the menu bar lists.
pub(in crate::runtime) fn picks(view: &View) -> bool {
    crate::contract::os().menu_bar() && slot::finds(view)
}

/// What the menu bar lists of the notices held on `chain`; nothing while no notifier picks its rows.
pub fn menu_of(chain: &str) -> watch::Receiver<NoticeMenu> {
    places().menu(chain).subscribe()
}

/// Held while a notifier hears what is held on `chain`; the menu's rows go as it ends.
struct Picks {
    chain: String,
    hearing: u64,
}

impl Picks {
    fn on(chain: &str) -> Self {
        let mut places = places();
        places.heard += 1;
        let hearing = places.heard;
        places.pick.insert(chain.to_owned(), hearing);
        Self {
            chain: chain.to_owned(),
            hearing,
        }
    }
}

impl Drop for Picks {
    fn drop(&mut self) {
        let mut places = places();
        if places.pick.get(&self.chain) == Some(&self.hearing) {
            places.pick.remove(&self.chain);
            places.menu(&self.chain).send_replace(NoticeMenu::default());
        }
    }
}

/// How a row reads beside what its entry says: the language of the app's own words, and what each
/// program is called and drawn with.
#[derive(Default, PartialEq)]
struct Reading {
    tongue: Tongue,
    programs: HashMap<String, (String, SlotFace)>,
}

impl Reading {
    fn of(tongue: Tongue, rail: &SlotRail) -> Self {
        let rows = rail.rows.iter().cloned();
        let programs = rows.map(|row| (row.program, (row.label, row.face.unwrap_or_default())));
        Self {
            tongue,
            programs: programs.collect(),
        }
    }

    fn say(&self, entry: &Entry, now: i64) -> HeldNotice {
        let program = match entry.host() {
            true => String::new(),
            false => entry.program.clone(),
        };
        let known = self.programs.get(&program).cloned();
        let (name, face) = known.unwrap_or_else(|| (entry.view.clone(), SlotFace::default()));
        let (title, body) = entry.said(self.tongue);
        HeldNotice {
            id: entry.id,
            program,
            name,
            icon: face.icon,
            tint: face.tint,
            title: title.to_string(),
            body: body.to_string(),
            link: entry.link.clone(),
            item: entry.item.clone(),
            item_title: entry.item_title.clone(),
            thread: entry.thread,
            seq: entry.change,
            at: seconds(entry.at),
            count: entry.count,
            read: entry.read,
            attention: entry.attention,
            waits: entry.waiting,
            rings: entry.ringing(seconds(now)),
        }
    }
}

/// What one view was told, so that it is told only what moved since.
#[derive(Default)]
struct Told {
    rows: BTreeMap<u64, (Arc<Entry>, HeldNotice)>,
    reading: Reading,
}

impl Told {
    /// What moved in what is held since the last item, where the rows read as `reading` by now.
    fn moved_to(&mut self, held: Vec<Arc<Entry>>, reading: Reading, now: i64) -> HeldNotices {
        let reads_alike = reading == self.reading;
        self.reading = reading;
        let mut before = std::mem::take(&mut self.rows);
        let mut put = Vec::new();
        for entry in held {
            let was = before.remove(&entry.id);
            let stands = |(was, said): &(Arc<Entry>, HeldNotice)| {
                reads_alike && Arc::ptr_eq(was, &entry) && !said.rings
            };
            let said = match was {
                Some(was) if stands(&was) => was.1,
                was => {
                    let said = self.reading.say(&entry, now);
                    if was.is_none_or(|(_, was)| was != said) {
                        put.push(said.clone());
                    }
                    said
                }
            };
            self.rows.insert(entry.id, (entry, said));
        }
        HeldNotices {
            now: seconds(now),
            put,
            gone: before.into_keys().collect(),
        }
    }

    /// How long until the first of the calls told as ringing is over by itself.
    fn rings_for(&self, now: i64) -> Option<Duration> {
        let ringing = self.rows.values().filter(|(_, said)| said.rings);
        let ends = ringing
            .map(|(entry, _)| entry.until)
            .filter(|until| *until != 0);
        let first = ends.min()?;
        Some(Duration::from_secs(first.saturating_sub(seconds(now))))
    }
}

/// Where what `view` hears is held: on the chain its network is bound to, connected or not, so the
/// rows stay, and can be acted on, while no node is reached.
fn held_for(view: &View) -> Posting {
    let network = view.connection.on.get();
    let bound = network.and_then(|network| network.chain().map(str::to_owned));
    Posting {
        stale: false,
        chain: bound.unwrap_or_else(|| view.connection.chain.clone()),
    }
}

fn seconds(at: i64) -> u64 {
    u64::try_from(at).unwrap_or(0)
}

async fn over_in(left: Option<Duration>) {
    match left {
        Some(left) => rt::time::sleep(left).await,
        None => std::future::pending().await,
    }
}

/// `notify.held`: the whole of it at subscribe, then an item for each move of the center, of what the
/// programs are called and drawn with, or of the language, which is said though no row moved: a
/// notifier picks the menu's rows in it.
pub(super) fn follow(view: &mut View, id: u64, payload: &[u8]) {
    if let Err(error) = methods::WatchNotifyHeld::decode_request(payload) {
        return view.refuse(id, refusal::MALFORMED_REQUEST, error);
    }
    let chain = held_for(view).chain;
    let picking = picks(view).then(|| Picks::on(&chain));
    let mut heard = center().lock().heard();
    let mut languages = crate::locale::follow();
    let mut rail = slot::rail_from(&chain);
    spawn_host_subscription(view, id, move |mut items| async move {
        let _picking = picking;
        let mut told = Told::default();
        let mut is_first = true;
        loop {
            heard.borrow_and_update();
            let tongue = Tongue::among(languages.borrow_and_update().iter());
            let reading = Reading::of(tongue, &rail.borrow_and_update());
            let is_read_otherwise = tongue != told.reading.tongue;
            let now = wall();
            let held = center().lock().entries(&chain).cloned().collect();
            let item = told.moved_to(held, reading, now);
            let says_something =
                is_first || is_read_otherwise || !item.put.is_empty() || !item.gone.is_empty();
            if says_something && !items.send(Ok(wire::encode(&item))).await {
                return;
            }
            is_first = false;
            let moved = tokio::select! {
                moved = heard.changed() => moved,
                moved = languages.changed() => moved,
                moved = rail.changed() => moved,
                () = over_in(told.rings_for(now)) => Ok(()),
            };
            if moved.is_err() {
                return;
            }
        }
    });
}

/// `view` acts at a press on what is held where it hears it: its request, or none where it was refused.
fn pressed<M: methods::Method>(
    view: &mut View,
    id: u64,
    payload: &[u8],
) -> Option<(Posting, M::Request)> {
    let asked = match M::decode_request(payload) {
        Ok(asked) => asked,
        Err(error) => {
            view.refuse(id, refusal::MALFORMED_REQUEST, error);
            return None;
        }
    };
    if !view.take_activation() {
        let refused = format!("`{}` needs a press or key", M::KIND);
        view.refuse(id, refusal::NEEDS_GESTURE, refused);
        return None;
    }
    Some((held_for(view), asked))
}

/// The banners of rows that were read or let go of here, down with them.
fn quieted(view: &mut View, posting: &Posting, rows: &[Arc<Entry>]) {
    let of_programs = rows.iter().filter(|entry| !entry.host());
    let banners = of_programs.map(|entry| (entry.program.clone(), entry.tag.clone()));
    take_down(posting, banners);
    view.intents.push(Intent::Notified);
}

/// `notify.open`: the row read as a press on its banner reads it, and handed to the shell to open.
pub(super) fn open(view: &mut View, id: u64, payload: &[u8]) {
    let Some((posting, asked)) = pressed::<methods::NotifyOpen>(view, id, payload) else {
        return;
    };
    let opened = center().lock().open(&posting.chain, asked.id);
    let Some(entry) = opened else {
        let refused = "no notice of that id is held here";
        return view.refuse(id, refusal::MALFORMED_REQUEST, refused);
    };
    let entry = Arc::new(entry);
    quieted(view, &posting, std::slice::from_ref(&entry));
    let held = std::mem::take(&mut view.held);
    let opened = held
        .secondary
        .then(|| row_opens(posting.chain.clone(), (*entry).clone(), None));
    view.intents.push(match opened.flatten() {
        Some(Opened::Link { link, .. }) => held.opens(link),
        _ => Intent::OpenHeld(entry, asked.place),
    });
    view.done(id);
}

pub(super) fn read(view: &mut View, id: u64, payload: &[u8]) {
    let Some((posting, asked)) = pressed::<methods::NotifyRead>(view, id, payload) else {
        return;
    };
    let read = {
        let mut center = center().lock();
        match asked {
            HeldRead::All => center.mark_all_read(&posting.chain),
            HeldRead::These(ids) => center.read_rows(&posting.chain, &ids),
        }
    };
    quieted(view, &posting, &read);
    view.done(id);
}

pub(super) fn clear(view: &mut View, id: u64, payload: &[u8]) {
    let Some((posting, ids)) = pressed::<methods::NotifyClear>(view, id, payload) else {
        return;
    };
    let gone = center().lock().let_go(&posting.chain, &ids);
    quieted(view, &posting, &gone);
    view.done(id);
}

/// `notify.menu`: kept for the shell's menu bar while the notifier that said it hears what is held.
pub(super) fn pick(view: &mut View, id: u64, payload: &[u8]) {
    match methods::SetNotifyMenu::decode_request(payload) {
        Ok(menu) => {
            let chain = held_for(view).chain;
            let mut places = places();
            if places.pick.contains_key(&chain) {
                places.menu(&chain).send_if_modified(|now| {
                    let moved = *now != menu;
                    *now = menu;
                    moved
                });
            }
            drop(places);
            view.done(id);
        }
        Err(error) => view.refuse(id, refusal::MALFORMED_REQUEST, error),
    }
}

#[cfg(test)]
mod tests;
