//! How far one account read one chain's conversations and notices on this device, and how much of it
//! the account's record holds already: this device's copy of the record every device of the account
//! shares. A mark's numbers only grow, so two devices' join by the furthest.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use view_wire::methods::{ReadMark, ReadPlace};

use super::center::Entry;
use super::chain_log::{message_of, place_of, position_of};

/// How far a conversation is read, as the log keeps it: every place up to `since`, the timeline up to
/// `timeline`, and each thread up to its own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ReadPosition {
    pub(super) since: u64,
    pub(super) timeline: u64,
    pub(super) threads: BTreeMap<u64, u64>,
}

impl ReadPosition {
    pub(super) fn cursor(&self, thread: Option<u64>) -> u64 {
        let own = match thread {
            None => Some(self.timeline),
            Some(root) => self.threads.get(&root).copied(),
        };
        own.unwrap_or_default().max(self.since)
    }

    pub(super) fn join(&mut self, other: &Self) {
        self.since = self.since.max(other.since);
        self.timeline = self.timeline.max(other.timeline).max(self.since);
        for (root, to) in &other.threads {
            let held = self.threads.entry(*root).or_insert(*to);
            *held = (*held).max(*to);
        }
        let since = self.since;
        self.threads.retain(|_, to| *to > since);
    }
}

/// What a mark is about: the record keeps one row of each.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Subject {
    Conversation(String),
    Item(String, String),
    Notice(String, String),
    Everything,
}

impl Subject {
    pub(super) fn of(mark: &ReadMark) -> Self {
        match mark {
            ReadMark::Conversation(place) => Self::Conversation(place.conversation.clone()),
            ReadMark::Item { program, item, .. } => Self::Item(program.clone(), item.clone()),
            ReadMark::Notice { program, tag, .. } => Self::Notice(program.clone(), tag.clone()),
            ReadMark::Everything { .. } => Self::Everything,
        }
    }
}

/// The last change of its subject the person saw the notice of, and the last they were
/// done with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Through {
    seen: u64,
    closed: u64,
}

/// What the marks say of one notice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Passed {
    pub(super) read: bool,
    pub(super) done: bool,
}

/// The account that read this, and the last of its record's reads taken in here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Follows {
    pub(super) reader: u64,
    pub(super) taken: u64,
}

/// What joining another's mark to this device's own came to: whether it moved ours, whether ours
/// says more than theirs did, and whether what every thread of its conversation is read to moved.
#[derive(Clone, Copy, Debug)]
pub(super) struct Joined {
    pub(super) moved: bool,
    further: bool,
    pub(super) moved_since: bool,
}

#[derive(Default)]
pub(super) struct Reads {
    pub(super) places: BTreeMap<String, ReadPosition>,
    through: BTreeMap<Subject, Through>,
    owed: BTreeSet<Subject>,
    changed: BTreeSet<Subject>,
    follows: Option<Follows>,
    follows_changed: bool,
}

impl Reads {
    pub(super) fn follows(&self) -> Option<Follows> {
        self.follows
    }

    pub(super) fn follow(&mut self, reader: u64) {
        self.follows = Some(Follows { reader, taken: 0 });
        self.follows_changed = true;
    }

    pub(super) fn take_through(&mut self, through: u64) {
        let Some(follows) = &mut self.follows else {
            return;
        };
        self.follows_changed |= through > follows.taken;
        follows.taken = follows.taken.max(through);
    }

    pub(super) fn owed(&self) -> impl Iterator<Item = &Subject> {
        self.owed.iter()
    }

    pub(super) fn owes(&self, subject: &Subject) -> bool {
        self.owed.contains(subject)
    }

    pub(super) fn join(&mut self, mark: &ReadMark, record_holds_theirs: bool) -> Joined {
        let subject = Subject::of(mark);
        let joined = match mark {
            ReadMark::Conversation(place) => self.join_place(place),
            ReadMark::Item { seen, closed, .. } => self.join_through(&subject, *seen, *closed),
            ReadMark::Notice { seen, .. } => self.join_through(&subject, *seen, 0),
            ReadMark::Everything { through } => self.join_through(&subject, *through, 0),
        };
        let record_held_ours = !self.owes(&subject);
        let record_holds_the_furthest = match (record_held_ours, record_holds_theirs) {
            (true, true) => true,
            (true, false) => !joined.moved,
            (false, true) => !joined.further,
            (false, false) => false,
        };
        let settled = match record_holds_the_furthest {
            true => self.owed.remove(&subject),
            false => self.owed.insert(subject.clone()),
        };
        let changed = joined.moved || settled;
        if changed {
            self.changed.insert(subject);
        }
        joined
    }

    fn join_place(&mut self, theirs: &ReadPlace) -> Joined {
        let told = position_of(theirs);
        let mut plainly = ReadPosition::default();
        plainly.join(&told);
        let place = self.places.entry(theirs.conversation.clone()).or_default();
        let before = place.clone();
        place.join(&told);
        Joined {
            moved: *place != before,
            further: *place != plainly,
            moved_since: place.since > before.since,
        }
    }

    fn join_through(&mut self, subject: &Subject, seen: u64, closed: u64) -> Joined {
        let ours = self.through.entry(subject.clone()).or_default();
        let joined = Through {
            seen: ours.seen.max(seen),
            closed: ours.closed.max(closed),
        };
        Joined {
            moved: std::mem::replace(ours, joined) != joined,
            further: joined != Through { seen, closed },
            moved_since: false,
        }
    }

    pub(super) fn passed(&self, row: &Entry) -> Passed {
        let Some(change) = row.change else {
            return Passed::default();
        };
        let through = |subject| self.through.get(&subject).copied().unwrap_or_default();
        let item = through(Subject::Item(row.program.clone(), row.item.clone()));
        let notice = through(Subject::Notice(row.program.clone(), row.tag.clone()));
        let everything = through(Subject::Everything);
        let done = change <= item.closed;
        let looked_at = change <= item.seen && message_of(&row.link).is_none();
        let read = done || looked_at || change <= notice.seen.max(everything.seen);
        Passed { read, done }
    }

    pub(super) fn mark(&self, subject: &Subject) -> Option<ReadMark> {
        if let Subject::Conversation(conversation) = subject {
            let position = self.places.get(conversation)?;
            return Some(ReadMark::Conversation(place_of(conversation, position)));
        }
        let Through { seen, closed } = *self.through.get(subject)?;
        Some(match subject.clone() {
            Subject::Conversation(_) => return None,
            Subject::Item(program, item) => ReadMark::Item {
                program,
                item,
                seen,
                closed,
            },
            Subject::Notice(program, tag) => ReadMark::Notice { program, tag, seen },
            Subject::Everything => ReadMark::Everything { through: seen },
        })
    }

    pub(super) fn subjects(&self) -> BTreeSet<Subject> {
        let conversations = self.places.keys().cloned().map(Subject::Conversation);
        conversations.chain(self.through.keys().cloned()).collect()
    }

    pub(super) fn records(&self) -> usize {
        let whose_and_how_far = 2 * usize::from(self.follows.is_some());
        self.places.len() + self.through.len() + whose_and_how_far
    }

    pub(super) fn take_changed(&mut self) -> Option<BTreeSet<Subject>> {
        let read = std::mem::take(&mut self.changed);
        let follows_changed = std::mem::take(&mut self.follows_changed);
        (follows_changed || !read.is_empty()).then_some(read)
    }
}
