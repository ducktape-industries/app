//! A video file on Linux, where no system player is sure to be: read as an mp4 (`film.rs`, `boxes.rs`) a part at a time
//! (`bytes.rs`), its pictures decoded (`frames.rs`) and painted (`paint.rs`), its sound decoded (`heard.rs`) for the
//! speaker every sound of the app shares, and both kept to one clock (`play.rs`). A play has a thread of its own, which
//! waits for news alone: bytes that came, a picture the window took, the speaker, and that nobody wants it any more. A
//! poster has one until its picture is drawn, and nothing of a film is held while it is not played but the list of its
//! packets.
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use ducktape_locale::Phrase;

use super::{MovieBytes, Reached, unread};
use crate::Picture;
use crate::feed::theirs;
use crate::speaker::{self, Queued, Told};

mod boxes;
mod bytes;
mod film;
mod frames;
mod heard;
mod paint;
mod play;
#[cfg(test)]
mod tests;

use bytes::Blocks;
use film::{Film, UNDECODED};
use frames::{Frames, Moved};
use play::{Next, Play, Seen};

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a film's thread waits for.
enum News {
    Length(Result<u64, Phrase>),
    Landed(u64, Vec<u8>),
    Read(u64, Result<(), Phrase>),
    /// What the speaker says of a film's sound, by its number.
    Sound(u64, Told),
    Look,
    Stop,
}

enum Halt {
    Stopped,
    Failed(Phrase),
}

impl From<Phrase> for Halt {
    fn from(why: Phrase) -> Self {
        Self::Failed(why)
    }
}

/// A film's thread, which ends once this is let go.
struct Worker(Sender<News>);

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.send(News::Stop);
    }
}

struct Inbox {
    news: Receiver<News>,
    tell: Sender<News>,
}

impl Inbox {
    fn next(&self) -> Result<News, Halt> {
        match self.news.recv() {
            Ok(News::Stop) | Err(_) => Err(Halt::Stopped),
            Ok(news) => Ok(news),
        }
    }

    fn next_within(&self, left: Duration) -> Result<News, Halt> {
        match self.news.recv_timeout(left) {
            Ok(News::Stop) | Err(RecvTimeoutError::Disconnected) => Err(Halt::Stopped),
            Ok(news) => Ok(news),
            Err(RecvTimeoutError::Timeout) => Ok(News::Look),
        }
    }
}

impl Worker {
    fn new(work: impl FnOnce(&Inbox) + Send + 'static) -> Result<Self, Phrase> {
        let (tell, news) = mpsc::channel();
        let inbox = Inbox {
            news,
            tell: tell.clone(),
        };
        std::thread::Builder::new()
            .name("av-movie".into())
            .spawn(move || work(&inbox))
            .map_err(|error| theirs(&error))?;
        Ok(Self(tell))
    }
}

pub(super) struct Player {
    file: File,
    heard: Arc<dyn Fn() + Send + Sync>,
    poster: Arc<Mutex<Option<Picture>>>,
    drawing: Option<Worker>,
    playing: Option<Playing>,
}

struct Playing {
    seen: Arc<Mutex<Seen>>,
    worker: Worker,
}

/// A video's bytes, and what they say of its film once they were read.
#[derive(Clone)]
struct File {
    bytes: Arc<dyn MovieBytes>,
    film: Arc<OnceLock<Arc<Film>>>,
}

impl File {
    fn opened(&self, inbox: &Inbox) -> Result<(Arc<Film>, Blocks), Halt> {
        let tell = inbox.tell.clone();
        self.bytes.length(Box::new(move |length| {
            let _ = tell.send(News::Length(length));
        }));
        let length = loop {
            if let News::Length(length) = inbox.next()? {
                break length?;
            }
        };
        let mut blocks = Blocks::new(self.bytes.clone(), length, inbox.tell.clone());
        if let Some(film) = self.film.get() {
            return Ok((film.clone(), blocks));
        }
        let film = Film::read(length, |range| {
            loop {
                match blocks.take(range.clone()) {
                    Some(bytes) => return Ok::<_, Halt>(bytes),
                    None => came(&mut blocks, inbox.next()?)?,
                }
            }
        })?;
        Ok((self.film.get_or_init(|| Arc::new(film)).clone(), blocks))
    }

    fn first_picture(&self, inbox: &Inbox) -> Result<Picture, Halt> {
        let (film, mut blocks) = self.opened(inbox)?;
        let mut frames = Frames::new(film.clone())?;
        let mut first = None;
        loop {
            let moved = frames.advance(&mut blocks, 0, &mut |drawn| {
                if drawn.shown >= 0 {
                    first
                        .get_or_insert_with(|| paint::painted(&drawn.yuv, drawn.colour, film.turn));
                }
            })?;
            if let Some(first) = first.take() {
                return Ok(first);
            }
            match moved {
                Moved::Starved => came(&mut blocks, inbox.next()?)?,
                Moved::Over => return Err(Halt::Failed(UNDECODED)),
                Moved::On | Moved::Full => {}
            }
        }
    }

    fn played(&self, seen: &Arc<Mutex<Seen>>, inbox: &Inbox) -> Result<(), Halt> {
        let (film, blocks) = self.opened(inbox)?;
        let speaker = Box::new(|sound: Arc<Queued>| speaker::lease(None, sound));
        let mut play = Play::new(film, blocks, seen.clone(), inbox.tell.clone(), speaker)?;
        loop {
            match play.step(Instant::now())? {
                Next::Step => {
                    while let Ok(news) = inbox.news.try_recv() {
                        match news {
                            News::Stop => return Err(Halt::Stopped),
                            news => play.hear(Instant::now(), news)?,
                        }
                    }
                }
                Next::Wait(None) => {
                    let news = inbox.next()?;
                    play.hear(Instant::now(), news)?;
                }
                Next::Wait(Some(left)) => {
                    let news = inbox.next_within(left)?;
                    play.hear(Instant::now(), news)?;
                }
                Next::Over if lock(seen).ends() => return Ok(()),
                Next::Over => {}
            }
        }
    }
}

fn came(blocks: &mut Blocks, news: News) -> Result<(), Phrase> {
    match news {
        News::Landed(read, piece) => blocks.landed(read, &piece),
        News::Read(read, how) => blocks.over(read, how)?,
        _ => {}
    }
    Ok(())
}

impl Player {
    pub(super) fn open(
        bytes: Arc<dyn MovieBytes>,
        _: &str,
        poster: bool,
        heard: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self, Phrase> {
        let file = File {
            bytes,
            film: Arc::default(),
        };
        let mut player = Self {
            file,
            heard: heard.into(),
            poster: Arc::default(),
            drawing: None,
            playing: None,
        };
        if poster {
            player.drawing = Some(player.draws_poster()?);
        }
        Ok(player)
    }

    fn draws_poster(&self) -> Result<Worker, Phrase> {
        let (file, poster, heard) = (self.file.clone(), self.poster.clone(), self.heard.clone());
        Worker::new(move |inbox| {
            // what a video that can't be drawn says, it says once it is played
            if let Ok(picture) = file.first_picture(inbox) {
                *lock(&poster) = Some(picture);
                heard();
            }
        })
    }

    pub(super) fn play(&mut self) -> Result<(), Phrase> {
        self.drawing = None;
        let playing = match self.playing.take() {
            Some(playing) => playing,
            None => self.begun(Seen::default())?,
        };
        lock(&playing.seen).hold(Instant::now(), false);
        let _ = playing.worker.0.send(News::Look);
        self.playing = Some(playing);
        Ok(())
    }

    /// Goes on from there, or stands there: a film that is not played, or no longer is, is held.
    pub(super) fn go_to(&mut self, at_ms: u64) -> Result<(), Phrase> {
        self.drawing = None;
        let at = i64::try_from(at_ms.saturating_mul(1000)).unwrap_or(i64::MAX);
        if let Some(playing) = &self.playing {
            let mut seen = lock(&playing.seen);
            if !seen.ended {
                seen.go_to(at);
                let _ = playing.worker.0.send(News::Look);
                return Ok(());
            }
        }
        let mut seen = Seen::default();
        seen.hold(Instant::now(), true);
        seen.go_to(at);
        self.playing = Some(self.begun(seen)?);
        Ok(())
    }

    /// It reads on a thread of its own, so it starts as it is asked.
    pub(super) fn goes_on(&mut self) -> Result<(), Phrase> {
        Ok(())
    }

    fn begun(&self, seen: Seen) -> Result<Playing, Phrase> {
        let seen = Arc::new(Mutex::new(seen));
        let (file, told, heard) = (self.file.clone(), seen.clone(), self.heard.clone());
        let worker = Worker::new(move |inbox| {
            match file.played(&told, inbox) {
                Ok(()) => {}
                Err(Halt::Failed(why)) => lock(&told).failure = Some(unread(&why)),
                Err(Halt::Stopped) => return,
            }
            heard();
        })?;
        Ok(Playing { seen, worker })
    }

    pub(super) fn finish(&mut self) {
        self.playing = None;
    }

    pub(super) fn pause(&self) {
        if let Some(playing) = &self.playing {
            lock(&playing.seen).hold(Instant::now(), true);
            let _ = playing.worker.0.send(News::Look);
        }
    }

    pub(super) fn poster(&self) -> Option<Picture> {
        lock(&self.poster).take()
    }

    pub(super) fn picture(&self) -> Option<Picture> {
        let playing = self.playing.as_ref()?;
        let picture = lock(&playing.seen).due(Instant::now())?;
        let _ = playing.worker.0.send(News::Look);
        Some(picture)
    }

    /// Whether it gave the picture of where it was sent last.
    pub(super) fn is_there(&self) -> bool {
        (self.playing.as_ref()).is_some_and(|playing| lock(&playing.seen).is_there())
    }

    pub(super) fn reached(&self) -> Reached {
        let milliseconds = |micros: i64| u64::try_from(micros / 1000).unwrap_or_default();
        let lasts = self.file.film.get().map_or(0, |film| film.lasts());
        let at = self.playing.as_ref();
        let at = at.map_or(0, |playing| lock(&playing.seen).at(Instant::now()));
        Reached {
            at_ms: milliseconds(at),
            length_ms: milliseconds(lasts),
        }
    }

    pub(super) fn failure(&self) -> Option<Phrase> {
        lock(&self.playing.as_ref()?.seen).failure.clone()
    }

    pub(super) fn ended(&self) -> bool {
        (self.playing.as_ref()).is_some_and(|playing| lock(&playing.seen).ended)
    }
}
