//! An mp4's boxes, and the packets they list one by one (ISO/IEC 14496-12): the tables of its `moov` (8.6, 8.7), and its
//! fragments, as downloads and recordings are written, where the `moov` says what the packets of each track are if
//! nothing else does (`trex`) and each `moof` after it lists runs of them (8.8).
use std::collections::BTreeMap;
use std::iter::repeat_n;

use mp4parse::{TimeOffsetVersion, Track as Listed};

use super::film::Room;

pub(super) struct Boxed {
    pub(super) kind: [u8; 4],
    head: u64,
    pub(super) size: u64,
}

impl Boxed {
    /// The box that `bytes` begin with, of the `left` its file or its parent still holds.
    pub(super) fn of(bytes: &[u8], left: u64) -> Option<Self> {
        let (size, rest) = bytes.split_first_chunk::<4>()?;
        let (kind, rest) = rest.split_first_chunk::<4>()?;
        let (head, size) = match u32::from_be_bytes(*size) {
            0 => (8, left),
            1 => (16, u64::from_be_bytes(*rest.first_chunk::<8>()?)),
            size => (8, size.into()),
        };
        (head..=left).contains(&size).then_some(Self {
            kind: *kind,
            head,
            size,
        })
    }
}

/// What the boxes of `kind` among `held` hold.
fn inside<'a>(held: &'a [u8], kind: &[u8; 4]) -> impl Iterator<Item = &'a [u8]> {
    let mut left = held;
    std::iter::from_fn(move || {
        let next = Boxed::of(left, left.len() as u64)?;
        let (whole, after) = left.split_at(next.size as usize);
        left = after;
        Some((next.kind, &whole[next.head as usize..]))
    })
    .filter_map(move |(found, held)| (found == *kind).then_some(held))
}

struct Words<'a>(&'a [u8]);

impl Words<'_> {
    fn next<const N: usize>(&mut self) -> Option<[u32; N]> {
        let mut words = [0; N];
        for word in &mut words {
            let (bytes, rest) = self.0.split_first_chunk()?;
            *word = u32::from_be_bytes(*bytes);
            self.0 = rest;
        }
        Some(words)
    }

    fn long(&mut self) -> Option<u64> {
        let [high, low] = self.next()?;
        Some(u64::from(high) << 32 | u64::from(low))
    }

    fn or(&mut self, said: bool, usual: u32) -> Option<u32> {
        match said {
            true => self.next().map(|[word]| word),
            false => Some(usual),
        }
    }
}

/// A packet as its file lists it, its times in its track's own ticks.
pub(super) struct Entry {
    pub(super) begins: u64,
    pub(super) size: u32,
    pub(super) decoded: i64,
    /// How long after it is decoded it is shown.
    pub(super) late: i32,
    pub(super) lasts: u32,
    pub(super) key: bool,
}

/// Gives the packets the `moov` lists of a track. Its tables say apart where each chunk of them is, how many it holds,
/// and how large each packet is, how long it lasts and how late it is shown.
pub(super) fn tables(
    track: &Listed,
    room: &mut Room,
    out: &mut dyn FnMut(Entry) -> Option<()>,
) -> Option<()> {
    let mut holds = track.stsc.as_ref()?.samples.iter().peekable();
    let sizes = track.stsz.as_ref()?;
    let lasts = track.stts.as_ref()?.samples.iter();
    let mut lasts = lasts.flat_map(|run| repeat_n(run.sample_delta, run.sample_count as usize));
    let late = track.ctts.iter().flat_map(|late| late.samples.iter());
    let mut late = late.flat_map(|run| {
        let late = match run.time_offset {
            // QuickTime writes offsets under 0 in this version, which has none
            TimeOffsetVersion::Version0(late) => late as i32,
            TimeOffsetVersion::Version1(late) => late,
        };
        repeat_n(late, run.sample_count as usize)
    });
    let keys = track.stss.as_ref().map(|keys| keys.samples.as_slice());
    let (mut held, mut number, mut decoded) = (0, 0u32, 0i64);
    for (chunk, begins) in (1..).zip(track.stco.as_ref()?.offsets.iter()) {
        while let Some(run) = holds.next_if(|run| run.first_chunk <= chunk) {
            held = run.samples_per_chunk;
        }
        room.take(held)?;
        let mut begins = *begins;
        for _ in 0..held {
            let size = match sizes.sample_size {
                0 => *sizes.sample_sizes.get(number as usize)?,
                size => size,
            };
            let lasts = lasts.next().unwrap_or(0);
            number = number.checked_add(1)?;
            out(Entry {
                begins,
                size,
                decoded,
                late: late.next().unwrap_or(0),
                lasts,
                key: keys.is_none_or(|keys| keys.binary_search(&number).is_ok()),
            })?;
            begins = begins.checked_add(size.into())?;
            decoded = decoded.checked_add(lasts.into())?;
        }
    }
    Some(())
}

/// What a track's packets are where a fragment does not say, and when its next one is decoded.
#[derive(Default)]
struct Usual {
    lasts: u32,
    size: u32,
    flags: u32,
    decoded: i64,
}

pub(super) struct Fragments(BTreeMap<u32, Usual>);

type Out<'a> = &'a mut dyn FnMut(u32, Entry) -> Option<()>;

impl Fragments {
    /// Those of the file whose `moov` this is, or none where it says that nothing follows it.
    pub(super) fn of(moov: &[u8]) -> Option<Self> {
        let usual = inside(inside(moov, b"moov").next()?, b"mvex").next()?;
        let tracks = inside(usual, b"trex").filter_map(|usual| {
            let [_, track, _, lasts, size, flags] = Words(usual).next()?;
            let usual = Usual {
                lasts,
                size,
                flags,
                decoded: 0,
            };
            Some((track, usual))
        });
        Some(Self(tracks.collect()))
    }

    /// Gives the packets the `moof` at `starts` lists, each with its track.
    pub(super) fn listed(
        &mut self,
        starts: u64,
        moof: &[u8],
        room: &mut Room,
        out: Out<'_>,
    ) -> Option<()> {
        let mut after = starts;
        for track in inside(inside(moof, b"moof").next()?, b"traf") {
            after = self.runs(starts, after, track, room, out)?;
        }
        Some(())
    }

    /// Gives the runs of one track, and answers where the last one's bytes end.
    fn runs(
        &mut self,
        moof: u64,
        after: u64,
        held: &[u8],
        room: &mut Room,
        out: Out<'_>,
    ) -> Option<u64> {
        let mut head = Words(inside(held, b"tfhd").next()?);
        let [said, track] = head.next()?;
        let says = |flag: u32| said & flag != 0;
        let base = match (says(0x1), says(0x2_0000)) {
            (true, _) => head.long()?,
            (false, true) => moof,
            (false, false) => after,
        };
        head.or(says(0x2), 0)?;
        let usual = self.0.entry(track).or_default();
        let lasts = head.or(says(0x8), usual.lasts)?;
        let size = head.or(says(0x10), usual.size)?;
        let flags = head.or(says(0x20), usual.flags)?;
        if let Some(begins) = inside(held, b"tfdt").next() {
            let mut begins = Words(begins);
            let [version] = begins.next()?;
            usual.decoded = match version >> 24 {
                0 => begins.or(true, 0)?.into(),
                _ => begins.long()?.try_into().ok()?,
            };
        }
        let mut at = base;
        for run in inside(held, b"trun") {
            let mut run = Words(run);
            let [said, count] = run.next()?;
            let says = |flag: u32| said & flag != 0;
            room.take(count)?;
            if says(0x1) {
                let [apart] = run.next()?;
                at = base.checked_add_signed((apart as i32).into())?;
            }
            let mut first = run.or(says(0x4), flags)?;
            for _ in 0..count {
                let lasts = run.or(says(0x100), lasts)?;
                let size = run.or(says(0x200), size)?;
                let flags = run.or(says(0x400), std::mem::replace(&mut first, flags))?;
                let entry = Entry {
                    begins: at,
                    size,
                    decoded: usual.decoded,
                    late: run.or(says(0x800), 0)? as i32,
                    lasts,
                    key: flags & 0x1_0000 == 0,
                };
                out(track, entry)?;
                usual.decoded = usual.decoded.checked_add(lasts.into())?;
                at = at.checked_add(size.into())?;
            }
        }
        Some(at)
    }
}
