//! A call's pictures and voice in a browser: each piece a task of the page, encoded and decoded by
//! the page's WebCodecs (`ducktape_av::web::call`), which hand back what they made.
use std::cell::RefCell;
use std::sync::Arc;

use ducktape_av::web::call::{Decoded, VideoReceiver, VideoSender, VoiceSender};
use ducktape_av::{CameraFeed, SOUND_FRAME, Status};
use ducktape_locale::Both;
use futures::channel::{mpsc, oneshot};
use futures::{FutureExt as _, StreamExt as _};
use rt::time::Instant;

use super::pieces::{
    News, PICTURE, Teller, VOICE_BITRATE, Woke, a_newer_app_sent_it, no_picture_shown, unsent, woke,
};
use crate::backend::live::media::{
    AudioNumbering, Chunker, Frame, Ladder, PictureKind, Reassembler, Rung, Viewers,
};
use crate::backend::live::{Object, Outbox, Pushed};
use crate::runtime::{HostPublication, HostSubscription, Subscribed, TrackHeard};

pub(super) fn run<F: Future<Output = ()> + 'static>(_: &str, _: &Teller, body: impl FnOnce() -> F) {
    rt::task::spawn(body());
}

/// 20 ms frames out as Opus packets.
pub(super) struct VoiceOut(VoiceSender);

impl VoiceOut {
    pub(super) fn new(
        objects: Arc<Outbox>,
        teller: &Teller,
        sends: Both<&'static str>,
    ) -> Result<Self, String> {
        let numbering = RefCell::new(AudioNumbering::default());
        let packet = move |body| {
            let (group, object) = numbering.borrow_mut().next();
            let _ = objects.push(Object {
                group,
                object,
                body,
                end: false,
            });
        };
        let teller = teller.clone();
        let failed = move |why: String| teller.say(News::Unsent(unsent(sends, &why)));
        VoiceSender::new(VOICE_BITRATE, packet, failed).map(Self)
    }

    pub(super) fn send(&mut self, frame: &[f32; SOUND_FRAME]) {
        let _ = self.0.encode(frame);
    }
}

pub(super) struct Pictures {
    pub(super) feed: Arc<CameraFeed>,
    pub(super) publication: HostPublication,
    pub(super) teller: Teller,
    pub(super) kind: PictureKind,
}

enum Made {
    /// The camera moved: it may be open now.
    Camera,
    Frame(Frame),
    Failed(String),
}

impl Pictures {
    pub(super) async fn sent(self, _: String, mut ended: oneshot::Receiver<()>) {
        let Self {
            feed,
            mut publication,
            teller,
            kind,
        } = self;
        let (tell, made) = mpsc::unbounded();
        let camera = feed.listen_as_encoder().map(|()| Made::Camera);
        let mut made = futures::stream::select(made, camera);
        let mut sender = opened(&feed, &tell);
        let mut chunker = Chunker::default();
        let mut ladder = Ladder::new(Instant::now(), kind);
        let mut viewers = Viewers::default();
        let mut broke = false;
        if let Some(sender) = &sender {
            apply(sender, ladder.rung());
        }
        loop {
            let woke = woke(&mut ended, &mut publication, &mut made).await;
            let now = Instant::now();
            let mut want_key = false;
            let mut at_once = true;
            match woke {
                Woke::Ended => break,
                Woke::Heard(heard) => {
                    let watched = match &heard {
                        TrackHeard::Up { subscribers } => Some(*subscribers),
                        TrackHeard::Waiting | TrackHeard::Ended { .. } | TrackHeard::None => None,
                    };
                    if !viewers.up() {
                        chunker.cut();
                    }
                    want_key = viewers.heard(watched);
                    teller.say(News::Track(heard));
                }
                Woke::Asked(Made::Camera) => {
                    if sender.is_none() {
                        sender = opened(&feed, &tell);
                        if let Some(sender) = &sender {
                            apply(sender, ladder.rung());
                        }
                    }
                }
                Woke::Asked(Made::Failed(why)) => {
                    if std::mem::replace(&mut broke, true) {
                        break teller.say(News::Unsent(unsent(PICTURE, &why)));
                    }
                    sender = opened(&feed, &tell);
                    if let Some(sender) = &sender {
                        apply(sender, ladder.rung());
                    }
                }
                Woke::Asked(Made::Frame(frame)) => {
                    broke = false;
                    let packed = chunker.push(&frame);
                    if packed.full {
                        want_key = true;
                        at_once = !frame.keyframe;
                    }
                    for object in packed.objects {
                        match publication.push(object) {
                            Pushed::Queued { .. } | Pushed::Replaced | Pushed::Dropped => {}
                            Pushed::Cut(_) => {
                                chunker.cut();
                                if let (Some(rung), Some(sender)) = (ladder.cut(now), &sender) {
                                    apply(sender, rung);
                                }
                                want_key = true;
                                teller.say_ladder(&ladder);
                                break;
                            }
                            Pushed::Closed => break,
                        }
                    }
                }
            }
            let Some(sender) = &sender else {
                continue;
            };
            sender.sending(viewers.watching());
            if let Some(rung) = ladder.tick(now) {
                apply(sender, rung);
                teller.say_ladder(&ladder);
            }
            if want_key {
                let replayed = chunker.replays_the_newest(sender.newest_sent());
                sender.keyframe(at_once && !replayed);
            }
        }
    }
}

fn opened(feed: &Arc<CameraFeed>, tell: &mpsc::UnboundedSender<Made>) -> Option<VideoSender> {
    let (made, failed) = (tell.clone(), tell.clone());
    let sender = VideoSender::of(
        feed,
        move |data, keyframe, ts_ms| {
            let _ = made.unbounded_send(Made::Frame(Frame {
                ts_ms,
                keyframe,
                data,
            }));
        },
        move |why| {
            let _ = failed.unbounded_send(Made::Failed(why));
        },
    );
    sender.unwrap_or_else(|why| {
        let _ = tell.unbounded_send(Made::Failed(why));
        None
    })
}

fn apply(sender: &VideoSender, rung: Rung) {
    sender.at(
        rung.width,
        rung.height,
        rung.bitrate,
        rung.fps,
        rung.group(),
    );
}

enum Next {
    Decoder(Decoded),
    Track(Subscribed),
}

pub(super) async fn pictures_played(
    mut subscription: HostSubscription,
    feed: Arc<CameraFeed>,
    teller: Teller,
    _: String,
) {
    let failed = |why: String| teller.say(News::Unsupported(no_picture_shown(&why)));
    let (tell, mut decoded) = mpsc::unbounded();
    let told = move |said| {
        let _ = tell.unbounded_send(said);
    };
    let receiver = match VideoReceiver::new(feed, told) {
        Ok(receiver) => receiver,
        Err(why) => return failed(why),
    };
    let mut frames = Reassembler::default();
    let mut live = false;
    loop {
        let next = {
            let item = subscription.recv().fuse();
            futures::pin_mut!(item);
            futures::select_biased! {
                said = decoded.select_next_some() => Next::Decoder(said),
                item = item => match item {
                    Some(item) => Next::Track(item),
                    None => return,
                },
            }
        };
        match next {
            Next::Decoder(Decoded::Shown) => {
                frames.shown();
            }
            Next::Decoder(Decoded::Broke) => frames.broke(),
            Next::Decoder(Decoded::Failed(why)) => failed(why),
            Next::Track(Subscribed::Heard(heard)) => {
                live &= !matches!(heard, TrackHeard::Ended { .. });
                if matches!(heard, TrackHeard::Up { .. }) {
                    frames.reset();
                    receiver.restart();
                }
                teller.say(News::Track(heard));
            }
            Next::Track(Subscribed::Data(data)) => {
                let frame = frames.push(data);
                if frames.is_of_a_later_format() {
                    return teller.say(News::Unsupported(a_newer_app_sent_it()));
                }
                if let Some(frame) = frame {
                    receiver.push(&frame.data, frame.keyframe, frame.ts_ms);
                    if !live {
                        live = true;
                        teller.say(News::Status(Status::Live));
                    }
                }
            }
        }
        if frames.lost_its_place() {
            receiver.restart();
            subscription.rejoin();
        }
    }
}
