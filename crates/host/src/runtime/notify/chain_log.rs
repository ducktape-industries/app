//! One chain's notification log: its rows in the order they came, found by id and by the
//! conversation each links to, how far the reader read, and the copies pushes carried here,
//! kept on disk as a journal (`<chain>.jsonl`) that takes each change as a record of its own, from
//! every instance of the app that has the chain open: what a record names, it names as any other would.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::Hash;
use std::ops::Bound;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use resource_path::ResourcePath;
use view_wire::methods::{
    NoticeKind, Notification, PartRead, ReadMark, ReadPart, ReadPlace, ReadStart, ReadsTaken,
    SlotItem,
};

use crate::disk;

use super::alerts::{Alert, Alerts};
use super::center::{
    About, CARRIED_KEPT, DEVICE_ROW_ID_BIT, Entry, Filing, Notice, UnreadItem, UnreadTalk, WEEK,
    notifications_dir, rings,
};
use super::reads::{Joined, Passed, ReadPosition, Reads, Subject};

pub(super) const READ_KEPT_FOR: i64 = WEEK;

/// Banners by the program and the tag each stands under.
pub(super) type Banners = BTreeSet<(String, String)>;

/// One line of a chain's journal: a row, a read mark or a carried copy as it now stands, or gone.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Record {
    /// A row as it stands, and its turn among rows that came in the same second.
    Row {
        arrival: u64,
        entry: Arc<Entry>,
    },
    /// A row taken out, `last` seen at that second with that count; none from an older build.
    Unrow {
        id: u64,
        #[serde(default)]
        last: Option<Seen>,
    },
    /// Where the reader has read a conversation to, and whether their account's record holds it.
    Place {
        conversation: String,
        position: ReadPosition,
        #[serde(default)]
        told: bool,
    },
    /// How far the reader read anything else, and whether their account's record holds it.
    Read {
        mark: ReadMark,
        told: bool,
    },
    /// The account whose reading the records after it say.
    Reader(u64),
    /// The last of the reads that account's record holds which is taken in here, with all before it.
    Taken(u64),
    Display {
        conversation: String,
        after: u64,
    },
    /// A copy a push carried here, waiting for this device's own run of it.
    Carried {
        key: u64,
        entry: Arc<Entry>,
    },
    /// A carried copy matched or let go.
    Uncarried {
        key: u64,
    },
    /// Where the alert of this change stands; nowhere once it was told, or taken back unseen.
    Alert {
        change: u64,
        stands: Option<Alert>,
    },
}

/// The second of a row's latest notice, and how many are folded into it.
type Seen = (i64, u32);

fn seen(entry: &Entry) -> Seen {
    (entry.at, entry.count)
}

/// A name out of `parts` that every instance of the app makes alike; the `nth` thing they name.
fn named(parts: &[&str], nth: u64) -> u64 {
    use sha2::Digest as _;
    let mut hash = sha2::Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.update(nth.to_le_bytes());
    let digest = hash.finalize();
    let first = digest.iter().take(size_of::<u64>());
    first.fold(0u64, |name, byte| (name << 8) | u64::from(*byte)) & !DEVICE_ROW_ID_BIT
}

/// One row out of two records of it. Where both count the same notices they are one, marked read, answered or over by
/// either; else the later one's words stand: of the later change, or that came later where neither tells one.
fn joined(kept: (u64, Arc<Entry>), more: (u64, Arc<Entry>)) -> (u64, Arc<Entry>) {
    let same = kept.1.count == more.1.count;
    let rank = |entry: &Entry| match same {
        true => (!entry.pending, entry.change, entry.at, entry.count),
        false => (true, entry.change, entry.at, entry.count),
    };
    let ((arrival, mut entry), other) = match rank(&more.1) < rank(&kept.1) {
        true => (kept, more.1),
        false => (more, kept.1),
    };
    if same {
        let entry = Arc::make_mut(&mut entry);
        entry.waiting &= other.waiting || !other.attention;
        if other.read {
            entry.read = true;
            entry.rings &= other.rings;
        }
    }
    (arrival, entry)
}

/// A chain's rows: in the order of their time (`Entry::at`, then the turn they came in), by id, and by the
/// conversation and message each links to; and the ids changed since the journal last took them.
#[derive(Default)]
pub(super) struct Rows {
    by_arrival: BTreeMap<(i64, u64), Arc<Entry>>,
    key_of: HashMap<u64, (i64, u64)>,
    by_message: HashMap<(String, String, String), u64>,
    by_item: HashMap<(String, String), BTreeSet<u64>>,
    by_tag: HashMap<String, BTreeSet<u64>>,
    newest: Option<u64>,
    arrivals: u64,
    changed: BTreeSet<u64>,
    removed: BTreeMap<u64, Seen>,
    unread: Unread,
    alerts: Alerts,
}

type ByPart = HashMap<Option<u64>, BTreeSet<(u64, u64)>>;
type ByItem = HashMap<(String, String), BTreeSet<(i64, u64, u64)>>;

/// The unread rows: every one of them, by its change (`rows`) and by the part of a conversation its
/// message is in (`parts`); and those that still show as new, by their items and conversations. One
/// whose message its conversation is read past (`passed`) shows as new nowhere.
#[derive(Default)]
struct Unread {
    rows: BTreeSet<(Option<u64>, u64)>,
    parts: HashMap<String, ByPart>,
    passed: HashSet<u64>,
    destinations: ByItem,
    in_conversation: BTreeMap<(String, String), u32>,
    items: BTreeMap<(String, String), UnreadItem>,
    moved: BTreeSet<(u64, String, String)>,
    moved_at: HashMap<(String, String), u64>,
    moves: u64,
}

fn item_key(entry: &Entry) -> (String, String) {
    (entry.program.clone(), entry.item.clone())
}

fn unfile<K: Eq + Hash>(index: &mut HashMap<K, BTreeSet<u64>>, name: &K, id: u64) {
    let emptied = index.get_mut(name).is_some_and(|ids| {
        ids.remove(&id);
        ids.is_empty()
    });
    if emptied {
        index.remove(name);
    }
}

fn message_key(entry: &Entry) -> Option<(String, String, String)> {
    if entry.filing() == Filing::Posted {
        return None;
    }
    message_of(&entry.link)?;
    Some((entry.program.clone(), entry.tag.clone(), entry.link.clone()))
}

fn linked(entry: &Entry) -> Option<(String, u64)> {
    if entry.filing() == Filing::Pending {
        return None;
    }
    message_of(&entry.link)
}

impl Unread {
    fn tally(&mut self, entry: &Entry, arrival: u64, up: bool) {
        let row = (entry.change, entry.id);
        match up {
            true => self.rows.insert(row),
            false => self.rows.remove(&row),
        };
        if let Some((conversation, seq)) = linked(entry) {
            self.tally_part(conversation, entry.thread, (seq, entry.id), up);
        }
        let shows_as_new = !self.passed.remove(&entry.id);
        if shows_as_new {
            self.tally_new(entry, arrival, up);
        }
    }

    fn tally_part(&mut self, conversation: String, part: Option<u64>, row: (u64, u64), up: bool) {
        let parts = self.parts.entry(conversation.clone()).or_default();
        let rows = parts.entry(part).or_default();
        if up {
            rows.insert(row);
            return;
        }
        rows.remove(&row);
        if rows.is_empty() {
            parts.remove(&part);
        }
        if parts.is_empty() {
            self.parts.remove(&conversation);
        }
    }

    fn pass(&mut self, entry: &Entry, arrival: u64, passed: bool) {
        let changes = match passed {
            true => self.passed.insert(entry.id),
            false => self.passed.remove(&entry.id),
        };
        if changes {
            self.tally_new(entry, arrival, !passed);
        }
    }

    /// The unread rows of messages of `conversation`: each one's part, its message's number and its id.
    fn of_conversation<'a>(
        &'a self,
        conversation: &str,
    ) -> impl Iterator<Item = (Option<u64>, u64, u64)> + use<'a> {
        let parts = self.parts.get(conversation).into_iter().flatten();
        parts.flat_map(|(part, rows)| rows.iter().map(move |(seq, id)| (*part, *seq, *id)))
    }

    fn tally_new(&mut self, entry: &Entry, arrival: u64, up: bool) {
        self.tally_item(entry, arrival, up);
        let Some((conversation, _)) = linked(entry) else {
            return;
        };
        let Some(program) = program_of(&conversation) else {
            return;
        };
        let at = (program, conversation);
        let count = self.in_conversation.entry(at.clone()).or_default();
        match up {
            true => *count += 1,
            false => *count -= 1,
        }
        if *count == 0 {
            self.in_conversation.remove(&at);
        }
        self.moves += 1;
        if let Some(was) = self.moved_at.insert(at.clone(), self.moves) {
            self.moved.remove(&(was, at.0.clone(), at.1.clone()));
        }
        self.moved.insert((self.moves, at.0, at.1));
    }

    fn tally_item(&mut self, entry: &Entry, arrival: u64, up: bool) {
        if entry.item.is_empty() {
            return;
        }
        let key = item_key(entry);
        if !entry.link.is_empty() {
            let links = self.destinations.entry(key.clone()).or_default();
            let order = (entry.at, arrival, entry.id);
            if up {
                links.insert(order);
            } else {
                links.remove(&order);
                if links.is_empty() {
                    self.destinations.remove(&key);
                }
            }
        }
        let item = self.items.entry(key.clone()).or_insert_with(|| UnreadItem {
            program: entry.program.clone(),
            item: entry.item.clone(),
            ..UnreadItem::default()
        });
        match up {
            true => {
                item.unread += 1;
                item.posted = item.posted.max(entry.at);
                if !entry.item_title.is_empty() {
                    item.title = entry.item_title.clone();
                }
            }
            false => item.unread -= 1,
        }
        if item.unread == 0 {
            self.items.remove(&key);
        }
    }

    fn counts(&self, program: &str, after: Option<u64>) -> (Vec<(String, u32)>, u64) {
        let count = |at: (String, String)| {
            let unread = self.in_conversation.get(&at).copied().unwrap_or(0);
            (at.1, unread)
        };
        let counts = match after {
            None => (self
                .in_conversation
                .range((program.to_owned(), String::new())..))
            .take_while(|((of, _), _)| of == program)
            .map(|((_, conversation), unread)| (conversation.clone(), *unread))
            .collect(),
            Some(after) => (self
                .moved
                .range((after + 1, String::new(), String::new())..))
            .filter(|(_, of, _)| of == program)
            .map(|(_, of, conversation)| count((of.clone(), conversation.clone())))
            .collect(),
        };
        (counts, self.moves)
    }
}

impl Rows {
    pub(super) fn len(&self) -> usize {
        self.by_arrival.len()
    }

    pub(super) fn iter(&self) -> std::collections::btree_map::Values<'_, (i64, u64), Arc<Entry>> {
        self.by_arrival.values()
    }

    pub(super) fn get(&self, id: u64) -> Option<&Arc<Entry>> {
        self.by_arrival.get(self.key_of.get(&id)?)
    }

    pub(super) fn under_tag(&self, tag: &str) -> impl Iterator<Item = &Arc<Entry>> {
        let ids = self.by_tag.get(tag).into_iter().flatten();
        let keys: BTreeSet<_> = ids.filter_map(|id| self.key_of.get(id)).collect();
        keys.into_iter().filter_map(|key| self.by_arrival.get(key))
    }

    pub(super) fn message(&self, program: &str, tag: &str, link: &str) -> Option<u64> {
        self.by_message
            .get(&(program.to_owned(), tag.to_owned(), link.to_owned()))
            .copied()
    }

    fn row_of_changes(&self, program: &str, tag: &str, link: &str) -> Option<&Arc<Entry>> {
        match message_of(link) {
            Some(_) => self.get(self.message(program, tag, link)?),
            None => (self.under_tag(tag))
                .filter(|row| row.program == program && row.filing() != Filing::Posted)
                .last(),
        }
    }

    pub(super) fn row_telling(&self, notice: &Notice, tag: &str) -> Option<u64> {
        let program = notice.program.as_str();
        let words = (&notice.title, &notice.body, &notice.link);
        let same = |row: &Entry| {
            let says = (&row.title, &row.body, &row.link) == words;
            row.program == program && row.tag.is_empty() && row.change == notice.change && says
        };
        let newest = match (tag.is_empty(), notice.change) {
            (true, _) => return self.last(same),
            (false, None) => (self.under_tag(tag))
                .filter(|row| row.posted_by(program))
                .last(),
            (false, Some(_)) => self.row_of_changes(program, tag, &notice.link),
        };
        let message = message_of(&notice.link).is_some();
        let tells_it = newest.filter(|row| message || row.change >= notice.change);
        tells_it.map(|row| row.id)
    }

    fn refile(&mut self, id: u64, amend: impl FnOnce(&mut Entry)) {
        let Some(&(_, arrival)) = self.key_of.get(&id) else {
            return;
        };
        let Some(mut entry) = self.take(id) else {
            return;
        };
        amend(Arc::make_mut(&mut entry));
        self.place(arrival, entry);
        self.changed.insert(id);
    }

    pub(super) fn change(
        &mut self,
        id: u64,
        change: impl FnOnce(&mut Entry),
    ) -> Option<Arc<Entry>> {
        let key = *self.key_of.get(&id)?;
        let entry = self.by_arrival.get_mut(&key)?;
        let read = entry.read;
        change(Arc::make_mut(entry));
        self.changed.insert(id);
        if entry.read != read {
            self.unread.tally(entry, key.1, !entry.read);
        }
        let changed = entry.clone();
        if changed.read {
            self.alerts.saw(id);
        }
        Some(changed)
    }

    pub(super) fn file_alert(&mut self, change: u64, id: u64) {
        self.alerts.put(change, Some(Alert::Unread(id)));
        self.see_alerts_if_read(id);
    }

    fn see_alerts_if_read(&mut self, id: u64) {
        if !self.is_unread(id) {
            self.alerts.saw(id);
        }
    }

    pub(super) fn forget_alerts(&mut self, id: u64) {
        self.alerts.forget(id);
    }

    pub(super) fn forget_alerts_if_read(&mut self, id: u64) {
        if !self.is_unread(id) {
            self.forget_alerts(id);
        }
    }

    pub(super) fn alerts_seen(&self, page: usize) -> Vec<u64> {
        self.alerts.seen().take(page).collect()
    }

    pub(super) fn alerts_told(&mut self, changes: &[u64]) {
        for change in changes {
            self.alerts.put(*change, None);
        }
    }

    fn is_unread(&self, id: u64) -> bool {
        self.get(id).is_some_and(|row| !row.read)
    }

    fn see_alerts_another_instance_read(&mut self) {
        for id in self.alerts.rows() {
            self.see_alerts_if_read(id);
        }
    }

    pub(super) fn unread(&self) -> usize {
        self.unread.rows.len()
    }

    pub(super) fn unread_items(&self) -> Vec<UnreadItem> {
        self.unread.items.values().cloned().collect()
    }

    /// Each conversation with something unread by its newest notice, and the newest notice of all.
    pub(super) fn unread_talks(&self) -> (u64, Vec<UnreadTalk>) {
        let talks = self
            .unread
            .parts
            .iter()
            .filter_map(|(conversation, parts)| {
                let newest = parts.values().filter_map(|ids| ids.last()).max()?;
                let row = self.get(newest.1)?;
                Some(UnreadTalk {
                    program: row.program.clone(),
                    conversation: conversation.clone(),
                    change: row.change?,
                    at: row.at,
                })
            });
        let mut talks: Vec<UnreadTalk> = talks.collect();
        talks.sort_by_key(|talk| talk.change);
        (self.newest.unwrap_or(0), talks)
    }

    pub(super) fn read_all_of(&mut self, program: &str, item: &str) -> Vec<(String, String)> {
        let key = (program.to_owned(), item.to_owned());
        let ids: Vec<u64> = self
            .by_item
            .get(&key)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let mut taken = BTreeSet::new();
        for id in ids {
            if let Some(entry) = self.see(id) {
                taken.extend(banners_it_may_stand_under(&entry));
            }
        }
        taken.into_iter().collect()
    }

    pub(super) fn see_each(&mut self, ids: Vec<u64>) -> bool {
        let seen = ids.into_iter().filter_map(|id| self.see(id));
        seen.count() > 0
    }

    pub(super) fn see(&mut self, id: u64) -> Option<Arc<Entry>> {
        self.get(id).filter(|entry| !entry.read || entry.waiting)?;
        self.change(id, |entry| {
            entry.read = true;
            entry.waiting = false;
        })
    }

    pub(super) fn newest_change(
        &self,
        (program, item): (&str, &str),
        counts: impl Fn(&Entry) -> bool,
    ) -> Option<u64> {
        let key = (program.to_owned(), item.to_owned());
        let rows = self.by_item.get(&key).into_iter().flatten();
        rows.filter_map(|id| self.get(*id))
            .filter(|row| counts(row))
            .filter_map(|row| row.change)
            .max()
    }

    pub(super) fn read_item(&mut self, program: &str, item: &str) -> bool {
        let key = (program.to_owned(), item.to_owned());
        let ids: Vec<u64> = self
            .by_item
            .get(&key)
            .into_iter()
            .flatten()
            .copied()
            .collect();
        let mut read = false;
        for id in ids {
            let off_conversation = self
                .get(id)
                .is_some_and(|entry| !entry.read && message_of(&entry.link).is_none());
            if off_conversation {
                self.change(id, |entry| entry.read = true);
                read = true;
            }
        }
        read
    }

    pub(super) fn counts(&self, program: &str, after: Option<u64>) -> (Vec<(String, u32)>, u64) {
        self.unread.counts(program, after)
    }

    pub(super) fn last(&self, matches: impl Fn(&Entry) -> bool) -> Option<u64> {
        self.iter()
            .rev()
            .find(|entry| matches(entry))
            .map(|entry| entry.id)
    }

    /// The id of a row for `entry`, a notice not logged yet: its notice's own, which every instance that logs it gives.
    pub(super) fn id_of(&self, entry: &Entry) -> u64 {
        let filed = match entry.filing() {
            Filing::Posted => "posted",
            Filing::Pending | Filing::Attributed => "attributed",
        };
        let mut parts = vec![filed, &entry.program, &entry.tag];
        if message_key(entry).is_some() {
            parts.push(&entry.link);
        } else if entry.tag.is_empty() {
            parts.extend([entry.link.as_str(), &entry.title, &entry.body]);
        }
        let mut ids = (0..).map(|nth| named(&parts, nth));
        ids.find(|id| !self.key_of.contains_key(id)).unwrap_or(0)
    }

    pub(super) fn add(&mut self, entry: Entry) {
        self.arrivals += 1;
        self.changed.insert(entry.id);
        let folded_into = |was: &Seen| seen(&entry) > *was && entry.count > was.1;
        if self.removed.get(&entry.id).is_some_and(folded_into) {
            self.removed.remove(&entry.id);
        }
        self.place(self.arrivals, Arc::new(entry));
    }

    pub(super) fn remove(&mut self, id: u64) -> Option<Arc<Entry>> {
        let entry = self.take(id)?;
        self.removed.insert(id, seen(&entry));
        Some(entry)
    }

    fn join(&mut self, arrival: u64, entry: Arc<Entry>) {
        let stood = self.key_of.get(&entry.id).map(|key| key.1);
        let (arrival, entry) = match (stood, self.take(entry.id)) {
            (Some(stood), Some(kept)) => joined((stood, kept), (arrival, entry)),
            _ => (arrival, entry),
        };
        self.place(arrival, entry);
    }

    /// The row another record took out, unless a later notice than it saw is in it by now.
    fn drop_seen(&mut self, id: u64, last: Option<Seen>) {
        let row = self.get(id).map(|row| seen(row));
        let later = row.zip(last).is_some_and(|(row, last)| {
            let (another, after) = (row.1 != last.1, row.0 > last.0);
            another & after
        });
        if !later {
            self.take(id);
        }
    }

    fn place(&mut self, arrival: u64, entry: Arc<Entry>) {
        self.take(entry.id);
        if !entry.read {
            self.unread.tally(&entry, arrival, true);
        }
        if !entry.item.is_empty() {
            let ids = self.by_item.entry(item_key(&entry)).or_default();
            ids.insert(entry.id);
        }
        if !entry.tag.is_empty() {
            let ids = self.by_tag.entry(entry.tag.clone()).or_default();
            ids.insert(entry.id);
        }
        let filed = entry.change.filter(|_| !entry.pending);
        self.newest = self.newest.max(filed);
        if let Some(key) = message_key(&entry) {
            self.by_message.insert(key, entry.id);
        }
        let mut key = (entry.at, arrival);
        while self.by_arrival.contains_key(&key) {
            key.1 += 1;
        }
        self.key_of.insert(entry.id, key);
        self.by_arrival.insert(key, entry);
    }

    fn take(&mut self, id: u64) -> Option<Arc<Entry>> {
        let key = self.key_of.remove(&id)?;
        let entry = self.by_arrival.remove(&key)?;
        if !entry.read {
            self.unread.tally(&entry, key.1, false);
        }
        unfile(&mut self.by_item, &item_key(&entry), id);
        unfile(&mut self.by_tag, &entry.tag, id);
        if let Some(key) = message_key(&entry) {
            self.by_message.remove(&key);
        }
        Some(entry)
    }

    pub(super) fn oldest_unread(&self, item: &SlotItem) -> Option<String> {
        let key = (item.program.clone(), item.item.clone());
        let &(_, _, id) = self.unread.destinations.get(&key)?.first()?;
        Some(self.get(id)?.link.clone())
    }

    /// The unread rows of messages of `conversation` that were looked at, as either of `places` says.
    fn looked_at(&self, conversation: &str, places: [&ReadPosition; 2]) -> Vec<u64> {
        let unread = self.unread.of_conversation(conversation);
        let looked_at =
            unread.filter(|(part, seq, _)| places.iter().any(|place| place.saw(*part, *seq)));
        looked_at.map(|(_, _, id)| id).collect()
    }

    /// Of the unread rows of messages of `conversation`, those it is read past show as new no more.
    fn show_as_new_past(&mut self, conversation: &str, place: &ReadPosition) {
        let unread = self.unread.of_conversation(conversation);
        let unread: Vec<(u64, bool)> = unread
            .map(|(part, seq, id)| (id, place.passed(part, seq)))
            .collect();
        for (id, passed) in unread {
            let Some(key) = self.key_of.get(&id) else {
                continue;
            };
            if let Some(entry) = self.by_arrival.get(key) {
                self.unread.pass(entry, key.1, passed);
            }
        }
    }

    pub(super) fn has_unread_of(&self, conversation: &str) -> bool {
        self.unread.parts.contains_key(conversation)
    }

    fn about(&self, mark: &ReadMark) -> Vec<u64> {
        match mark {
            ReadMark::Conversation(_) => Vec::new(),
            ReadMark::Item { program, item, .. } => {
                let ids = self.by_item.get(&(program.clone(), item.clone()));
                ids.into_iter().flatten().copied().collect()
            }
            ReadMark::Notice { program, tag, .. } => (self.under_tag(tag))
                .filter(|row| row.program == *program)
                .map(|row| row.id)
                .collect(),
            ReadMark::Everything { through } => {
                let filed = (Some(0), 0)..=(Some(*through), u64::MAX);
                (self.unread.rows.range(filed)).map(|&(_, id)| id).collect()
            }
        }
    }

    fn pass(&mut self, id: u64, passed: Passed) -> Option<Arc<Entry>> {
        let row = self.get(id)?;
        let moves = (passed.read && !row.read) || (passed.done && row.waiting);
        if !moves {
            return None;
        }
        self.change(id, |row| {
            row.read = true;
            row.waiting &= !passed.done;
        })
    }

    fn read_all(&mut self) -> Vec<Arc<Entry>> {
        let unread: Vec<u64> = self.unread.rows.iter().map(|&(_, id)| id).collect();
        let read = |id| self.change(id, |entry| entry.read = true);
        unread.into_iter().filter_map(read).collect()
    }

    fn record(&self, id: u64) -> Option<Record> {
        let key = self.key_of.get(&id)?;
        Some(Record::Row {
            arrival: key.1,
            entry: self.by_arrival.get(key)?.clone(),
        })
    }

    fn changes(&mut self) -> Vec<Record> {
        let removed = std::mem::take(&mut self.removed);
        let gone = removed.into_iter().map(|(id, last)| Record::Unrow {
            id,
            last: Some(last),
        });
        let changed = std::mem::take(&mut self.changed);
        let standing = changed.into_iter().filter_map(|id| self.record(id));
        gone.chain(standing).collect()
    }
}

fn own_banner(entry: &Entry) -> Option<(String, String)> {
    let tagged = !entry.tag.is_empty();
    tagged.then(|| (entry.program.clone(), entry.tag.clone()))
}

fn banners_it_may_stand_under(entry: &Entry) -> impl Iterator<Item = (String, String)> {
    let conversation = message_of(&entry.link).map(|(conversation, _)| conversation);
    let its_group = conversation.map(|conversation| (entry.program.clone(), conversation));
    own_banner(entry).into_iter().chain(its_group)
}

/// The copies pushes carried here, each by its own name, oldest first, at most [`CARRIED_KEPT`] of them.
#[derive(Default)]
struct Carried {
    copies: Vec<(u64, Arc<Entry>)>,
    changed: BTreeSet<u64>,
}

impl Carried {
    fn push(&mut self, copy: Entry) {
        let parts = [
            &copy.program,
            &copy.tag,
            &copy.link,
            &copy.title,
            &copy.body,
        ];
        let parts = parts.map(String::as_str);
        let mut keys = (0..).map(|nth| named(&parts, nth));
        let key = keys.find(|key| self.of(*key).is_none()).unwrap_or(0);
        self.copies.push((key, Arc::new(copy)));
        self.changed.insert(key);
        if self.copies.len() > CARRIED_KEPT {
            let (oldest, _) = self.copies.remove(0);
            self.changed.insert(oldest);
        }
    }

    fn of(&self, key: u64) -> Option<&Arc<Entry>> {
        let copy = self.copies.iter().find(|(name, _)| *name == key);
        copy.map(|(_, copy)| copy)
    }

    fn put(&mut self, key: u64, copy: Arc<Entry>) {
        match self.copies.iter_mut().find(|(name, _)| *name == key) {
            Some((_, kept)) => *kept = copy,
            None => self.copies.push((key, copy)),
        }
    }

    fn drop_copy(&mut self, key: u64) {
        self.copies.retain(|(name, _)| *name != key);
    }

    fn take(&mut self, is_twin: impl Fn(&Entry) -> bool) -> bool {
        let twin = self.copies.iter().position(|(_, copy)| is_twin(copy));
        let Some(twin) = twin else {
            return false;
        };
        let (key, _) = self.copies.remove(twin);
        self.changed.insert(key);
        true
    }

    fn take_of_another(&mut self, chain: &str) -> Vec<Arc<Entry>> {
        let strays = |(_, copy): &mut (u64, Arc<Entry>)| names_another(&copy.link, chain);
        let strays = self.copies.extract_if(.., strays);
        let (keys, strays): (Vec<u64>, Vec<_>) = strays.unzip();
        self.changed.extend(keys);
        strays
    }
}

/// A chain's journal on disk: how many records it holds, and whether its next write must be whole.
struct Journal {
    path: PathBuf,
    records: usize,
    whole_next: bool,
}

/// One write of a chain's journal: this instance's records after what the file holds, whichever instance
/// wrote it, or `whole`, both as one record for each thing they leave standing. They are put into
/// bytes as they land, never where they were taken: that is under the centre's lock.
pub(super) struct Save {
    path: PathBuf,
    records: Vec<Record>,
    whole: bool,
}

impl Save {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) async fn land(self) {
        let records = encoded(&self.records);
        let landing = match self.whole {
            true => whole_after(&self.path, records),
            false => disk::append(&self.path, records),
        };
        let _ = landing.await;
    }
}

fn whole_after(path: &Path, records: Vec<u8>) -> disk::Landing {
    let named = path.to_owned();
    disk::change(path, move |kept| {
        let every = [kept.unwrap_or_default(), b"\n", &records].concat();
        Ok(Some(encoded(&Log::replayed(&every, &named).every_record())))
    })
}

/// One chain's log: its rows, how far the reader read, the copies pushes carried here, the
/// banners standing under each tag, and its journal.
#[derive(Default)]
pub(crate) struct Log {
    journal: Option<Journal>,
    pub(super) rows: Rows,
    carried: Carried,
    pub(super) reads: Reads,
    others: BTreeMap<u64, Reads>,
    starts: BTreeMap<String, u64>,
    starts_changed: BTreeSet<String>,
    /// The banners that come down by themselves or are a call, by tag, each with its `until`.
    pub(super) until: HashMap<String, u64>,
    pub(super) calls: HashMap<String, String>,
    pub(super) place_moves: BTreeMap<String, u64>,
    pub(super) moved_places: BTreeSet<(u64, String)>,
    pub(super) logged: Option<u64>,
}

impl Log {
    /// `chain`'s log off the disk, less what was carried into it of another network.
    pub(crate) fn of(chain: &str, path: Option<PathBuf>) -> Self {
        let mut log = Self::read(path);
        for stray in log.carried.take_of_another(chain) {
            let row = log.rows.get(stray.id);
            if row.is_some_and(|row| row.link == stray.link) {
                log.rows.remove(stray.id);
            }
        }
        log
    }

    fn read(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            return Log::default();
        };
        let mut log = match crate::contract::os().disk().read(&path) {
            Ok(kept) => Log::replayed(&kept.unwrap_or_default(), &path),
            Err(error) => {
                tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "notification log unreadable, not saving over it");
                Log::default()
            }
        };
        for (_, copy) in &log.carried.copies {
            let pending = log.rows.get(copy.id).is_some_and(|row| {
                row.filing() == Filing::Posted
                    && row.link == copy.link
                    && row.tag == copy.tag
                    && message_of(&row.link).is_some()
            });
            if pending {
                log.rows.refile(copy.id, |row| row.pending = true);
            }
        }
        log.rows.changed.clear();
        log.rows.alerts.take_changed();
        log.rows.see_alerts_another_instance_read();
        log.carried.changed.clear();
        for reads in log.everyones_reads() {
            reads.take_changed();
        }
        log.show_as_new_what_is_past_each_place();
        log
    }

    fn replayed(bytes: &[u8], path: &Path) -> Self {
        let mut log = Log::default();
        let (mut records, mut cut_short) = (0, 0);
        for line in bytes
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
        {
            match serde_json::from_slice::<Record>(line) {
                Ok(record) => log.apply(record),
                Err(_) => cut_short += 1,
            }
            records += 1;
        }
        if cut_short > 0 {
            tracing::warn!(target: "ducktape::app", path = %path.display(), cut_short, "notification log records cut short, left out");
        }
        let ends_on_a_record = bytes.last().is_none_or(|byte| *byte == b'\n');
        log.journal = Some(Journal {
            path: path.to_owned(),
            records,
            whole_next: cut_short > 0 || !ends_on_a_record,
        });
        log
    }

    fn apply(&mut self, record: Record) {
        match record {
            Record::Row { arrival, entry } => {
                self.rows.arrivals = self.rows.arrivals.max(arrival);
                self.rows.join(arrival, entry);
            }
            Record::Unrow { id, last } => self.rows.drop_seen(id, last),
            Record::Place {
                conversation,
                position,
                told,
            } => {
                let place = ReadMark::Conversation(place_of(&conversation, &position));
                self.reads.join(&place, told);
                if let Some(place) = self.reads.places.get_mut(&conversation) {
                    place.ahead = position.ahead;
                }
            }
            Record::Read { mark, told } => {
                self.reads.join(&mark, told);
            }
            Record::Reader(reader) => {
                self.follow_record_of(reader);
            }
            Record::Taken(through) => self.reads.take_through(through),
            Record::Display {
                conversation,
                after,
            } => {
                self.starts.entry(conversation).or_insert(after);
            }
            Record::Carried { key, entry } => self.carried.put(key, entry),
            Record::Uncarried { key } => self.carried.drop_copy(key),
            Record::Alert { change, stands } => self.rows.alerts.put(change, stands),
        }
    }

    pub(super) fn moved_at(&mut self, moves: u64) {
        let places = || self.reads.places.keys().cloned();
        self.place_moves = places().map(|at| (at, moves)).collect();
        self.moved_places = places().map(|at| (moves, at)).collect();
    }

    fn everyones_reads(&mut self) -> impl Iterator<Item = &mut Reads> {
        self.others.values_mut().chain([&mut self.reads])
    }

    pub(super) fn unsaved(&mut self) -> Option<Save> {
        let changes = self.changes();
        let read: usize = self.everyones_reads().map(|reads| reads.records()).sum();
        let kept = self.starts.len() + self.carried.copies.len() + self.rows.alerts.len();
        let live = self.rows.len() + read + kept;
        let journal = self.journal.as_ref()?;
        let nothing_to_write = changes.is_empty() && !journal.whole_next;
        if nothing_to_write {
            return None;
        }
        let outgrown = journal.records + changes.len() > 2 * live;
        let whole = journal.whole_next || outgrown;
        let records = match whole {
            true => live,
            false => journal.records + changes.len(),
        };
        let journal = self.journal.as_mut()?;
        journal.records = records;
        journal.whole_next = false;
        Some(Save {
            path: journal.path.clone(),
            records: changes,
            whole,
        })
    }

    fn changes(&mut self) -> Vec<Record> {
        let mut records = self.rows.changes();
        for reads in self.everyones_reads() {
            if let Some(changed) = reads.take_changed() {
                records.extend(read_records(reads, changed));
            }
        }
        for conversation in std::mem::take(&mut self.starts_changed) {
            if let Some(&after) = self.starts.get(&conversation) {
                records.push(Record::Display {
                    conversation,
                    after,
                });
            }
        }
        for key in std::mem::take(&mut self.carried.changed) {
            records.push(match self.carried.of(key) {
                Some(entry) => Record::Carried {
                    key,
                    entry: entry.clone(),
                },
                None => Record::Uncarried { key },
            });
        }
        let alerts = self.rows.alerts.take_changed().into_iter();
        records.extend(alerts.map(|(change, stands)| Record::Alert { change, stands }));
        records
    }

    fn every_record(&self) -> Vec<Record> {
        let rows = (self.rows.by_arrival.iter()).map(|(&(_, arrival), entry)| Record::Row {
            arrival,
            entry: entry.clone(),
        });
        let everyones = self.others.values().chain([&self.reads]);
        let read = everyones.flat_map(|reads| read_records(reads, reads.subjects()));
        let carried = (self.carried.copies.iter()).map(|(key, entry)| Record::Carried {
            key: *key,
            entry: entry.clone(),
        });
        let starts = self
            .starts
            .iter()
            .map(|(conversation, &after)| Record::Display {
                conversation: conversation.clone(),
                after,
            });
        let alerts = self.rows.alerts.all();
        let alerts = alerts.map(|(change, stands)| Record::Alert { change, stands });
        (rows.chain(read).chain(starts))
            .chain(carried)
            .chain(alerts)
            .collect()
    }

    pub(super) fn expire(&mut self, now: i64) {
        let before = now.saturating_sub(READ_KEPT_FOR);
        let old = self.rows.iter().take_while(|entry| entry.at < before);
        let done_with = old.filter(|entry| entry.read && !entry.waiting);
        let gone: Vec<u64> = done_with.map(|entry| entry.id).collect();
        for id in gone {
            self.rows.remove(id);
        }
    }

    pub(super) fn alert_logged(&mut self, alert: Option<u64>) {
        match (self.logged, alert) {
            (Some(row), Some(change)) => self.rows.file_alert(change, row),
            (Some(row), None) => self.rows.forget_alerts_if_read(row),
            (None, _) => {}
        }
    }

    pub(super) fn carry(&mut self, notice: &Notice, tag: &str, at: i64) -> u64 {
        self.expire(at);
        let earlier = self.rows.row_of_changes(&notice.program, tag, &notice.link);
        let earlier = earlier.map(|row| row.id);
        let earlier = earlier.and_then(|id| self.rows.remove(id));
        let earlier = earlier.map(Arc::unwrap_or_clone).unwrap_or_default();
        let mut entry = Entry {
            program: notice.program.clone(),
            view: notice.program.clone(),
            title: notice.title.clone(),
            body: notice.body.clone(),
            tag: tag.to_owned(),
            link: notice.link.clone(),
            at,
            count: earlier.count + 1,
            pending: true,
            read: false,
            rings: notice.kind == NoticeKind::Call,
            until: notice.until,
            change: notice.change,
            ..earlier
        };
        entry.id = self.rows.id_of(&entry);
        let id = entry.id;
        self.carried.push(entry.clone());
        self.rows.add(entry);
        id
    }

    pub(super) fn start_display(&mut self, start: ReadStart) -> bool {
        let name = start.conversation;
        if self.reads.places.get(&name).is_some_and(|p| p.since != 0) {
            return false;
        }
        let std::collections::btree_map::Entry::Vacant(slot) = self.starts.entry(name.clone())
        else {
            return false;
        };
        slot.insert(start.display_after);
        self.starts_changed.insert(name);
        true
    }

    pub(super) fn part_read(&self, part: &ReadPart) -> PartRead {
        let position = self.reads.places.get(&part.conversation);
        let cursor = position.map_or(0, |p| p.cursor(part.thread));
        let read_to = Some(cursor).filter(|to| *to != 0);
        let display_after = self
            .starts
            .get(&part.conversation)
            .copied()
            .or_else(|| position.map(|p| p.since).filter(|since| *since != 0));
        let unread = self
            .rows
            .unread
            .parts
            .get(&part.conversation)
            .and_then(|parts| parts.get(&part.thread));
        let past = (Bound::Excluded((cursor, u64::MAX)), Bound::Unbounded);
        PartRead {
            read_to,
            display_after,
            unread_notices: unread.map_or(0, |ids| ids.range(past).count() as u32),
            unseen_notices: unread.map_or(0, |ids| ids.len() as u32),
        }
    }

    fn join(&mut self, mark: &ReadMark, record_holds_it: bool, moves: &mut u64) -> Joined {
        let joined = self.reads.join(mark, record_holds_it);
        if let (true, ReadMark::Conversation(place)) = (joined.read_on, mark) {
            *moves += 1;
            let at = place.conversation.clone();
            if let Some(was) = self.place_moves.insert(at.clone(), *moves) {
                self.moved_places.remove(&(was, at.clone()));
            }
            self.moved_places.insert((*moves, at));
        }
        joined
    }

    fn read_by(&mut self, mark: &ReadMark) -> Vec<Arc<Entry>> {
        let passed: Vec<(u64, Passed)> = match mark {
            ReadMark::Conversation(place) => {
                let looked_at = Passed {
                    read: true,
                    done: false,
                };
                let conversation = &place.conversation;
                let told = position_of(place);
                let kept = self.reads.places.get(conversation).unwrap_or(&told);
                let ids = self.rows.looked_at(conversation, [&told, kept]);
                ids.into_iter().map(|id| (id, looked_at)).collect()
            }
            _ => (self.rows.about(mark).into_iter())
                .filter_map(|id| Some((id, self.reads.passed(self.rows.get(id)?))))
                .collect(),
        };
        let read: Vec<Arc<Entry>> = (passed.into_iter())
            .filter_map(|(id, passed)| self.rows.pass(id, passed))
            .collect();
        if let ReadMark::Conversation(place) = mark {
            read.iter().for_each(|row| self.looked_at(row));
            self.show_as_new_what_is_past(&place.conversation);
        }
        read
    }

    fn show_as_new_what_is_past(&mut self, conversation: &str) {
        let nowhere = ReadPosition::default();
        let place = self.reads.places.get(conversation).unwrap_or(&nowhere);
        self.rows.show_as_new_past(conversation, place);
    }

    pub(super) fn show_as_new_what_is_past_each_place(&mut self) {
        let conversations: Vec<String> = self.rows.unread.parts.keys().cloned().collect();
        for conversation in conversations {
            self.show_as_new_what_is_past(&conversation);
        }
    }

    fn banners_of(&mut self, read: &[Arc<Entry>]) -> Banners {
        let banners: Banners = read.iter().filter_map(|row| own_banner(row)).collect();
        for (program, tag) in &banners {
            self.until.remove(&format!("{program}/{tag}"));
        }
        banners
    }

    pub(super) fn shown(&mut self, place: &ReadPlace, moves: &mut u64) -> Option<Banners> {
        let mark = ReadMark::Conversation(place.clone());
        let joined = self.join(&mark, false, moves);
        let read = self.read_by(&mark);
        let changed = joined.moved || !read.is_empty();
        changed.then(|| self.banners_of(&read))
    }

    pub(super) fn read_here(&mut self, mark: &ReadMark) {
        self.reads.join(mark, false);
    }

    /// The person read this row where it is listed, or on its banner ([`ReadPosition::read_by_hand`]).
    pub(super) fn read_by_hand(&mut self, row: &Entry) {
        if let Some((conversation, seq)) = linked(row) {
            self.reads.read_by_hand(&conversation, row.thread, seq);
            self.looked_at(row);
        }
    }

    /// The message of this row was looked at. Where its conversation is read past it and forgot that look,
    /// its notice is told read by itself.
    fn looked_at(&mut self, row: &Entry) {
        let forgotten = linked(row).is_some_and(|(conversation, seq)| {
            let place = self.reads.places.get(&conversation);
            place.is_some_and(|p| p.passed(row.thread, seq) && !p.saw(row.thread, seq))
        });
        if let (true, Some(seen)) = (forgotten, row.change) {
            self.read_here(&ReadMark::Notice {
                program: row.program.clone(),
                tag: row.tag.clone(),
                seen,
            });
        }
    }

    pub(super) fn message_logged(&mut self, link: &str) {
        if let Some((conversation, _)) = message_of(link) {
            self.show_as_new_what_is_past(&conversation);
        }
    }

    pub(super) fn mark_all_read(&mut self) -> Vec<Arc<Entry>> {
        let read = self.rows.read_all();
        if let Some(through) = self.rows.newest {
            self.read_here(&ReadMark::Everything { through });
        }
        read
    }

    pub(super) fn passed(&self, program: &str, post: &Notification, about: &About) -> Passed {
        self.reads.passed(&Entry {
            program: program.to_owned(),
            item: about.item.clone(),
            tag: post.tag.clone(),
            link: post.link.clone(),
            change: about.change,
            ..Entry::default()
        })
    }

    pub(super) fn follow_record_of(&mut self, reader: u64) -> bool {
        let follows = self.reads.follows();
        if follows.is_some_and(|follows| follows.reader == reader) {
            return false;
        }
        if let Some(follows) = follows {
            let theirs = self.others.remove(&reader).unwrap_or_default();
            let left = std::mem::replace(&mut self.reads, theirs);
            self.others.insert(follows.reader, left);
        }
        if self.reads.follows().is_none() {
            self.reads.follow(reader);
        }
        true
    }

    pub(super) fn recorded(&mut self, marks: &[ReadMark]) {
        for mark in marks {
            self.reads.join(mark, true);
        }
    }

    pub(super) fn take_in(&mut self, taken: &ReadsTaken, moves: &mut u64) -> Banners {
        let mut read = Vec::new();
        for mark in &taken.marks {
            self.join(mark, true, moves);
            read.extend(self.read_by(mark));
        }
        self.reads.take_through(taken.through);
        self.banners_of(&read)
    }

    pub(super) fn raised(&mut self, notice: &Notice) {
        if notice.tag.is_empty() {
            return;
        }
        match notice.kind == NoticeKind::Call || notice.until != 0 {
            true => self.until.insert(notice.tag.clone(), notice.until),
            false => self.until.remove(&notice.tag),
        };
    }

    pub(super) fn log(
        &mut self,
        program: &str,
        view: &str,
        post: Notification,
        about: About,
        wall: i64,
    ) -> bool {
        self.expire(wall);
        let rings = rings(&post);
        let filing = about.filing();
        let message = message_of(&post.link).is_some();
        let waiting = post.attention && !about.done;
        let of_a_change = filing == Filing::Attributed;
        let shown = of_a_change && (self.carried).take(|copy| copy.change == about.change);
        let standing = (self.rows.row_of_changes(program, &post.tag, &post.link))
            .filter(|_| of_a_change)
            .cloned();
        let told = (standing.as_ref()).filter(|row| {
            row.filing() == Filing::Pending && (message || row.change >= about.change)
        });
        let let_go_since = shown && standing.is_none();
        if let_go_since {
            self.logged = None;
            return true;
        }
        if let Some(row) = told {
            self.logged = Some(row.id);
            let a_later_one_is_told = !message && row.change > about.change;
            if a_later_one_is_told {
                return true;
            }
            let (id, opened) = (row.id, row.read);
            if let (true, false, Some(seen)) = (opened, message, about.change) {
                self.read_here(&ReadMark::Notice {
                    program: program.to_owned(),
                    tag: post.tag.clone(),
                    seen,
                });
            }
            self.rows.refile(id, |row| {
                row.pending = false;
                row.read |= about.read;
                row.attributed = true;
                row.change = about.change;
                row.at = about.at.unwrap_or(row.at);
                row.item = about.item;
                row.item_title = about.title;
                row.thread = about.thread;
                row.view = view.to_owned();
                row.link = post.link;
                row.body = post.body;
                row.title = post.title;
                row.rings = rings;
                row.until = post.until;
                row.waiting = waiting;
                row.attention = post.attention;
            });
            if let Some(row) = self.rows.get(id).filter(|_| opened).cloned() {
                self.read_by_hand(&row);
            }
            return true;
        }
        let folded = (self.rows.under_tag(&post.tag))
            .find(|entry| {
                let posted = entry.filing() == Filing::Posted;
                entry.program == program && posted != of_a_change
            })
            .map(|entry| entry.id);
        let folded = folded.and_then(|id| self.rows.remove(id));
        let at = about.at.unwrap_or(wall);
        let mut entry = match folded.map(Arc::unwrap_or_clone) {
            Some(mut entry) => {
                entry.count += 1;
                entry.read = about.read;
                entry.pending = false;
                entry.attributed = of_a_change;
                entry.thread = about.thread;
                entry.title = post.title;
                entry.body = post.body;
                entry.link = post.link;
                entry.view = view.to_owned();
                entry.at = at;
                entry.rings = rings;
                entry.until = post.until;
                entry.waiting = waiting;
                entry.attention = post.attention;
                entry.change = about.change;
                entry.item = about.item;
                entry.item_title = about.title;
                entry
            }
            None => Entry {
                id: 0,
                program: program.to_owned(),
                view: view.to_owned(),
                title: post.title,
                body: post.body,
                own: None,
                tag: post.tag,
                link: post.link,
                at,
                count: 1,
                read: about.read,
                thread: about.thread,
                pending: false,
                attributed: of_a_change,
                change: about.change,
                attention: post.attention,
                waiting,
                rings,
                until: post.until,
                item: about.item,
                item_title: about.title,
            },
        };
        entry.id = self.rows.id_of(&entry);
        self.logged = Some(entry.id);
        self.rows.add(entry);
        shown
    }
}

fn read_records(reads: &Reads, subjects: BTreeSet<Subject>) -> Vec<Record> {
    let follows = reads.follows();
    let whose = follows.map(|follows| Record::Reader(follows.reader));
    let taken = follows.map(|follows| Record::Taken(follows.taken));
    let read = subjects.iter().filter_map(|subject| {
        let told = !reads.owes(subject);
        Some(match subject {
            Subject::Conversation(conversation) => Record::Place {
                conversation: conversation.clone(),
                position: reads.places.get(conversation)?.clone(),
                told,
            },
            _ => Record::Read {
                mark: reads.mark(subject)?,
                told,
            },
        })
    });
    whose.into_iter().chain(read).chain(taken).collect()
}

fn encoded(records: &[Record]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for record in records {
        if let Ok(line) = serde_json::to_vec(record) {
            bytes.extend_from_slice(&line);
            bytes.push(b'\n');
        }
    }
    bytes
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
    Some(notifications_dir().join(format!("{file}.jsonl")))
}

/// The conversation a message's link names and its number there: the link of a numbered thing said
/// about a resource, whichever program it is under.
pub(super) fn message_of(link: &str) -> Option<(String, u64)> {
    let link = ducklink::Link::parse(link).ok()?;
    let tail: Vec<&str> = link.tail.iter().map(String::as_str).collect();
    let named = ResourcePath::read(&tail)?;
    let seq = named.number?;
    Some((named.place().segments().join("/"), seq))
}

/// Whether `link` is of another network than `chain`.
pub(super) fn names_another(link: &str, chain: &str) -> bool {
    ducklink::Link::parse(link).is_ok_and(|link| link.chain.to_string() != chain)
}

pub(super) fn looked_at(
    places: &BTreeMap<String, ReadPosition>,
    link: &str,
    thread: Option<u64>,
) -> bool {
    message_of(link)
        .is_some_and(|(at, seq)| (places.get(&at)).is_some_and(|place| place.saw(thread, seq)))
}

pub(super) fn position_of(place: &ReadPlace) -> ReadPosition {
    ReadPosition {
        since: place.since,
        timeline: place.read_to,
        threads: place.threads.iter().copied().collect(),
        unseen: place.unseen.clone(),
        ..ReadPosition::default()
    }
}

pub(super) fn place_of(conversation: &str, position: &ReadPosition) -> ReadPlace {
    ReadPlace {
        conversation: conversation.to_owned(),
        read_to: position.timeline,
        threads: (position.threads.iter())
            .map(|(root, to)| (*root, *to))
            .collect(),
        since: position.since,
        unseen: position.unseen.clone(),
    }
}

pub(super) fn program_of(conversation: &str) -> Option<String> {
    let path: Vec<&str> = conversation.split('/').collect();
    Some(ResourcePath::read(&path)?.program)
}

#[cfg(test)]
pub(super) fn stored_rows(path: &Path) -> Vec<Entry> {
    Log::read(Some(path.to_owned()))
        .rows
        .iter()
        .map(|row| Entry::clone(row))
        .collect()
}
