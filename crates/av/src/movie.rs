//! A video file played in a gpui window: the system's player decodes it, plays its sound and keeps
//! its time, and the picture it holds for the moment is drawn each time the window draws a frame.
use std::sync::Arc;

use gpui_kit::*;

use crate::Status;
use crate::camera::{drawn, rendered};

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use apple::Player;

/// Whether this build plays video files ([`Movie`]).
pub const PLAYS_VIDEO: bool = cfg!(any(target_os = "macos", target_os = "ios"));

/// One video file, played from when its file is in place until dropped. Emits its [`crate::State`]:
/// Starting, Live once a picture is drawn, Gone at its end, Failed with why.
pub struct Movie {
    player: Option<Player>,
    _file: Option<Box<dyn AsRef<std::path::Path> + Send>>,
    shown: Option<Arc<RenderImage>>,
    fit: ObjectFit,
    paused: bool,
    told: crate::State,
    _opening: Task<()>,
    _heard: Option<Task<()>>,
}

impl EventEmitter<crate::State> for Movie {}

impl Movie {
    pub fn new<File: AsRef<std::path::Path> + Send + 'static>(
        file: impl std::future::Future<Output = Result<File, String>> + Send + 'static,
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
        let _opening = cx.spawn(async move |this, cx| {
            let opening = cx.background_spawn(async move {
                let file = file.await?;
                let told = Box::new(move || {
                    let _ = tell.unbounded_send(());
                });
                let player = Player::open(file.as_ref(), told)?;
                let file: Box<dyn AsRef<std::path::Path> + Send> = Box::new(file);
                Ok::<_, String>((player, file))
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
            _file: None,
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
        if let Some(player) = &self.player {
            match paused {
                true => player.pause(),
                false => player.play(),
            }
        }
        cx.notify();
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

    fn opened(
        &mut self,
        opened: Result<(Player, Box<dyn AsRef<std::path::Path> + Send>), String>,
        cx: &mut Context<Self>,
    ) {
        match opened {
            Ok((player, file)) => {
                if !self.paused {
                    player.play();
                }
                self.player = Some(player);
                self._file = Some(file);
                cx.notify();
            }
            Err(why) => self.tell(Status::Failed(why), cx),
        }
    }

    fn heard(&mut self, cx: &mut Context<Self>) {
        let Some(player) = &self.player else {
            return;
        };
        if let Some(why) = player.failure() {
            self.tell(Status::Failed(why), cx);
        } else if player.ended() {
            self.tell(Status::Gone(String::new()), cx);
        }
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
        }
        drawn(self.shown.clone(), &self.fit)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
struct Player;

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
impl Player {
    fn open(_: &std::path::Path, _: Box<dyn Fn() + Send + Sync>) -> Result<Self, String> {
        Err("This device plays no videos here yet.".into())
    }
    fn play(&self) {}
    fn pause(&self) {}
    fn picture(&self) -> Option<crate::backend::Picture> {
        None
    }
    fn failure(&self) -> Option<String> {
        None
    }
    fn ended(&self) -> bool {
        false
    }
}
