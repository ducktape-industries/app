//! Calls: a camera or microphone piece that `publish`es into a live track,
//! and a remote piece (`wire::Node::Remote`) that plays one. The view
//! places the pieces; this host captures, encodes, publishes, subscribes,
//! decodes, draws and plays (media never crosses the view wire).
//!
//! With feature `call`:
//! - a publishing camera piece shares its device with its preview: the
//!   [`ducktape_av::Camera`] `av.rs` made draws, and a thread of ours reads
//!   the same feed's tap, encodes at the ladder's rung, chunks and pushes
//!   onto a host-owned publication (`runtime::HostLive`, stamped and
//!   granted as the view's own requests are); the published picture is
//!   never mirrored;
//! - a publishing microphone piece's meter is fed by the app's one voice
//!   I/O (`ducktape_av::voice`, echo-cancelled); a thread encodes its
//!   frames onto a datagram publication; `muted` drops the capture (the
//!   device released while no other holds it) and keeps the track up;
//! - a remote video piece is a `Camera::remote` whose feed a thread fills
//!   from the subscription (reassembled, decoded); a remote audio piece is
//!   a voice on the mixer, its packets moved by a thread, `speaking` from
//!   its level with the meter's hysteresis;
//! - every piece's `MediaState.track` comes from what its track heard,
//!   told through `on_state` on each change ([`Calls::poll`], 30 Hz).
//!
//! A view may have [`MAX_REMOTE`] remote pieces; its own devices' caps
//! are `av.rs`'s. Without `call`, a remote piece says the build has no
//! calls and `publish` publishes nothing.

use super::*;
#[cfg(feature = "call")]
use gpui_kit::{EntityId, Task};
#[cfg(feature = "call")]
use inner::{Publisher, Remote};

#[derive(Default)]
pub(super) struct Calls {
    #[cfg(feature = "call")]
    publishers: HashMap<AuthoredPath, Publisher>,
    #[cfg(feature = "call")]
    remotes: HashMap<AuthoredPath, Remote>,
    #[cfg(feature = "call")]
    _poll: Option<Task<()>>,
}

#[cfg(feature = "call")]
pub(super) const MAX_REMOTE: usize = 16;

impl Calls {
    pub(super) fn retain(&mut self, root: &wire::Node) {
        #[cfg(feature = "call")]
        if !self.publishers.is_empty() || !self.remotes.is_empty() {
            let mut kept = std::collections::HashSet::new();
            commands::walk_authored_paths(root, None, &mut Vec::new(), &mut |node, path| {
                if matches!(
                    node,
                    wire::Node::Camera { .. }
                        | wire::Node::Microphone { .. }
                        | wire::Node::Remote { .. }
                        | wire::Node::Screen { .. }
                ) {
                    kept.insert(path.clone());
                }
            });
            self.publishers.retain(|path, _| kept.contains(path));
            self.remotes.retain(|path, _| kept.contains(path));
        }
        let _ = root;
    }

    pub(super) fn release(&mut self) {
        #[cfg(feature = "call")]
        {
            self.publishers.clear();
            self.remotes.clear();
            self._poll = None;
        }
    }

    #[cfg_attr(not(feature = "call"), allow(dead_code))]
    pub(super) fn adorn(&self, path: &AuthoredPath, state: &mut wire::MediaState) {
        #[cfg(feature = "call")]
        if let Some(publisher) = self.publishers.get(path) {
            publisher.adorn(state);
        }
        let _ = (path, state);
    }
}

impl ViewTree {
    pub(super) fn remote(&mut self, node: &wire::Node, cx: &mut Context<Self>) -> AnyElement {
        let wire::Node::Remote { id, style, .. } = node else {
            unreachable!()
        };
        let element = div()
            .refine_style(&self.style(*style))
            .id(native_id(id))
            .overflow_hidden();
        #[cfg(feature = "call")]
        let element = element.children(self.remote_piece(node, cx));
        #[cfg(not(feature = "call"))]
        let element = {
            let _ = cx;
            element
                .flex()
                .items_center()
                .justify_center()
                .child("This build has no calls")
        };
        element.into_any_element()
    }
}

#[cfg(feature = "call")]
mod shared {
    use std::sync::Mutex;

    use super::wire;
    use crate::backend::live::media::Ladder;
    use ducktape_av::Status;

    pub(super) const VOICE_BITRATE: u32 = 32_000;
    pub(super) use crate::backend::live::media::{VIDEO_PRIORITY, VOICE_PRIORITY};
    const LESS_PICTURE: &str = "sending less picture";

    #[derive(Clone, Default, PartialEq)]
    pub(in crate::render) struct Standing {
        pub(in crate::render) status: Status,
        pub(in crate::render) track: wire::TrackState,
        pub(in crate::render) detail: String,
        pub(in crate::render) unsupported: bool,
    }

    pub(super) fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn less(ladder: &Ladder) -> String {
        match ladder.lowered() {
            true => LESS_PICTURE.into(),
            false => String::new(),
        }
    }
}

#[cfg(all(feature = "call", feature = "browser"))]
#[path = "call/web.rs"]
mod inner;

#[cfg(all(feature = "call", not(feature = "browser")))]
mod inner {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, Weak};
    use std::time::{Duration, Instant};

    use super::shared::*;
    use super::*;
    use crate::backend::live::media::{
        AudioNumbering, Chunker, FRESH, Frame, GOP, Ladder, Pace, PictureKind, Reassembler,
        Received, Rung, Sent, VoiceRate,
    };
    use crate::backend::live::{Data, Mode, Object, Pushed, Start};
    use crate::runtime::{HostLive, HostPublication, Subscribed, TrackHeard};
    use ducktape_av::codec::{AudioEncoder, FRAME, VideoDecoder, VideoEncoder};
    use ducktape_av::{CameraFeed, MicFeed, Speaking, Status, voice};
    use futures::channel::oneshot;
    use view_wire::methods::LiveTrack;

    const MIC_WAIT: Duration = Duration::from_millis(100);

    pub(in crate::render) struct Publisher {
        track: LiveTrack,
        entity: EntityId,
        output: Option<String>,
        standing: Arc<Mutex<Standing>>,
        told: Standing,
        muted: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        sound: Option<Sounding>,
        _ending: Option<oneshot::Sender<()>>,
    }

    /// What woke a camera's publisher.
    enum CameraWoke {
        /// A captured picture was left for the encoder.
        Picture,
        /// The node said something of the track.
        Heard(TrackHeard),
        /// The piece let the publication go, or the track's channel ended.
        Ended,
    }

    struct Sounding {
        track: LiveTrack,
        standing: Arc<Mutex<Standing>>,
        told: Standing,
        stop: Arc<AtomicBool>,
    }

    impl Drop for Sounding {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    impl Sounding {
        fn moved(&mut self) -> bool {
            let now = lock(&self.standing).clone();
            let moved = now != self.told;
            self.told = now;
            moved
        }
    }

    impl Drop for Publisher {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    impl Publisher {
        pub(super) fn adorn(&self, state: &mut wire::MediaState) {
            if let Some(sound) = &self.sound {
                state.audio = lock(&sound.standing).track.clone();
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

    type Played = Option<(Arc<voice::Io>, Arc<voice::Voice>)>;

    enum Plays {
        Video(Entity<ducktape_av::Camera>),
        Audio(Played),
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
            let feed = camera.read(cx).feed().clone();
            let publication = live.publish(track, Mode::Stream, VIDEO_PRIORITY);
            let mut publisher = Publisher::new(track.clone(), camera.entity_id());
            let (ending, ended) = oneshot::channel();
            publisher._ending = Some(ending);
            let standing = publisher.standing.clone();
            let name = track.name.to_string();
            spawn("call-camera", move || {
                publish_camera(feed, publication, standing, ended, kind, name);
            });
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
            publisher.sound = None;
            let (Some(audio), Some(live)) = (audio, live) else {
                return;
            };
            let sound = Sounding {
                track: audio.clone(),
                standing: Arc::default(),
                told: Standing::default(),
                stop: Arc::new(AtomicBool::new(false)),
            };
            let heard = screen.read(cx).feed().sound.hear();
            let publication = live.publish(audio, Mode::Datagram, VOICE_PRIORITY);
            let (standing, stop) = (sound.standing.clone(), sound.stop.clone());
            spawn("call-sound", move || {
                publish_sound(heard, publication, standing, stop);
            });
            publisher.sound = Some(sound);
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
            let (muted, device, output) = (*muted, device.clone(), output.clone());
            let Some((track, live)) = publish.as_ref().zip(live) else {
                self.publishers.remove(path);
                return;
            };
            if let Some(held) = self
                .publishers
                .get_mut(path)
                .filter(|held| held.track == *track && held.entity == meter.entity_id())
            {
                let unmuted = held.muted.load(Ordering::Relaxed) && !muted;
                let output_changed = held.output != output;
                if unmuted {
                    voice::select_devices(device, output.clone());
                } else if output_changed {
                    voice::select_output(output.clone());
                }
                held.output = output;
                held.muted.store(muted, Ordering::Relaxed);
                return;
            }
            self.publishers.remove(path);
            let feed = meter.read(cx).feed().clone();
            let publication = live.publish(track, Mode::Datagram, VOICE_PRIORITY);
            voice::select_devices(device, output.clone());
            let mut publisher = Publisher::new(track.clone(), meter.entity_id());
            publisher.output = output;
            publisher.muted.store(muted, Ordering::Relaxed);
            let (standing, stop, mute) = (
                publisher.standing.clone(),
                publisher.stop.clone(),
                publisher.muted.clone(),
            );
            spawn("call-microphone", move || {
                let io = voice::hold();
                publish_microphone(io, feed, publication, standing, stop, mute);
            });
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

    impl Publisher {
        fn new(track: LiveTrack, entity: EntityId) -> Self {
            Self {
                track,
                entity,
                output: None,
                standing: Arc::default(),
                told: Standing::default(),
                muted: Arc::new(AtomicBool::new(false)),
                stop: Arc::new(AtomicBool::new(false)),
                sound: None,
                _ending: None,
            }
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
                    || matches!(held.plays, Plays::Refused)
                        && self.calls.remotes.len() <= MAX_REMOTE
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
            match &remote.plays {
                Plays::Video(camera) => {
                    let camera = camera.clone();
                    if let wire::RemoteMedia::Video { object_fit } = media {
                        let fit = super::super::pictures::primitive_object_fit(*object_fit);
                        camera.update(cx, |camera, cx| camera.set_fit(fit, cx));
                    }
                    Some(camera)
                }
                Plays::Audio(_) => {
                    match media {
                        wire::RemoteMedia::Audio { output } if remote.output != *output => {
                            remote.output = output.clone();
                            voice::select_output(output.clone());
                        }
                        _ => {}
                    }
                    None
                }
                Plays::Refused => None,
            }
        }

        fn poll_calls(&mut self, cx: &mut Context<Self>) -> bool {
            let now = Instant::now();
            let mut events = Vec::new();
            for (path, publisher) in &mut self.calls.publishers {
                let standing = lock(&publisher.standing).clone();
                let sound = publisher.sound.as_mut().is_some_and(Sounding::moved);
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
                if let Plays::Audio(played) = &remote.plays
                    && let Some((io, voice)) = played
                {
                    if let Some((status, detail)) = speaker_fault(io.speaker()) {
                        state.status = status;
                        state.detail = detail;
                    }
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
        let mut subscription = live.subscribe(track, from);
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
                let word = standing.clone();
                let name = track.name.to_string();
                spawn("call-video", move || {
                    play_video(&mut subscription, feed, word, name);
                });
                Plays::Video(camera)
            }
            wire::RemoteMedia::Audio { output } => {
                voice::select_output(output.clone());
                let io = voice::hold();
                let played: Played = match io.voice() {
                    Ok(voice) => Some((io, Arc::new(voice))),
                    Err(_) => {
                        lock(&standing).unsupported = true;
                        None
                    }
                };
                let voice = played.as_ref().map(|(_, voice)| Arc::downgrade(voice));
                let word = standing.clone();
                spawn("call-audio", move || {
                    play_audio(&mut subscription, voice, word);
                });
                Plays::Audio(played)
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

    fn spawn(name: &str, body: impl FnOnce() + Send + 'static) {
        if let Err(error) = std::thread::Builder::new().name(name.into()).spawn(body) {
            tracing::error!(target: "ducktape::call", %error, "{name} thread did not start");
        }
    }

    fn speaker_fault(status: Status) -> Option<(wire::MediaStatus, String)> {
        let said = |why: &str| -> String {
            why.chars()
                .filter(crate::runtime::plain)
                .take(200)
                .collect()
        };
        Some(match status {
            Status::Starting | Status::Live => return None,
            Status::Denied => (
                wire::MediaStatus::Denied,
                "The system refused the speaker.".into(),
            ),
            Status::Busy => (
                wire::MediaStatus::Busy,
                "Another app is using the speaker.".into(),
            ),
            Status::NoDevice => (wire::MediaStatus::NoDevice, "No speaker found.".into()),
            Status::Gone(why) => (wire::MediaStatus::Gone, said(&why)),
            Status::Failed(why) => (wire::MediaStatus::Failed, said(&why)),
        })
    }

    fn tap(tap: &mut Option<std::fs::File>, line: std::fmt::Arguments) {
        if let Some(tap) = tap {
            use std::io::Write as _;
            let _ = tap.write_fmt(line).and_then(|()| tap.write_all(b"\n"));
        }
    }

    fn publish_camera(
        feed: Arc<CameraFeed>,
        mut publication: HostPublication,
        standing: Arc<Mutex<Standing>>,
        mut ended: oneshot::Receiver<()>,
        kind: PictureKind,
        track: String,
    ) {
        let started = Instant::now();
        let mut ladder = Ladder::new(started, kind);
        let mut encoder = match encoder_at(ladder.rung()) {
            Ok(encoder) => Some(encoder),
            Err(why) => {
                let mut word = lock(&standing);
                word.unsupported = true;
                word.detail = format!("no picture sent: {why}");
                None
            }
        };
        let mut pictures = feed.listen_as_encoder();
        feed.tapped.store(encoder.is_some(), Ordering::Relaxed);
        let mut sent = ducktape_av::fake::tap("sent.log");
        let mut chunker = Chunker::default();
        let mut subscribers = 0u32;
        let mut up = false;
        let mut want_key = false;
        let mut pace = Pace::default();
        let mut last: Option<ducktape_av::Picture> = None;
        let mut shape = (0u32, 0u32);
        let mut counted = Sent::default();
        loop {
            let woke = futures::executor::block_on(async {
                let heard = futures::FutureExt::fuse(publication.next_heard());
                let mut picture = futures::StreamExt::next(&mut pictures);
                futures::pin_mut!(heard);
                futures::select_biased! {
                    _ = &mut ended => CameraWoke::Ended,
                    heard = heard => heard.map_or(CameraWoke::Ended, CameraWoke::Heard),
                    picture = picture => picture.map_or(CameraWoke::Ended, |()| CameraWoke::Picture),
                }
            });
            let mut heard_first = match woke {
                CameraWoke::Ended => break,
                CameraWoke::Heard(heard) => Some(heard),
                CameraWoke::Picture => None,
            };
            while let Some(heard) = heard_first.take().or_else(|| publication.heard()) {
                let mut word = lock(&standing);
                match &heard {
                    TrackHeard::Up { subscribers: n } => {
                        if !up {
                            want_key = true;
                            chunker.cut();
                        }
                        if *n > subscribers
                            && chunker.age(Instant::now()).is_none_or(|age| age > FRESH)
                        {
                            want_key = true;
                        }
                        subscribers = *n;
                        up = true;
                    }
                    TrackHeard::Waiting | TrackHeard::Ended { .. } | TrackHeard::None => {
                        if up {
                            told_sent(&track, "call_video_sent", &counted);
                        }
                        up = false;
                    }
                }
                word.track = heard;
            }
            let now = Instant::now();
            if let Some(rung) = ladder.tick(now)
                && let Some(encoder) = &mut encoder
            {
                apply(encoder, rung, kind.size(rung, shape.0, shape.1));
                lock(&standing).detail = less(&ladder);
            }
            let taken = feed.take_tap();
            let fresh = taken.is_some();
            if let Some(mut picture) = taken {
                counted.pictures += 1;
                if feed.mirror.load(Ordering::Relaxed) {
                    picture.flip_horizontal();
                }
                last = Some(picture);
            }
            let (Some(encoder), Some(picture)) = (&mut encoder, &last) else {
                continue;
            };
            if !up || subscribers == 0 {
                continue;
            }
            let paced = fresh && pace.admits(now, ladder.rung().fps);
            let sends = paced || want_key;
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
            if want_key || chunker.age(now).is_some_and(|age| age > GOP) {
                encoder.keyframe();
                want_key = false;
            }
            let packet = match encoder.encode(picture, now - started) {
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
                ts_ms: (now - started).as_millis() as u32,
                keyframe: packet.keyframe,
                data: packet.data,
            };
            let objects = chunker.push(&frame, now);
            tap(
                &mut sent,
                format_args!(
                    "frame {} key {} bytes {} objects {} rung {}x{}",
                    frame.ts_ms,
                    frame.keyframe,
                    frame.data.len(),
                    objects.len(),
                    ladder.rung().width,
                    ladder.rung().height
                ),
            );
            for object in objects {
                let pushed = publication.push(object);
                counted.pushed(&pushed);
                match pushed {
                    Pushed::Queued { .. } | Pushed::Replaced | Pushed::Dropped => {}
                    Pushed::Cut(_) => {
                        tap(&mut sent, format_args!("cut"));
                        chunker.cut();
                        if let Some(rung) = ladder.cut(now) {
                            apply(encoder, rung, kind.size(rung, shape.0, shape.1));
                        }
                        want_key = true;
                        lock(&standing).detail = less(&ladder);
                        break;
                    }
                    Pushed::Closed => break,
                }
            }
        }
        told_sent(&track, "call_video_sent_ended", &counted);
        feed.tapped.store(false, Ordering::Relaxed);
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

    fn publish_microphone(
        io: Arc<voice::Io>,
        feed: Arc<MicFeed>,
        mut publication: HostPublication,
        standing: Arc<Mutex<Standing>>,
        stop: Arc<AtomicBool>,
        muted: Arc<AtomicBool>,
    ) {
        let mut encoder = match AudioEncoder::new(VOICE_BITRATE) {
            Ok(encoder) => Some(encoder),
            Err(_) => {
                lock(&standing).unsupported = true;
                None
            }
        };
        let mut numbering = AudioNumbering::default();
        let mut rate = VoiceRate::new(VOICE_BITRATE, AudioEncoder::LOWEST_BITRATE);
        let mut capture: Option<voice::Capture> = None;
        let mut up = false;
        while !stop.load(Ordering::Relaxed) {
            while let Some(heard) = publication.heard() {
                up = matches!(heard, TrackHeard::Up { .. });
                lock(&standing).track = heard;
            }
            let (status, name) = io.status();
            *feed.status.lock().expect("feed status") = (status, name);
            match (muted.load(Ordering::Relaxed), capture.is_some()) {
                (false, false) => capture = Some(io.capture()),
                (true, true) => {
                    capture = None;
                    feed.level.store(0f32.to_bits(), Ordering::Relaxed);
                }
                _ => {}
            }
            let Some(held) = &capture else {
                std::thread::sleep(MIC_WAIT);
                continue;
            };
            let Some(frame) = held.recv_timeout(MIC_WAIT) else {
                continue;
            };
            feed.level.store(io.level().to_bits(), Ordering::Relaxed);
            let (Some(encoder), true) = (&mut encoder, up) else {
                continue;
            };
            let body = match encoder.encode(&frame) {
                Ok(body) => body,
                Err(error) => {
                    tracing::warn!(target: "ducktape::call", %error, "a frame did not encode");
                    continue;
                }
            };
            let (group, object) = numbering.next();
            let pushed = publication.push(Object {
                group,
                object,
                body,
                end: false,
            });
            if matches!(pushed, Pushed::Closed) {
                break;
            }
            let Some(bitrate) = rate.heard(&pushed) else {
                continue;
            };
            match encoder.set_bitrate(bitrate) {
                Ok(()) => {
                    tracing::info!(target: "ducktape::call", bitrate, ?pushed, "voice bitrate set by the send queue");
                }
                Err(error) => {
                    tracing::warn!(target: "ducktape::call", %error, "voice bitrate did not change");
                }
            }
        }
    }

    fn publish_sound(
        heard: std::sync::mpsc::Receiver<Vec<f32>>,
        mut publication: HostPublication,
        standing: Arc<Mutex<Standing>>,
        stop: Arc<AtomicBool>,
    ) {
        let mut encoder = AudioEncoder::new(VOICE_BITRATE).ok();
        let mut numbering = AudioNumbering::default();
        let mut up = false;
        while !stop.load(Ordering::Relaxed) {
            while let Some(told) = publication.heard() {
                up = matches!(told, TrackHeard::Up { .. });
                lock(&standing).track = told;
            }
            let frame = match heard.recv_timeout(MIC_WAIT) {
                Ok(frame) => frame,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            };
            let (Some(encoder), true, Ok(pcm)) = (
                &mut encoder,
                up,
                <&[f32; FRAME]>::try_from(frame.as_slice()),
            ) else {
                continue;
            };
            let body = match encoder.encode(pcm) {
                Ok(body) => body,
                Err(error) => {
                    tracing::warn!(target: "ducktape::call", %error, "a sound frame did not encode");
                    continue;
                }
            };
            let (group, object) = numbering.next();
            let pushed = publication.push(Object {
                group,
                object,
                body,
                end: false,
            });
            if matches!(pushed, Pushed::Closed) {
                break;
            }
        }
    }

    fn play_video(
        subscription: &mut crate::runtime::HostSubscription,
        feed: Arc<CameraFeed>,
        standing: Arc<Mutex<Standing>>,
        track: String,
    ) {
        let mut decoder = VideoDecoder::new().ok();
        if decoder.is_none() {
            lock(&standing).unsupported = true;
        }
        let mut shown = ducktape_av::fake::tap("video.log");
        let mut got = ducktape_av::fake::tap("recv.log");
        let mut frames = Reassembler::default();
        let mut showing = false;
        let mut received = Received::default();
        while let Some(item) = futures::executor::block_on(subscription.recv()) {
            match &item {
                Subscribed::Heard(heard) => tap(&mut got, format_args!("heard {heard:?}")),
                Subscribed::Data(Data::Object { group, body, .. }) => {
                    tap(&mut got, format_args!("object {group} {}", body.len()));
                }
                Subscribed::Data(Data::GroupEnd { group, complete }) => {
                    tap(&mut got, format_args!("end {group} {complete}"));
                }
            }
            match item {
                Subscribed::Heard(heard) => {
                    let mut word = lock(&standing);
                    if let TrackHeard::Ended { code } = &heard {
                        word.status = Status::Gone(code.clone());
                    }
                    if matches!(heard, TrackHeard::Up { .. }) {
                        frames.reset();
                        showing = false;
                        decoder = decoder.and_then(|_| VideoDecoder::new().ok());
                    }
                    word.track = heard;
                }
                Subscribed::Data(data) => {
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
                    let lost_its_place = showing && !frames.armed();
                    if lost_its_place {
                        showing = false;
                        received.rejoins += 1;
                        told(&track, "call_video_lost_place", &received);
                        subscription.rejoin();
                        continue;
                    }
                    let Some(frame) = frame else {
                        continue;
                    };
                    received.frames += 1;
                    let Some(decoder) = &mut decoder else {
                        continue;
                    };
                    match decoder.decode(&frame.data) {
                        Ok(Some(picture)) => {
                            received.decoded += 1;
                            let showing_again = !showing;
                            showing = true;
                            if showing_again {
                                told(&track, "call_video_showing", &received);
                            }
                            if shown.is_some()
                                && let Some(n) = ducktape_av::fake::read_stamp(&picture)
                            {
                                tap(&mut shown, format_args!("{n}"));
                            }
                            feed.show(picture);
                            feed.set_status(Status::Live);
                            lock(&standing).status = Status::Live;
                        }
                        Ok(None) => {}
                        Err(_) => {
                            received.undecodable += 1;
                            frames.reset();
                        }
                    }
                }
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

    fn play_audio(
        subscription: &mut crate::runtime::HostSubscription,
        voice: Option<Weak<voice::Voice>>,
        standing: Arc<Mutex<Standing>>,
    ) {
        while let Some(item) = futures::executor::block_on(subscription.recv()) {
            match item {
                Subscribed::Heard(heard) => {
                    let mut word = lock(&standing);
                    if let TrackHeard::Ended { code } = &heard {
                        word.status = Status::Gone(code.clone());
                    }
                    word.track = heard;
                }
                Subscribed::Data(Data::Object {
                    group,
                    object,
                    body,
                }) => {
                    if let Some(voice) = voice.as_ref().and_then(Weak::upgrade) {
                        voice.push(
                            group * u64::from(crate::backend::live::media::AUDIO_GROUP)
                                + u64::from(object),
                            body,
                        );
                    }
                    let mut word = lock(&standing);
                    if word.status != Status::Live {
                        word.status = Status::Live;
                    }
                }
                Subscribed::Data(Data::GroupEnd { .. }) => {}
            }
        }
    }
}
