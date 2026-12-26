//! A film's pictures decoded, each given with when it is shown: H.264 by Cisco's OpenH264 (`crate::codec`), VP9 by
//! rusty_vp9. A decoder holds pictures back and lets some out in another order than they are shown, so each is known by
//! its packet and never by its turn.
use std::sync::Arc;

use ducktape_locale::{Both, Phrase, phrase};
use rusty_vp9::{BitReader, Error, Vp9Decoder, parse_uncompressed_header};

use super::bytes::Blocks;
use super::film::{Avc, Codec, Film, UNDECODED};
use super::paint::{Colour, Matrix};
use crate::codec::{Marked, Yuv};
use crate::feed::in_english;

const DAMAGED: Both<&str> = Both::new(
    "a part of its file is damaged",
    "파일의 일부가 손상되었습니다",
);

fn undecoded(why: String) -> Phrase {
    phrase(
        format!("a picture in it could not be decoded: {why}"),
        format!("화면을 풀지 못했습니다: {why}"),
    )
}

fn no_decoder(why: String) -> Phrase {
    phrase(
        format!("Cisco's OpenH264, which decodes its pictures, can't be used: {why}"),
        format!("화면을 푸는 Cisco의 OpenH264를 쓸 수 없습니다: {why}"),
    )
}

/// How far a step got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Moved {
    On,
    /// It waits for bytes of the file.
    Starved,
    /// It waits until what it holds is taken.
    Full,
    Over,
}

pub(super) struct Drawn<'a> {
    pub(super) shown: i64,
    pub(super) yuv: Yuv<'a>,
    pub(super) colour: Colour,
}

pub(super) struct Frames {
    film: Arc<Film>,
    decoder: Decoder,
    next: usize,
    /// How many of the film's keys are due.
    keys: usize,
    /// The newest of them, until its bytes say whether a decoder can begin there.
    jump: Option<usize>,
    /// Where it began, or jumped to: a picture held back from before is not shown any more.
    from: usize,
    decoded: bool,
    over: bool,
}

enum Decoder {
    H264(Box<Marked>, Avc),
    Vp9(Box<Vp9Decoder>, Colour),
}

impl Frames {
    pub(super) fn new(film: Arc<Film>) -> Result<Self, Phrase> {
        let decoder = match &film.codec {
            Codec::H264(avc) => {
                let decoder = Marked::new().map_err(no_decoder)?;
                Decoder::H264(Box::new(decoder), avc.clone())
            }
            Codec::Vp9 => Decoder::Vp9(Box::default(), Colour::default()),
        };
        Ok(Self {
            film,
            decoder,
            next: 0,
            keys: 0,
            jump: None,
            from: 0,
            decoded: false,
            over: false,
        })
    }

    /// Decodes the next packet of a film that is at `at`. One that fell behind goes on from the newest packet already due
    /// that a decoder can begin at, and past those already due that no other picture needs. A packet that can't be
    /// decoded shows no picture, and is why the film fails only where none before it could.
    pub(super) fn advance(
        &mut self,
        blocks: &mut Blocks,
        at: i64,
        out: &mut dyn FnMut(Drawn<'_>),
    ) -> Result<Moved, Phrase> {
        let film = &*self.film;
        let packets = &film.pictures.packets;
        let keys = film.keys[self.keys..].iter();
        for key in keys.take_while(|key| packets[**key].shown <= at) {
            self.keys += 1;
            self.jump = Some(*key).filter(|key| *key > self.next);
        }
        if let Some(key) = self.jump {
            let Some(bytes) = blocks.take(packets[key].at()) else {
                return Ok(Moved::Starved);
            };
            self.jump = None;
            if self.decoder.begins(&bytes) {
                (self.next, self.from) = (key, key);
            }
        }
        let from = self.from;
        let mut out = |mark: u64, yuv: Yuv<'_>, colour| {
            let packet = packets.get(mark as usize);
            if let Some(packet) = packet.filter(|_| mark >= from as u64) {
                let shown = packet.shown;
                out(Drawn { shown, yuv, colour });
            }
        };
        let Some(packet) = packets.get(self.next) else {
            if !std::mem::replace(&mut self.over, true) {
                self.decoder.finish(&mut out)?;
            }
            return Ok(Moved::Over);
        };
        let Some(bytes) = blocks.take(packet.at()) else {
            return Ok(Moved::Starved);
        };
        let mark = self.next as u64;
        self.next += 1;
        let unseen = packet.shown < at && self.decoder.stands_alone(&bytes);
        if unseen {
            return Ok(Moved::On);
        }
        match self.decoder.decode(&bytes, packet.key, mark, &mut out) {
            Ok(()) => self.decoded = true,
            Err(why) if self.decoded => {
                tracing::debug!(target: "ducktape::av", why = %in_english(why), "a picture of a video passed over");
            }
            Err(why) => return Err(why),
        }
        Ok(Moved::On)
    }
}

type Out<'a> = &'a mut dyn FnMut(u64, Yuv<'_>, Colour);

impl Decoder {
    /// Whether what a file marks as a key is one: an H.264 key whose pictures lean on those before it needs them.
    fn begins(&self, packet: &[u8]) -> bool {
        match self {
            Self::H264(_, avc) => avc.begins(packet),
            Self::Vp9(..) => true,
        }
    }

    fn stands_alone(&self, packet: &[u8]) -> bool {
        match self {
            Self::H264(_, avc) => avc.alone(packet),
            Self::Vp9(..) => false,
        }
    }

    fn decode(&mut self, packet: &[u8], key: bool, mark: u64, out: Out<'_>) -> Result<(), Phrase> {
        match self {
            Self::H264(decoder, avc) => {
                let units = avc.units(packet, key).ok_or(DAMAGED)?;
                let colour = avc.colour;
                decoder
                    .decode(&units, mark, &mut |mark, yuv| out(mark, yuv, colour))
                    .map_err(undecoded)
            }
            Self::Vp9(decoder, colour) => {
                if key {
                    *colour = vp9_colour(packet);
                }
                let failed = |error: Error| undecoded(error.to_string());
                decoder.push(packet, None).map_err(failed)?;
                loop {
                    let frame = match decoder.next_frame() {
                        Ok(frame) => frame,
                        Err(Error::Again | Error::Eof) => return Ok(()),
                        Err(error) => return Err(failed(error)),
                    };
                    let sampled = (frame.bit_depth, frame.subsampling_x, frame.subsampling_y);
                    let (8, 1, 1) = sampled else {
                        return Err(UNDECODED.into());
                    };
                    let yuv = Yuv {
                        width: frame.width as usize,
                        height: frame.height as usize,
                        planes: [&frame.planes[0], &frame.planes[1], &frame.planes[2]],
                        strides: [frame.strides[0], frame.strides[1], frame.strides[2]],
                    };
                    out(mark, yuv, *colour);
                }
            }
        }
    }

    fn finish(&mut self, out: Out<'_>) -> Result<(), Phrase> {
        match self {
            Self::H264(decoder, avc) => {
                let colour = avc.colour;
                decoder
                    .finish(&mut |mark, yuv| out(mark, yuv, colour))
                    .map_err(undecoded)
            }
            Self::Vp9(..) => Ok(()),
        }
    }
}

fn vp9_colour(packet: &[u8]) -> Colour {
    let head = parse_uncompressed_header(&mut BitReader::new(packet), &[(0, 0); 8]);
    let matrix = match head.map(|head| head.color_space) {
        Ok(1 | 3) => Matrix::Bt601,
        Ok(2) => Matrix::Bt709,
        Ok(5) => Matrix::Bt2020,
        _ => Matrix::Unsaid,
    };
    Colour {
        matrix,
        full: false,
    }
}
