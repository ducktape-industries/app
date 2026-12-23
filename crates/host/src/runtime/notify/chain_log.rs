//! One chain's notification log: its rows in the order they came, found by id and by the
//! conversation each links to, the reader's places there, and the copies pushes carried here,
//! kept on disk as a journal (`<chain>.jsonl`) that takes each change as a record of its own, from
//! every instance of the app that has the chain open: what a record names, it names as any other would.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use conversations::ReadPosition;
use view_wire::methods::{Notification, PartRead, ReadPart, ReadStart, SlotItem};

use crate::disk;

use super::center::{
    About, CARRIED_KEPT, DEVICE_ROW_ID_BIT, Entry, Filing, Notice, UnreadItem, WEEK,
    notifications_dir, ringing_until,
};

pub(super) const READ_KEPT_FOR: i64 = WEEK;

/// One line of a chain's journal: a row, a read place or a carried copy as it now stands, or gone.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum Record {
    /// A row as it stands, and its turn among rows that came in the same second.
    Row {
        arrival: u64,
        entry: Entry,
    },
    /// A row taken out, `last` seen at that second with that count; none from an older build.
    Unrow {
        id: u64,
        #[serde(default)]
        last: Option<Seen>,
    },
    /// Where the reader has read a conversation to.
    Place {
        conversation: String,
        position: ReadPosition,
    },
    Display {
        conversation: String,
        after: u64,
    },
    /// A copy a push carried here, waiting for this device's own run of it.
    Carried {
        key: u64,
        entry: Entry,
    },
    /// A carried copy matched or let go.
    Uncarried {
        key: u64,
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
/// either; else the later one's words stand.
fn joined(kept: (u64, Entry), more: (u64, Entry)) -> (u64, Entry) {
    let same = kept.1.count == more.1.count;
    let rank = |entry: &Entry| match same {
        true => (!entry.pending_message, entry.at, entry.count),
        false => (true, entry.at, entry.count),
    };
    let ((arrival, mut entry), other) = match rank(&more.1) < rank(&kept.1) {
        true => (kept, more.1),
        false => (more, kept.1),
    };
    if same {
        entry.waiting &= other.waiting || !other.attention;
        if other.read {
            entry.read = true;
            entry.ring_until = entry.ring_until.min(other.ring_until);
        }
    }
    (arrival, entry)
}

/// A chain's rows: in the order they came (their second, then their turn), by id, and by the
/// conversation and message each links to; and the ids changed since the journal last took them.
#[derive(Default)]
pub(super) struct Rows {
    by_arrival: BTreeMap<(i64, u64), Entry>,
    key_of: HashMap<u64, (i64, u64)>,
    by_message: HashMap<(String, String, String), u64>,
    by_item: HashMap<(String, String), BTreeSet<u64>>,
    arrivals: u64,
    changed: BTreeSet<u64>,
    removed: BTreeMap<u64, Seen>,
    unread: Unread,
}

type ByPart = HashMap<Option<u64>, BTreeSet<(u64, u64)>>;
type ByItem = HashMap<(String, String), BTreeSet<(i64, u64, u64)>>;

#[derive(Default)]
struct Unread {
    parts: HashMap<String, ByPart>,
    destinations: ByItem,
    total: usize,
    in_conversation: BTreeMap<(String, String), u32>,
    items: BTreeMap<(String, String), UnreadItem>,
    moved: BTreeSet<(u64, String, String)>,
    moved_at: HashMap<(String, String), u64>,
    moves: u64,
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
        match up {
            true => self.total += 1,
            false => self.total -= 1,
        }
        self.tally_item(entry, arrival, up);
        let Some((conversation, seq)) = linked(entry) else {
            return;
        };
        let Some(program) = program_of(&conversation) else {
            return;
        };
        let parts = self.parts.entry(conversation.clone()).or_default();
        let ids = parts.entry(entry.thread).or_default();
        let key = (seq, entry.id);
        if up {
            ids.insert(key);
        } else {
            ids.remove(&key);
            if ids.is_empty() {
                parts.remove(&entry.thread);
            }
            if parts.is_empty() {
                self.parts.remove(&conversation);
            }
        }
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
        let key = (entry.program.clone(), entry.item.clone());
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

    pub(super) fn iter(&self) -> std::collections::btree_map::Values<'_, (i64, u64), Entry> {
        self.by_arrival.values()
    }

    pub(super) fn get(&self, id: u64) -> Option<&Entry> {
        self.by_arrival.get(self.key_of.get(&id)?)
    }

    pub(super) fn message(&self, program: &str, tag: &str, link: &str) -> Option<u64> {
        self.by_message
            .get(&(program.to_owned(), tag.to_owned(), link.to_owned()))
            .copied()
    }

    fn refile(&mut self, id: u64, amend: impl FnOnce(&mut Entry)) {
        let Some(&(_, arrival)) = self.key_of.get(&id) else {
            return;
        };
        let Some(mut entry) = self.take(id) else {
            return;
        };
        amend(&mut entry);
        self.place(arrival, entry);
        self.changed.insert(id);
    }

    pub(super) fn change(&mut self, id: u64, change: impl FnOnce(&mut Entry)) -> Option<Entry> {
        let key = *self.key_of.get(&id)?;
        let entry = self.by_arrival.get_mut(&key)?;
        let read = entry.read;
        change(entry);
        self.changed.insert(id);
        if entry.read != read {
            self.unread.tally(entry, key.1, !entry.read);
        }
        Some(entry.clone())
    }

    pub(super) fn unread(&self) -> usize {
        self.unread.total
    }

    pub(super) fn unread_items(&self) -> Vec<UnreadItem> {
        self.unread.items.values().cloned().collect()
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
            let Some(entry) = self.get(id).filter(|entry| !entry.read || entry.waiting) else {
                continue;
            };
            if !entry.tag.is_empty() {
                taken.insert((entry.program.clone(), entry.tag.clone()));
            }
            if let Some((conversation, _)) = message_of(&entry.link) {
                taken.insert((entry.program.clone(), conversation));
            }
            self.change(id, |entry| {
                entry.read = true;
                entry.waiting = false;
            });
        }
        taken.into_iter().collect()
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

    pub(super) fn first(&self, matches: impl Fn(&Entry) -> bool) -> Option<u64> {
        self.iter()
            .find(|entry| matches(entry))
            .map(|entry| entry.id)
    }

    pub(super) fn last(&self, matches: impl Fn(&Entry) -> bool) -> Option<u64> {
        self.iter()
            .rev()
            .find(|entry| matches(entry))
            .map(|entry| entry.id)
    }

    pub(super) fn update(&mut self, mut change: impl FnMut(&mut Entry) -> bool) -> bool {
        let mut changed = false;
        for (&(_, arrival), entry) in &mut self.by_arrival {
            let read = entry.read;
            if change(entry) {
                self.changed.insert(entry.id);
                if entry.read != read {
                    self.unread.tally(entry, arrival, !entry.read);
                }
                changed = true;
            }
        }
        changed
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
        self.place(self.arrivals, entry);
    }

    pub(super) fn remove(&mut self, id: u64) -> Option<Entry> {
        let entry = self.take(id)?;
        self.removed.insert(id, seen(&entry));
        Some(entry)
    }

    fn join(&mut self, arrival: u64, entry: Entry) {
        let stood = self.key_of.get(&entry.id).map(|key| key.1);
        let (arrival, entry) = match (stood, self.take(entry.id)) {
            (Some(stood), Some(kept)) => joined((stood, kept), (arrival, entry)),
            _ => (arrival, entry),
        };
        self.place(arrival, entry);
    }

    /// The row another record took out, unless a later notice than it saw is in it by now.
    fn drop_seen(&mut self, id: u64, last: Option<Seen>) {
        let row = self.get(id).map(seen);
        let later = row.zip(last).is_some_and(|(row, last)| {
            let (another, after) = (row.1 != last.1, row.0 > last.0);
            another & after
        });
        if !later {
            self.take(id);
        }
    }

    pub(super) fn retain(&mut self, keep: impl Fn(&Entry) -> bool) {
        let gone: Vec<u64> = (self.iter().filter(|entry| !keep(entry)))
            .map(|entry| entry.id)
            .collect();
        for id in gone {
            self.remove(id);
        }
    }

    fn place(&mut self, arrival: u64, entry: Entry) {
        self.take(entry.id);
        if !entry.read {
            self.unread.tally(&entry, arrival, true);
        }
        if !entry.item.is_empty() {
            let key = (entry.program.clone(), entry.item.clone());
            self.by_item.entry(key).or_default().insert(entry.id);
        }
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

    fn take(&mut self, id: u64) -> Option<Entry> {
        let key = self.key_of.remove(&id)?;
        let entry = self.by_arrival.remove(&key)?;
        if !entry.read {
            self.unread.tally(&entry, key.1, false);
        }
        let key = (entry.program.clone(), entry.item.clone());
        let emptied = self.by_item.get_mut(&key).is_some_and(|ids| {
            ids.remove(&id);
            ids.is_empty()
        });
        if emptied {
            self.by_item.remove(&key);
        }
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

    fn passed(&mut self, conversation: &str, told: &ReadPosition, moved_since: bool) -> bool {
        let Some(parts) = self.unread.parts.get(conversation) else {
            return false;
        };
        let mut passed = Vec::new();
        let mut through = |thread| {
            if let Some(ids) = parts.get(&thread) {
                let to = told.cursor(thread);
                passed.extend(ids.range(..=(to, u64::MAX)).map(|&(_, id)| id));
            }
        };
        if moved_since {
            parts.keys().copied().for_each(through);
        } else {
            through(None);
            told.threads.keys().copied().map(Some).for_each(through);
        }
        let read = !passed.is_empty();
        for id in passed {
            self.change(id, |entry| entry.read = true);
        }
        read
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

/// The copies pushes carried here, each by its own name, oldest first, at most [`CARRIED_KEPT`] of them.
#[derive(Default)]
struct Carried {
    copies: Vec<(u64, Entry)>,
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
        self.copies.push((key, copy));
        self.changed.insert(key);
        if self.copies.len() > CARRIED_KEPT {
            let (oldest, _) = self.copies.remove(0);
            self.changed.insert(oldest);
        }
    }

    fn of(&self, key: u64) -> Option<&Entry> {
        let copy = self.copies.iter().find(|(name, _)| *name == key);
        copy.map(|(_, copy)| copy)
    }

    fn put(&mut self, key: u64, copy: Entry) {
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
}

/// A chain's journal on disk: how many records it holds, whether its next write must be whole,
/// and the old files it takes over once written whole.
struct Journal {
    path: PathBuf,
    records: usize,
    whole_next: bool,
    moved_from: Vec<PathBuf>,
}

/// One write of a chain's journal: this instance's records after what the file holds, whichever instance
/// wrote it, or `whole`, both as one record for each thing they leave standing.
pub(super) struct Save {
    path: PathBuf,
    records: Vec<u8>,
    whole: bool,
    moved_from: Vec<PathBuf>,
}

impl Save {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) async fn land(self) {
        let landing = match self.whole {
            true => whole_after(&self.path, self.records),
            false => disk::append(&self.path, self.records),
        };
        if landing.await.is_err() {
            return;
        }
        for moved in &self.moved_from {
            if let Err(error) = disk::change(moved, |_| Ok(None)).await {
                tracing::warn!(target: "ducktape::app", path = %moved.display(), %error, "old notification file not removed");
            }
        }
    }
}

fn whole_after(path: &Path, records: Vec<u8>) -> disk::Landing {
    let named = path.to_owned();
    disk::change(path, move |kept| {
        let every = [kept.unwrap_or_default(), b"\n", &records].concat();
        Ok(Some(encoded(&Log::replayed(&every, &named).every_record())))
    })
}

/// One chain's log: its rows, the reader's places, the copies pushes carried here, the
/// banners standing under each tag, and its journal.
#[derive(Default)]
pub(crate) struct Log {
    journal: Option<Journal>,
    pub(super) rows: Rows,
    carried: Carried,
    pub(super) places: BTreeMap<String, ReadPosition>,
    places_changed: BTreeSet<String>,
    starts: BTreeMap<String, u64>,
    starts_changed: BTreeSet<String>,
    pub(super) until: HashMap<String, u64>,
    pub(super) calls: HashMap<String, String>,
    pub(super) place_moves: BTreeMap<String, u64>,
    pub(super) moved_places: BTreeSet<(u64, String)>,
    pub(super) logged: Option<u64>,
}

impl Log {
    pub(crate) fn of(network: &str) -> Self {
        Self::read(log_path(network))
    }

    pub(crate) fn read(path: Option<PathBuf>) -> Self {
        let Some(path) = path else {
            return Log::default();
        };
        let log = match crate::contract::os().disk().read(&path) {
            Ok(Some(bytes)) => Ok(Log::replayed(&bytes, &path)),
            Ok(None) => Log::carried_over(&path),
            Err(error) => Err(error),
        };
        let mut log = log.unwrap_or_else(|error| {
            tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "notification log unreadable, not saving over it");
            Log::default()
        });
        for (_, copy) in &log.carried.copies {
            let pending = log.rows.get(copy.id).is_some_and(|row| {
                row.filing() == Filing::Posted
                    && row.link == copy.link
                    && row.tag == copy.tag
                    && message_of(&row.link).is_some()
            });
            if pending {
                log.rows.refile(copy.id, |row| row.pending_message = true);
            }
        }
        log.rows.changed.clear();
        log.carried.changed.clear();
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
            moved_from: Vec::new(),
        });
        log
    }

    fn carried_over(path: &Path) -> std::io::Result<Self> {
        let (rows_path, carried_path, places_path) = old_paths(path);
        let rows: Vec<Entry> = old_file(&rows_path)?.unwrap_or_default();
        let mut log = Log::default();
        rows.into_iter().for_each(|entry| log.rows.add(entry));
        let mut moved_from = vec![rows_path];
        match old_file::<Vec<Entry>>(&carried_path) {
            Ok(carried) => {
                (carried.into_iter().flatten()).for_each(|copy| log.carried.push(copy));
                moved_from.push(carried_path);
            }
            Err(error) => left_in_place(&carried_path, &error),
        }
        match old_file::<BTreeMap<String, ReadPosition>>(&places_path) {
            Ok(places) => {
                log.places = places.unwrap_or_default();
                moved_from.push(places_path);
            }
            Err(error) => left_in_place(&places_path, &error),
        }
        log.journal = Some(Journal {
            path: path.to_owned(),
            records: 0,
            whole_next: true,
            moved_from,
        });
        Ok(log)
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
            } => {
                self.places.entry(conversation).or_default().join(&position);
            }
            Record::Display {
                conversation,
                after,
            } => {
                self.starts.entry(conversation).or_insert(after);
            }
            Record::Carried { key, entry } => self.carried.put(key, entry),
            Record::Uncarried { key } => self.carried.drop_copy(key),
        }
    }

    pub(super) fn moved_at(mut self, moves: u64) -> Self {
        self.place_moves = (self.places.keys()).map(|at| (at.clone(), moves)).collect();
        self.moved_places = (self.places.keys()).map(|at| (moves, at.clone())).collect();
        self
    }

    pub(super) fn unsaved(&mut self) -> Option<Save> {
        let changes = self.changes();
        let live =
            self.rows.len() + self.places.len() + self.starts.len() + self.carried.copies.len();
        let journal = self.journal.as_ref()?;
        let nothing_to_write = changes.is_empty() && !journal.whole_next;
        if nothing_to_write {
            return None;
        }
        let outgrown = journal.records + changes.len() > 2 * live;
        let whole = journal.whole_next || outgrown;
        let taking_over = !journal.moved_from.is_empty();
        let unkept = match taking_over {
            true => encoded(&self.every_record()),
            false => encoded(&changes),
        };
        let records = match whole {
            true => live,
            false => journal.records + changes.len(),
        };
        let journal = self.journal.as_mut()?;
        journal.records = records;
        journal.whole_next = false;
        let moved_from = match whole {
            true => std::mem::take(&mut journal.moved_from),
            false => Vec::new(),
        };
        Some(Save {
            path: journal.path.clone(),
            records: unkept,
            whole,
            moved_from,
        })
    }

    fn changes(&mut self) -> Vec<Record> {
        let mut records = self.rows.changes();
        for conversation in std::mem::take(&mut self.places_changed) {
            if let Some(position) = self.places.get(&conversation).cloned() {
                records.push(Record::Place {
                    conversation,
                    position,
                });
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
        records
    }

    fn every_record(&self) -> Vec<Record> {
        let rows = (self.rows.by_arrival.iter()).map(|(&(_, arrival), entry)| Record::Row {
            arrival,
            entry: entry.clone(),
        });
        let places = (self.places.iter()).map(|(conversation, position)| Record::Place {
            conversation: conversation.clone(),
            position: position.clone(),
        });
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
        rows.chain(places).chain(starts).chain(carried).collect()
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

    pub(super) fn carry(&mut self, copy: Entry) {
        self.carried.push(copy);
    }

    pub(super) fn start_display(&mut self, start: ReadStart) -> bool {
        let name = start.conversation;
        if self.places.get(&name).is_some_and(|p| p.since != 0) {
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
        let position = self.places.get(&part.conversation);
        let read_to = position
            .map(|p| p.cursor(part.thread))
            .filter(|to| *to != 0);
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
        PartRead {
            read_to,
            display_after,
            unread_notices: unread.map_or(0, |ids| ids.len() as u32),
        }
    }

    pub(super) fn shown(
        &mut self,
        conversation: &str,
        told: &ReadPosition,
        moves: &mut u64,
    ) -> bool {
        let place = self.places.entry(conversation.to_owned()).or_default();
        let before = place.clone();
        place.join(told);
        let moved = *place != before;
        let moved_since = place.since > before.since;
        if moved {
            *moves += 1;
            if let Some(was) = (self.place_moves).insert(conversation.to_owned(), *moves) {
                self.moved_places.remove(&(was, conversation.to_owned()));
            }
            self.moved_places.insert((*moves, conversation.to_owned()));
            self.places_changed.insert(conversation.to_owned());
        }
        let read = self.rows.passed(conversation, told, moved_since);
        moved || read
    }

    pub(super) fn raised(&mut self, notice: &Notice) {
        if notice.tag.is_empty() {
            return;
        }
        match notice.until {
            0 => self.until.remove(&notice.tag),
            until => self.until.insert(notice.tag.clone(), until),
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
        let ring_until = ringing_until(&post);
        let filing = about.filing();
        let message = message_of(&post.link).is_some();
        let pending = match (message, filing) {
            (true, Filing::Attributed) => {
                self.rows
                    .message(program, &post.tag, &post.link)
                    .filter(|id| {
                        self.rows
                            .get(*id)
                            .is_some_and(|row| row.filing() == Filing::Pending)
                    })
            }
            _ => None,
        };
        let is_twin = |copy: &Entry| {
            let same = copy.program == program && copy.tag == post.tag && copy.link == post.link;
            let matches = match message {
                true => filing == Filing::Attributed,
                false => copy.title == post.title && copy.body == post.body,
            };
            same && matches
        };
        let carried = self.carried.take(is_twin);
        let already_logged = carried || pending.is_some();
        if already_logged {
            self.logged = match message {
                true => pending,
                false => self
                    .rows
                    .last(|row| row.filing() == Filing::Posted && is_twin(row)),
            };
            if let Some(id) = self.logged {
                self.rows.refile(id, |row| {
                    row.pending_message = false;
                    row.read |= about.read;
                    row.attributed = about.attributed;
                    row.item = about.item;
                    row.item_title = about.title;
                    row.thread = about.thread;
                    row.view = view.to_owned();
                    row.body = post.body;
                    row.title = post.title;
                    row.ring_until = ring_until;
                    row.waiting = post.attention;
                    row.attention = post.attention;
                    row.answers = post.answers;
                });
            }
            return true;
        }
        let folded = match post.tag.is_empty() {
            true => None,
            false => self.rows.first(|entry| {
                let under_tag = entry.program == program && entry.tag == post.tag;
                under_tag && entry.filing() == filing
            }),
        };
        let mut entry = match folded.and_then(|id| self.rows.remove(id)) {
            Some(mut entry) => {
                entry.count += 1;
                entry.read = about.read;
                entry.pending_message = false;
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
            None => Entry {
                id: 0,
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
                pending_message: false,
                attributed: about.attributed,
                attention: post.attention,
                answers: post.answers,
                waiting: post.attention,
                ring_until,
                item: about.item,
                item_title: about.title,
            },
        };
        entry.id = self.rows.id_of(&entry);
        self.logged = Some(entry.id);
        self.rows.add(entry);
        false
    }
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

fn old_file<T: serde::de::DeserializeOwned + 'static>(path: &Path) -> std::io::Result<Option<T>> {
    crate::backend::read_or_set_aside(path, |bytes| serde_json::from_slice(bytes))
}

fn left_in_place(path: &Path, error: &std::io::Error) {
    tracing::warn!(target: "ducktape::app", path = %path.display(), %error, "old notification file unreadable, left in place");
}

fn old_paths(journal: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let chain = journal.file_stem().unwrap_or_default().to_string_lossy();
    let named = |name: String| journal.with_file_name(name);
    (
        named(format!("{chain}.json")),
        named(format!("{chain}@carried.json")),
        named(format!("{chain}@read.json")),
    )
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

pub(super) fn message_of(link: &str) -> Option<(String, u64)> {
    let link = ducklink::Link::parse(link).ok()?;
    if link.program != conversations::PROGRAM {
        return None;
    }
    let tail: Vec<&str> = link.tail.iter().map(String::as_str).collect();
    let (at, seq) = conversations::link::of(&tail)?;
    Some((conversations::link::path(&at, None).join("/"), seq?))
}

pub(super) fn read_at(
    places: &BTreeMap<String, ReadPosition>,
    link: &str,
    thread: Option<u64>,
) -> bool {
    message_of(link)
        .is_some_and(|(at, seq)| (places.get(&at)).is_some_and(|place| seq <= place.cursor(thread)))
}

pub(super) fn program_of(conversation: &str) -> Option<String> {
    let path: Vec<&str> = conversation.split('/').collect();
    let (at, _) = conversations::link::of(&path)?;
    Some(at.resource.program)
}

#[cfg(test)]
pub(super) fn stored_rows(path: &Path) -> Vec<Entry> {
    Log::read(Some(path.to_owned()))
        .rows
        .iter()
        .cloned()
        .collect()
}
