//! A video file played in a gpui window: a player decodes it, plays its sound and keeps its time,
//! reading the file's bytes range by range as it needs them ([`MovieBytes`]), and the picture it
//! holds for the moment is drawn each time the window draws a frame. The player is the system's on
//! macOS, iOS and in a browser, and one of this crate's own on Linux.
use ducktape_locale::Phrase;
use std::sync::Arc;

use gpui_kit::*;

use crate::Status;
use crate::camera::{drawn, rendered};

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
    Phrase::each(|t| {
        let why = why.of(t);
        t.says(
            format!("This video can't be played: {why}"),
            format!("이 동영상을 재생할 수 없습니다: {why}"),
        )
    })
}

/// One video file, named `name` (its kind is its extension), read from its bytes until dropped:
/// opened paused, its first picture as its poster; once played, the parts it plays. Emits its
/// [`crate::State`]: Starting, Live once a played picture is drawn, Gone at its end (its player
/// let go), Failed with why; played again after its end, it starts over. Dropped, its reads stop.
pub struct Movie {
    player: Option<Player>,
    shown: Option<Arc<RenderImage>>,
    fit: ObjectFit,
    paused: bool,
    told: crate::State,
    _opening: Task<()>,
    _heard: Option<Task<()>>,
}

impl EventEmitter<crate::State> for Movie {}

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
            told: crate::State::default(),
            _opening,
            _heard: None,
        }
    }

    pub fn set_paused(&mut self, paused: bool, cx: &mut Context<Self>) {
        if paused == self.paused {
            return;
        }
        self.paused = paused;
        if !paused && matches!(self.told.status, Status::Gone(_)) {
            self.told = crate::State::default();
        }
        self.apply(cx);
        cx.notify();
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

    /// The state as last emitted.
    pub fn state(&self) -> &crate::State {
        &self.told
    }

    fn opened(&mut self, opened: Result<Player, Phrase>, cx: &mut Context<Self>) {
        match opened {
            Ok(player) => {
                self.player = Some(player);
                self.apply(cx);
                cx.notify();
            }
            Err(why) => self.tell(Status::Failed(why), cx),
        }
    }

    fn heard(&mut self, cx: &mut Context<Self>) {
        let Some(player) = self.player.as_mut() else {
            return;
        };
        let over = match player.failure() {
            Some(why) => Some(Status::Failed(why)),
            None if player.ended() => {
                player.finish();
                Some(Status::Gone(Phrase::default()))
            }
            None => None,
        };
        if let Some(status) = over {
            self.tell(status, cx);
        }
        cx.notify();
    }

    fn tell(&mut self, status: Status, cx: &mut Context<Self>) {
        let state = crate::State {
            status,
            ..Default::default()
        };
        if state != self.told {
            self.told = state.clone();
            cx.emit(state);
            cx.notify();
        }
    }

    fn running(&self) -> bool {
        let over = matches!(self.told.status, Status::Gone(_) | Status::Failed(_));
        let opened = self.player.is_some();
        opened && !self.paused && !over
    }
}

impl Render for Movie {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failure = (self.player.as_ref())
            .filter(|_| self.running())
            .and_then(Player::failure);
        if let Some(why) = failure {
            self.tell(Status::Failed(why), cx);
        } else if self.running() {
            window.request_animation_frame();
            let fresh = self.player.as_ref().and_then(Player::picture);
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
        Err(ducktape_locale::phrase(
            "This device plays no videos here yet.",
            "이 기기에서는 아직 여기서 동영상을 재생할 수 없습니다.",
        ))
    }
    fn play(&mut self) -> Result<(), Phrase> {
        Ok(())
    }
    fn finish(&mut self) {}
    fn pause(&self) {}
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
