//! A sound file played on the app's speaker by a gpui entity: held where it is and gone on with
//! from there, telling how far it is as it begins, at each second, as it is held and at its end.
use ducktape_locale::Phrase;
use gpui_kit::*;

use crate::Status;

#[cfg(not(target_family = "wasm"))]
mod native;
#[cfg(not(target_family = "wasm"))]
use native::Playing;
#[cfg(target_family = "wasm")]
mod web;
#[cfg(target_family = "wasm")]
use web::Playing;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub status: Status,
    pub at_ms: u64,
}

#[cfg(not(target_family = "wasm"))]
pub type Opens = Box<dyn FnOnce() -> Result<crate::Sound, Phrase> + Send>;
#[cfg(target_family = "wasm")]
pub type Opens = std::pin::Pin<Box<dyn Future<Output = Result<Vec<u8>, Phrase>>>>;

fn unplayed(why: &Phrase) -> Phrase {
    Phrase::each(|t| {
        let why = why.of(t);
        t.says(
            format!("This sound can't be played: {why}"),
            format!("이 소리를 재생할 수 없습니다: {why}"),
        )
    })
}

pub struct Player {
    playing: Playing,
    paused: bool,
    _heard: Task<()>,
}

impl EventEmitter<Heard> for Player {}

impl Player {
    pub fn new(sound: Opens, paused: bool, cx: &mut Context<Self>) -> Self {
        let (tell, mut heard) = futures_channel::mpsc::unbounded();
        let playing = Playing::new(sound, paused, move |now| {
            let _ = tell.unbounded_send(now);
        });
        let _heard = cx.spawn(async move |this, cx| {
            while let Some(now) = futures_lite::StreamExt::next(&mut heard).await {
                if this.update(cx, |_, cx| cx.emit(now)).is_err() {
                    break;
                }
            }
        });
        Self {
            playing,
            paused,
            _heard,
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        if paused != self.paused {
            self.paused = paused;
            self.playing.hold(paused);
        }
    }
}
