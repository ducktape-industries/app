//! A film being played, one step at a time: what its thread does next, and what that thread shares with the window
//! ([`Seen`]). The window takes the picture that is due each time it draws and the speaker takes the sound at its own
//! pace; the film's clock runs between them, no further than the sound the speaker took. A window that draws nothing
//! takes no pictures, so none are decoded for it, and the sound and the clock go on.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use ducktape_locale::Phrase;

use super::bytes::Blocks;
use super::film::Film;
use super::frames::{Frames, Moved};
use super::heard::Heard;
use super::paint::painted;
use super::{News, lock};
use crate::Picture;
use crate::feed::{Lease, in_english, speaker_problem};
use crate::speaker::{Queued, Told};

/// How many pictures are held for the window.
const AHEAD: usize = 6;

/// How far the pictures may fall behind the samples the speaker took. It takes them some 20 ms at a time and sounds them
/// a little later, so within this the clock runs evenly.
const BEHIND: i64 = 80_000;

/// The film's time, in microseconds.
#[derive(Default)]
struct Clock {
    at: i64,
    since: Option<Instant>,
}

impl Clock {
    fn read(&mut self, now: Instant, heard: Option<i64>) -> i64 {
        let since = (self.since).map_or(Duration::ZERO, |at| now.saturating_duration_since(at));
        let ran = i64::try_from(since.as_micros()).unwrap_or(i64::MAX);
        let ran = self.at.saturating_add(ran);
        self.at = heard.map_or(ran, |heard| ran.clamp(heard - BEHIND, heard));
        self.since = self.since.map(|_| now);
        self.at
    }

    fn run(&mut self, now: Instant, runs: bool) {
        self.since = runs.then_some(now);
    }
}

/// What the window sees of a film being played.
#[derive(Default)]
pub(super) struct Seen {
    paused: bool,
    /// Where the film was sent, until its thread sets out for there.
    sent_to: Option<i64>,
    /// The picture it begins with: none shown before it is wanted.
    from: i64,
    pictures: BTreeMap<i64, Picture>,
    given: Option<i64>,
    clock: Clock,
    /// Where in the film its sound begins, and that sound.
    sound: Option<(i64, Arc<Queued>)>,
    pub(super) failure: Option<Phrase>,
    pub(super) ended: bool,
}

impl Seen {
    pub(super) fn at(&mut self, now: Instant) -> i64 {
        let sound = (self.sound.as_ref()).filter(|(_, sound)| !sound.heard_out());
        let heard = sound.map(|(from, sound)| from + sound.played_ms() as i64 * 1000);
        self.clock.read(now, heard)
    }

    /// Lets go of what it held for the window, and stands there until the picture there has come.
    pub(super) fn go_to(&mut self, at: i64) {
        *self = Self {
            paused: self.paused,
            sent_to: Some(at),
            clock: Clock { at, since: None },
            ..Self::default()
        };
    }

    /// What its thread brings from where it set out for. Once the film was sent elsewhere that is of no use:
    /// what is seen then is of the new place, and nothing of it is there yet.
    fn takes(&mut self, brought: impl FnOnce(&mut Self)) {
        if self.sent_to.is_none() {
            brought(self);
        }
    }

    /// Whether it gave a picture of where it was sent last.
    pub(super) fn is_there(&self) -> bool {
        self.given.is_some()
    }

    /// Whether a film that is over ends: one that was sent elsewhere meanwhile goes on.
    pub(super) fn ends(&mut self) -> bool {
        self.ended = self.sent_to.is_none();
        self.ended
    }

    fn run(&mut self, now: Instant, runs: bool) {
        self.at(now);
        self.clock.run(now, runs);
    }

    pub(super) fn hold(&mut self, now: Instant, paused: bool) {
        self.paused = paused;
        if paused {
            self.run(now, false);
        }
    }

    /// The newest picture due that was not taken yet; the ones due before it are let go.
    pub(super) fn due(&mut self, now: Instant) -> Option<Picture> {
        let at = self.at(now);
        let later = self.pictures.split_off(&(at + 1));
        let due = std::mem::replace(&mut self.pictures, later);
        let (shown, picture) = due.into_iter().next_back()?;
        self.given = Some(shown);
        Some(picture)
    }

    /// Whether a picture shown at `shown` is worth painting at `at`: one that is late only where none waits.
    fn wants(&self, shown: i64, at: i64) -> bool {
        let fresh = shown >= self.from && self.given.is_none_or(|given| shown > given);
        let stays = self.sent_to.is_none();
        stays && fresh && (shown >= at || self.pictures.is_empty())
    }
}

/// What a film's thread does once it took a step.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    Step,
    /// Waits for news, and where it says how long, no longer: only time ends a film whose sound is over.
    Wait(Option<Duration>),
    Over,
}

pub(super) type Speaker = Box<dyn Fn(Arc<Queued>) -> Arc<Lease>>;

pub(super) struct Play {
    film: Arc<Film>,
    blocks: Blocks,
    seen: Arc<Mutex<Seen>>,
    tell: mpsc::Sender<News>,
    frames: Frames,
    /// How many sounds it began: what an earlier one still tells is of no use.
    sounds: u64,
    sound: Option<Heard>,
    speaker: Speaker,
    lease: Option<Arc<Lease>>,
    begun: bool,
}

impl Play {
    pub(super) fn new(
        film: Arc<Film>,
        mut blocks: Blocks,
        seen: Arc<Mutex<Seen>>,
        tell: mpsc::Sender<News>,
        speaker: Speaker,
    ) -> Result<Self, Phrase> {
        blocks.read_ahead();
        let mut play = Self {
            frames: Frames::new(film.clone())?,
            film,
            blocks,
            seen,
            tell,
            sounds: 0,
            sound: None,
            speaker,
            lease: None,
            begun: false,
        };
        play.sound_from(Instant::now(), 0);
        Ok(play)
    }

    fn sound_from(&mut self, now: Instant, at: i64) {
        self.sounds += 1;
        let (tell, sounds) = (self.tell.clone(), self.sounds);
        let heard = Heard::new(self.film.clone(), at, move |told| {
            let _ = tell.send(News::Sound(sounds, told));
        });
        match heard {
            Ok(sound) => self.sound = sound,
            Err(why) => self.silence(now, why),
        }
        let queued = self.sound.as_ref().map(Heard::queued);
        lock(&self.seen).takes(|seen| seen.sound = queued.map(|queued| (at, queued)));
    }

    /// Begins anew, with the picture that is seen at `at` and the sound from there on.
    fn go_to(&mut self, now: Instant, at: i64) -> Result<(), Phrase> {
        self.frames = Frames::new(self.film.clone())?;
        self.begun = false;
        self.lease = None;
        let from = self.film.pictures.showing(at);
        lock(&self.seen).takes(|seen| seen.from = from);
        self.sound_from(now, at);
        Ok(())
    }

    pub(super) fn step(&mut self, now: Instant) -> Result<Next, Phrase> {
        let sent_to = lock(&self.seen).sent_to.take();
        if let Some(at) = sent_to {
            self.go_to(now, at)?;
        }
        let filled = (self.sound.as_mut()).map_or(Ok(()), |sound| sound.fill(&mut self.blocks));
        if let Err(why) = filled {
            self.silence(now, why);
        }
        let at = lock(&self.seen).at(now);
        let moved = self.draw(at)?;
        let runs = self.settle(now, moved);
        let silent = self.sound.is_none();
        let left = self.film.pictures.ends - at;
        let over = silent && self.begun && left <= 0;
        if over {
            return Ok(Next::Over);
        }
        let left = Duration::from_micros(left.unsigned_abs());
        Ok(match moved {
            Moved::On => Next::Step,
            _ => Next::Wait(Some(left).filter(|_| runs && silent)),
        })
    }

    pub(super) fn hear(&mut self, now: Instant, news: News) -> Result<(), Phrase> {
        match news {
            News::Landed(read, piece) => self.blocks.landed(read, &piece),
            News::Read(read, how) => self.blocks.over(read, how)?,
            News::Sound(sounds, told) if sounds == self.sounds => match told {
                Told::Played => self.quiet(now),
                Told::Ended(status) => self.silence(now, speaker_problem(&status)),
                Told::Low | Told::At(_) | Told::Stopped => {}
            },
            News::Sound(..) | News::Length(_) | News::Look | News::Stop => {}
        }
        Ok(())
    }

    fn draw(&mut self, at: i64) -> Result<Moved, Phrase> {
        if lock(&self.seen).pictures.len() >= AHEAD {
            return Ok(Moved::Full);
        }
        let (film, seen) = (&self.film, &self.seen);
        // until its first picture is there the film is at that one, however far past it it was sent
        let at = match self.begun {
            true => at,
            false => lock(seen).from,
        };
        let cut = film.pictures.cut.unwrap_or(i64::MAX);
        self.frames.advance(&mut self.blocks, at, &mut |drawn| {
            let wanted = drawn.shown < cut && lock(seen).wants(drawn.shown, at);
            if wanted {
                let picture = painted(&drawn.yuv, drawn.colour, film.turn);
                lock(seen).takes(|seen| {
                    seen.pictures.insert(drawn.shown, picture);
                });
            }
        })
    }

    /// Runs the clock and the speaker, or holds them: while the person holds the film, until its first picture is there,
    /// and, with no sound to keep the time, while the pictures wait for bytes.
    fn settle(&mut self, now: Instant, moved: Moved) -> bool {
        let mut seen = lock(&self.seen);
        let bare = seen.pictures.is_empty();
        self.begun |= !bare || seen.given.is_some() || moved == Moved::Over;
        let starved = bare && moved == Moved::Starved && self.sound.is_none();
        let stays = seen.sent_to.is_none();
        let runs = self.begun && !starved && !seen.paused && stays;
        seen.run(now, runs);
        drop(seen);
        let Some(sound) = self.sound.as_ref().filter(|_| runs) else {
            self.lease = None;
            return runs;
        };
        if self.lease.is_none() {
            self.lease = Some((self.speaker)(sound.queued()));
        }
        runs
    }

    fn silence(&mut self, now: Instant, why: Phrase) {
        tracing::warn!(target: "ducktape::av", why = %in_english(why), "a video plays without its sound");
        self.quiet(now);
    }

    /// Lets the sound go, whose time the film was at until now.
    fn quiet(&mut self, now: Instant) {
        self.sound = None;
        self.lease = None;
        let mut seen = lock(&self.seen);
        seen.at(now);
        seen.sound = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_films_thread_still_brings_of_where_it_was_is_let_go() {
        let picture = || Picture {
            width: 1,
            height: 1,
            bgra: vec![0; 4],
        };
        let now = Instant::now();
        let mut seen = Seen::default();
        seen.hold(now, true);
        seen.go_to(200_000);
        assert_eq!(seen.sent_to.take(), Some(200_000), "its thread sets out");
        seen.go_to(700_000);
        seen.takes(|seen| seen.from = 200_000);
        seen.takes(|seen| {
            seen.pictures.insert(200_000, picture());
        });
        let sound = Queued::new(48_000, 48_000, |_| {});
        seen.takes(|seen| seen.sound = Some((200_000, sound)));
        assert_eq!(seen.at(now), 700_000);
        assert!(seen.due(now).is_none());
        assert!(!seen.is_there());

        assert_eq!(seen.sent_to.take(), Some(700_000));
        seen.takes(|seen| {
            seen.pictures.insert(700_000, picture());
        });
        assert!(seen.due(now).is_some());
        assert!(seen.is_there());
    }
}
