//! A sound file on its way to the speaker, on a thread of its own: decoded a second ahead, the
//! speaker leased only while it plays.
use std::sync::{Arc, mpsc};

use ducktape_locale::Phrase;

use super::{Heard, Opens, unplayed};
use crate::Status;
use crate::feed::{Lease, speaker_problem, theirs};
use crate::speaker::{self, Plays, Queued, Told};

enum Steer {
    Hold(bool),
    Told(Told),
    Stop,
}

pub(super) struct Playing(mpsc::Sender<Steer>);

type Leases = fn(Option<String>, Arc<dyn Plays>) -> Arc<Lease>;

impl Playing {
    pub(super) fn new(sound: Opens, held: bool, tell: impl Fn(Heard) + Send + 'static) -> Self {
        Self::on(speaker::lease, sound, held, tell)
    }

    fn on(leases: Leases, sound: Opens, held: bool, tell: impl Fn(Heard) + Send + 'static) -> Self {
        let (steer, steered) = mpsc::channel();
        let news = steer.clone();
        let tell = Arc::new(std::sync::Mutex::new(tell));
        let failed = tell.clone();
        let fail = move |why| {
            let status = Status::Failed(why);
            (failed.lock().expect("a sound's teller"))(Heard { status, at_ms: 0 });
        };
        let unstarted = fail.clone();
        let spawned = std::thread::Builder::new()
            .name("av-sound".into())
            .spawn(move || {
                let tell = |status, at_ms| {
                    (tell.lock().expect("a sound's teller"))(Heard { status, at_ms });
                };
                if let Err(why) = play(leases, sound, held, news, &steered, tell) {
                    fail(why);
                }
            });
        if let Err(error) = spawned {
            unstarted(theirs(&error));
        }
        Self(steer)
    }

    pub(super) fn hold(&self, held: bool) {
        let _ = self.0.send(Steer::Hold(held));
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        let _ = self.0.send(Steer::Stop);
    }
}

fn play(
    leases: Leases,
    sound: Opens,
    mut held: bool,
    news: mpsc::Sender<Steer>,
    steered: &mpsc::Receiver<Steer>,
    tell: impl Fn(Status, u64),
) -> Result<(), Phrase> {
    let mut sound = sound().map_err(|why| unplayed(&why))?;
    let rate = sound.rate();
    let queued = Queued::new(rate, rate as usize, move |told| {
        let _ = news.send(Steer::Told(told));
    });
    let filled = queued.clone();
    let mut fill = move || -> Result<(), Phrase> {
        while filled.takes_more() {
            match sound.next_samples().map_err(|why| unplayed(&why))? {
                Some(samples) => filled.push(samples),
                None => filled.finish(),
            }
        }
        Ok(())
    };
    fill()?;
    let mut lease = None;
    if held {
        tell(Status::Live, 0);
    }
    loop {
        match (held, lease.is_some()) {
            (true, true) => {
                lease = None;
                tell(Status::Live, queued.played_ms());
            }
            (false, false) => lease = Some(leases(None, queued.clone())),
            _ => {}
        }
        match steered.recv() {
            Ok(Steer::Hold(to)) => held = to,
            Ok(Steer::Told(Told::Low)) => fill()?,
            Ok(Steer::Told(Told::At(ms))) => tell(Status::Live, ms),
            Ok(Steer::Told(Told::Played)) => {
                tell(Status::Gone(Phrase::default()), queued.played_ms());
                return Ok(());
            }
            Ok(Steer::Told(Told::Ended(status))) if lease.is_some() => {
                return Err(speaker_problem(&status));
            }
            Ok(Steer::Told(Told::Ended(_) | Told::Stopped)) => {}
            Ok(Steer::Stop) | Err(_) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_locale::phrase;
    use std::sync::Mutex;

    static LEASED: Mutex<Vec<Arc<dyn Plays>>> = Mutex::new(Vec::new());

    fn leases(_: Option<String>, sink: Arc<dyn Plays>) -> Arc<Lease> {
        LEASED.lock().unwrap().push(sink);
        Lease::new(|| {
            LEASED.lock().unwrap().pop();
        })
    }

    fn tone(rate: u32, samples: usize) -> Vec<u8> {
        let size = samples as u32 * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + size).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16u32.to_le_bytes());
        bytes.extend([1, 0, 1, 0]);
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * 2).to_le_bytes());
        bytes.extend([2, 0, 16, 0]);
        bytes.extend(b"data");
        bytes.extend(size.to_le_bytes());
        bytes.extend(std::iter::repeat_n(8_000i16.to_le_bytes(), samples).flatten());
        bytes
    }

    fn sounds(milliseconds: usize) {
        let sink = LEASED.lock().unwrap().last().cloned();
        let sink = sink.expect("the speaker is leased");
        sink.play(&mut vec![0.; milliseconds * 8], 8_000);
    }

    #[test]
    fn a_sound_tells_each_second_holds_where_it_is_and_says_its_end() {
        let (tell, told) = mpsc::channel();
        let opens = || crate::Sound::open("a.wav", std::io::Cursor::new(tone(8_000, 20_000)));
        let playing = Playing::on(leases, Box::new(opens), true, move |now| {
            let _ = tell.send(now);
        });
        let live = |at_ms| Heard {
            status: Status::Live,
            at_ms,
        };
        assert_eq!(told.recv(), Ok(live(0)), "held, it stands at its start");
        playing.hold(false);
        while LEASED.lock().unwrap().is_empty() {
            std::thread::yield_now();
        }
        sounds(700);
        assert_eq!(told.recv(), Ok(live(0)), "it begins");
        sounds(700);
        assert_eq!(told.recv(), Ok(live(1_000)));
        playing.hold(true);
        assert_eq!(told.recv(), Ok(live(1_400)), "held where it is");
        assert!(LEASED.lock().unwrap().is_empty(), "the speaker let go");
        playing.hold(false);
        while LEASED.lock().unwrap().is_empty() {
            std::thread::yield_now();
        }
        sounds(700);
        assert_eq!(told.recv(), Ok(live(2_000)));
        sounds(1_000);
        let over = Heard {
            status: Status::Gone(Phrase::default()),
            at_ms: 2_500,
        };
        assert_eq!(told.recv(), Ok(over));
        assert!(told.recv().is_err(), "and nothing after");
    }

    #[test]
    fn a_sound_that_does_not_open_says_why_in_both_languages() {
        let (tell, told) = mpsc::channel();
        let gone = phrase("no such file", "그런 파일이 없습니다");
        let _playing = Playing::on(leases, Box::new(move || Err(gone)), false, {
            move |now| {
                let _ = tell.send(now);
            }
        });
        let failed = Heard {
            status: Status::Failed(phrase(
                "This sound can't be played: no such file",
                "이 소리를 재생할 수 없습니다: 그런 파일이 없습니다",
            )),
            at_ms: 0,
        };
        assert_eq!(told.recv(), Ok(failed));
    }
}
