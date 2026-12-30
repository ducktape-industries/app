//! A film's sound on its way to the speaker, up to a second ahead of what is heard: each packet decoded and laid where
//! the film's time line has it, what the file's edits cut away left out and what they leave empty silent.
use std::sync::Arc;

use ducktape_locale::Phrase;
use symphonia::core::codecs::{CODEC_TYPE_AAC, CodecParameters};
use symphonia::core::formats::Packet;

use super::bytes::Blocks;
use super::film::Film;
use crate::feed::theirs;
use crate::sound::Decodes;
use crate::speaker::{Queued, Told};

pub(super) struct Heard {
    film: Arc<Film>,
    decoder: Decodes,
    queued: Arc<Queued>,
    rate: i64,
    next: usize,
    /// The first sample that is heard.
    from: i64,
    laid: i64,
    held: Option<(i64, Vec<f32>)>,
}

impl Heard {
    /// The film's sound from `at` on, where it has one. A packet is decoded onto the one before it, so that one is too.
    pub(super) fn new(
        film: Arc<Film>,
        at: i64,
        tell: impl Fn(Told) + Send + Sync + 'static,
    ) -> Result<Option<Self>, Phrase> {
        let Some((track, config)) = &film.sound else {
            return Ok(None);
        };
        let begun = (track.packets).partition_point(|packet| packet.shown <= at);
        let mut coded = CodecParameters::new();
        coded
            .for_codec(CODEC_TYPE_AAC)
            .with_extra_data(config.clone().into_boxed_slice());
        let decoder = Decodes::of("mp4", &coded)?;
        let rate = decoder.rate();
        let mut heard = Self {
            film,
            decoder,
            queued: Queued::new(rate, rate as usize, tell),
            rate: rate.into(),
            next: begun.saturating_sub(2),
            from: 0,
            laid: 0,
            held: None,
        };
        heard.from = heard.samples(at);
        heard.laid = heard.from;
        Ok(Some(heard))
    }

    pub(super) fn queued(&self) -> Arc<Queued> {
        self.queued.clone()
    }

    /// Decodes until the speaker's queue is full, the bytes that came are used up, or it is over.
    pub(super) fn fill(&mut self, blocks: &mut Blocks) -> Result<(), Phrase> {
        let film = self.film.clone();
        let Some((track, _)) = &film.sound else {
            return Ok(());
        };
        let room = track.cut.map_or(i64::MAX, |cut| self.samples(cut));
        while self.queued.takes_more() {
            if let Some((starts, samples)) = self.held.take() {
                self.lay(starts, samples, room - self.laid);
                continue;
            }
            let Some(packet) = track.packets.get(self.next).filter(|_| self.laid < room) else {
                self.queued.finish();
                return Ok(());
            };
            let Some(bytes) = blocks.take(packet.at()) else {
                return Ok(());
            };
            self.next += 1;
            let coded = Packet::new_from_slice(0, 0, 0, &bytes);
            let samples = self.decoder.mono(&coded).map_err(|error| theirs(&error))?;
            self.held = samples.map(|samples| (self.samples(packet.shown), samples));
        }
        Ok(())
    }

    fn samples(&self, micros: i64) -> i64 {
        let samples = i128::from(micros) * i128::from(self.rate) + 500_000;
        i64::try_from(samples.div_euclid(1_000_000)).unwrap_or(i64::MAX)
    }

    /// Lays samples that begin at `starts`, after what silence that leaves, a tenth of a second of it at a time. Once a
    /// sound has begun, a packet within a twentieth of a second of the last one's end follows it: times are rounded, and
    /// a sample left out or added is heard.
    fn lay(&mut self, starts: i64, mut samples: Vec<f32>, room: i64) {
        let apart = starts.saturating_sub(self.laid);
        let follows = self.laid > self.from && apart.saturating_abs() <= self.rate / 20;
        let apart = if follows { 0 } else { apart };
        if apart > 0 {
            let silent = apart.min(self.rate / 10).min(room);
            self.held = Some((starts, samples)).filter(|_| silent < room);
            self.queued.push(std::iter::repeat_n(0., silent as usize));
            self.laid += silent;
            return;
        }
        let early = usize::try_from(apart.unsigned_abs()).unwrap_or(usize::MAX);
        samples.drain(..early.min(samples.len()));
        samples.truncate(usize::try_from(room).unwrap_or(usize::MAX));
        self.laid += samples.len() as i64;
        self.queued.push(samples);
    }
}
