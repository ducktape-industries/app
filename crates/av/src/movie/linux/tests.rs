//! Films played a step at a time, over files whose left half is painted the grey of its picture's number (16 + 4n), with
//! a speaker that takes what the test says and a clock the test moves.
use std::ops::Range;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use ducktape_locale::Phrase;

use super::bytes::Blocks;
use super::film::{Film, Track, UNDECODED};
use super::heard::Heard;
use super::play::{Next, Play, Seen};
use super::{News, Player, lock};
use crate::Picture;
use crate::feed::Lease;
use crate::movie::{MovieBytes, MovieEnd, MoviePiece};
use crate::speaker::{Plays, Queued};

/// 2 s at 24 pictures a second, H.264 with pictures out of order and a key each second, and AAC; its list at its end.
const SOUND: &[u8] = include_bytes!("../../../testdata/sound.mp4");
/// 1 s at 10 pictures a second, H.264.
const FLAT: &[u8] = include_bytes!("../../../testdata/flat.mp4");
/// `FLAT` taken with the camera on its side: shown turned a quarter clockwise.
const TURNED: &[u8] = include_bytes!("../../../testdata/turned.mp4");
/// The beginning of `SOUND`, listed in fragments, whose bytes are counted from the fragment or from the track before.
const FRAGMENTS: [&[u8]; 2] = [
    include_bytes!("../../../testdata/fragments.mp4"),
    include_bytes!("../../../testdata/trailing.mp4"),
];
/// `FLAT`, its first packets listed in the `moov` and the rest in fragments, whose bytes are counted from the file's start.
const BEGUN: &[u8] = include_bytes!("../../../testdata/begun.mp4");
/// 1 s at 24 pictures a second, VP9.
const VP9: &[u8] = include_bytes!("../../../testdata/vp9.mp4");
/// H.264 of 10 bits.
const DEEP: &[u8] = include_bytes!("../../../testdata/deep.mp4");

type Read = (Range<usize>, MoviePiece, MovieEnd);

/// A file whose reads the test answers, or that answers each at once.
struct Kept {
    bytes: &'static [u8],
    asked: Option<mpsc::Sender<Read>>,
    let_go: mpsc::Sender<()>,
}

struct Reading(mpsc::Sender<()>);

impl Drop for Reading {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

impl MovieBytes for Kept {
    fn length(&self, answer: Box<dyn FnOnce(Result<u64, Phrase>) + Send>) {
        answer(Ok(self.bytes.len() as u64));
    }

    fn read(&self, offset: u64, len: u64, piece: MoviePiece, end: MovieEnd) -> Box<dyn Send> {
        let range = offset as usize..(offset + len) as usize;
        match &self.asked {
            Some(asked) => {
                let _ = asked.send((range, piece, end));
            }
            None => {
                self.bytes[range].chunks(1000).for_each(piece);
                end(Ok(()));
            }
        }
        Box::new(Reading(self.let_go.clone()))
    }
}

fn kept(bytes: &'static [u8]) -> Arc<Kept> {
    Arc::new(Kept {
        bytes,
        asked: None,
        let_go: mpsc::channel().0,
    })
}

struct Asked {
    file: Arc<Kept>,
    reads: mpsc::Receiver<Read>,
    let_go: mpsc::Receiver<()>,
}

fn asked(bytes: &'static [u8]) -> Asked {
    let (ask, reads) = mpsc::channel();
    let (let_go, gone) = mpsc::channel();
    Asked {
        file: Arc::new(Kept {
            bytes,
            asked: Some(ask),
            let_go,
        }),
        reads,
        let_go: gone,
    }
}

fn film(bytes: &'static [u8]) -> Result<Film, Phrase> {
    Film::read(bytes.len() as u64, |range| {
        Ok(bytes[range.start as usize..range.end as usize].to_vec())
    })
}

/// Where the box of that name begins to say what it holds.
fn inside(bytes: &[u8], name: &[u8; 4]) -> Option<usize> {
    let name = bytes.windows(4).position(|found| found == name);
    name.map(|at| at + 4)
}

fn word(bytes: &mut [u8], at: usize) -> &mut [u8; 4] {
    bytes[at..].first_chunk_mut().unwrap()
}

/// Each packet of a track: when it is shown, whether it is a key, and its bytes.
fn listed(bytes: &'static [u8], track: &Track) -> Vec<(i64, bool, &'static [u8])> {
    let packets = track.packets.iter();
    packets
        .map(|packet| {
            let at = packet.at().start as usize..packet.at().end as usize;
            (packet.shown, packet.key, &bytes[at])
        })
        .collect()
}

/// The number a film's picture is painted with.
fn number(picture: &Picture) -> usize {
    let row = (picture.width * (picture.height / 2) * 4) as usize;
    let grey = f64::from(picture.bgra[row + picture.width as usize / 4 * 4]);
    (grey / (4. * 255. / 219.)).round() as usize
}

struct Playing {
    play: Play,
    seen: Arc<Mutex<Seen>>,
    news: mpsc::Receiver<News>,
    speaker: Arc<Mutex<Option<Arc<Queued>>>>,
    now: Instant,
}

impl Playing {
    fn new(bytes: &'static [u8], from: Arc<Kept>) -> Self {
        crate::codec::tests::ready();
        let (tell, news) = mpsc::channel();
        let blocks = Blocks::new(from, bytes.len() as u64, tell.clone());
        let seen = Arc::<Mutex<Seen>>::default();
        let speaker = Arc::<Mutex<Option<Arc<Queued>>>>::default();
        let device = speaker.clone();
        let leased = Box::new(move |sound| {
            *lock(&device) = Some(sound);
            let device = device.clone();
            Lease::new(move || *lock(&device) = None)
        });
        let film = Arc::new(film(bytes).unwrap());
        Self {
            play: Play::new(film, blocks, seen.clone(), tell, leased).unwrap(),
            seen,
            news,
            speaker,
            now: Instant::now(),
        }
    }

    fn of(bytes: &'static [u8]) -> Self {
        Self::new(bytes, kept(bytes))
    }

    /// Steps until it waits for more than what it was told.
    fn step(&mut self) -> Result<Next, Phrase> {
        loop {
            let next = self.play.step(self.now)?;
            let mut heard = false;
            while let Ok(news) = self.news.try_recv() {
                heard = true;
                self.play.hear(self.now, news)?;
            }
            let waits = next != Next::Step && !heard;
            if waits {
                return Ok(next);
            }
        }
    }

    fn pass(&mut self, milliseconds: u64) {
        self.now += Duration::from_millis(milliseconds);
        let speaker = lock(&self.speaker).clone();
        if let Some(sound) = speaker {
            sound.play(&mut vec![0.; milliseconds as usize * 48], 48_000);
        }
    }

    fn picture(&self) -> Option<usize> {
        lock(&self.seen).due(self.now).as_ref().map(number)
    }

    /// What a window that draws each 10 ms shows for `ticks` of them, each picture with when it came.
    fn shown(&mut self, ticks: u64) -> Vec<(usize, u64)> {
        let mut shown = Vec::new();
        for tick in 0..ticks {
            self.step().unwrap();
            shown.extend(self.picture().map(|picture| (picture, tick * 10)));
            self.pass(10);
        }
        shown
    }

    fn holds_speaker(&self) -> bool {
        lock(&self.speaker).is_some()
    }
}

/// Every picture once, in order, none before its time and none more than `late` after it.
fn on_time(shown: &[(usize, u64)], pictures: Range<usize>, a_second: usize, late: u64) {
    let numbers: Vec<_> = shown.iter().map(|(picture, _)| *picture).collect();
    assert_eq!(numbers, pictures.clone().collect::<Vec<_>>());
    for (picture, at) in shown {
        let due = ((picture - pictures.start) * 1000 / a_second) as u64;
        assert!(
            (due..=due + late).contains(at),
            "picture {picture} at {at} ms"
        );
    }
}

#[test]
fn every_picture_comes_once_in_order_with_the_sound() {
    let mut playing = Playing::of(SOUND);
    let shown = playing.shown(200);
    assert!(playing.holds_speaker());
    on_time(&shown, 0..48, 24, 20);
    playing.shown(30);
    assert_eq!(playing.step().unwrap(), Next::Over);
    assert!(!playing.holds_speaker());
}

#[test]
fn a_film_without_sound_keeps_time_and_ends_with_its_last_picture() {
    let mut playing = Playing::of(FLAT);
    let shown = playing.shown(99);
    on_time(&shown, 0..10, 10, 10);
    let left = Duration::from_millis(10);
    assert_eq!(playing.step().unwrap(), Next::Wait(Some(left)));
    playing.pass(10);
    assert_eq!(playing.step().unwrap(), Next::Over);
}

#[test]
fn vp9_plays() {
    let shown = Playing::of(VP9).shown(100);
    on_time(&shown, 0..24, 24, 10);
}

#[test]
fn a_film_listed_in_fragments_is_the_film_it_was() {
    let whole = film(SOUND).unwrap();
    for bytes in FRAGMENTS {
        let part = film(bytes).unwrap();
        let pictures = listed(bytes, &part.pictures);
        assert_eq!(pictures, listed(SOUND, &whole.pictures)[..26]);
        let [heard, all] = [&part, &whole].map(|film| &film.sound.as_ref().unwrap().0);
        let heard = listed(bytes, heard);
        assert_eq!((pictures.len(), heard.len()), (26, 45));
        assert_eq!(heard, listed(SOUND, all)[..heard.len()]);
    }
    let (whole, begun) = (film(FLAT).unwrap(), film(BEGUN).unwrap());
    assert_eq!(
        listed(BEGUN, &begun.pictures),
        listed(FLAT, &whole.pictures)
    );
    assert_eq!(begun.pictures.ends, 1_000_000);
    let shown = Playing::of(BEGUN).shown(99);
    on_time(&shown, 0..10, 10, 10);
}

/// As QuickTime writes offsets under 0: in the version of the box that has none.
#[test]
fn a_film_whose_pictures_are_shown_before_they_are_decoded_ends_with_them() {
    let mut early = SOUND.to_vec();
    while let Some(edits) = inside(&early, b"edts") {
        *word(&mut early, edits - 4) = *b"free";
    }
    let offsets = inside(&early, b"ctts").unwrap();
    let runs = u32::from_be_bytes(*word(&mut early, offsets + 4)) as usize;
    for run in 0..runs {
        let late = word(&mut early, offsets + 12 + run * 8);
        *late = u32::from_be_bytes(*late).wrapping_sub(1024).to_be_bytes();
    }
    let early: &[u8] = early.leak();
    let (early_film, whole) = (film(early).unwrap(), film(SOUND).unwrap());
    assert_eq!(
        listed(early, &early_film.pictures),
        listed(SOUND, &whole.pictures)
    );
    assert_eq!(early_film.pictures.ends, 2_000_000);
}

/// A few bytes list a packet for nearly each byte of the file, and each takes many times that in memory.
#[test]
fn a_file_that_lists_more_than_it_could_hold_is_refused() {
    const LISTED: u32 = 3_000_000;
    let mut table = FLAT.to_vec();
    table.resize(4 << 20, 0);
    let mut fragment = FRAGMENTS[0].to_vec();
    fragment.resize(4 << 20, 0);

    let sizes = inside(&table, b"stsz").unwrap();
    *word(&mut table, sizes + 4) = 1u32.to_be_bytes();
    let chunks = inside(&table, b"stsc").unwrap();
    *word(&mut table, chunks + 12) = LISTED.to_be_bytes();
    let run = inside(&fragment, b"trun").unwrap();
    *word(&mut fragment, run) = [0; 4];
    *word(&mut fragment, run + 4) = LISTED.to_be_bytes();

    for (bytes, said) in [(table, "its pictures"), (fragment, "a fragment")] {
        let why = film(bytes.leak()).err().unwrap();
        let why = why.english().to_string();
        assert!(why.ends_with(said), "{why}");
    }
}

#[test]
fn a_held_film_goes_on_where_it_was_held() {
    let mut playing = Playing::of(SOUND);
    let before = playing.shown(100);
    let last = before.last().unwrap().0;
    lock(&playing.seen).hold(playing.now, true);
    let held = playing.shown(500);
    assert!(held.is_empty(), "{held:?}");
    assert!(!playing.holds_speaker());
    lock(&playing.seen).hold(playing.now, false);
    let after = playing.shown(100);
    assert!(playing.holds_speaker());
    on_time(&after, last + 1..last + 1 + after.len(), 24, 20);
}

#[test]
fn a_film_sent_elsewhere_goes_on_from_the_picture_there_with_its_sound() {
    assert_eq!(film(FLAT).unwrap().lasts(), 1_000_000);
    let mut playing = Playing::of(SOUND);
    playing.shown(60);
    for (at, first) in [(1_500, 36), (500, 12), (1_020, 24)] {
        lock(&playing.seen).go_to(at * 1000);
        let shown = playing.shown(40);
        assert!(playing.holds_speaker());
        assert!(shown.len() >= 9, "{shown:?}");
        for (place, (picture, came)) in shown.into_iter().enumerate() {
            assert_eq!(picture, first + place);
            let due = (picture as u64 * 1000 / 24).saturating_sub(at as u64);
            assert!(
                (due..=due + 20).contains(&came),
                "picture {picture} {came} ms after {at}"
            );
        }
    }
}

#[test]
fn a_held_film_sent_elsewhere_shows_the_one_picture_there() {
    let mut playing = Playing::of(SOUND);
    playing.shown(20);
    lock(&playing.seen).hold(playing.now, true);
    for (at, picture) in [(1_700, 40), (1_700, 40), (250, 6), (1_950, 46)] {
        lock(&playing.seen).go_to(at * 1000);
        assert!(!lock(&playing.seen).is_there());
        assert_eq!(playing.shown(30), [(picture, 0)]);
        assert!(lock(&playing.seen).is_there());
        assert_eq!(lock(&playing.seen).at(playing.now), at * 1000);
        assert!(!playing.holds_speaker());
    }
    lock(&playing.seen).hold(playing.now, false);
    let shown = playing.shown(30);
    assert_eq!(shown.first().map(|(picture, _)| *picture), Some(47));
    assert_eq!(shown.len(), 1);
}

#[gpui_kit::test]
fn a_film_sent_somewhere_before_it_is_open_opens_there(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    crate::codec::tests::ready();
    let movie = cx.new(|cx| {
        let fit = gpui_kit::ObjectFit::Contain;
        crate::Movie::new(kept(SOUND), "ducks.mp4", false, fit, cx)
    });
    movie.update(cx, |movie, cx| {
        movie.set_paused(true, cx);
        movie.go_to(700, cx);
        assert!(movie.player.is_none(), "it opens in the background");
    });
    cx.run_until_parked();
    movie.update(cx, |movie, _| {
        let player = movie.player.as_ref().expect("it is open");
        assert_eq!(player.reached().at_ms, 700);
    });
}

#[gpui_kit::test]
fn a_film_put_aside_as_it_opens_waits_for_another_play_in_front(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    crate::codec::tests::ready();
    let movie = cx.new(|cx| {
        crate::Movie::new(
            kept(FLAT),
            "ducks.mp4",
            false,
            gpui_kit::ObjectFit::Contain,
            cx,
        )
    });
    movie.update(cx, |movie, cx| {
        movie.set_backgrounded(true, cx);
        assert_eq!(
            movie.sent_to,
            Some(0),
            "its first picture will show it held"
        );
        movie.go_to(700, cx);
    });
    cx.run_until_parked();
    movie.update(cx, |movie, cx| {
        assert_eq!(movie.player.as_ref().unwrap().reached().at_ms, 700);
        movie.set_paused(true, cx);
        movie.set_paused(false, cx);
        assert!(!movie.runs(), "not even a play arriving behind another app");
        movie.set_backgrounded(false, cx);
        movie.set_paused(false, cx);
        assert!(!movie.runs(), "drawing it again is not a play");
        movie.set_paused(true, cx);
        movie.set_paused(false, cx);
        assert!(movie.runs());
        movie.set_backgrounded(true, cx);
        assert!(!movie.runs());
        movie.set_backgrounded(false, cx);
        assert!(!movie.runs());
    });
}

#[gpui_kit::test]
fn a_seek_and_a_play_in_one_frame_never_report_a_hold(cx: &mut gpui_kit::TestAppContext) {
    use gpui_kit::AppContext as _;
    crate::codec::tests::ready();
    let movie = cx.new(|cx| {
        let fit = gpui_kit::ObjectFit::Contain;
        crate::Movie::new(kept(FLAT), "ducks.mp4", true, fit, cx)
    });
    cx.run_until_parked();
    movie.update(cx, |movie, cx| {
        movie.go_to(200, cx);
        movie.tell(crate::Status::Live, cx);
        assert_eq!(movie.reported().state.playback, crate::Playback::Idle);
    });
    let (tell, told) = mpsc::channel();
    cx.update(|cx| {
        cx.subscribe(&movie, move |_, report: &crate::Watched, _| {
            tell.send((report.state.status.clone(), report.state.playback.clone()))
                .unwrap();
        })
        .detach();
    });
    movie.update(cx, |movie, cx| movie.set_playback(false, Some(500), cx));
    assert_eq!(
        told.try_iter().collect::<Vec<_>>(),
        [(crate::Status::Live, crate::Playback::Playing)]
    );
    movie.update(cx, |movie, cx| {
        movie.set_backgrounded(true, cx);
        movie.set_playback(false, Some(300), cx);
        assert_eq!(movie.reported().state.playback, crate::Playback::Idle);
        movie.set_paused(true, cx);
    });
    let _ = told.try_iter().last();
    movie.update(cx, |movie, cx| {
        movie.set_paused(false, cx);
        movie.set_paused(false, cx);
    });
    assert_eq!(
        told.try_iter().collect::<Vec<_>>(),
        [
            (crate::Status::Starting, crate::Playback::Idle),
            (crate::Status::Live, crate::Playback::Idle),
        ],
        "a new play stopped as it starts, not another word about the old pause"
    );
}

#[test]
fn a_film_sent_elsewhere_as_it_ends_goes_on() {
    let mut playing = Playing::of(FLAT);
    playing.shown(100);
    assert_eq!(playing.step().unwrap(), Next::Over);
    lock(&playing.seen).go_to(300_000);
    assert!(!lock(&playing.seen).ends());
    let shown = playing.shown(69);
    on_time(&shown, 3..10, 10, 10);
    playing.pass(10);
    assert_eq!(playing.step().unwrap(), Next::Over);
    assert!(lock(&playing.seen).ends());
}

#[test]
fn the_sound_from_a_moment_on_is_the_films_own() {
    const RATE: usize = 44_100;
    let film = Arc::new(film(SOUND).unwrap());
    let from = |at: i64, seconds: usize| {
        let (tell, news) = mpsc::channel();
        let mut blocks = Blocks::new(kept(SOUND), SOUND.len() as u64, tell);
        let mut heard = Heard::new(film.clone(), at, |_| {}).unwrap().unwrap();
        let mut samples = vec![0.; RATE * seconds / 2];
        for half in samples.chunks_mut(RATE / 4) {
            heard.fill(&mut blocks).unwrap();
            for news in news.try_iter() {
                super::came(&mut blocks, news).unwrap();
            }
            heard.fill(&mut blocks).unwrap();
            heard.queued().play(half, RATE as u32);
        }
        samples
    };
    let energy = |samples: &mut dyn Iterator<Item = f32>| samples.map(|s| s * s).sum::<f32>();
    let (whole, part) = (from(0, 3), from(1_000_000, 1));
    let whole = &whole[RATE..];
    let apart = energy(&mut whole.iter().zip(&part).map(|(one, other)| one - other));
    let said = energy(&mut whole.iter().copied());
    assert!(said > 0. && apart < said / 20., "{apart} of {said}");
}

#[test]
fn a_silent_film_waits_for_its_bytes() {
    let asked = asked(FLAT);
    let mut playing = Playing::new(FLAT, asked.file.clone());
    assert_eq!(playing.step().unwrap(), Next::Wait(None));
    let (range, mut piece, end) = asked.reads.try_recv().unwrap();
    assert_eq!(range, 0..FLAT.len());
    let sixth = film(FLAT).unwrap().pictures.packets[5].at().end as usize;
    piece(&FLAT[..sixth]);
    let before = playing.shown(500);
    on_time(&before, 0..6, 10, 10);
    piece(&FLAT[sixth..]);
    end(Ok(()));
    let after = playing.shown(60);
    let numbers: Vec<_> = after.iter().map(|(picture, _)| *picture).collect();
    assert_eq!(numbers, [6, 7, 8, 9]);
}

#[test]
fn a_window_that_draws_nothing_leaves_the_film_running() {
    let mut playing = Playing::of(SOUND);
    let first = playing.shown(1);
    assert_eq!(first, [(0, 0)]);
    for _ in 0..150 {
        playing.step().unwrap();
        playing.pass(10);
    }
    let back = playing.shown(20);
    let numbers: Vec<_> = back.iter().map(|(picture, _)| *picture).collect();
    assert!(numbers.is_sorted(), "{numbers:?}");
    // what waited when it stopped drawing, then from the newest key on
    assert!(numbers.iter().all(|n| *n <= 6 || *n >= 24), "{numbers:?}");
    assert!(numbers.last().is_some_and(|n| *n >= 38), "{numbers:?}");
    for _ in 0..70 {
        playing.step().unwrap();
        playing.pass(10);
    }
    assert_eq!(playing.step().unwrap(), Next::Over);
}

/// Sound and pictures far apart in the file, and a picture larger than what is kept between them.
#[test]
fn a_file_is_read_once_however_far_apart_its_parts_are() {
    let large: &'static [u8] = vec![7; 40 << 20].leak();
    let asked = asked(large);
    let (tell, news) = mpsc::channel();
    let mut blocks = Blocks::new(asked.file.clone(), large.len() as u64, tell);
    blocks.read_ahead();
    let mut reads = Vec::new();
    for step in 0..8 {
        let picture = step << 20..(step + 7) << 20;
        let sound = (30 << 20) + step * 1000..(30 << 20) + step * 1000 + 900;
        while [&picture, &sound]
            .map(|part| blocks.take(part.clone()))
            .contains(&None)
        {
            for (range, mut piece, end) in asked.reads.try_iter() {
                piece(&large[range.clone()]);
                end(Ok(()));
                reads.push(range.start >> 20);
            }
            for news in news.try_iter() {
                super::came(&mut blocks, news).unwrap();
            }
        }
    }
    reads.extend(asked.reads.try_iter().map(|(range, ..)| range.start >> 20));
    reads.sort_unstable();
    let once: Vec<_> = (0..15).chain([30, 31]).collect();
    assert_eq!(reads, once);
    // what is behind was let go
    assert!(blocks.kept() <= 12, "{} blocks kept", blocks.kept());
}

#[test]
fn a_film_goes_on_without_the_speaker() {
    use crate::feed::Status;
    use crate::owner::Sink as _;
    let mut playing = Playing::of(SOUND);
    playing.step().unwrap();
    // the speaker took a while to say so
    playing.now += Duration::from_secs(1);
    let sound = lock(&playing.speaker).clone().unwrap();
    sound.told(&Status::NoDevice, &Phrase::default());
    let shown = playing.shown(200);
    on_time(&shown, 0..48, 24, 10);
    playing.pass(50);
    assert_eq!(playing.step().unwrap(), Next::Over);
}

#[test]
fn a_file_that_can_not_be_played_says_why() {
    let why = |bytes| film(bytes).err().unwrap();
    assert_eq!(why(DEEP), UNDECODED);
    let begun = (&FLAT[..32], "no moov");
    for (bytes, said) in [begun, (&b"not a film at all"[..], "a box's size")] {
        let why = why(bytes);
        let why = why.english().to_string();
        assert!(why.ends_with(said), "{why}");
    }

    let refusal = Phrase::as_is("The network is out of reach.");
    let answers = [
        (Err(refusal.clone()), refusal),
        (Ok(()), super::bytes::CUT_SHORT),
    ];
    for (answer, why) in answers {
        let asked = asked(FLAT);
        let mut playing = Playing::new(FLAT, asked.file.clone());
        playing.step().unwrap();
        let (_, mut piece, end) = asked.reads.try_recv().unwrap();
        piece(&FLAT[..100]);
        end(answer);
        assert_eq!(playing.step().unwrap_err(), why);
    }
}

fn opened(from: Arc<Kept>, poster: bool) -> (Player, mpsc::Receiver<()>) {
    crate::codec::tests::ready();
    let (tell, told) = mpsc::channel();
    let heard = Box::new(move || {
        let _ = tell.send(());
    });
    (Player::open(from, "film.mp4", poster, heard).unwrap(), told)
}

fn poster(bytes: &'static [u8]) -> Picture {
    let (player, told) = opened(kept(bytes), true);
    told.recv().unwrap();
    player.poster().unwrap()
}

#[test]
fn a_poster_is_the_first_picture_the_way_up_it_was_taken() {
    let (upright, turned) = (poster(FLAT), poster(TURNED));
    assert_eq!(number(&upright), 0);
    assert_eq!((upright.width, upright.height), (96, 64));
    assert_eq!((turned.width, turned.height), (64, 96));
    let pixel = |picture: &Picture, x: u32, y: u32| {
        let at = ((y * picture.width + x) * 4) as usize;
        picture.bgra[at..at + 4].to_vec()
    };
    for (x, y) in [(0, 0), (90, 5), (95, 63), (3, 60), (70, 30)] {
        assert_eq!(pixel(&turned, 63 - y, x), pixel(&upright, x, y), "{x}, {y}");
    }
}

#[test]
fn a_player_says_why_it_failed() {
    let (mut player, told) = opened(kept(DEEP), true);
    player.pause();
    player.play().unwrap();
    told.recv().unwrap();
    assert_eq!(player.failure(), Some(super::unread(&UNDECODED)));
    assert!(player.poster().is_none());
    assert!(!player.ended());
}

#[test]
fn a_player_let_go_lets_its_reads_go() {
    let asked = asked(FLAT);
    let (player, told) = opened(asked.file.clone(), true);
    let (_, _piece, _end) = asked.reads.recv().unwrap();
    assert!(asked.let_go.try_recv().is_err());
    drop(player);
    asked.let_go.recv().unwrap();
    assert!(told.recv().is_err(), "it told of a film nobody waits for");
}
