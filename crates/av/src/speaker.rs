//! The speakers: one session a leased speaker, playing the sum of what each of its leases gives it
//! and telling them all how it ended, and the sounds played out on one: a file, a chime, a
//! recording, a monitor.
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};

use cpal::traits::{DeviceTrait as _, StreamTrait as _};
use ducktape_locale::{Phrase, phrase};

use crate::backend::{self, StreamEvent};
use crate::feed::{Lease, Status, in_english, speaker_problem};
use crate::owner::{Owner, Sink};
use crate::platform;

pub(crate) trait Plays: Sink {
    fn play(&self, mono: &mut [f32], rate: u32);
}

static SPEAKERS: Owner<dyn Plays> = Owner::new("av-speaker", serve);

pub(crate) fn lease(device: Option<String>, sink: Arc<dyn Plays>) -> Arc<Lease> {
    SPEAKERS.lease(device, sink)
}

enum Woke {
    Leases,
    Ended(Status),
}

fn serve(owner: &'static Owner<dyn Plays>, device: &Option<String>) -> Option<Status> {
    let host = cpal::default_host();
    let Some(speaker) = platform::find(&host, device.as_deref(), false) else {
        return Some(Status::NoDevice);
    };
    let (tell, woken) = mpsc::channel();
    let stopped = tell.clone();
    let ends = Arc::new(move |why| {
        let _ = stopped.send(Woke::Ended(why));
    });
    let session = match platform::activate(backend::Holds::Speaker(ends.clone())) {
        Ok(session) => session,
        Err(status) => return Some(status),
    };
    let stream = match opened(owner, &speaker, device, move |why| ends(why)) {
        Ok(stream) => stream,
        Err(status) => return Some(status),
    };
    owner.on_change(device, move || {
        let _ = tell.send(Woke::Leases);
    });
    owner.set_status(device, Status::Live);
    let mut ended = None;
    while ended.is_none() && owner.wants(device) {
        match woken.recv() {
            Ok(Woke::Leases) => {}
            Ok(Woke::Ended(why)) => ended = Some(why),
            Err(_) => break,
        }
    }
    drop((stream, session));
    ended
}

fn opened(
    owner: &'static Owner<dyn Plays>,
    speaker: &cpal::Device,
    device: &Option<String>,
    ends: impl Fn(Status) + Send + 'static,
) -> Result<cpal::Stream, Status> {
    let refused = |error| backend::refused(&error);
    let config = speaker.default_output_config().map_err(refused)?;
    let channels = usize::from(config.channels()).max(1);
    let rate = config.sample_rate();
    let mut sum = Sum {
        owner,
        device: device.clone(),
        rate,
        whole: Vec::new(),
        one: Vec::new(),
    };
    let on_error = move |error: cpal::Error| {
        if let StreamEvent::Ended(why) =
            backend::stream_event(&error, platform::ROUTED_IN_PLACE, backend::SPEAKER)
        {
            ends(why);
        }
    };
    macro_rules! typed {
        ($t:ty) => {
            speaker.build_output_stream::<$t, _, _>(
                backend::with_twenty_millisecond_buffer(&config),
                move |data: &mut [$t], _| {
                    let heard = sum.next(data.len() / channels);
                    for (frame, sample) in data.chunks_mut(channels).zip(heard) {
                        frame.fill(<$t as cpal::FromSample<f32>>::from_sample_(*sample));
                    }
                },
                on_error,
                None,
            )
        };
    }
    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => typed!(f32),
        cpal::SampleFormat::I16 => typed!(i16),
        cpal::SampleFormat::I32 => typed!(i32),
        cpal::SampleFormat::U16 => typed!(u16),
        other => {
            return Err(Status::Failed(phrase(
                format!("The speaker takes only {other} sound, which the app does not make."),
                format!("스피커가 앱이 만들지 못하는 {other} 형식의 소리만 받습니다."),
            )));
        }
    }
    .map_err(refused)?;
    stream.play().map_err(refused)?;
    Ok(stream)
}

struct Sum {
    owner: &'static Owner<dyn Plays>,
    device: Option<String>,
    rate: u32,
    whole: Vec<f32>,
    one: Vec<f32>,
}

impl Sum {
    fn next(&mut self, frames: usize) -> &[f32] {
        self.whole.clear();
        self.whole.resize(frames, 0.);
        for sink in self.owner.sinks(&self.device) {
            self.one.clear();
            self.one.resize(frames, 0.);
            sink.play(&mut self.one, self.rate);
            for (out, sample) in self.whole.iter_mut().zip(&self.one) {
                *out = (*out + sample).clamp(-1., 1.);
            }
        }
        &self.whole
    }
}

/// Samples of one rate taken at another, each the newest there was at its moment.
#[derive(Default)]
pub(crate) struct Resample {
    due: f64,
    sample: f32,
}

impl Resample {
    pub(crate) fn next(&mut self, from: u32, to: u32, mut pull: impl FnMut() -> f32) -> f32 {
        self.due += f64::from(from) / f64::from(to.max(1));
        while self.due >= 1. {
            self.due -= 1.;
            self.sample = pull();
        }
        self.sample
    }
}

/// What a sound being played tells whoever plays it.
#[derive(Debug, PartialEq)]
pub(crate) enum Told {
    /// It holds less than half of what it keeps ahead.
    Low,
    /// The speaker took its first sample, or one more second's: how far it is, in milliseconds.
    At(u64),
    /// Every sample was taken by the speaker.
    Played,
    /// The speaker did not open, or ended.
    Ended(Status),
    /// Whoever asked for the sound let it go.
    Stopped,
}

/// Samples on their way to a speaker, kept ahead of it by up to `ahead`.
pub(crate) struct Queued {
    rate: u32,
    ahead: usize,
    line: Mutex<Line>,
    tell: Box<dyn Fn(Told) + Send + Sync>,
}

#[derive(Default)]
struct Line {
    samples: VecDeque<f32>,
    resample: Resample,
    playing: bool,
    whole: bool,
    told: bool,
    came: u64,
    played: u64,
}

const PRIMED_MS: usize = 60;
const TAIL_MS: usize = 100;

impl Queued {
    pub(crate) fn new(
        rate: u32,
        ahead: usize,
        tell: impl Fn(Told) + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            rate: rate.max(1),
            ahead,
            line: Mutex::default(),
            tell: Box::new(tell),
        })
    }

    pub(crate) fn whole(
        rate: u32,
        samples: Vec<f32>,
        tell: impl Fn(Told) + Send + Sync + 'static,
    ) -> Arc<Self> {
        let queued = Self::new(rate, samples.len(), tell);
        queued.push(samples);
        queued.finish();
        queued
    }

    fn line(&self) -> MutexGuard<'_, Line> {
        self.line.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn samples_of(&self, milliseconds: usize) -> usize {
        self.rate as usize * milliseconds / 1000
    }

    pub(crate) fn takes_more(&self) -> bool {
        let line = self.line();
        !line.whole && line.samples.len() < self.ahead
    }

    pub(crate) fn push(&self, samples: impl IntoIterator<Item = f32>) {
        let mut line = self.line();
        let held = line.samples.len();
        line.samples.extend(samples);
        line.came += (line.samples.len() - held) as u64;
        line.told = false;
    }

    pub(crate) fn played_ms(&self) -> u64 {
        self.at_ms(&self.line())
    }

    /// Whether the speaker took every sample of a sound that is over.
    #[cfg(all(target_os = "linux", feature = "call"))]
    pub(crate) fn heard_out(&self) -> bool {
        let line = self.line();
        line.whole && line.played >= line.came
    }

    fn at_ms(&self, line: &Line) -> u64 {
        line.played.min(line.came) * 1000 / u64::from(self.rate)
    }

    pub(crate) fn push_newest(&self, samples: &[f32]) {
        let mut line = self.line();
        line.samples.extend(samples);
        let over = line.samples.len().saturating_sub(self.ahead);
        line.samples.drain(..over);
    }

    pub(crate) fn finish(&self) {
        let tail = self.samples_of(TAIL_MS);
        let mut line = self.line();
        line.samples.extend(std::iter::repeat_n(0., tail));
        line.whole = true;
        line.told = false;
    }
}

impl Sink for Queued {
    fn told(&self, status: &Status, _: &Phrase) {
        if !matches!(status, Status::Starting | Status::Live) {
            (self.tell)(Told::Ended(status.clone()));
        }
    }
}

impl Plays for Queued {
    fn play(&self, mono: &mut [f32], rate: u32) {
        let primed_at = self.samples_of(PRIMED_MS);
        let mut held = self.line();
        let line = &mut *held;
        let (begun, before) = (line.played > 0, self.at_ms(line));
        for out in mono {
            let ready = line.whole || line.samples.len() >= primed_at;
            line.playing = ready || (line.playing && !line.samples.is_empty());
            if line.playing {
                let (samples, played) = (&mut line.samples, &mut line.played);
                *out = line.resample.next(self.rate, rate, || {
                    let next = samples.pop_front();
                    *played += u64::from(next.is_some());
                    next.unwrap_or(0.)
                });
            }
        }
        let tell = match line.whole {
            true => line.samples.is_empty().then_some(Told::Played),
            false => (line.samples.len() < self.ahead / 2).then_some(Told::Low),
        };
        let news = tell.filter(|_| !line.told);
        line.told |= news.is_some();
        let second = self.at_ms(line) / 1000;
        let ticked = (line.played > 0 && !begun) || second > before / 1000;
        drop(held);
        let at = ticked.then_some(Told::At(second * 1000));
        let (before_it, after_it) = match news {
            Some(Told::Low) => (news, at),
            _ => (at, news),
        };
        for news in before_it.into_iter().chain(after_it) {
            (self.tell)(news);
        }
    }
}

/// Ends a sound playing with its [`Stopping`] once told or dropped.
pub struct Stopper(mpsc::Sender<Told>);

impl Drop for Stopper {
    fn drop(&mut self) {
        let _ = self.0.send(Told::Stopped);
    }
}

/// What a sound playing hears its [`Stopper`] by.
pub struct Stopping {
    tell: mpsc::Sender<Told>,
    told: mpsc::Receiver<Told>,
}

pub fn stopping() -> (Stopper, Stopping) {
    let (tell, told) = mpsc::channel();
    (Stopper(tell.clone()), Stopping { tell, told })
}

/// [`crate::play_chime`]: the chime on its own lease of the speaker, waited out.
pub fn play_chime(output: Option<&str>) -> Result<(), String> {
    play_sound(output, crate::feed::chime(CHIME_RATE), CHIME_RATE)
}

const CHIME_RATE: u32 = 48_000;

pub fn play_sound(output: Option<&str>, samples: Vec<f32>, rate: u32) -> Result<(), String> {
    let (tell, told) = mpsc::channel();
    let queued = Queued::whole(rate, samples, move |news| {
        let _ = tell.send(news);
    });
    let _lease = lease(output.map(str::to_owned), queued);
    played(&told, || Ok(()))
}

/// [`crate::play_sound_file`]: `next` decoded into the speaker's queue while it holds less than a
/// second at `rate`, so a long file holds a second of samples, not all of them.
pub fn play_streamed(
    output: Option<&str>,
    rate: u32,
    mut next: impl FnMut() -> Result<Option<Vec<f32>>, String>,
    Stopping { tell, told }: Stopping,
) -> Result<(), String> {
    let queued = Queued::new(rate, rate.max(1) as usize, move |news| {
        let _ = tell.send(news);
    });
    let filled = queued.clone();
    let mut fill = move || {
        while filled.takes_more() {
            match next()? {
                Some(samples) => filled.push(samples),
                None => filled.finish(),
            }
        }
        Ok(())
    };
    fill()?;
    let _lease = lease(output.map(str::to_owned), queued);
    played(&told, fill)
}

fn played(
    told: &mpsc::Receiver<Told>,
    mut fill: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    loop {
        match told.recv() {
            Ok(Told::Low) => fill()?,
            Ok(Told::At(_)) => {}
            Ok(Told::Ended(status)) => return Err(in_english(speaker_problem(&status))),
            Ok(Told::Played | Told::Stopped) | Err(_) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_sound_is_played_out_once_however_short_it_is() {
        let (tell, told) = mpsc::channel();
        let queued = Queued::whole(1000, vec![0.5; 10], move |news| {
            let _ = tell.send(news);
        });
        let mut heard = vec![0f32; 50];
        queued.play(&mut heard, 1000);
        assert_eq!(heard[..10], [0.5; 10]);
        assert_eq!(heard[10..], [0.; 40]);
        assert_eq!(told.try_recv(), Ok(Told::At(0)), "it begins");
        assert!(told.try_recv().is_err(), "its tail still plays");
        queued.play(&mut [0f32; 70], 1000);
        queued.play(&mut [0f32; 70], 1000);
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [Told::Played]);
        assert_eq!(queued.played_ms(), 10, "its tail is no part of it");
    }

    #[test]
    fn a_streamed_sound_asks_for_more_once_at_half_and_again_after_it_was_filled() {
        let (tell, told) = mpsc::channel();
        let queued = Queued::new(1000, 200, move |news| {
            let _ = tell.send(news);
        });
        queued.push(vec![0.1; 200]);
        assert!(!queued.takes_more());
        queued.play(&mut [0f32; 90], 1000);
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [Told::At(0)]);
        queued.play(&mut [0f32; 20], 1000);
        queued.play(&mut [0f32; 20], 1000);
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [Told::Low]);
        queued.push(vec![0.1; 100]);
        queued.play(&mut [0f32; 80], 1000);
        assert_eq!(told.try_iter().collect::<Vec<_>>(), [Told::Low]);
    }

    #[test]
    fn a_sound_tells_each_second_once_it_was_filled_for_the_next() {
        let (tell, told) = mpsc::channel();
        let queued = Queued::new(1000, 1000, move |news| {
            let _ = tell.send(news);
        });
        queued.push(vec![0.1; 1000]);
        queued.play(&mut [0f32; 990], 1000);
        queued.push(vec![0.1; 1000]);
        queued.play(&mut [0f32; 20], 1000);
        queued.play(&mut [0f32; 980], 1000);
        queued.play(&mut [0f32; 20], 1000);
        let heard: Vec<_> = told.try_iter().collect();
        assert_eq!(
            heard,
            [
                Told::Low,
                Told::At(0),
                Told::At(1000),
                Told::Low,
                Told::At(2000)
            ]
        );
    }

    #[test]
    fn a_sound_whose_speaker_ends_says_why_and_one_let_go_ends_quietly() {
        let (tell, told) = mpsc::channel();
        let queued = Queued::whole(1000, vec![0.; 10], move |news| {
            let _ = tell.send(news);
        });
        queued.told(&Status::Live, &Phrase::default());
        let gone = Status::Gone(Phrase::as_is("The speaker was disconnected."));
        queued.told(&gone, &Phrase::default());
        assert_eq!(
            played(&told, || Ok(())),
            Err("The speaker was disconnected.".into())
        );
        let (stopper, stopping) = stopping();
        drop(stopper);
        assert_eq!(played(&stopping.told, || Ok(())), Ok(()));
    }
}
