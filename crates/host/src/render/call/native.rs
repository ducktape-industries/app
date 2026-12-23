//! A call's pictures and voice on every system but a browser: each piece on a thread of its own, a
//! picture encoded and decoded by the system's codec, the voice by Opus.
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ducktape_av::codec::{AudioEncoder, FRAME, VideoDecoder, VideoEncoder};
use ducktape_av::{CameraFeed, Status};
use ducktape_locale::{Both, phrase};
use futures::channel::oneshot;

use super::pieces::{
    News, PICTURE, Teller, VOICE_BITRATE, Woke, a_newer_app_sent_it, no_picture_shown, unsent, woke,
};
use crate::backend::live::media::{
    AudioNumbering, Chunker, Frame, Ladder, Pace, PictureKind, Reassembler, Received, Rung, Sent,
    Viewers, VoiceRate,
};
use crate::backend::live::{Data, Object, Outbox, Pushed};
use crate::runtime::{HostPublication, HostSubscription, Subscribed, TrackHeard};

/// Runs `body` on a thread of its own, a thread the system refused told as a piece that does not
/// send or play.
pub(super) fn run<F: Future<Output = ()>>(
    name: &str,
    teller: &Teller,
    body: impl FnOnce() -> F + Send + 'static,
) {
    let started = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || futures::executor::block_on(body()));
    if let Err(error) = started {
        tracing::error!(target: "ducktape::call", %error, "{name} thread did not start");
        teller.say(News::Unsupported(phrase(
            format!("the call did not start: {error}"),
            format!("통화를 시작하지 못했습니다: {error}"),
        )));
    }
}

/// 20 ms frames out as Opus packets, at the bitrate the send queue takes.
pub(super) struct VoiceOut {
    objects: Arc<Outbox>,
    encoder: AudioEncoder,
    numbering: AudioNumbering,
    rate: VoiceRate,
}

impl VoiceOut {
    pub(super) fn new(objects: Arc<Outbox>, _: &Teller, _: Both<&str>) -> Result<Self, String> {
        Ok(Self {
            objects,
            encoder: AudioEncoder::new(VOICE_BITRATE)?,
            numbering: AudioNumbering::default(),
            rate: VoiceRate::new(VOICE_BITRATE, AudioEncoder::LOWEST_BITRATE),
        })
    }

    pub(super) fn send(&mut self, frame: &[f32; FRAME]) {
        let body = match self.encoder.encode(frame) {
            Ok(body) => body,
            Err(error) => {
                tracing::warn!(target: "ducktape::call", %error, "a frame did not encode");
                return;
            }
        };
        let (group, object) = self.numbering.next();
        let pushed = self.objects.push(Object {
            group,
            object,
            body,
            end: false,
        });
        let Some(bitrate) = self.rate.heard(&pushed) else {
            return;
        };
        match self.encoder.set_bitrate(bitrate) {
            Ok(()) => {
                tracing::info!(target: "ducktape::call", bitrate, ?pushed, "voice bitrate set by the send queue");
            }
            Err(error) => {
                tracing::warn!(target: "ducktape::call", %error, "voice bitrate did not change");
            }
        }
    }
}

pub(super) struct Pictures {
    pub(super) feed: Arc<CameraFeed>,
    pub(super) publication: HostPublication,
    pub(super) teller: Teller,
    pub(super) kind: PictureKind,
}

impl Pictures {
    pub(super) async fn sent(self, track: String, mut ended: oneshot::Receiver<()>) {
        let Self {
            feed,
            mut publication,
            teller,
            kind,
        } = self;
        let started = Instant::now();
        let mut ladder = Ladder::new(started, kind);
        let mut encoder = encoder_at(ladder.rung())
            .map_err(|why| teller.say(News::Unsupported(unsent(PICTURE, &why))))
            .ok();
        let mut pictures = feed.listen_as_encoder();
        feed.tapped.store(encoder.is_some(), Ordering::Relaxed);
        let mut chunker = Chunker::default();
        let mut viewers = Viewers::default();
        let mut want_key = false;
        let mut pace = Pace::default();
        let mut last: Option<ducktape_av::Picture> = None;
        let mut newest_sent = false;
        let mut left_out = false;
        let mut shape = (0u32, 0u32);
        let mut counted = Sent::default();
        loop {
            let woke = match std::mem::take(&mut left_out) {
                true => Woke::Asked(()),
                false => woke(&mut ended, &mut publication, &mut pictures).await,
            };
            match woke {
                Woke::Ended => break,
                Woke::Asked(()) => {}
                Woke::Heard(heard) => {
                    let watched = match &heard {
                        TrackHeard::Up { subscribers } => Some(*subscribers),
                        TrackHeard::Waiting | TrackHeard::Ended { .. } | TrackHeard::None => None,
                    };
                    if viewers.up() && watched.is_none() {
                        told_sent(&track, "call_video_sent", &counted);
                    }
                    if !viewers.up() {
                        chunker.cut();
                    }
                    want_key |= viewers.heard(watched);
                    teller.say(News::Track(heard));
                }
            }
            let now = Instant::now();
            if let (Some(rung), Some(encoder)) = (ladder.tick(now), &mut encoder) {
                apply(encoder, rung, kind.size(rung, shape.0, shape.1));
                teller.say_ladder(&ladder);
            }
            let taken = feed.take_tap();
            let fresh = taken.is_some();
            if let Some(mut picture) = taken {
                counted.pictures += 1;
                if feed.mirror.load(Ordering::Relaxed) {
                    picture.flip_horizontal();
                }
                last = Some(picture);
                newest_sent = false;
            }
            let (Some(encoder), Some(picture)) = (&mut encoder, &last) else {
                continue;
            };
            if !viewers.watching() {
                continue;
            }
            let paced = fresh && pace.admits(now, ladder.rung().fps);
            let replayed = chunker.replays_the_newest(newest_sent);
            let sends = paced || (want_key && !replayed);
            if !sends {
                continue;
            }
            shape = (picture.width, picture.height);
            let rung = ladder.rung();
            let (width, height) = kind.size(rung, picture.width, picture.height);
            if let Err(error) = encoder.set_size(width, height, rung.fps) {
                tracing::warn!(target: "ducktape::call", %error, "a picture's size did not take");
                counted.size_refused += 1;
                continue;
            }
            if want_key || chunker.pictures() >= rung.group() {
                encoder.keyframe();
                want_key = false;
            }
            let at = Duration::from_millis((now - started).as_millis() as u64);
            let packet = match encoder.encode(picture, at) {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    counted.skipped += 1;
                    continue;
                }
                Err(error) => {
                    tracing::warn!(target: "ducktape::call", %error, "a picture did not encode");
                    counted.unencodable += 1;
                    continue;
                }
            };
            counted.frames += 1;
            counted.keyframes += u64::from(packet.keyframe);
            let frame = Frame {
                ts_ms: packet.at.as_millis() as u32,
                keyframe: packet.keyframe,
                data: packet.data,
            };
            let packed = chunker.push(&frame);
            newest_sent = packet.at == at && !packed.full;
            if packed.full {
                want_key = true;
                left_out = !frame.keyframe;
            }
            for object in packed.objects {
                let pushed = publication.push(object);
                counted.pushed(&pushed);
                match pushed {
                    Pushed::Queued { .. } | Pushed::Replaced | Pushed::Dropped => {}
                    Pushed::Cut(_) => {
                        chunker.cut();
                        if let Some(rung) = ladder.cut(now) {
                            apply(encoder, rung, kind.size(rung, shape.0, shape.1));
                        }
                        want_key = true;
                        teller.say_ladder(&ladder);
                        break;
                    }
                    Pushed::Closed => break,
                }
            }
        }
        told_sent(&track, "call_video_sent_ended", &counted);
        feed.tapped.store(false, Ordering::Relaxed);
    }
}

fn told_sent(track: &str, event: &'static str, sent: &Sent) {
    tracing::info!(
        target: "ducktape::call",
        event,
        track,
        pictures = sent.pictures,
        size_refused = sent.size_refused,
        skipped = sent.skipped,
        unencodable = sent.unencodable,
        frames = sent.frames,
        keyframes = sent.keyframes,
        objects = sent.objects,
        groups_cut = sent.groups_cut,
        dropped = sent.dropped,
        "a published picture's counts"
    );
}

fn encoder_at(rung: Rung) -> Result<VideoEncoder, String> {
    VideoEncoder::new(rung.width, rung.height, rung.bitrate, rung.fps)
}

fn apply(encoder: &mut VideoEncoder, rung: Rung, (width, height): (u32, u32)) {
    let _ = encoder.set_size(width, height, rung.fps);
    let _ = encoder.set_bitrate(rung.bitrate);
}

pub(super) async fn pictures_played(
    mut subscription: HostSubscription,
    feed: Arc<CameraFeed>,
    teller: Teller,
    track: String,
) {
    let unsupported = |why: String| teller.say(News::Unsupported(no_picture_shown(&why)));
    let mut decoder = VideoDecoder::new().map_err(unsupported).ok();
    let mut frames = Reassembler::default();
    let mut live = false;
    let mut received = Received::default();
    while let Some(item) = subscription.recv().await {
        let data = match item {
            Subscribed::Heard(heard) => {
                live &= !matches!(heard, TrackHeard::Ended { .. });
                if matches!(heard, TrackHeard::Up { .. }) {
                    frames.reset();
                    decoder = decoder.and_then(|_| VideoDecoder::new().map_err(unsupported).ok());
                }
                teller.say(News::Track(heard));
                continue;
            }
            Subscribed::Data(data) => data,
        };
        received.heard(&data);
        let cut_short = matches!(
            data,
            Data::GroupEnd {
                complete: false,
                ..
            }
        );
        if cut_short {
            told(&track, "call_video_group_cut", &received);
        }
        let frame = frames.push(data);
        if frames.is_of_a_later_format() {
            teller.say(News::Unsupported(a_newer_app_sent_it()));
            break;
        }
        received.frames += u64::from(frame.is_some());
        let decoded = match (&frame, &mut decoder) {
            (Some(frame), Some(decoder)) => decoder.decode(&frame.data),
            _ => Ok(None),
        };
        match decoded {
            Ok(Some(picture)) => {
                received.decoded += 1;
                if frames.shown() {
                    told(&track, "call_video_showing", &received);
                }
                feed.show(picture);
                if !live {
                    live = true;
                    feed.set_status(Status::Live);
                    teller.say(News::Status(Status::Live));
                }
            }
            Ok(None) => {}
            Err(_) => {
                received.undecodable += 1;
                frames.broke();
            }
        }
        if frames.lost_its_place() {
            received.rejoins += 1;
            told(&track, "call_video_lost_place", &received);
            subscription.rejoin();
        }
    }
    told(&track, "call_video_ended", &received);
}

fn told(track: &str, event: &'static str, received: &Received) {
    tracing::info!(
        target: "ducktape::call",
        event,
        track,
        groups = received.groups,
        groups_cut = received.groups_cut,
        frames = received.frames,
        decoded = received.decoded,
        undecodable = received.undecodable,
        rejoins = received.rejoins,
        "a remote picture's counts"
    );
}
