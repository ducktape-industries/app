//! Every remote voice summed for the one speaker: a [`Source`] per person (their packets through
//! [`crate::jitter`] and the decoder), and [`Mixer::pull`] the frame the speaker plays, each
//! voice's level told to its piece.
use std::sync::{Arc, Mutex, Weak};

use crate::codec::{AudioDecoder, FRAME};
use crate::jitter::{Jitter, Pop};

/// The remote voices to mix.
#[derive(Default)]
pub struct Mixer {
    sources: Mutex<Vec<Weak<Shared>>>,
}

struct Shared {
    jitter: Mutex<Jitter>,
    decoder: Mutex<AudioDecoder>,
    heard: Box<dyn Fn(f32) + Send + Sync>,
}

/// One remote voice, mixed from the first [`Source::push`] until dropped.
pub struct Source(Arc<Shared>);

impl Mixer {
    pub fn source(&self, heard: impl Fn(f32) + Send + Sync + 'static) -> Result<Source, String> {
        let shared = Arc::new(Shared {
            jitter: Mutex::new(Jitter::default()),
            decoder: Mutex::new(AudioDecoder::new()?),
            heard: Box::new(heard),
        });
        lock(&self.sources).push(Arc::downgrade(&shared));
        Ok(Source(shared))
    }

    /// One frame of every voice summed into `out`, soft-clipped; a voice
    /// with nothing to play adds silence. How many voices were mixed.
    pub fn pull(&self, out: &mut [f32; FRAME]) -> usize {
        out.fill(0.);
        let mut held = lock(&self.sources);
        held.retain(|source| source.strong_count() > 0);
        let sources: Vec<_> = held.iter().filter_map(Weak::upgrade).collect();
        drop(held);
        let mut mixed = 0;
        for source in sources {
            let popped = lock(&source.jitter).pop();
            let frame = match popped {
                Pop::Empty => {
                    (source.heard)(0.);
                    continue;
                }
                Pop::Packet(packet) => lock(&source.decoder).decode(&packet),
                Pop::Lost { next } => lock(&source.decoder).lost(next.as_deref()),
            };
            let Ok(frame) = frame else {
                continue;
            };
            (source.heard)(level(&frame));
            mix(out, &frame);
            mixed += 1;
        }
        mixed
    }
}

impl Source {
    /// `packet` numbered `seq` by its sender.
    pub fn push(&self, seq: u64, packet: Vec<u8>) {
        lock(&self.0.jitter).push(seq, packet);
    }
}

pub(crate) fn mix(into: &mut [f32], frame: &[f32]) {
    for (out, sample) in into.iter_mut().zip(frame) {
        *out = soft_clip(*out + sample);
    }
}

fn soft_clip(sample: f32) -> f32 {
    sample.tanh()
}

pub(crate) fn level(frame: &[f32]) -> f32 {
    let power = frame.iter().map(|s| s * s).sum::<f32>() / frame.len().max(1) as f32;
    let db = 10.0 * power.max(1e-10).log10();
    ((db + 60.0) / 60.0).clamp(0.0, 1.0)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sum_is_soft_clipped() {
        let mut out = [0f32; 4];
        mix(&mut out, &[1., -1., 0.1, 0.]);
        mix(&mut out, &[1., -1., 0.1, 0.]);
        assert!(out[0] < 1. && out[0] > 0.9);
        assert!(out[1] > -1. && out[1] < -0.9);
        assert!((out[2] - 0.2).abs() < 0.01);
        assert_eq!(out[3], 0.);
    }

    #[test]
    fn a_level_is_dbfs_on_the_feeds_scale() {
        assert_eq!(level(&[1., -1., 1., -1.]), 1.);
        assert_eq!(level(&[0.; 4]), 0.);
        let half = 10f32.powf(-30. / 20.);
        assert!((level(&[half, -half]) - 0.5).abs() < 0.01);
    }
}
