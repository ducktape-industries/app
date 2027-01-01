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

/// What a [`Movie`] emits: as its state changes, at each second of the film, and as it is held or
/// sent elsewhere. While it is Live its playback says whether it plays or is held.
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
    told: Watched,
    /// Where it was sent, until the picture there is drawn.
    sent_to: Option<u64>,
    _opening: Task<()>,
    _heard: Option<Task<()>>,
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
            player: None,
            shown: None,
            fit,
            paused,
            told: Watched::default(),
            sent_to: None,
            _opening,
            _heard: None,
        }
    }

    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if paused == self.paused {
            return;
        }
        self.paused = paused;
        if !paused && self.is_over() {
            self.told = Watched {
                reached: Reached {
                    at_ms: 0,
                    ..self.told.reached
                },
                ..Watched::default()
            };
        }
        self.apply(cx);
        if self.told.state.status == Status::Live {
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
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let played = match self.paused {
            true => {
                player.pause();
                Ok(())
            }
            false => player.play(),
        };
        if let Err(why) = played {
            self.tell(Status::Failed(why), cx);
        }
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
            None => None,
        };
        if let Some(status) = over {
            self.tell(status, cx);
        }
        cx.notify();
    }

    fn watched(&self, status: Status) -> Watched {
        let plays = status == Status::Live && !self.paused;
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
        self.is_open() && !self.paused
    }

    /// Whether another picture is to come.
    fn changes(&self) -> bool {
        self.runs() || (self.is_open() && self.sent_to.is_some())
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
