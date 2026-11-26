//! Calls in a browser: the pieces `call.rs` names, over the page's capture and WebCodecs
//! (`ducktape_av::web`), driven by what the page hands over (a 20 ms frame, an encoded picture)
//! and by each subscription's items, all on the page's one thread.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rt::time::Instant;

use super::shared::*;
use super::*;
use crate::backend::live::media::{
    AUDIO_GROUP, AudioNumbering, Chunker, FRESH, Frame, GOP, Ladder, PictureKind, Reassembler, Rung,
};
use crate::backend::live::{Data, Mode, Object, Pushed, Start};
use crate::runtime::{HostLive, HostPublication, HostSubscription, Subscribed, TrackHeard};
use ducktape_av::web::MicStream;
use ducktape_av::web::call::{VideoReceiver, VideoSender, VoiceReceiver, VoiceSender};
use ducktape_av::{CameraFeed, MicFeed, Speaking, Status};
use view_wire::methods::LiveTrack;

pub(in crate::render) struct Publisher {
    track: LiveTrack,
    entity: EntityId,
    output: Option<String>,
    standing: Arc<Mutex<Standing>>,
    told: Standing,
    sound: Option<Sounding>,
    sends: Sends,
}

enum Sends {
    Picture(Rc<RefCell<Picturing>>),
    Voice(Rc<RefCell<Voicing>>),
}

impl Publisher {
    pub(super) fn adorn(&self, state: &mut wire::MediaState) {
        if let Some(sound) = &self.sound {
            state.audio = sound.track_state();
        }
        let standing = lock(&self.standing);
        state.track = standing.track.clone();
        if standing.unsupported {
            state.status = wire::MediaStatus::Unsupported;
        }
        if !standing.detail.is_empty() {
            state.detail = standing.detail.clone();
        }
    }
}

struct Picturing {
    feed: Arc<CameraFeed>,
    publication: HostPublication,
    standing: Arc<Mutex<Standing>>,
    sender: Option<VideoSender>,
    unsupported: bool,
    chunker: Chunker,
    ladder: Ladder,
    subscribers: u32,
    up: bool,
}

fn apply(sender: &VideoSender, rung: Rung) {
    sender.at(rung.width, rung.height, rung.bitrate, rung.fps);
}

impl Picturing {
    fn poll(this: &Rc<RefCell<Self>>, now: Instant) {
        let mut held = this.borrow_mut();
        if held.sender.is_none() && !held.unsupported {
            let weak = Rc::downgrade(this);
            let gop = GOP.as_millis() as u32;
            let sent = move |data, keyframe, ts_ms| {
                if let Some(this) = weak.upgrade() {
                    this.borrow_mut().sent(Frame {
                        ts_ms,
                        keyframe,
                        data,
                    });
                }
            };
            match VideoSender::of(&held.feed, gop, sent) {
                Ok(Some(sender)) => {
                    apply(&sender, held.ladder.rung());
                    held.sender = Some(sender);
                }
                Ok(None) => {}
                Err(why) => {
                    held.unsupported = true;
                    let mut word = lock(&held.standing);
                    word.unsupported = true;
                    word.detail = format!("no picture sent: {why}");
                }
            }
        }
        let mut want_key = false;
        while let Some(heard) = held.publication.heard() {
            match &heard {
                TrackHeard::Up { subscribers } => {
                    if !held.up {
                        want_key = true;
                        held.chunker.cut();
                    }
                    if *subscribers > held.subscribers
                        && held.chunker.age(now).is_none_or(|age| age > FRESH)
                    {
                        want_key = true;
                    }
                    held.subscribers = *subscribers;
                    held.up = true;
                }
                TrackHeard::Waiting | TrackHeard::Ended { .. } | TrackHeard::None => {
                    held.up = false;
                }
            }
            lock(&held.standing).track = heard;
        }
        let rung = held.ladder.tick(now);
        let lowered = less(&held.ladder);
        let sending = held.up && held.subscribers > 0;
        if let Some(why) = held.sender.as_ref().and_then(VideoSender::failure) {
            held.sender = None;
            held.unsupported = true;
            let mut word = lock(&held.standing);
            word.unsupported = true;
            word.detail = format!("no picture sent: {why}");
            return;
        }
        let Some(sender) = &held.sender else {
            return;
        };
        sender.sending(sending);
        if want_key {
            sender.keyframe();
        }
        if let Some(rung) = rung {
            apply(sender, rung);
            lock(&held.standing).detail = lowered;
        }
    }

    fn sent(&mut self, frame: Frame) {
        let now = Instant::now();
        for object in self.chunker.push(&frame, now) {
            match self.publication.push(object) {
                Pushed::Queued { .. } | Pushed::Replaced | Pushed::Dropped => {}
                Pushed::Cut(_) => {
                    self.chunker.cut();
                    let rung = self.ladder.cut(now);
                    if let Some(sender) = &self.sender {
                        if let Some(rung) = rung {
                            apply(sender, rung);
                        }
                        sender.keyframe();
                    }
                    lock(&self.standing).detail = less(&self.ladder);
                    break;
                }
                Pushed::Closed => break,
            }
        }
    }
}

impl Drop for Picturing {
    fn drop(&mut self) {
        self.sender = None;
    }
}

struct Voicing {
    feed: Arc<MicFeed>,
    device: Option<String>,
    muted: bool,
    stream: Option<MicStream>,
    opening: bool,
    sending: Rc<RefCell<Sending>>,
    encoder: Option<VoiceSender>,
}

struct Sending {
    publication: HostPublication,
    standing: Arc<Mutex<Standing>>,
    numbering: AudioNumbering,
    up: bool,
}

impl Sending {
    fn heard(&mut self) {
        while let Some(heard) = self.publication.heard() {
            self.up = matches!(heard, TrackHeard::Up { .. });
            lock(&self.standing).track = heard;
        }
    }

    fn packet(&mut self, body: Vec<u8>) {
        let (group, object) = self.numbering.next();
        let _ = self.publication.push(Object {
            group,
            object,
            body,
            end: false,
        });
    }
}

struct Sounding {
    track: LiveTrack,
    heard: std::sync::mpsc::Receiver<Vec<f32>>,
    sending: Rc<RefCell<Sending>>,
    encoder: Option<VoiceSender>,
    told: Standing,
}

impl Sounding {
    fn new(track: &LiveTrack, feed: &CameraFeed, live: &HostLive) -> Self {
        let sending = Rc::new(RefCell::new(Sending {
            publication: live.publish(track, Mode::Datagram, VOICE_PRIORITY),
            standing: Arc::default(),
            numbering: AudioNumbering::default(),
            up: false,
        }));
        let packets = Rc::downgrade(&sending);
        let encoder = VoiceSender::new(VOICE_BITRATE, move |packet| {
            if let Some(sending) = packets.upgrade() {
                sending.borrow_mut().packet(packet);
            }
        });
        Self {
            track: track.clone(),
            heard: feed.sound.hear(),
            sending,
            encoder: encoder.ok(),
            told: Standing::default(),
        }
    }

    fn moved(&mut self) -> bool {
        self.sending.borrow_mut().heard();
        let up = self.sending.borrow().up;
        while let Ok(frame) = self.heard.try_recv() {
            if let (Some(encoder), true) = (&self.encoder, up) {
                let _ = encoder.encode(&frame);
            }
        }
        let now = lock(&self.sending.borrow().standing).clone();
        let moved = now != self.told;
        self.told = now;
        moved
    }

    fn track_state(&self) -> wire::TrackState {
        lock(&self.sending.borrow().standing).track.clone()
    }
}

impl Voicing {
    fn mute(this: &Rc<RefCell<Self>>, muted: bool) {
        let mut held = this.borrow_mut();
        held.muted = muted;
        if muted {
            held.stream = None;
            held.feed
                .level
                .store(0f32.to_bits(), std::sync::atomic::Ordering::Relaxed);
            return;
        }
        if held.stream.is_some() || held.opening {
            return;
        }
        held.opening = true;
        let (device, feed, weak) = (held.device.clone(), held.feed.clone(), Rc::downgrade(this));
        drop(held);
        rt::task::spawn(async move {
            let heard = weak.clone();
            let gone = feed.clone();
            let opened = MicStream::open(
                device,
                move |frame| Voicing::frame(&heard, frame),
                move || gone.status.lock().expect("feed status").0 = Status::Gone(String::new()),
            )
            .await;
            let Some(this) = weak.upgrade() else {
                return;
            };
            let mut held = this.borrow_mut();
            held.opening = false;
            match opened {
                Ok((stream, name)) => {
                    *feed.status.lock().expect("feed status") = (Status::Live, name);
                    if !held.muted {
                        held.stream = Some(stream);
                    }
                }
                Err(status) => feed.status.lock().expect("feed status").0 = status,
            }
        });
    }

    fn frame(this: &Weak<RefCell<Self>>, frame: &[f32]) {
        let Some(this) = this.upgrade() else {
            return;
        };
        let held = this.borrow();
        if held.muted {
            return;
        }
        let sum: f32 = frame.iter().map(|sample| sample * sample).sum();
        let level = ducktape_av::web::level(sum / frame.len().max(1) as f32);
        held.feed
            .level
            .store(level.to_bits(), std::sync::atomic::Ordering::Relaxed);
        let up = {
            let mut sending = held.sending.borrow_mut();
            sending.heard();
            sending.up
        };
        if let (true, Some(encoder)) = (up, &held.encoder) {
            encoder.encode(frame);
        }
    }
}

pub(in crate::render) struct Remote {
    track: LiveTrack,
    output: Option<String>,
    plays: Plays,
    standing: Arc<Mutex<Standing>>,
    speaking: Speaking,
    told: Option<wire::MediaState>,
    on_state: Option<u32>,
    _stopper: Option<rt::task::Stopper>,
}

impl Drop for Remote {
    fn drop(&mut self) {
        if let Some(stopper) = self._stopper.take() {
            stopper.abort();
        }
    }
}

enum Plays {
    Video(Entity<ducktape_av::Camera>),
    Audio(Option<Rc<VoiceReceiver>>),
    Refused,
}

impl Calls {
    pub(in crate::render) fn camera(
        &mut self,
        path: &AuthoredPath,
        publish: Option<&LiveTrack>,
        camera: &Entity<ducktape_av::Camera>,
        live: Option<&HostLive>,
        kind: PictureKind,
        cx: &mut Context<ViewTree>,
    ) {
        let Some((track, live)) = publish.zip(live) else {
            self.publishers.remove(path);
            return;
        };
        if self
            .publishers
            .get(path)
            .is_some_and(|held| held.track == *track && held.entity == camera.entity_id())
        {
            return;
        }
        self.publishers.remove(path);
        let standing: Arc<Mutex<Standing>> = Arc::default();
        let picturing = Picturing {
            feed: camera.read(cx).feed().clone(),
            publication: live.publish(track, Mode::Stream, VIDEO_PRIORITY),
            standing: standing.clone(),
            sender: None,
            unsupported: false,
            chunker: Chunker::default(),
            ladder: Ladder::new(Instant::now(), kind),
            subscribers: 0,
            up: false,
        };
        let publisher = Publisher {
            track: track.clone(),
            entity: camera.entity_id(),
            output: None,
            standing,
            told: Standing::default(),
            sound: None,
            sends: Sends::Picture(Rc::new(RefCell::new(picturing))),
        };
        self.publishers.insert(path.clone(), publisher);
        self.ensure_poll(cx);
    }

    pub(in crate::render) fn sound(
        &mut self,
        path: &AuthoredPath,
        audio: Option<&LiveTrack>,
        screen: &Entity<ducktape_av::Camera>,
        live: Option<&HostLive>,
        cx: &mut Context<ViewTree>,
    ) {
        let Some(publisher) = self.publishers.get_mut(path) else {
            return;
        };
        if publisher.sound.as_ref().map(|sound| &sound.track) == audio {
            return;
        }
        publisher.sound = audio
            .zip(live)
            .map(|(audio, live)| Sounding::new(audio, screen.read(cx).feed(), live));
    }

    pub(in crate::render) fn microphone(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        meter: &Entity<ducktape_av::Meter>,
        live: Option<&HostLive>,
        cx: &mut Context<ViewTree>,
    ) {
        let wire::Node::Microphone {
            device,
            output,
            publish,
            muted,
            ..
        } = node
        else {
            unreachable!()
        };
        let Some((track, live)) = publish.as_ref().zip(live) else {
            self.publishers.remove(path);
            return;
        };
        if let Some(held) = self
            .publishers
            .get_mut(path)
            .filter(|held| held.track == *track && held.entity == meter.entity_id())
        {
            if held.output != *output {
                held.output = output.clone();
                ducktape_av::web::select_output(output.clone());
            }
            if let Sends::Voice(voicing) = &held.sends {
                Voicing::mute(voicing, *muted);
            }
            return;
        }
        self.publishers.remove(path);
        ducktape_av::web::select_output(output.clone());
        let standing: Arc<Mutex<Standing>> = Arc::default();
        let sending = Rc::new(RefCell::new(Sending {
            publication: live.publish(track, Mode::Datagram, VOICE_PRIORITY),
            standing: standing.clone(),
            numbering: AudioNumbering::default(),
            up: false,
        }));
        let packets = Rc::downgrade(&sending);
        let encoder = VoiceSender::new(VOICE_BITRATE, move |packet| {
            if let Some(sending) = packets.upgrade() {
                sending.borrow_mut().packet(packet);
            }
        });
        if encoder.is_err() {
            lock(&standing).unsupported = true;
        }
        let voicing = Rc::new(RefCell::new(Voicing {
            feed: meter.read(cx).feed().clone(),
            device: device.clone(),
            muted: true,
            stream: None,
            opening: false,
            sending,
            encoder: encoder.ok(),
        }));
        Voicing::mute(&voicing, *muted);
        let publisher = Publisher {
            track: track.clone(),
            entity: meter.entity_id(),
            output: output.clone(),
            standing,
            told: Standing::default(),
            sound: None,
            sends: Sends::Voice(voicing),
        };
        self.publishers.insert(path.clone(), publisher);
        self.ensure_poll(cx);
    }

    fn ensure_poll(&mut self, cx: &mut Context<ViewTree>) {
        if self._poll.is_some() {
            return;
        }
        self._poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                let alive = this.update(cx, |tree, cx| tree.poll_calls(cx));
                if !alive.unwrap_or(false) {
                    break;
                }
            }
        }));
    }
}

impl ViewTree {
    pub(in crate::render) fn remote_piece(
        &mut self,
        node: &wire::Node,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ducktape_av::Camera>> {
        let wire::Node::Remote {
            track,
            media,
            on_state,
            ..
        } = node
        else {
            unreachable!()
        };
        let path = self.authored_path.clone();
        let video = matches!(media, wire::RemoteMedia::Video { .. });
        let again = self.calls.remotes.get(&path).is_none_or(|held| {
            held.track != *track
                || matches!(held.plays, Plays::Video(_)) != video
                || matches!(held.plays, Plays::Refused) && self.calls.remotes.len() <= MAX_REMOTE
        });
        if again {
            self.calls.remotes.remove(&path);
            let open = self
                .calls
                .remotes
                .values()
                .filter(|held| !matches!(held.plays, Plays::Refused))
                .count();
            let remote = match (open < MAX_REMOTE, self.live.clone()) {
                (true, Some(live)) => make_remote(track, media, &live, cx),
                _ => Remote::refused(track.clone()),
            };
            self.calls.remotes.insert(path.clone(), remote);
            self.calls.ensure_poll(cx);
        }
        let remote = self.calls.remotes.get_mut(&path).expect("made above");
        remote.on_state = *on_state;
        match (&remote.plays, media) {
            (Plays::Video(camera), wire::RemoteMedia::Video { object_fit }) => {
                let camera = camera.clone();
                let fit = super::super::pictures::primitive_object_fit(*object_fit);
                camera.update(cx, |camera, cx| camera.set_fit(fit, cx));
                Some(camera)
            }
            (Plays::Audio(_), wire::RemoteMedia::Audio { output }) => {
                if remote.output != *output {
                    remote.output = output.clone();
                    ducktape_av::web::select_output(output.clone());
                }
                None
            }
            _ => None,
        }
    }

    fn poll_calls(&mut self, cx: &mut Context<Self>) -> bool {
        let now = Instant::now();
        let mut events = Vec::new();
        for (path, publisher) in &mut self.calls.publishers {
            match &publisher.sends {
                Sends::Picture(picturing) => Picturing::poll(picturing, now),
                Sends::Voice(voicing) => {
                    let mut held = voicing.borrow_mut();
                    held.sending.borrow_mut().heard();
                    if let Some(why) = held.encoder.as_ref().and_then(VoiceSender::failure) {
                        held.encoder = None;
                        let mut word = lock(&publisher.standing);
                        word.unsupported = true;
                        word.detail = format!("no voice sent: {why}");
                    }
                }
            }
            let sound = publisher.sound.as_mut().is_some_and(Sounding::moved);
            let standing = lock(&publisher.standing).clone();
            if standing == publisher.told && !sound {
                continue;
            }
            publisher.told = standing;
            if let Some((handler, mut state)) = self.media.last_told(path) {
                publisher.adorn(&mut state);
                events.push(wire::Event::Media { handler, state });
            }
        }
        for remote in self.calls.remotes.values_mut() {
            let standing = lock(&remote.standing).clone();
            let mut state = super::av::told(
                &ducktape_av::State {
                    status: standing.status,
                    ..Default::default()
                },
                ducktape_av::Kind::Camera,
            );
            state.track = standing.track.clone();
            if standing.unsupported {
                state.status = wire::MediaStatus::Unsupported;
            }
            if !standing.detail.is_empty() {
                state.detail = standing.detail.clone();
            }
            if let Plays::Audio(Some(voice)) = &remote.plays {
                let live = state.status == wire::MediaStatus::Live;
                state.speaking = live && remote.speaking.heard(voice.level(), now);
            }
            if matches!(remote.plays, Plays::Refused) {
                state.status = wire::MediaStatus::Failed;
                state.detail = "This view has as many remote pieces open as it may.".into();
            }
            if remote.told.as_ref() != Some(&state) {
                remote.told = Some(state.clone());
                if let Some(handler) = remote.on_state {
                    events.push(wire::Event::Media { handler, state });
                }
            }
        }
        for event in events {
            cx.emit(event);
        }
        let alive = !self.calls.publishers.is_empty() || !self.calls.remotes.is_empty();
        if !alive {
            self.calls._poll = None;
        }
        alive
    }
}

impl Remote {
    fn refused(track: LiveTrack) -> Self {
        Self {
            track,
            output: None,
            plays: Plays::Refused,
            standing: Arc::default(),
            speaking: Speaking::default(),
            told: None,
            on_state: None,
            _stopper: None,
        }
    }
}

fn heard(standing: &Mutex<Standing>, heard: TrackHeard) {
    let mut word = lock(standing);
    if let TrackHeard::Ended { code } = &heard {
        word.status = Status::Gone(code.clone());
    }
    word.track = heard;
}

fn make_remote(
    track: &LiveTrack,
    media: &wire::RemoteMedia,
    live: &HostLive,
    cx: &mut Context<ViewTree>,
) -> Remote {
    let standing: Arc<Mutex<Standing>> = Arc::default();
    let from = match media {
        wire::RemoteMedia::Video { .. } => Start::Latest,
        wire::RemoteMedia::Audio { .. } => Start::Next,
    };
    let subscription = live.subscribe(track, from);
    let stopper = subscription.stopper();
    let plays = match media {
        wire::RemoteMedia::Video { object_fit } => {
            let fit = super::super::pictures::primitive_object_fit(*object_fit);
            let mut feed = None;
            let camera = cx.new(|cx| {
                let (camera, fed) = ducktape_av::Camera::remote(fit, cx);
                feed = Some(fed);
                camera
            });
            let feed = feed.expect("made above");
            match VideoReceiver::new(feed) {
                Ok(receiver) => play_video(subscription, receiver, standing.clone()),
                Err(_) => lock(&standing).unsupported = true,
            }
            Plays::Video(camera)
        }
        wire::RemoteMedia::Audio { output } => {
            ducktape_av::web::select_output(output.clone());
            let voice = VoiceReceiver::new().ok().map(Rc::new);
            match &voice {
                Some(voice) => play_audio(subscription, voice.clone(), standing.clone()),
                None => lock(&standing).unsupported = true,
            }
            Plays::Audio(voice)
        }
    };
    Remote {
        track: track.clone(),
        output: match media {
            wire::RemoteMedia::Audio { output } => output.clone(),
            _ => None,
        },
        plays,
        standing,
        speaking: Speaking::default(),
        told: None,
        on_state: None,
        _stopper: Some(stopper),
    }
}

fn play_video(
    mut subscription: HostSubscription,
    receiver: VideoReceiver,
    standing: Arc<Mutex<Standing>>,
) {
    rt::task::spawn(async move {
        let mut frames = Reassembler::default();
        while let Some(item) = subscription.recv().await {
            match item {
                Subscribed::Heard(told) => {
                    if matches!(told, TrackHeard::Up { .. }) {
                        frames.reset();
                        receiver.lost();
                    }
                    heard(&standing, told);
                }
                Subscribed::Data(data) => {
                    let Some(frame) = frames.push(data) else {
                        continue;
                    };
                    receiver.push(&frame.data, frame.keyframe, frame.ts_ms);
                    let mut word = lock(&standing);
                    if let Some(why) = receiver.failure() {
                        word.unsupported = true;
                        word.detail = format!("no picture shown: {why}");
                        break;
                    }
                    if word.status != Status::Live {
                        word.status = Status::Live;
                    }
                }
            }
        }
    });
}

fn play_audio(
    mut subscription: HostSubscription,
    voice: Rc<VoiceReceiver>,
    standing: Arc<Mutex<Standing>>,
) {
    rt::task::spawn(async move {
        let mut last: Option<u64> = None;
        while let Some(item) = subscription.recv().await {
            match item {
                Subscribed::Heard(told) => heard(&standing, told),
                Subscribed::Data(Data::Object {
                    group,
                    object,
                    body,
                }) => {
                    let at = group * u64::from(AUDIO_GROUP) + u64::from(object);
                    let stale = last
                        .is_some_and(|last| at <= last && last - at < ducktape_av::jitter::RESTART);
                    if stale {
                        continue;
                    }
                    last = Some(at);
                    voice.push(&body);
                    let mut word = lock(&standing);
                    if let Some(why) = voice.failure() {
                        word.unsupported = true;
                        word.detail = format!("no voice played: {why}");
                        break;
                    }
                    if word.status != Status::Live {
                        word.status = Status::Live;
                    }
                }
                Subscribed::Data(Data::GroupEnd { .. }) => {}
            }
        }
    });
}
