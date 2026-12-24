//! A microphone's level drawn into gpui: a bar from the left, redrawn by
//! the meter alone (its view never draws for it), and the recording and
//! the monitor it runs; and how loud a voice is and whether it speaks, read
//! the same off every voice.
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui_kit::*;

#[cfg(not(target_family = "wasm"))]
pub(crate) use std::time::Instant as Moment;
#[cfg(target_family = "wasm")]
pub(crate) use web_time::Instant as Moment;

use crate::backend::{self, Ask, MicFeed};
use crate::feed::{Lease, Loudest};

/// One microphone, open from [`Meter::new`] until dropped. Emits its
/// [`crate::State`].
pub struct Meter {
    feed: Arc<MicFeed>,
    lease: Arc<Lease>,
    color: Hsla,
    shown: f32,
    loudness: Arc<Loudness>,
    speaking: Speaking,
    told: crate::State,
    _heard: Task<()>,
}

impl EventEmitter<crate::State> for Meter {}

impl EventEmitter<Loudest> for Meter {}

impl Meter {
    /// Opens `device` (an input [`crate::audio_devices`] listed; `None`:
    /// the default), recordings and the monitor playing on `output` (an
    /// output it listed; `None`: the default; [`Meter::set_output`] moves
    /// them).
    pub fn new(
        device: Option<String>,
        output: Option<String>,
        color: Hsla,
        cx: &mut Context<Self>,
    ) -> Self {
        let feed = Arc::new(MicFeed::default());
        feed.set_output(output);
        let woken = feed.listen_as_piece();
        let lease = backend::lease_microphone(device, feed.clone());
        Self::on(feed, woken, lease, color, cx)
    }

    /// A meter over a feed the caller fills (a call's voice I/O: its
    /// status and level, `crate::voice`): no device opens here, and a
    /// recording or the monitor asked of it is never served.
    #[cfg(feature = "call")]
    pub fn fed(color: Hsla, cx: &mut Context<Self>) -> (Self, Arc<MicFeed>) {
        let feed = Arc::new(MicFeed::default());
        let woken = feed.listen_as_piece();
        let meter = Self::on(feed.clone(), woken, feed.stopping(), color, cx);
        (meter, feed)
    }

    /// The feed a [`Meter::fed`] meter reads.
    #[cfg(feature = "call")]
    pub fn feed(&self) -> &Arc<MicFeed> {
        &self.feed
    }

    fn on(
        feed: Arc<MicFeed>,
        mut woken: futures_channel::mpsc::Receiver<()>,
        lease: Arc<Lease>,
        color: Hsla,
        cx: &mut Context<Self>,
    ) -> Self {
        let _heard = cx.spawn(async move |this, cx| {
            loop {
                if this.update(cx, |this, cx| this.heard(cx)).is_err() {
                    break;
                }
                if futures_lite::StreamExt::next(&mut woken).await.is_none() {
                    break;
                }
            }
        });
        Self {
            feed,
            lease,
            color,
            shown: 0.,
            loudness: Arc::default(),
            speaking: Speaking::default(),
            told: crate::State::default(),
            _heard,
        }
    }

    pub fn set_color(&mut self, color: Hsla, cx: &mut Context<Self>) {
        if self.color != color {
            self.color = color;
            cx.notify();
        }
    }

    /// Plays what the microphone hears straight back while on.
    /// Asked on again and again (each frame), it stays off once the
    /// system turned it off under the piece (its sound fell to the
    /// loudspeaker), until asked off ([`MicFeed::ask_monitor`]).
    pub fn set_monitor(&self, monitor: bool) {
        self.feed.ask_monitor(monitor);
    }

    /// Whether the monitor plays: set on, and not turned off since.
    #[cfg(feature = "test-support")]
    pub fn monitor(&self) -> bool {
        self.feed.monitoring()
    }

    /// The speaker recordings and the monitor play on from now (an output
    /// [`crate::audio_devices`] listed; `None`: the default): the
    /// microphone stays open, a monitor moves over.
    pub fn set_output(&self, output: Option<String>) {
        self.feed.set_output(output);
    }

    /// Records `seconds` (one to [`backend::MAX_RECORD_SECONDS`]), then
    /// plays the recording back; replaces one under way.
    pub fn record(&self, seconds: u8) {
        self.feed.ask(Ask::Record(seconds));
    }

    /// Ends a recording or its playback.
    pub fn stop(&self) {
        self.feed.ask(Ask::Stop);
    }

    pub fn take(&self) {
        self.feed.ask(Ask::Take);
    }

    pub fn keep(&self) {
        self.feed.ask(Ask::Keep);
    }

    /// What this piece asked its microphone last, not yet taken up.
    #[cfg(feature = "test-support")]
    pub fn asked(&self) -> Option<Ask> {
        self.feed.asked()
    }

    /// What lets this microphone go at once when dropped
    /// ([`crate::Release`]).
    pub fn release(&self) -> crate::Release {
        crate::Release(self.lease.clone())
    }

    /// Whether this microphone was let go: its device closes, or never
    /// opens.
    #[cfg(feature = "test-support")]
    pub fn let_go(&self) -> bool {
        self.lease.ended()
    }

    pub fn state(&self) -> &crate::State {
        &self.told
    }

    #[cfg(feature = "test-support")]
    pub fn tell(&mut self, state: crate::State, cx: &mut Context<Self>) {
        self.speaking = Speaking {
            on: state.speaking,
            crossed: None,
        };
        self.told = state.clone();
        cx.emit(state);
    }

    pub fn loudness(&self) -> &Arc<Loudness> {
        &self.loudness
    }

    fn heard(&mut self, cx: &mut Context<Self>) {
        let (status, device) = self.feed.status();
        let hears = status == crate::Status::Live && !self.feed.muted();
        let level = match hears {
            true => self.feed.level(),
            false => 0.,
        };
        match hears {
            true => _ = self.speaking.changed(level, Moment::now()),
            false => self.speaking = Speaking::default(),
        }
        let state = crate::State {
            status,
            device,
            playback: self.feed.playback(),
            speaking: self.speaking.on,
            monitor_stopped: self.feed.monitor_stopped(),
            taken: self.feed.taken(),
            picture: None,
        };
        if let Some(loudest) = self.feed.take_level() {
            cx.emit(loudest);
        }
        if state != self.told {
            self.told = state.clone();
            cx.emit(state);
        }
        let next = match hears {
            true => self.loudness.hear(level),
            false => self.loudness.hush(),
        };
        if (next - self.shown).abs() > 0.004 {
            self.shown = next;
            cx.notify();
        }
    }
}

#[derive(Debug, Default)]
pub struct Loudness(AtomicU32);

impl Loudness {
    pub fn hear(&self, level: f32) -> f32 {
        self.stands(level.max(self.level() * 0.85))
    }

    pub(crate) fn hush(&self) -> f32 {
        self.stands(0.)
    }

    fn stands(&self, level: f32) -> f32 {
        self.0.store(level.to_bits(), Ordering::Relaxed);
        level
    }

    fn level(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    pub fn of_speech(&self) -> f32 {
        ((self.level() - SPEAKING_LEVEL) / (1. - SPEAKING_LEVEL)).clamp(0., 1.)
    }
}

/// "Speaking", from the level with hysteresis: on after the level has held
/// over -40 dBFS for 150 ms, off after 600 ms under it, so a breath between
/// words does not flicker it and a click does not raise it. A remote
/// voice's piece reads the same off its level.
#[derive(Default)]
pub struct Speaking {
    on: bool,
    crossed: Option<Moment>,
}

const SPEAKING_LEVEL: f32 = 20. / 60.;
const SPEAKING_ON: std::time::Duration = std::time::Duration::from_millis(150);
const SPEAKING_OFF: std::time::Duration = std::time::Duration::from_millis(600);

impl Speaking {
    pub(crate) fn changed(&mut self, level: f32, now: Moment) -> Option<bool> {
        let before = self.on;
        let now = self.heard(level, now);
        (now != before).then_some(now)
    }

    /// Whether the voice speaks, now at `level`.
    pub fn heard(&mut self, level: f32, now: Moment) -> bool {
        let loud = level >= SPEAKING_LEVEL;
        if loud == self.on {
            self.crossed = None;
            return self.on;
        }
        let since = *self.crossed.get_or_insert(now);
        let hold = if loud { SPEAKING_ON } else { SPEAKING_OFF };
        if now.duration_since(since) >= hold {
            self.on = loud;
            self.crossed = None;
        }
        self.on
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        self.lease.end();
    }
}

impl Render for Meter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(div().h_full().w(relative(self.shown)).bg(self.color))
    }
}

#[cfg(test)]
mod tests {
    use super::{Loudness, Speaking};
    use std::time::{Duration, Instant};

    #[test]
    fn a_loudness_rises_at_once_falls_by_shares_and_counts_from_speech() {
        let loudness = Loudness::default();
        assert_eq!(loudness.of_speech(), 0.);
        loudness.hear(1.);
        assert_eq!(loudness.of_speech(), 1.);
        loudness.hear(0.);
        assert!((loudness.of_speech() - (0.85 - 1. / 3.) * 1.5).abs() < 0.001);
        for _ in 0..7 {
            loudness.hear(0.);
        }
        assert_eq!(loudness.of_speech(), 0., "under what counts as speech");
        loudness.hear(2. / 3.);
        assert!((loudness.of_speech() - 0.5).abs() < 0.001);
        loudness.hush();
        assert_eq!(loudness.of_speech(), 0.);
    }

    #[cfg(feature = "call")]
    #[gpui_kit::test]
    fn a_mute_ends_speech_at_once_and_an_unmute_brings_none_back(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::AppContext as _;

        let meter = cx.new(|cx| {
            let mut meter = super::Meter::fed(Default::default(), cx).0;
            meter.speaking.on = true;
            meter
        });
        let feed = meter.read_with(cx, |meter, _| meter.feed().clone());
        let speech = |cx: &mut gpui_kit::TestAppContext| {
            cx.run_until_parked();
            meter.read_with(cx, |meter, _| {
                (meter.state().speaking, meter.loudness().of_speech())
            })
        };
        feed.set_status(crate::Status::Live, Default::default());
        feed.set_level(1.);
        assert_eq!(speech(cx), (true, 1.));
        feed.set_muted(true);
        assert_eq!(speech(cx), (false, 0.));
        feed.set_muted(false);
        assert_eq!(speech(cx), (false, 0.), "nothing said since");
    }

    #[test]
    fn speaking_has_hysteresis() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut speaking = Speaking::default();
        assert!(!speaking.heard(0.8, at(0)));
        assert!(!speaking.heard(0.8, at(100)));
        assert!(!speaking.heard(0.1, at(133)));
        assert!(!speaking.heard(0.5, at(200)));
        assert!(speaking.heard(0.5, at(350)));
        assert!(speaking.heard(0.1, at(400)));
        assert!(speaking.heard(0.1, at(799)));
        assert!(speaking.heard(0.5, at(800)));
        assert!(speaking.heard(0.1, at(900)));
        assert!(speaking.heard(0.1, at(1499)));
        assert!(!speaking.heard(0.1, at(1500)));
    }
}
