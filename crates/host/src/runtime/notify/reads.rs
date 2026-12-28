//! How far one account read one chain's conversations and notices on this device, and how much of it
//! the account's record holds already: this device's copy of the record every device of the account
//! shares. A mark's numbers only grow, so two devices' join by the furthest, and by what either looked
//! at.
//!
//! How far a conversation is read says what shows as new in it. Whether a notice of a post is read is
//! whether the post was looked at ([`ReadPosition::saw`]): a press on a conversation passes every post
//! of it, and the person finds those nobody looked at by their notices.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use view_wire::methods::{ReadMark, ReadPlace, Spans, Unseen};

use super::center::Entry;
use super::chain_log::{message_of, place_of, position_of};

/// How far a conversation is read, as the log keeps it: every place up to `since`, the timeline up to
/// `timeline`, and each thread up to its own; and the posts there that nobody looked at.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct ReadPosition {
    pub(super) since: u64,
    pub(super) timeline: u64,
    pub(super) threads: BTreeMap<u64, u64>,
    #[serde(default, skip_serializing_if = "Unseen::is_empty")]
    pub(super) unseen: Unseen,
    /// The posts further on than their part is read whose notices the person read by hand: each is
    /// looked at once it is passed. No other device is told of one before.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(super) ahead: BTreeSet<(Option<u64>, u64)>,
}

/// The posts of `thread`, or of the timeline: a thread's stand after its root.
fn posts_of(thread: Option<u64>) -> Spans {
    Spans::of(thread.map_or(0, |root| root.saturating_add(1)), u64::MAX)
}

impl ReadPosition {
    pub(super) fn cursor(&self, thread: Option<u64>) -> u64 {
        let own = match thread {
            None => Some(self.timeline),
            Some(root) => self.threads.get(&root).copied(),
        };
        own.unwrap_or_default().max(self.since)
    }

    pub(super) fn passed(&self, thread: Option<u64>, seq: u64) -> bool {
        seq <= self.cursor(thread)
    }

    fn is_read_as(&self, other: &Self) -> bool {
        (self.since, self.timeline, &self.threads) == (other.since, other.timeline, &other.threads)
    }

    fn is_told_as(&self, other: &Self) -> bool {
        self.is_read_as(other) && self.unseen == other.unseen
    }

    /// Whether nothing of the conversation is read.
    pub(super) fn is_unread(&self) -> bool {
        self.is_read_as(&Self::default())
    }

    pub(super) fn saw(&self, thread: Option<u64>, seq: u64) -> bool {
        self.passed(thread, seq) && !self.unseen.of(thread).holds(seq)
    }

    pub(super) fn join(&mut self, other: &Self) {
        let unseen = self.unseen_with(other);
        self.since = self.since.max(other.since);
        self.timeline = self.timeline.max(other.timeline).max(self.since);
        for (root, to) in &other.threads {
            let held = self.threads.entry(*root).or_insert(*to);
            *held = (*held).max(*to);
        }
        let since = self.since;
        self.threads.retain(|_, to| *to > since);
        self.keep(unseen);
    }

    /// Of the posts either passed, those neither looked at.
    fn unseen_with(&self, other: &Self) -> Unseen {
        let by_neither = |(ours, to): (&Spans, u64), (theirs, their_to): (&Spans, u64)| {
            let past = |to: u64| match to.checked_add(1) {
                Some(next) => Spans::of(next, u64::MAX),
                None => Spans::default(),
            };
            let unseen = (ours.and(&past(to))).both(&theirs.and(&past(their_to)));
            unseen.except(&past(to.max(their_to)))
        };
        let of = |part| {
            by_neither(
                (self.unseen.of(part), self.cursor(part)),
                (other.unseen.of(part), other.cursor(part)),
            )
        };
        let elsewhere = by_neither(
            (&self.unseen.elsewhere, self.since),
            (&other.unseen.elsewhere, other.since),
        );
        let threads = [self, other].into_iter().flat_map(|one| {
            let unseen = one.unseen.threads.iter().map(|(root, _)| root);
            one.threads.keys().chain(unseen)
        });
        let threads: BTreeSet<u64> = threads.copied().collect();
        let threads = threads.into_iter().map(|root| (root, of(Some(root))));
        Unseen {
            timeline: of(None),
            threads: threads.collect(),
            elsewhere,
        }
    }

    /// The person read the notice of the post `seq` where it is listed or shown: the post is looked at,
    /// and how far its part is read stays where it is.
    pub(super) fn read_by_hand(&mut self, thread: Option<u64>, seq: u64) {
        if !self.passed(thread, seq) {
            self.ahead.insert((thread, seq));
            return;
        }
        let mut unseen = self.unseen.clone();
        let left = unseen.of(thread).except(&Spans::of(seq, seq));
        match thread {
            None => unseen.timeline = left,
            Some(root) => {
                unseen.threads.retain(|(named, _)| *named != root);
                unseen.threads.push((root, left));
            }
        }
        self.keep(unseen);
    }

    /// Keeps `unseen` in no more room than it may take for good, here and in the record, which is written
    /// again at each read. A thread is named where its posts stand otherwise than those of the rest, and
    /// the rest have one stretch, from the first post any thread has unseen. Past [`KEPT`] stretches of a
    /// part the oldest are one, with what was looked at between them, and past [`KEPT`] threads that are
    /// read no further than the rest, those last looked at the furthest back stand as the rest do.
    ///
    /// So a look may be forgotten and none is made up: a notice stays listed on a device that did not hear
    /// of that look before, and one listed here is told by itself (`Log::looked_at`).
    /// Which look goes follows from the posts alone, so two devices that tell each other come to the same.
    fn keep(&mut self, unseen: Unseen) {
        let Unseen {
            timeline,
            threads,
            elsewhere,
        } = unseen;
        let threads = threads.into_iter().map(|(root, unseen)| {
            let of_its_posts = unseen.both(&posts_of(Some(root)));
            (root, of_its_posts)
        });
        let (further, mut level): (Vec<_>, Vec<_>) =
            threads.partition(|(root, _)| self.threads.contains_key(root));
        let of_any_thread = (further.iter().chain(&level))
            .map(|(_, unseen)| unseen)
            .chain([&elsewhere]);
        let first = of_any_thread
            .filter_map(|unseen| unseen.iter().next())
            .min();
        let elsewhere =
            first.map_or_else(Spans::default, |(first, _)| Spans::of(first, self.since));
        level.sort_by_cached_key(|(root, unseen)| {
            let looks = elsewhere.both(&posts_of(Some(*root))).except(unseen);
            let last = looks.iter().last();
            Reverse((last.map(|(_, last)| last), *root))
        });
        level.truncate(KEPT);
        let mut threads: Vec<(u64, Spans)> = (further.into_iter().chain(level))
            .map(|(root, unseen)| (root, kept_apart(unseen)))
            .filter(|(root, unseen)| *unseen != elsewhere.both(&posts_of(Some(*root))))
            .collect();
        threads.sort_unstable_by_key(|(root, _)| *root);
        self.unseen = Unseen {
            timeline: kept_apart(timeline),
            threads,
            elsewhere,
        };
    }
}

/// How many stretches of one part are kept apart, and how many threads are named that are read no
/// further than the rest.
const KEPT: usize = 64;

fn kept_apart(spans: Spans) -> Spans {
    let mut spans: Vec<(u64, u64)> = spans.into();
    let over = spans.len().saturating_sub(KEPT);
    if let (Some(&(first, _)), Some(&(_, last))) = (spans.first(), spans.get(over)) {
        spans.splice(..=over, [(first, last)]);
    }
    spans.into()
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

/// What joining another's mark to this device's own came to: whether it moved ours, whether how far a
/// conversation is read moved with it, whether ours says more than theirs did, and whether it passed a
/// post whose notice was read by hand here, which neither said before.
#[derive(Clone, Copy, Debug)]
pub(super) struct Joined {
    pub(super) moved: bool,
    pub(super) read_on: bool,
    further: bool,
    by_hand: bool,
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
            (true, true) => !joined.by_hand,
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
        let joined = place.unseen.clone();
        for (thread, seq) in std::mem::take(&mut place.ahead) {
            place.read_by_hand(thread, seq);
        }
        Joined {
            by_hand: place.unseen != joined,
            moved: *place != before,
            read_on: !place.is_read_as(&before),
            further: !place.is_told_as(&plainly),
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
            by_hand: false,
            read_on: false,
            further: joined != Through { seen, closed },
        }
    }

    pub(super) fn read_by_hand(&mut self, conversation: &str, thread: Option<u64>, seq: u64) {
        let place = self.places.entry(conversation.to_owned()).or_default();
        let before = place.clone();
        place.read_by_hand(thread, seq);
        let subject = Subject::Conversation(conversation.to_owned());
        if place.unseen != before.unseen {
            self.owed.insert(subject.clone());
        }
        if *place != before {
            self.changed.insert(subject);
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

#[cfg(test)]
mod tests {
    use super::*;

    const PARTS: [Option<u64>; 3] = [None, Some(1), Some(2)];
    const LAST: u64 = 7;
    const MANY: u64 = 2 * KEPT as u64;

    /// The numbers of a sequence that is the same each run.
    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, end: u64) -> u64 {
            self.0 = (self.0.wrapping_mul(6_364_136_223_846_793_005)).wrapping_add(1);
            (self.0 >> 33) % end
        }

        fn spans(&mut self) -> Spans {
            let mut one = || {
                let first = self.below(LAST) + 1;
                (first, first + self.below(3))
            };
            vec![one(), one()].into()
        }

        /// A place as any view may tell it: one thread named, the other not.
        fn told(&mut self) -> ReadPosition {
            let mut told = ReadPosition::default();
            told.join(&ReadPosition {
                since: self.below(LAST),
                timeline: self.below(LAST),
                threads: [(1, self.below(LAST))].into(),
                unseen: Unseen {
                    timeline: self.spans(),
                    threads: vec![(1, self.spans())],
                    elsewhere: self.spans(),
                },
                ..ReadPosition::default()
            });
            told
        }

        /// A place passed whole, with looks at more stretches and in more threads than are kept.
        fn crowded(&mut self) -> ReadPosition {
            let shift = self.below(MANY);
            let mut unseen = || {
                let one = |at: u64| {
                    let first = 8 * at + self.below(3) + 1;
                    (first, first + self.below(4))
                };
                Spans::from((0..MANY).map(one).collect::<Vec<_>>())
            };
            let mut place = ReadPosition::default();
            place.join(&ReadPosition {
                since: 8 * MANY,
                unseen: Unseen {
                    timeline: unseen(),
                    threads: (0..MANY).map(|at| (4 * at + shift, unseen())).collect(),
                    elsewhere: Spans::of(1, 8 * MANY),
                },
                ..ReadPosition::default()
            });
            place
        }
    }

    fn posts() -> impl Iterator<Item = (Option<u64>, u64)> {
        let of = |part: Option<u64>| (part.unwrap_or(0) + 1..=2 * LAST).map(move |seq| (part, seq));
        PARTS.into_iter().flat_map(of)
    }

    #[test]
    fn places_join_by_the_furthest_and_by_what_any_of_them_saw_in_whatever_order() {
        let mut numbers = Numbers(1);
        for _ in 0..4_000 {
            let told: Vec<ReadPosition> = (0..3).map(|_| numbers.told()).collect();
            let joined = |order: [usize; 3]| {
                let mut place = ReadPosition::default();
                order.iter().for_each(|at| place.join(&told[*at]));
                place
            };
            let place = joined([0, 1, 2]);
            for (part, seq) in posts() {
                let passed = told.iter().any(|one| one.passed(part, seq));
                let saw = told.iter().any(|one| one.saw(part, seq));
                let is = (place.passed(part, seq), place.saw(part, seq));
                assert_eq!(is, (passed, saw), "{part:?} {seq} of {told:?}");
            }
            for order in [[2, 1, 0], [1, 2, 0], [0, 2, 1]] {
                assert_eq!(joined(order), place, "{told:?}");
            }
        }
    }

    #[test]
    fn a_notice_read_by_hand_says_its_own_post_was_seen_and_no_other() {
        let mut numbers = Numbers(2);
        for _ in 0..400 {
            let before = numbers.told();
            for (part, seq) in posts() {
                let mut place = before.clone();
                place.read_by_hand(part, seq);
                assert!(place.is_read_as(&before));
                for (other, at) in posts() {
                    let this = (other, at) == (part, seq) && before.passed(part, seq);
                    let saw = this || before.saw(other, at);
                    assert_eq!(place.saw(other, at), saw, "{part:?} {seq} of {before:?}");
                }
            }
        }
    }

    #[test]
    fn a_place_kept_short_makes_no_look_up_and_two_devices_come_to_the_same() {
        let mut numbers = Numbers(3);
        let joined = |one: &ReadPosition, other: &ReadPosition| {
            let mut place = one.clone();
            place.join(other);
            place
        };
        for _ in 0..40 {
            let (ours, theirs) = (numbers.crowded(), numbers.crowded());
            let here = joined(&ours, &theirs);
            assert!(here.unseen.timeline.iter().count() <= KEPT);
            assert_eq!(here.unseen.threads.len(), KEPT);
            let there = joined(&theirs, &here);
            assert_eq!(there, here);
            assert_eq!(joined(&here, &there), here);
            for _ in 0..400 {
                let part = [None, Some(numbers.below(6 * MANY))][numbers.below(2) as usize];
                let seq = part.unwrap_or(0) + 1 + numbers.below(8 * MANY);
                let saw = ours.saw(part, seq) || theirs.saw(part, seq);
                assert!(saw || !here.saw(part, seq), "{part:?} {seq}");
            }
        }
    }
}
