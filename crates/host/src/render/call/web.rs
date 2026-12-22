//! A call's pictures and voice in a browser: each piece a task of the page, encoded and decoded by
//! the page's WebCodecs (`ducktape_av::web::call`), which hand back what they made.
use std::cell::RefCell;
use std::sync::Arc;

use ducktape_av::web::call::{VideoReceiver, VideoSender, VoiceSender};
use ducktape_av::{CameraFeed, SOUND_FRAME, Status};
use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use rt::time::Instant;

use super::pieces::{News, Teller, VOICE_BITRATE, Woke, woke};
use crate::backend::live::media::{
    AudioNumbering, Chunker, FRESH, Frame, GOP, Ladder, PictureKind, Reassembler, Rung,
};
use crate::backend::live::{Object, Outbox, Pushed};
use crate::runtime::{HostPublication, HostSubscription, Subscribed, TrackHeard};

pub(super) fn run<F: Future<Output = ()> + 'static>(_: &str, _: &Teller, body: impl FnOnce() -> F) {
    rt::task::spawn(body());
}

/// 20 ms frames out as Opus packets.
pub(super) struct VoiceOut(VoiceSender);

impl VoiceOut {
    pub(super) fn new(objects: Arc<Outbox>, teller: &Teller, sends: &str) -> Result<Self, String> {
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
        let (teller, sends) = (teller.clone(), sends.to_owned());
        let failed = move |why| teller.say(News::Unsupported(format!("no {sends} sent: {why}")));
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
        let mut subscribers = 0u32;
        let mut up = false;
        let mut unsupported = false;
        if let Some(sender) = &sender {
            apply(sender, ladder.rung());
        }
        loop {
            let woke = woke(&mut ended, &mut publication, &mut made).await;
            let now = Instant::now();
            let mut want_key = false;
            match woke {
                Woke::Ended => break,
                Woke::Heard(heard) => {
                    let watched = match &heard {
                        TrackHeard::Up { subscribers } => Some(*subscribers),
                        TrackHeard::Waiting | TrackHeard::Ended { .. } | TrackHeard::None => None,
                    };
                    if let Some(now_watch) = watched {
                        if !up {
                            chunker.cut();
                        }
                        let stale = chunker.age(now).is_none_or(|age| age > FRESH);
                        let someone_new_waits = now_watch > subscribers && stale;
                        want_key = !up || someone_new_waits;
                        subscribers = now_watch;
                    }
                    up = watched.is_some();
                    teller.say(News::Track(heard));
                }
                Woke::Asked(Made::Camera) => {
                    if sender.is_none() && !unsupported {
                        sender = opened(&feed, &tell);
                        if let Some(sender) = &sender {
                            apply(sender, ladder.rung());
                        }
                    }
                }
                Woke::Asked(Made::Failed(why)) => {
                    sender = None;
                    unsupported = true;
                    teller.say(News::Unsupported(format!("no picture sent: {why}")));
                }
                Woke::Asked(Made::Frame(frame)) => {
                    for object in chunker.push(&frame, now) {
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
            sender.sending(up && subscribers > 0);
            if let Some(rung) = ladder.tick(now) {
                apply(sender, rung);
                teller.say_ladder(&ladder);
            }
            if want_key {
                sender.keyframe();
            }
        }
    }
}

fn opened(feed: &Arc<CameraFeed>, tell: &mpsc::UnboundedSender<Made>) -> Option<VideoSender> {
    let (made, failed) = (tell.clone(), tell.clone());
    let sender = VideoSender::of(
        feed,
        GOP.as_millis() as u32,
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
    sender.at(rung.width, rung.height, rung.bitrate, rung.fps);
}

pub(super) async fn pictures_played(
    mut subscription: HostSubscription,
    feed: Arc<CameraFeed>,
    teller: Teller,
    _: String,
) {
    let says = teller.clone();
    let failed = move |why: String| says.say(News::Unsupported(format!("no picture shown: {why}")));
    let receiver = match VideoReceiver::new(feed, failed.clone()) {
        Ok(receiver) => receiver,
        Err(why) => return failed(why),
    };
    let mut frames = Reassembler::default();
    let mut live = false;
    while let Some(item) = subscription.recv().await {
        match item {
            Subscribed::Heard(heard) => {
                live &= !matches!(heard, TrackHeard::Ended { .. });
                if matches!(heard, TrackHeard::Up { .. }) {
                    frames.reset();
                    receiver.lost();
                }
                teller.say(News::Track(heard));
            }
            Subscribed::Data(data) => {
                let Some(frame) = frames.push(data) else {
                    continue;
                };
                receiver.push(&frame.data, frame.keyframe, frame.ts_ms);
                if !live {
                    live = true;
                    teller.say(News::Status(Status::Live));
                }
            }
        }
    }
}
