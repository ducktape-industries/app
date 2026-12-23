//! A voice kept: what a microphone hears brought to 48 kHz at the device, coded as Opus a slice at
//! a time on the meter's thread, and ended as one Ogg file.
use crate::codec::{AudioEncoder, FRAME};
use crate::feed::Taken;
use crate::ogg::{CODER_DELAY, Ogg};

const BITRATE: u32 = 32_000;
const RATE: u32 = 48_000;

pub(crate) const SLICE: usize = RATE as usize / 10;

/// What was heard since the last slice, at 48 kHz.
#[derive(Default)]
pub(crate) struct Slice {
    pub(crate) samples: Vec<f32>,
    pub(crate) loudest: f32,
    at: f64,
    last: f32,
}

impl Slice {
    pub(crate) fn hear(&mut self, mono: &[f32], rate: u32, level: f32) {
        self.loudest = self.loudest.max(level);
        if rate == RATE {
            self.samples.extend(mono);
            return;
        }
        let step = f64::from(rate) / f64::from(RATE);
        for &sample in mono {
            while self.at < 1. {
                let between = self.last + (sample - self.last) * self.at as f32;
                self.samples.push(between);
                self.at += step;
            }
            self.at -= 1.;
            self.last = sample;
        }
    }

    pub(crate) fn whole(&self) -> bool {
        self.samples.len() >= SLICE
    }

    pub(crate) fn next(&mut self) -> (Vec<f32>, f32) {
        (
            std::mem::take(&mut self.samples),
            std::mem::take(&mut self.loudest),
        )
    }
}

pub(crate) struct Take {
    coder: AudioEncoder,
    ogg: Ogg,
    frame: Vec<f32>,
    samples: u64,
}

impl Take {
    pub(crate) fn new() -> Result<Self, String> {
        let mut coder = AudioEncoder::new(BITRATE)?;
        coder.set_loss(0)?;
        Ok(Self {
            coder,
            ogg: Ogg::new(),
            frame: Vec::with_capacity(FRAME),
            samples: 0,
        })
    }

    pub(crate) fn push(&mut self, samples: &[f32]) -> Result<(), String> {
        self.samples += samples.len() as u64;
        self.code(samples)
    }

    fn code(&mut self, mut samples: &[f32]) -> Result<(), String> {
        while !samples.is_empty() {
            let room = (FRAME - self.frame.len()).min(samples.len());
            let (now, later) = samples.split_at(room);
            self.frame.extend(now);
            samples = later;
            if let Ok(frame) = self.frame[..].try_into() {
                self.ogg.push(&self.coder.encode(frame)?);
                self.frame.clear();
            }
        }
        Ok(())
    }

    pub(crate) fn ms(&self) -> u64 {
        self.samples * 1000 / u64::from(RATE)
    }

    pub(crate) fn finish(mut self) -> Result<Option<Taken>, String> {
        if self.samples == 0 {
            return Ok(None);
        }
        let short = (self.samples + CODER_DELAY).next_multiple_of(FRAME as u64) - self.samples;
        self.code(&vec![0.; short as usize])?;
        Ok(Some(Taken {
            ms: self.ms(),
            bytes: self.ogg.finish(self.samples).into(),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Sound;

    const TONE: f32 = 440. * std::f32::consts::TAU;

    fn tone(rate: u32, ms: u32) -> Vec<f32> {
        (0..rate * ms / 1000)
            .map(|at| 0.5 * (at as f32 / rate as f32 * TONE).sin())
            .collect()
    }

    fn share_of_the_tone(heard: &[f32]) -> f32 {
        let (mut along, mut across, mut power) = (0., 0., 0.);
        for (at, sample) in heard.iter().enumerate() {
            let turn = at as f32 / RATE as f32 * TONE;
            along += sample * turn.cos();
            across += sample * turn.sin();
            power += sample * sample;
        }
        2. * (along * along + across * across) / (heard.len() as f32 * power)
    }

    #[test]
    fn a_take_plays_back_as_it_was_said_at_any_devices_rate_and_length() {
        let said = [16_000, 44_100, 48_000, 96_000]
            .into_iter()
            .flat_map(|rate| [(rate, 500), (rate, 1_505)]);
        for (rate, ms) in said {
            let mut slice = Slice::default();
            let mut take = Take::new().expect("an encoder");
            for heard in tone(rate, ms).chunks(rate as usize / 50) {
                slice.hear(heard, rate, 0.5);
                if slice.whole() {
                    let (samples, loudest) = slice.next();
                    assert_eq!(loudest, 0.5);
                    take.push(&samples).expect("coded");
                }
            }
            take.push(&slice.next().0).expect("coded");
            let taken = take.finish().expect("coded").expect("heard");
            let off = taken.ms.abs_diff(u64::from(ms));
            assert!(off <= 1, "{ms} ms at {rate}: {}", taken.ms);
            assert!(taken.bytes.len() < 10_000, "{} bytes", taken.bytes.len());

            let file = std::io::Cursor::new(taken.bytes.to_vec());
            let mut sound = Sound::open("recording.ogg", file).expect("a sound");
            assert_eq!(sound.rate(), RATE);
            let mut back = Vec::new();
            while let Some(samples) = sound.next_samples().expect("decoded") {
                back.extend(samples);
            }
            let samples = (RATE * ms / 1000) as usize;
            assert!(back.len() >= samples, "{ms} ms at {rate}: cut short");
            let coded = back.len() + CODER_DELAY as usize;
            let only_the_delay = coded.is_multiple_of(FRAME);
            assert!(only_the_delay, "{ms} ms at {rate}: its start is off");
            let share = share_of_the_tone(&back[9_600..samples - 9_600]);
            assert!(share > 0.9, "{ms} ms at {rate}: {share}");
        }
    }

    #[test]
    fn a_take_that_heard_nothing_keeps_nothing() {
        let take = Take::new().expect("an encoder");
        assert_eq!(take.finish().expect("no error"), None);
    }
}
