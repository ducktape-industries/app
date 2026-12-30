//! What an mp4 or QuickTime file says of its film, read from its `moov` box alone, wherever it stands, and from the
//! fragments after it where it says there are some: where each packet of the pictures and of the sound is and when it is
//! shown, how the pictures are coded, and which way up they were taken. Every time is in microseconds on the film's own
//! time line, which its edit lists place; a packet shown before 0 is decoded for those after it and not shown.
use std::ops::Range;

use ducktape_locale::Phrase;
use h264_reader::avcc::AvcDecoderConfigurationRecord;
use h264_reader::nal::sps::{ChromaFormat, FrameMbsFlags, SeqParameterSet};
use h264_reader::nal::{Nal as _, RefNal};
use mp4parse::{
    AudioCodecSpecific, CodecType, MediaContext, SampleEntry, Track as Listed, TrackType,
    VideoCodecSpecific, VideoSampleEntry,
};

use super::boxes::{Boxed, Entry, Fragments, tables};
use super::paint::{Colour, Matrix, Turn};

pub(super) const UNDECODED: Phrase = crate::sentences::this_app_cant_decode_format;

fn unlisted(why: &str) -> Phrase {
    phrase!(this_app_cant_read_its, why)
}

pub(super) struct Film {
    pub(super) pictures: Track,
    /// The packets a decoder can begin at, by their place in `pictures`.
    pub(super) keys: Vec<usize>,
    pub(super) codec: Codec,
    pub(super) turn: Turn,
    /// The sound's track and its AAC decoder's configuration.
    pub(super) sound: Option<(Track, Vec<u8>)>,
}

pub(super) enum Codec {
    H264(Avc),
    Vp9,
}

pub(super) struct Track {
    number: Option<u32>,
    line: Line,
    /// How long its file is.
    file: u64,
    pub(super) packets: Vec<Packet>,
    pub(super) ends: i64,
    /// Where the file's edits cut it off.
    pub(super) cut: Option<i64>,
}

/// Where a track's own ticks stand on the film's time line.
struct Line {
    scale: u64,
    starts: i64,
    waits: i64,
}

pub(super) struct Packet {
    begins: u64,
    pub(super) shown: i64,
    size: u32,
    pub(super) key: bool,
}

impl Packet {
    /// Where it is in the file.
    pub(super) fn at(&self) -> Range<u64> {
        self.begins..self.begins + u64::from(self.size)
    }
}

/// How many more packets a film may list. A few bytes can list millions, so the list takes no more memory than the file
/// itself would, or than 64 MiB if that is more: a still screen is coded in hardly more bytes than its list takes.
pub(super) struct Room(u64);

impl Room {
    fn of(length: u64) -> Self {
        Self(length.max(64 << 20) / size_of::<Packet>() as u64)
    }

    pub(super) fn take(&mut self, packets: u32) -> Option<()> {
        self.0 = self.0.checked_sub(packets.into())?;
        Some(())
    }
}

impl Film {
    /// How long it plays: until its pictures are over and its sound is.
    pub(super) fn lasts(&self) -> i64 {
        let sound = self.sound.as_ref().map_or(0, |(sound, _)| sound.ends);
        self.pictures.ends.max(sound)
    }

    /// The film of a file `length` bytes long, whose bytes `read` gives.
    pub(super) fn read<E: From<Phrase>>(
        length: u64,
        mut read: impl FnMut(Range<u64>) -> Result<Vec<u8>, E>,
    ) -> Result<Self, E> {
        let mut at = 0;
        let mut boxed = |at: u64, kind: &[u8; 4]| {
            let head = read(at..length.min(at + 16))?;
            let next = Boxed::of(&head, length - at).ok_or_else(|| unlisted("a box's size"))?;
            let held = (next.kind == *kind).then(|| read(at..at + next.size));
            Ok::<_, E>((held.transpose()?, at + next.size))
        };
        let holds = |at: u64| length.saturating_sub(at) >= 8;
        let moov = loop {
            if !holds(at) {
                return Err(unlisted("no moov").into());
            }
            let (moov, after) = boxed(at, b"moov")?;
            at = after;
            if let Some(moov) = moov {
                break moov;
            }
        };
        let listed = mp4parse::read_mp4(&mut std::io::Cursor::new(&moov))
            .map_err(|error| unlisted(&format!("{error:?}")))?;
        let mut room = Room::of(length);
        let mut film = Self::of(&listed, length, &mut room)?;
        if let Some(mut fragments) = Fragments::of(&moov) {
            while holds(at) {
                let (moof, after) = boxed(at, b"moof")?;
                let added = moof.map_or(Some(()), |moof| {
                    fragments.listed(at, &moof, &mut room, &mut |track, entry| {
                        film.add(track, entry)
                    })
                });
                added.ok_or_else(|| unlisted("a fragment"))?;
                at = after;
            }
        }
        Ok(film.whole()?)
    }

    /// The film with the packets the `moov` lists.
    fn of(listed: &MediaContext, length: u64, room: &mut Room) -> Result<Self, Phrase> {
        let film_scale = listed.timescale.map_or(0, |scale| scale.0);
        let of =
            |kind| (listed.tracks.iter()).filter(move |track: &&Listed| track.track_type == kind);
        let coded = of(TrackType::Video).find_map(|track| Some((track, codec(track)?)));
        let (track, codec) = coded.ok_or(UNDECODED)?;
        let turn = track.tkhd.as_ref().map_or_else(Turn::default, |head| {
            let matrix = &head.matrix;
            Turn::of([matrix.a, matrix.b, matrix.c, matrix.d])
        });
        let pictures = Track::of(track, film_scale, length, room);
        let sound = of(TrackType::Audio).find_map(|track| {
            let config = aac(track)?;
            Some((Track::of(track, film_scale, length, room)?, config))
        });
        Ok(Self {
            pictures: pictures.ok_or_else(|| unlisted("its pictures"))?,
            keys: Vec::new(),
            codec,
            turn,
            sound,
        })
    }

    fn add(&mut self, track: u32, entry: Entry) -> Option<()> {
        let sound = self.sound.as_mut().map(|(sound, _)| sound);
        let mut tracks = [Some(&mut self.pictures), sound].into_iter().flatten();
        match tracks.find(|listed| listed.number == Some(track)) {
            Some(listed) => listed.push(entry),
            None => Some(()),
        }
    }

    /// The film once every packet was added.
    fn whole(mut self) -> Result<Self, Phrase> {
        if self.pictures.packets.is_empty() {
            return Err(unlisted("its pictures"));
        }
        self.sound = (self.sound).filter(|(sound, _)| !sound.packets.is_empty());
        self.keys = (self.pictures.packets.iter().enumerate())
            .filter(|(_, packet)| packet.key)
            .map(|(at, _)| at)
            .collect();
        Ok(self)
    }
}

fn entries(track: &Listed) -> impl Iterator<Item = &SampleEntry> {
    (track.stsd.iter()).flat_map(|described| described.descriptions.iter())
}

fn codec(track: &Listed) -> Option<Codec> {
    entries(track).find_map(|entry| match entry {
        SampleEntry::Video(entry) => decoded(entry),
        _ => None,
    })
}

fn decoded(entry: &VideoSampleEntry) -> Option<Codec> {
    match (entry.codec_type, &entry.codec_specific) {
        (CodecType::H264, VideoCodecSpecific::AVCConfig(config)) => {
            Avc::of(config).map(Codec::H264)
        }
        (CodecType::VP9, VideoCodecSpecific::VPxConfig(config)) => {
            let plain = config.bit_depth == 8 && config.chroma_subsampling < 2;
            plain.then_some(Codec::Vp9)
        }
        _ => None,
    }
}

fn aac(track: &Listed) -> Option<Vec<u8>> {
    entries(track).find_map(|entry| match entry {
        SampleEntry::Audio(entry) => match &entry.codec_specific {
            AudioCodecSpecific::ES_Descriptor(told) => {
                (told.audio_codec == CodecType::AAC).then(|| told.decoder_specific_data.to_vec())
            }
            _ => None,
        },
        _ => None,
    })
}

fn micros(ticks: i128, scale: u64) -> Option<i64> {
    let micros = ticks.checked_mul(1_000_000)?;
    i64::try_from(micros.checked_div(scale.into())?).ok()
}

impl Line {
    fn at(&self, ticks: i64) -> Option<i64> {
        let ticks = i128::from(ticks) - i128::from(self.starts);
        self.waits.checked_add(micros(ticks, self.scale)?)
    }
}

impl Track {
    /// When what is seen at `at` was shown: the newest picture by then.
    pub(super) fn showing(&self, at: i64) -> i64 {
        let shown = self.packets.iter().map(|packet| packet.shown);
        let newest = shown.filter(|shown| *shown <= at).max();
        newest.unwrap_or_default().max(0)
    }

    /// A track with the packets the `moov` lists of it.
    fn of(listed: &Listed, film_scale: u64, file: u64, room: &mut Room) -> Option<Self> {
        let waits = match listed.empty_duration.map_or(0, |empty| empty.0) {
            0 => 0,
            empty => micros(empty.into(), film_scale)?,
        };
        let cut = match listed.edited_duration.map_or(0, |edited| edited.0) {
            0 => None,
            edited => Some(waits.checked_add(micros(edited.into(), film_scale)?)?),
        };
        let line = Line {
            scale: listed.timescale?.0,
            starts: i64::try_from(listed.media_time.map_or(0, |time| time.0)).ok()?,
            waits,
        };
        let mut track = Self {
            number: listed.track_id,
            line,
            file,
            packets: Vec::new(),
            ends: cut.unwrap_or(0),
            cut,
        };
        tables(listed, room, &mut |entry| track.push(entry))?;
        Some(track)
    }

    fn push(&mut self, entry: Entry) -> Option<()> {
        if entry.size == 0 {
            return Some(());
        }
        let shown = entry.decoded.checked_add(entry.late.into())?;
        if self.cut.is_none() {
            let ends = self.line.at(shown.checked_add(entry.lasts.into())?)?;
            self.ends = self.ends.max(ends);
        }
        let packet = Packet {
            begins: entry.begins,
            shown: self.line.at(shown)?,
            size: entry.size,
            key: entry.key,
        };
        let ends = entry.begins.checked_add(entry.size.into())?;
        self.packets.push((ends <= self.file).then_some(packet)?);
        Some(())
    }
}

/// H.264 as a file keeps it: the parameter sets apart, and each unit of a packet behind its length.
#[derive(Clone)]
pub(super) struct Avc {
    head: Vec<u8>,
    sizes: usize,
    pub(super) colour: Colour,
}

const START: [u8; 4] = [0, 0, 0, 1];

impl Avc {
    fn of(config: &[u8]) -> Option<Self> {
        let config = AvcDecoderConfigurationRecord::try_from(config).ok()?;
        let sequence = || config.sequence_parameter_sets().flatten();
        let sets = sequence().chain(config.picture_parameter_sets().flatten());
        let head = sets.flat_map(|set| [&START[..], set].concat()).collect();
        let said = (sequence().filter(|set| !set.is_empty())).find_map(|set| {
            SeqParameterSet::from_bits(RefNal::new(set, &[], true).rbsp_bits()).ok()
        });
        said.as_ref().is_none_or(is_decoded).then(|| Self {
            head,
            sizes: usize::from(config.length_size_minus_one()) + 1,
            colour: said.as_ref().map_or_else(Colour::default, colour),
        })
    }

    /// The packet as a decoder takes it: a start code before each unit, and before a key packet the parameter sets.
    pub(super) fn units(&self, packet: &[u8], key: bool) -> Option<Vec<u8>> {
        let mut units = Vec::with_capacity(self.head.len() + packet.len() + 64);
        if key {
            units.extend_from_slice(&self.head);
        }
        let mut left = packet;
        while !left.is_empty() {
            let (unit, after) = self.unit(left)?;
            units.extend_from_slice(&START);
            units.extend_from_slice(unit);
            left = after;
        }
        Some(units)
    }

    fn unit<'a>(&self, packet: &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
        let (size, rest) = packet.split_at_checked(self.sizes)?;
        let size = (size.iter()).fold(0, |size, byte| (size << 8) | usize::from(*byte));
        rest.split_at_checked(size)
    }

    /// The header of the packet's first slice, which says what its picture is to the others.
    fn slice(&self, packet: &[u8]) -> Option<u8> {
        let mut left = packet;
        let mut heads = std::iter::from_fn(|| {
            let (unit, after) = self.unit(left)?;
            left = after;
            Some(*unit.first()?)
        });
        heads.find(|head| (1..=5).contains(&(head & 0x1f)))
    }

    /// Whether no picture after the packet's is decoded from one before it.
    pub(super) fn begins(&self, packet: &[u8]) -> bool {
        self.slice(packet).is_some_and(|head| head & 0x1f == 5)
    }

    /// Whether no other picture is decoded from the packet's.
    pub(super) fn alone(&self, packet: &[u8]) -> bool {
        self.slice(packet).is_some_and(|head| head & 0x60 == 0)
    }
}

fn is_decoded(said: &SeqParameterSet) -> bool {
    let chroma = &said.chroma_info;
    let depths = [chroma.bit_depth_luma_minus8, chroma.bit_depth_chroma_minus8];
    let sampled = chroma.chroma_format == ChromaFormat::YUV420 && depths == [0, 0];
    sampled && said.frame_mbs_flags == FrameMbsFlags::Frames
}

fn colour(said: &SeqParameterSet) -> Colour {
    let shown = said.vui_parameters.as_ref();
    let signal = shown.and_then(|shown| shown.video_signal_type.as_ref());
    let described = signal.and_then(|signal| signal.colour_description.as_ref());
    Colour {
        matrix: described.map_or(Matrix::Unsaid, |colour| {
            Matrix::coded(colour.matrix_coefficients)
        }),
        full: signal.is_some_and(|signal| signal.video_full_range_flag),
    }
}
