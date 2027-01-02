//! A video file played in a gpui window: a player decodes it, plays its sound and keeps its time,
//! reading the file's bytes range by range as it needs them ([`MovieBytes`]), and the picture it
//! holds for the moment is drawn each time the window draws a frame. The player is the system's on
//! macOS, iOS and in a browser, and one of this crate's own on Linux.
use ducktape_locale::Phrase;
use std::sync::Arc;

use gpui_kit::*;

use crate::camera::{drawn, rendered};
use crate::{Playback, Status};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use apple::Player;
#[cfg(all(target_os = "linux", feature = "call"))]
mod linux;
#[cfg(all(target_os = "linux", feature = "call"))]
use linux::Player;
#[cfg(target_family = "wasm")]
mod web;
#[cfg(target_family = "wasm")]
use web::Player;
#[cfg(target_family = "wasm")]
pub use web::movies_fed_by;

/// Whether this build plays video files ([`Movie`]).
pub const PLAYS_VIDEO: bool = cfg!(any(
    target_os = "macos",
    target_os = "ios",
    all(target_os = "linux", feature = "call"),
    target_family = "wasm"
));

/// Each piece of a range a [`MovieBytes`] read hands over, in order, as it lands.
pub type MoviePiece = Box<dyn FnMut(&[u8]) + Send>;

/// How a [`MovieBytes`] read ended: every byte of its range handed over, or why not.
pub type MovieEnd = Box<dyn FnOnce(Result<(), Phrase>) + Send>;

/// A video file's bytes where they are kept, read as the player asks for them.
pub trait MovieBytes: Send + Sync + 'static {
    /// The file's length, answered once it is known.
    fn length(&self, answer: Box<dyn FnOnce(Result<u64, Phrase>) + Send>);
    /// The `len` bytes from `offset`, handed to `piece` as they land and then to `end`; dropping
    /// what it returns stops the read.
    fn read(&self, offset: u64, len: u64, piece: MoviePiece, end: MovieEnd) -> Box<dyn Send>;
}

#[cfg(any(
    target_os = "macos",
    target_os = "ios",
    all(target_os = "linux", feature = "call"),
    target_family = "wasm"
))]
fn unread(why: &Phrase) -> Phrase {
    phrase!(this_video_cant_be_played, why)
}

/// How near its end a film is taken. There is no picture at the very end, and a system's player sent
/// there may never say that it came; what is left plays, and the film ends by itself.
const SHORT_OF_ITS_END_MS: u64 = 50;

/// Where a film is and how long it is, in milliseconds. It is 0 long until its file said how long.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reached {
    pub at_ms: u64,
    pub length_ms: u64,
}

impl Reached {
    fn second(&self) -> u64 {
        self.at_ms / 1000
    }

    /// Where a film that is sent to `at_ms` is taken.
    fn taken_to(&self, at_ms: u64) -> u64 {
        match self.length_ms {
            0 => at_ms,
            length => at_ms.min(length.saturating_sub(SHORT_OF_ITS_END_MS)),
        }
    }
}

/// A film's state and position, including a pause by its device.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Watched {
    pub state: crate::State,
    pub reached: Reached,
}

/// One video file, named `name` (its kind is its extension), read from its bytes until dropped:
/// opened paused, its first picture as its poster; once played, the parts it plays. Emits
/// [`Watched`]: Starting, Live once a played picture is drawn, Gone at its end (its player let go),
/// Failed with why; played again after its end, it starts over, and sent elsewhere then
/// ([`Movie::go_to`]) it goes on from there. Dropped, its reads stop.
pub struct Movie {
    player: Option<Player>,
    shown: Option<Arc<RenderImage>>,
    fit: ObjectFit,
    paused: bool,
    is_held: bool,
    behind: bool,
    #[cfg(target_os = "ios")]
    sound: Option<Sound>,
    told: Watched,
    /// Where it was sent, until the picture there is drawn.
    sent_to: Option<u64>,
    _opening: Task<()>,
    _heard: Option<Task<()>>,
}

#[cfg(target_os = "ios")]
struct Sound {
    ready: bool,
    _listening: Task<()>,
}

impl EventEmitter<Watched> for Movie {}

impl Movie {
    pub fn new(
        bytes: Arc<dyn MovieBytes>,
        name: &str,
        paused: bool,
        fit: ObjectFit,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this: &mut Self, cx| {
            #[cfg(target_os = "ios")]
            this.silence();
            if let Some(shown) = this.shown.take() {
                cx.drop_image(shown, None);
            }
        })
        .detach();
        let (tell, mut heard) = futures_channel::mpsc::unbounded::<()>();
        let name = name.to_owned();
        let _opening = cx.spawn(async move |this, cx| {
            let opening = cx.background_spawn(async move {
                let told = Box::new(move || {
                    let _ = tell.unbounded_send(());
                });
                Player::open(bytes, &name, paused, told)
            });
            let opened = opening.await;
            let _ = this.update(cx, |movie, cx| movie.opened(opened, cx));
            while futures_lite::StreamExt::next(&mut heard).await.is_some() {
                if this.update(cx, |movie, cx| movie.heard(cx)).is_err() {
                    break;
                }
            }
        });
        Self {
            _opening,
            ..Self::unopened(paused, fit)
        }
    }

    /// A film nothing opens: none of it is read and no player runs. [`Movie::new`] starts from it, and a test of
    /// what holds films takes it as it is, since a player's own threads wake the test's scheduler whenever they like.
    pub fn unopened(paused: bool, fit: ObjectFit) -> Self {
        Self {
            player: None,
            shown: None,
            fit,
            paused,
            is_held: false,
            behind: false,
            #[cfg(target_os = "ios")]
            sound: None,
            told: Watched::default(),
            sent_to: None,
            _opening: Task::ready(()),
            _heard: None,
        }
    }

    /// Leaving the app holds the film. Coming back is not a request to play.
    pub fn set_backgrounded(&mut self, behind: bool, cx: &mut Context<Self>) {
        self.behind = behind;
        if behind {
            self.interrupt(cx);
        }
    }

    fn interrupt(&mut self, cx: &mut Context<Self>) {
        let stopped = self.stands() || self.is_over() || self.has_failed();
        if stopped {
            return;
        }
        self.is_held = true;
        self.apply(cx);
        match self.told.state.status {
            Status::Starting if self.sent_to.is_none() => self.go_to(0, cx),
            Status::Live => self.emit(self.watched(Status::Live), cx),
            _ => {}
        }
        cx.notify();
    }

    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        self.set_playback(paused, None, cx);
    }

    /// A frame may take the film to a new place and resume it in the same act.
    pub fn set_playback(&mut self, paused: bool, to: Option<u64>, cx: &mut Context<Self>) {
        if self.has_failed() {
            return;
        }
        if paused == self.paused {
            if let Some(at_ms) = to {
                self.go_to(at_ms, cx);
            }
            return;
        }
        self.paused = paused;
        self.is_held = false;
        let starts_again = !paused && self.is_over();
        if starts_again {
            self.told = Watched {
                reached: Reached {
                    at_ms: 0,
                    ..self.told.reached
                },
                ..Watched::default()
            };
        }
        let cannot_play = self.behind && !paused;
        if cannot_play {
            cx.emit(self.watched(Status::Starting));
            self.interrupt(cx);
        } else if paused {
            self.apply(cx);
        }
        if let Some(at_ms) = to {
            self.go_to(at_ms, cx);
        } else {
            if !self.stands() {
                self.apply(cx);
            }
            self.play_changed(cx);
        }
        let starting = !self.stands() && self.starting();
        if starting {
            cx.emit(self.watched(Status::Starting));
        }
    }

    fn starting(&self) -> bool {
        self.told.state.status == Status::Starting || self.waits_for_sound()
    }

    /// The state a new listener can take over without waiting for a change.
    pub fn reported(&self) -> Watched {
        match self.starting() {
            true => self.watched(Status::Starting),
            false => self.told.clone(),
        }
    }

    fn play_changed(&mut self, cx: &mut Context<Self>) {
        let live = self.told.state.status == Status::Live && !self.waits_for_sound();
        if live {
            self.tell(Status::Live, cx);
        }
        cx.notify();
    }

    /// Has it go on from there, or stand there while it is held, after its end too. One that is not open
    /// yet opens there.
    pub fn go_to(&mut self, at_ms: u64, cx: &mut Context<Self>) {
        if self.has_failed() {
            return;
        }
        self.sent_to = Some(self.reached().taken_to(at_ms));
        self.sets_out(cx);
        if self.waits_for_sound() {
            if self.is_over() {
                self.told.state.status = Status::Starting;
            }
            return;
        }
        let now = self.watched(match self.told.state.status.clone() {
            Status::Gone(_) => Status::Live,
            status => status,
        });
        if now != self.told {
            self.emit(now, cx);
        }
        cx.notify();
    }

    /// Has the player go where the film was sent.
    fn sets_out(&mut self, cx: &mut Context<Self>) {
        let (Some(player), Some(at_ms)) = (self.player.as_mut(), self.sent_to) else {
            return;
        };
        match player.go_to(at_ms) {
            Ok(()) => self.apply(cx),
            Err(why) => self.tell(Status::Failed(why), cx),
        }
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        let stands = self.stands();
        #[cfg(target_os = "ios")]
        if !stands {
            let needs_sound =
                self.player.is_some() && !self.sound.as_ref().is_some_and(|sound| sound.ready);
            if needs_sound {
                self.ask_for_sound(cx);
                return;
            }
        }
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let played = match stands {
            true => {
                player.pause();
                #[cfg(target_os = "ios")]
                {
                    self.sound = None;
                }
                Ok(())
            }
            false => player.play(),
        };
        if let Err(why) = played {
            self.tell(Status::Failed(why), cx);
        }
    }

    fn waits_for_sound(&self) -> bool {
        #[cfg(target_os = "ios")]
        return self.sound.as_ref().is_some_and(|sound| !sound.ready);
        #[cfg(not(target_os = "ios"))]
        false
    }

    #[cfg(target_os = "ios")]
    fn ask_for_sound(&mut self, cx: &mut Context<Self>) {
        if self.sound.is_some() {
            return;
        }
        let (send, mut hear) = futures_channel::mpsc::unbounded();
        let (hold, released) = futures_channel::oneshot::channel::<()>();
        cx.background_spawn(async move {
            let stopped = send.clone();
            let sound = crate::ios::sound_for_film(Arc::new(move |why| {
                let _ = stopped.unbounded_send(Err(why));
            }));
            let ready = sound.as_ref().map(|_| ()).map_err(|why| Some(why.clone()));
            if send.unbounded_send(ready).is_ok() {
                let _ = released.await;
            }
            drop(sound);
        })
        .detach();
        let listening = cx.spawn(async move |this, cx| {
            let _hold = hold;
            while let Some(word) = futures_lite::StreamExt::next(&mut hear).await {
                let stopped = word.is_err();
                let heard = this.update(cx, |movie, cx| match word {
                    Ok(()) => {
                        let Some(sound) = &mut movie.sound else {
                            return;
                        };
                        sound.ready = true;
                        movie.apply(cx);
                        movie.play_changed(cx);
                    }
                    Err(None) => movie.interrupt(cx),
                    Err(Some(why)) => movie.tell(Status::Failed(why), cx),
                });
                let over = stopped || heard.is_err();
                if over {
                    break;
                }
            }
        });
        self.sound = Some(Sound {
            ready: false,
            _listening: listening,
        });
    }

    #[cfg(target_os = "ios")]
    fn silence(&mut self) {
        if let Some(player) = self.player.as_mut() {
            player.pause();
        }
        self.sound = None;
    }

    pub fn set_fit(&mut self, fit: ObjectFit, cx: &mut Context<Self>) {
        if std::mem::discriminant(&self.fit) != std::mem::discriminant(&fit) {
            self.fit = fit;
            cx.notify();
        }
    }

    /// Where it is now. Where it was sent counts from the moment it was.
    pub fn reached(&self) -> Reached {
        self.reached_as(&self.told.state.status)
    }

    fn reached_as(&self, status: &Status) -> Reached {
        let now = self.player.as_ref().map(Player::reached);
        let now = now.unwrap_or_default();
        // a player let go at its end knows of no film any more
        let length_ms = now.length_ms.max(self.told.reached.length_ms);
        let at_ms = match status {
            Status::Gone(_) => length_ms,
            _ => self.sent_to.unwrap_or(now.at_ms).min(length_ms),
        };
        Reached { at_ms, length_ms }
    }

    fn opened(&mut self, opened: Result<Player, Phrase>, cx: &mut Context<Self>) {
        match opened {
            Ok(player) => {
                self.player = Some(player);
                match self.sent_to {
                    Some(_) => self.sets_out(cx),
                    None => self.apply(cx),
                }
                cx.notify();
            }
            Err(why) => self.tell(Status::Failed(why), cx),
        }
    }

    fn heard(&mut self, cx: &mut Context<Self>) {
        if self.has_failed() {
            return;
        }
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let unplayed = player.goes_on().err();
        let over = match unplayed.or_else(|| player.failure()) {
            Some(why) => Some(Status::Failed(why)),
            None if player.ended() => {
                player.finish();
                self.sent_to = None;
                Some(Status::Gone(Phrase::default()))
            }
            #[cfg(target_family = "wasm")]
            None if player.was_stopped() => return self.interrupt(cx),
            None => None,
        };
        if let Some(status) = over {
            self.tell(status, cx);
        }
        cx.notify();
    }

    fn stands(&self) -> bool {
        self.paused || self.is_held
    }

    fn watched(&self, status: Status) -> Watched {
        let plays = status == Status::Live && !self.stands();
        Watched {
            reached: self.reached_as(&status),
            state: crate::State {
                status,
                playback: match plays {
                    true => Playback::Playing,
                    false => Playback::Idle,
                },
                ..Default::default()
            },
        }
    }

    fn tell(&mut self, status: Status, cx: &mut Context<Self>) {
        #[cfg(target_os = "ios")]
        if matches!(status, Status::Gone(_) | Status::Failed(_)) {
            self.silence();
        }
        let now = self.watched(status);
        let (told, reached) = (&self.told, now.reached);
        let same_length = reached.length_ms == told.reached.length_ms;
        let same_second = reached.second() == told.reached.second();
        let is_told = now.state == told.state && same_length && same_second;
        if !is_told {
            self.emit(now, cx);
        }
    }

    fn emit(&mut self, now: Watched, cx: &mut Context<Self>) {
        self.told = now.clone();
        cx.emit(now);
        cx.notify();
    }

    fn is_over(&self) -> bool {
        matches!(self.told.state.status, Status::Gone(_))
    }

    fn has_failed(&self) -> bool {
        matches!(self.told.state.status, Status::Failed(_))
    }

    fn is_open(&self) -> bool {
        self.player.is_some() && !self.is_over() && !self.has_failed()
    }

    /// Whether it goes on by itself now.
    pub fn runs(&self) -> bool {
        self.is_open() && !self.stands() && !self.waits_for_sound()
    }

    /// Whether another picture is to come.
    fn changes(&self) -> bool {
        self.is_open() && !self.waits_for_sound() && (!self.stands() || self.sent_to.is_some())
    }
}

impl Render for Movie {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failure = (self.player.as_ref())
            .filter(|_| self.changes())
            .and_then(Player::failure);
        if let Some(why) = failure {
            self.tell(Status::Failed(why), cx);
        } else if self.changes() {
            window.request_animation_frame();
            let fresh = self.player.as_ref().and_then(Player::picture);
            // a film sent where it stands already has no other picture to give
            let is_there = self.player.as_ref().is_some_and(Player::is_there);
            self.sent_to = self.sent_to.filter(|_| !is_there);
            if let Some(image) = fresh.and_then(rendered) {
                if let Some(old) = self.shown.replace(image) {
                    let _ = window.drop_image(old);
                }
                self.tell(Status::Live, cx);
            }
        } else if self.shown.is_none() {
            let poster = self.player.as_ref().and_then(Player::poster);
            self.shown = poster.and_then(rendered);
        }
        drawn(self.shown.clone(), &self.fit)
    }
}

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    all(target_os = "linux", feature = "call"),
    target_family = "wasm"
)))]
struct Player;

#[cfg(not(any(
    target_os = "macos",
    target_os = "ios",
    all(target_os = "linux", feature = "call"),
    target_family = "wasm"
)))]
impl Player {
    fn open(
        _: Arc<dyn MovieBytes>,
        _: &str,
        _: bool,
        _: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self, Phrase> {
        Err(phrase!(this_device_plays_no_videos))
    }
    fn play(&mut self) -> Result<(), Phrase> {
        Ok(())
    }
    fn finish(&mut self) {}
    fn pause(&self) {}
    fn go_to(&mut self, _: u64) -> Result<(), Phrase> {
        Ok(())
    }
    fn goes_on(&mut self) -> Result<(), Phrase> {
        Ok(())
    }
    fn is_there(&self) -> bool {
        true
    }
    fn reached(&self) -> Reached {
        Reached::default()
    }
    fn poster(&self) -> Option<crate::backend::Picture> {
        None
    }
    fn picture(&self) -> Option<crate::backend::Picture> {
        None
    }
    fn failure(&self) -> Option<Phrase> {
        None
    }
    fn ended(&self) -> bool {
        false
    }
}
