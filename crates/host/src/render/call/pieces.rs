//! The call pieces a tree places: each a device or a live track of its own, run by `system`, whose
//! news comes back here in order and is told to the view at once. Voice of every piece goes through
//! the app's one voice I/O (`ducktape_av::voice`).
use futures::channel::{mpsc, oneshot};
use futures::{FutureExt as _, Stream, StreamExt as _};
use gpui_kit::{EntityId, Task};

use ducktape_av::choice::Named;
use ducktape_av::voice::{self, Captured, Played};
use ducktape_av::{Loudness, MicFeed, SOUND_FRAME, Status};
use ducktape_locale::{Phrase, Tongue};
use view_wire::methods::LiveTrack;

use super::super::placed::{Opens, Placed};
use super::super::*;
use super::system::{self, VoiceOut};
use crate::backend::live::media::{Ladder, PictureKind, VIDEO_PRIORITY, VOICE_PRIORITY};
use crate::backend::live::{Data, Mode, Start};
use crate::runtime::{
    HostLive, HostPublication, HostSubscription, Subscribed, TrackHeard, wire_line,
};

#[path = "voices.rs"]
mod voices;

pub(super) const VOICE_BITRATE: u32 = 32_000;
const LESS_PICTURE: Phrase = crate::sentences::sending_less_picture;
const NO_NETWORK: Phrase = crate::sentences::this_window_is_on_no;
pub(super) const PICTURE: Phrase = crate::sentences::picture;
const VOICE: Phrase = crate::sentences::voice;
const SOUND: Phrase = crate::sentences::sound;

pub(super) fn unsent(sends: &Phrase, why: &str) -> Phrase {
    phrase!(no_sends_sent_why, sends, why)
}

pub(super) fn no_picture_shown(why: &str) -> Phrase {
    phrase!(no_picture_shown_why, why)
}

pub(super) fn a_newer_app_sent_it() -> Phrase {
    phrase!(no_picture_shown_newer_app)
}

/// What a running piece says of itself.
pub(super) enum News {
    Track(TrackHeard),
    /// the track of a shared screen's sound
    Sound(TrackHeard),
    Status(Status),
    Detail(Phrase),
    /// this build cannot play it: why, in a line
    Unsupported(Phrase),
    /// what the device makes cannot be sent: why, in a line
    Unsent(Phrase),
    Speaker(voice::Speaker),
    Speaking(bool),
    Picture(Option<[u32; 2]>),
}

/// What a running piece tells its news by.
#[derive(Clone)]
pub(super) struct Teller {
    piece: u64,
    tell: mpsc::UnboundedSender<(u64, News)>,
}

impl Teller {
    pub(super) fn say(&self, news: News) {
        let _ = self.tell.unbounded_send((self.piece, news));
    }

    pub(super) fn say_ladder(&self, ladder: &Ladder) {
        self.say(News::Detail(match ladder.lowered() {
            true => LESS_PICTURE,
            false => Phrase::default(),
        }));
    }
}

#[derive(Clone, Default, PartialEq)]
struct Standing {
    status: Status,
    track: wire::TrackState,
    sound: wire::TrackState,
    detail: Phrase,
    unsupported: Option<Phrase>,
    unsent: Option<Phrase>,
    speaker: voice::Speaker,
    speaking: bool,
    picture: Option<[u32; 2]>,
}

impl Standing {
    fn heard(&mut self, news: News) {
        match news {
            News::Track(track) => {
                match &track {
                    TrackHeard::Ended { code } => {
                        self.status = Status::Gone(Phrase::as_is(code.clone()));
                    }
                    _ if matches!(self.status, Status::Gone(_)) => self.status = Status::Starting,
                    _ => {}
                }
                self.track = track;
            }
            News::Sound(sound) => self.sound = sound,
            News::Status(status) => self.status = status,
            News::Detail(detail) => self.detail = detail,
            News::Unsupported(why) => self.unsupported = Some(why),
            News::Unsent(why) => self.unsent = Some(why),
            News::Speaker(speaker) => self.speaker = speaker,
            News::Speaking(speaking) => self.speaking = speaking,
            News::Picture(picture) => self.picture = picture,
        }
    }

    fn adorn(&self, state: &mut wire::MediaState, t: Tongue) {
        state.audio = self.sound.clone();
        state.track = self.track.clone();
        if !self.detail.is_empty() {
            state.detail = self.detail.said(t).to_string();
        }
        if let Some(why) = &self.unsupported {
            state.status = wire::MediaStatus::Unsupported;
            state.detail = why.said(t).to_string();
        }
        if let Some(why) = &self.unsent {
            state.status = wire::MediaStatus::Failed;
            state.detail = why.said(t).to_string();
        }
    }

    fn played(&self, t: Tongue) -> wire::MediaState {
        let device = ducktape_av::State {
            status: self.status.clone(),
            picture: self.picture,
            ..Default::default()
        };
        let mut state = av::told(&device, ducktape_av::Kind::Camera, t);
        self.adorn(&mut state, t);
        state.speaker_problem = wire_line(&self.speaker.problem().said(t));
        let sounds = state.status == wire::MediaStatus::Live && self.speaker.status == Status::Live;
        state.speaking = self.speaking && sounds;
        state
    }
}

/// Ends what it runs when dropped.
struct Running {
    _held: oneshot::Sender<()>,
}

/// Where what a [`Running`] runs hears its end. `select!` passes over a oneshot whose sender was dropped, as over one
/// that answered already, so the receiver itself never stands in one.
pub(super) struct Ended(oneshot::Receiver<()>);

fn running() -> (Running, Ended) {
    let (held, ended) = oneshot::channel();
    (Running { _held: held }, Ended(ended))
}

impl Ended {
    async fn comes(&mut self) {
        let _ = (&mut self.0).await;
    }
}

#[derive(Default)]
pub(in crate::render) struct Calls {
    publishers: HashMap<AuthoredPath, Publisher>,
    remotes: HashMap<AuthoredPath, Remote>,
    rooms: HashMap<AuthoredPath, voices::Room>,
    unplaced: Vec<Remote>,
    named: Named,
    tell: Option<mpsc::UnboundedSender<(u64, News)>>,
    pieces: u64,
    _told: Option<Task<()>>,
}

struct Publisher {
    piece: u64,
    track: LiveTrack,
    entity: EntityId,
    standing: Standing,
    voice: Option<Sending>,
    sound: Option<(LiveTrack, Running)>,
    _running: Running,
}

/// A publishing microphone: its hold on the voice I/O, and what its task is asked.
struct Sending {
    io: voice::Held,
    muted: bool,
    ask: mpsc::UnboundedSender<Mic>,
}

struct Remote {
    piece: u64,
    track: LiveTrack,
    plays: Plays,
    standing: Standing,
    told: Option<wire::MediaState>,
    on_state: Option<u32>,
    has_moved: bool,
    stopper: Option<rt::task::Stopper>,
}

impl Remote {
    fn speaks(&self) -> bool {
        self.told.as_ref().is_some_and(|told| told.speaking)
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        if let Some(stopper) = self.stopper.take() {
            stopper.abort();
        }
    }
}

enum Plays {
    Video(Entity<ducktape_av::Camera>),
    Audio(voice::Held, Arc<Loudness>),
    Nothing,
}

enum Mic {
    Frame(Box<[f32; SOUND_FRAME]>, f32),
    Status(Status, Phrase),
    Muted(bool),
}

impl Calls {
    pub(in crate::render) fn retain(&mut self, placed: &Placed) {
        self.publishers
            .retain(|path, _| placed.has(path, &Opens::Device));
        self.remotes
            .retain(|path, _| placed.has(path, &Opens::Remote));
        self.rooms.retain(|path, _| placed.has(path, &Opens::Room));
        self.forget_the_devices_of_a_call_over();
    }

    pub(in crate::render) fn carries_what_is_sent(
        &mut self,
        from: &AuthoredPath,
        to: &AuthoredPath,
    ) {
        if let Some(publisher) = self.publishers.remove(from) {
            self.publishers.insert(to.clone(), publisher);
        }
    }

    pub(in crate::render) fn carries_who_is_heard(
        &mut self,
        from: &AuthoredPath,
        to: &AuthoredPath,
    ) {
        if let Some(mut remote) = self.remotes.remove(from) {
            remote.has_moved = true;
            self.remotes.insert(to.clone(), remote);
        }
    }

    pub(in crate::render) fn carries_a_room(&mut self, from: &AuthoredPath, to: &AuthoredPath) {
        if let Some(room) = self.rooms.remove(from) {
            self.rooms.insert(to.clone(), room);
        }
    }

    pub(in crate::render) fn release(&mut self) {
        self.publishers.clear();
        self.remotes.clear();
        self.rooms.clear();
        self.unplaced.clear();
        self.forget_the_devices_of_a_call_over();
    }

    #[cfg(test)]
    pub(in crate::render) fn opened(&self) -> usize {
        self.publishers.len() + self.remotes.len() + self.rooms.len() + self.unplaced.len()
    }

    pub(in crate::render) fn adorn(
        &self,
        path: &AuthoredPath,
        state: &mut wire::MediaState,
        t: Tongue,
    ) {
        if let Some(publisher) = self.publishers.get(path) {
            publisher.standing.adorn(state, t);
        }
    }

    fn forget_the_devices_of_a_call_over(&mut self) {
        let speaks = self.publishers.values().any(|held| held.voice.is_some());
        let hears = (self.remotes.values()).any(|held| matches!(held.plays, Plays::Audio(..)));
        let call_over = !speaks && !hears && self.rooms.is_empty();
        if call_over {
            self.named = Named::default();
        }
    }

    pub(in crate::render) fn unpublish(&mut self, path: &AuthoredPath) {
        if self.publishers.remove(path).is_some() {
            self.forget_the_devices_of_a_call_over();
        }
    }

    fn teller(&mut self, cx: &mut Context<ViewTree>) -> Teller {
        self.pieces += 1;
        let tell = self.tell.get_or_insert_with(|| {
            let (tell, mut told) = mpsc::unbounded();
            self._told = Some(cx.spawn(async move |tree, cx| {
                while let Some((piece, news)) = told.next().await {
                    let heard = tree.update(cx, |tree, cx| tree.call_told(piece, news, cx));
                    if heard.is_err() {
                        break;
                    }
                }
            }));
            tell
        });
        Teller {
            piece: self.pieces,
            tell: tell.clone(),
        }
    }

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
            return self.unpublish(path);
        };
        let entity = camera.entity_id();
        if self
            .publishers
            .get(path)
            .is_some_and(|held| held.is(track, entity))
        {
            return;
        }
        self.unpublish(path);
        let teller = self.teller(cx);
        let (running, ended) = running();
        let pictures = system::Pictures {
            feed: camera.read(cx).feed().clone(),
            publication: live.publish(track, Mode::Stream, VIDEO_PRIORITY),
            teller: teller.clone(),
            kind,
        };
        let name = track.name.to_string();
        system::run("call-camera", &teller, move || pictures.sent(name, ended));
        let publisher = Publisher::new(teller.piece, track, entity, None, running);
        self.publishers.insert(path.clone(), publisher);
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
        if publisher.sound.as_ref().map(|(track, _)| track) == audio {
            return;
        }
        publisher.sound = None;
        publisher.standing.sound = Default::default();
        let piece = publisher.piece;
        let Some((audio, live)) = audio.zip(live) else {
            return;
        };
        let teller = Teller {
            piece,
            ..self.teller(cx)
        };
        let (running, ended) = running();
        let heard = screen.read(cx).feed().sound.hear();
        let publication = live.publish(audio, Mode::Datagram, VOICE_PRIORITY);
        let says = teller.clone();
        system::run("call-sound", &teller, move || {
            sound_sent(heard, publication, says, ended)
        });
        if let Some(publisher) = self.publishers.get_mut(path) {
            publisher.sound = Some((audio.clone(), running));
        }
    }

    pub(in crate::render) fn microphone(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        meter: &Entity<ducktape_av::Meter>,
        muted: bool,
        live: Option<&HostLive>,
        cx: &mut Context<ViewTree>,
    ) {
        let wire::Node::Microphone {
            device,
            output,
            publish,
            ..
        } = node
        else {
            unreachable!()
        };
        let Some((track, live)) = publish.as_ref().zip(live) else {
            return self.unpublish(path);
        };
        let entity = meter.entity_id();
        let speaks_here = self
            .publishers
            .get_mut(path)
            .filter(|held| held.voice.is_some());
        let pick = match speaks_here {
            Some(held) => {
                let pick = self.named.moved(device, output);
                if let (true, Some(voice)) = (held.is(track, entity), &mut held.voice) {
                    voice.io.pick(pick);
                    voice.mute(muted);
                    return;
                }
                pick
            }
            None => self.named.opened(device, output),
        };
        let io = voice::hold(pick);
        let teller = self.teller(cx);
        let (running, ended) = running();
        let (ask, asked) = mpsc::unbounded();
        let microphone = Microphone {
            io: io.clone(),
            feed: meter.read(cx).feed().clone(),
            publication: live.publish(track, Mode::Datagram, VOICE_PRIORITY),
            teller: teller.clone(),
            muted,
            tell: ask.clone(),
        };
        system::run("call-microphone", &teller, move || {
            microphone.sent(asked, ended)
        });
        let sending = Sending { io, muted, ask };
        let publisher = Publisher::new(teller.piece, track, entity, Some(sending), running);
        self.publishers.insert(path.clone(), publisher);
    }
}

impl Publisher {
    fn new(
        piece: u64,
        track: &LiveTrack,
        entity: EntityId,
        voice: Option<Sending>,
        running: Running,
    ) -> Self {
        Self {
            piece,
            track: track.clone(),
            entity,
            standing: Standing::default(),
            voice,
            sound: None,
            _running: running,
        }
    }

    fn is(&self, track: &LiveTrack, entity: EntityId) -> bool {
        self.track == *track && self.entity == entity
    }
}

impl ViewTree {
    pub(in crate::render) fn voice(&self, track: &LiveTrack, cx: &App) -> Option<moving::Voice> {
        let loudness = self.loudness(track, cx)?;
        Some(std::rc::Rc::new(move || loudness.of_speech()))
    }

    fn loudness(&self, track: &LiveTrack, cx: &App) -> Option<Arc<Loudness>> {
        for held in self.calls.remotes.values() {
            if let Plays::Audio(_, loudness) = &held.plays
                && held.track == *track
            {
                return held.speaks().then(|| loudness.clone());
            }
        }
        let mut publishers = self.calls.publishers.iter();
        let (path, _) = publishers.find(|(_, held)| held.track == *track)?;
        let meter = self.media.meter(path)?.read(cx);
        meter.state().speaking.then(|| meter.loudness().clone())
    }
}

impl Sending {
    fn mute(&mut self, muted: bool) {
        if self.muted != muted {
            self.muted = muted;
            let _ = self.ask.unbounded_send(Mic::Muted(muted));
        }
    }
}

impl ViewTree {
    pub(in crate::render) fn drawn_remote(
        &self,
        node: &wire::Node,
    ) -> Option<Entity<ducktape_av::Camera>> {
        if !self.places(node) {
            return None;
        }
        match &self.calls.remotes.get(&self.authored_path)?.plays {
            Plays::Video(picture) => Some(picture.clone()),
            Plays::Audio(..) | Plays::Nothing => None,
        }
    }

    pub(in crate::render) fn run_remote(
        &mut self,
        path: &AuthoredPath,
        node: &wire::Node,
        cx: &mut Context<Self>,
    ) -> bool {
        let wire::Node::Remote {
            track,
            media,
            on_state,
            ..
        } = node
        else {
            unreachable!()
        };
        let on_a_network = self.supplies.live.is_some();
        let opens = self.calls.remotes.get(path).is_none_or(|held| {
            let serves = match (&held.plays, media) {
                (Plays::Video(..), wire::RemoteMedia::Video { .. })
                | (Plays::Audio(..), wire::RemoteMedia::Audio { .. }) => true,
                (Plays::Nothing, _) => !on_a_network,
                _ => false,
            };
            held.track != *track || !serves
        });
        if opens {
            let heard = match media {
                wire::RemoteMedia::Audio { .. } => self.calls.hands_over(track),
                wire::RemoteMedia::Video { .. } => None,
            };
            let remote = heard.unwrap_or_else(|| self.opened_remote(track, media, cx));
            self.calls.remotes.insert(path.clone(), remote);
        }
        let remote = self.calls.remotes.get_mut(path).expect("made above");
        remote.on_state = *on_state;
        let told = std::mem::take(&mut remote.has_moved).then(|| remote.told.clone());
        if let Some((handler, state)) = remote.on_state.zip(told.flatten()) {
            cx.emit(wire::Event::Media { handler, state });
        }
        match (&remote.plays, media) {
            (Plays::Video(camera), wire::RemoteMedia::Video { object_fit }) => {
                let fit = pictures::primitive_object_fit(*object_fit);
                camera.update(cx, |camera, cx| camera.set_fit(fit, cx));
            }
            (Plays::Audio(io, _), wire::RemoteMedia::Audio { output }) => {
                io.pick(self.calls.named.moved_output(output));
            }
            _ => {}
        }
        opens
    }

    fn opened_remote(
        &mut self,
        track: &LiveTrack,
        media: &wire::RemoteMedia,
        cx: &mut Context<Self>,
    ) -> Remote {
        let teller = self.calls.teller(cx);
        let mut remote = Remote {
            piece: teller.piece,
            track: track.clone(),
            plays: Plays::Nothing,
            standing: Standing::default(),
            told: None,
            on_state: None,
            has_moved: false,
            stopper: None,
        };
        teller.say(News::Status(Status::Starting));
        let Some(live) = &self.supplies.live else {
            teller.say(News::Status(Status::Failed(NO_NETWORK)));
            return remote;
        };
        let says = teller.clone();
        match media {
            wire::RemoteMedia::Video { object_fit } => {
                let subscription = live.subscribe(track, Start::Latest);
                remote.stopper = Some(subscription.stopper());
                let fit = pictures::primitive_object_fit(*object_fit);
                let mut feed = None;
                let camera = cx.new(|cx| {
                    let (camera, fed) = ducktape_av::Camera::remote(fit, cx);
                    feed = Some(fed);
                    camera
                });
                let feed = feed.expect("made above");
                let piece = teller.piece;
                cx.subscribe(&camera, move |tree, _, state, cx| {
                    let state: &ducktape_av::State = state;
                    tree.call_told(piece, News::Picture(state.picture), cx)
                })
                .detach();
                remote.plays = Plays::Video(camera);
                let name = track.name.to_string();
                system::run("call-video", &teller, move || {
                    system::pictures_played(subscription, feed, says, name)
                });
            }
            wire::RemoteMedia::Audio { output } => {
                let io = voice::hold(self.calls.named.opened_output(output));
                let heard = teller.clone();
                let voice = io.voice(move |played| {
                    heard.say(match played {
                        Played::Speaking(speaking) => News::Speaking(speaking),
                        Played::Speaker(speaker) => News::Speaker(speaker),
                        Played::Undecoded(why) => News::Unsupported(no_voice_played(&why)),
                    });
                });
                match voice {
                    Ok(voice) => {
                        remote.plays = Plays::Audio(io, voice.loudness().clone());
                        let subscription = live.subscribe(track, Start::Next);
                        remote.stopper = Some(subscription.stopper());
                        system::run("call-audio", &teller, move || {
                            voice_played(subscription, voice, says)
                        });
                    }
                    Err(why) => {
                        remote.plays = Plays::Audio(io, Arc::default());
                        teller.say(News::Unsupported(no_voice_played(&why)));
                    }
                }
            }
        }
        remote
    }

    fn call_told(&mut self, piece: u64, news: News, cx: &mut Context<Self>) {
        let publisher = self
            .calls
            .publishers
            .iter_mut()
            .find(|(_, held)| held.piece == piece);
        if let Some((path, publisher)) = publisher {
            let before = publisher.standing.clone();
            publisher.standing.heard(news);
            if publisher.standing == before {
                return;
            }
            if let Some((handler, mut state)) = self.media.last_told(path) {
                publisher.standing.adorn(&mut state, Tongue::of(cx));
                cx.emit(wire::Event::Media { handler, state });
            }
            return;
        }
        let placed = self.calls.remotes.values_mut();
        let mut remotes = placed.chain(&mut self.calls.unplaced);
        let Some(remote) = remotes.find(|held| held.piece == piece) else {
            return;
        };
        remote.standing.heard(news);
        let state = remote.standing.played(Tongue::of(cx));
        if remote.told.as_ref() == Some(&state) {
            return;
        }
        let spoke = remote.speaks();
        remote.told = Some(state.clone());
        let turned = spoke != remote.speaks();
        if let Some(handler) = remote.on_state {
            cx.emit(wire::Event::Media { handler, state });
        }
        if turned {
            self.touch_voices(cx);
        }
    }
}

fn no_voice_played(why: &str) -> Phrase {
    phrase!(no_voice_played_why, why)
}

/// What woke a task that publishes.
pub(super) enum Woke<T> {
    /// The node said something of the track.
    Heard(TrackHeard),
    Asked(T),
    /// The piece let the publication go, or what it sends ended.
    Ended,
}

pub(super) async fn woke<T>(
    ended: &mut Ended,
    publication: &mut HostPublication,
    asked: &mut (impl Stream<Item = T> + Unpin),
) -> Woke<T> {
    let ended = ended.comes().fuse();
    let heard = publication.next_heard().fuse();
    let mut asked = asked.next().fuse();
    futures::pin_mut!(ended, heard);
    futures::select_biased! {
        () = ended => Woke::Ended,
        heard = heard => heard.map_or(Woke::Ended, Woke::Heard),
        asked = asked => asked.map_or(Woke::Ended, Woke::Asked),
    }
}

fn voice_out(publication: &HostPublication, teller: &Teller, sends: Phrase) -> Option<VoiceOut> {
    VoiceOut::new(publication.objects(), teller, sends.clone())
        .map_err(|why| teller.say(News::Unsent(unsent(&sends, &why))))
        .ok()
}

struct Microphone {
    io: voice::Held,
    feed: Arc<MicFeed>,
    publication: HostPublication,
    teller: Teller,
    muted: bool,
    tell: mpsc::UnboundedSender<Mic>,
}

impl Microphone {
    fn captures(&self) -> voice::Capture {
        let tell = self.tell.clone();
        self.io.capture(move |heard| {
            let _ = tell.unbounded_send(match heard {
                Captured::Frame(frame, level) => Mic::Frame(Box::new(*frame), level),
                Captured::Status(status, name) => Mic::Status(status, name),
            });
        })
    }

    async fn sent(mut self, mut asked: mpsc::UnboundedReceiver<Mic>, mut ended: Ended) {
        let mut out = voice_out(&self.publication, &self.teller, VOICE);
        self.feed.set_muted(self.muted);
        let mut capture = (!self.muted).then(|| self.captures());
        let mut up = false;
        loop {
            match woke(&mut ended, &mut self.publication, &mut asked).await {
                Woke::Ended => break,
                Woke::Heard(heard) => {
                    up = matches!(heard, TrackHeard::Up { .. });
                    self.teller.say(News::Track(heard));
                }
                Woke::Asked(Mic::Muted(true)) => {
                    capture = None;
                    self.feed.set_muted(true);
                    self.feed.set_status(Status::Starting, Phrase::default());
                }
                Woke::Asked(Mic::Muted(false)) => {
                    self.feed.set_muted(false);
                    capture.get_or_insert_with(|| self.captures());
                }
                Woke::Asked(_) if capture.is_none() => {}
                Woke::Asked(Mic::Status(status, name)) => self.feed.set_status(status, name),
                Woke::Asked(Mic::Frame(frame, level)) => {
                    self.feed.set_level(level);
                    if let (true, Some(out)) = (up, &mut out) {
                        out.send(&frame);
                    }
                }
            }
        }
    }
}

async fn sound_sent(
    mut heard: mpsc::Receiver<Vec<f32>>,
    mut publication: HostPublication,
    teller: Teller,
    mut ended: Ended,
) {
    let mut out = voice_out(&publication, &teller, SOUND);
    let mut up = false;
    loop {
        match woke(&mut ended, &mut publication, &mut heard).await {
            Woke::Ended => break,
            Woke::Heard(heard) => {
                up = matches!(heard, TrackHeard::Up { .. });
                teller.say(News::Sound(heard));
            }
            Woke::Asked(frame) => {
                let whole = <&[f32; SOUND_FRAME]>::try_from(frame.as_slice());
                if let (true, Some(out), Ok(frame)) = (up, &mut out, whole) {
                    out.send(frame);
                }
            }
        }
    }
}

async fn voice_played(mut subscription: HostSubscription, voice: voice::Voice, teller: Teller) {
    let mut live = false;
    while let Some(item) = subscription.recv().await {
        match item {
            Subscribed::Heard(heard) => {
                live &= !matches!(heard, TrackHeard::Ended { .. });
                teller.say(News::Track(heard));
            }
            Subscribed::Data(Data::Object {
                group,
                object,
                body,
            }) => {
                let at = group * u64::from(wire::track::VOICE_PACKETS_A_GROUP) + u64::from(object);
                voice.push(at, body);
                if !live {
                    live = true;
                    teller.say(News::Status(Status::Live));
                }
            }
            Subscribed::Data(Data::GroupEnd { .. }) => {}
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
