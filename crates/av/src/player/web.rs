//! The browser's player of a sound file: an audio element no page shows, over the file's bytes once
//! they are all here; its pauses, its seconds and its end told as the page says them.
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ducktape_locale::Phrase;
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::{Heard, Opens, unplayed};
use crate::Status;

#[wasm_bindgen(module = "/src/web/media.js")]
extern "C" {
    type SoundFile;
    #[wasm_bindgen(constructor)]
    fn new(bytes: &Uint8Array, tell: &Closure<dyn FnMut(String, f64)>) -> SoundFile;
    #[wasm_bindgen(method)]
    fn go(this: &SoundFile);
    #[wasm_bindgen(method)]
    fn hold(this: &SoundFile);
    #[wasm_bindgen(method)]
    fn close(this: &SoundFile);
}

struct Open {
    file: SoundFile,
    _tell: Closure<dyn FnMut(String, f64)>,
}

impl Drop for Open {
    fn drop(&mut self) {
        self.file.close();
    }
}

#[derive(Default)]
struct Shared {
    held: Cell<bool>,
    closed: Cell<bool>,
    open: RefCell<Option<Open>>,
}

pub(super) struct Playing(Rc<Shared>);

impl Playing {
    pub(super) fn new(sound: Opens, held: bool, tell: impl Fn(Heard) + 'static) -> Self {
        let shared = Rc::new(Shared::default());
        shared.held.set(held);
        let opening = shared.clone();
        spawn_local(async move {
            let bytes = match sound.await {
                Ok(bytes) => bytes,
                Err(why) => {
                    let status = Status::Failed(unplayed(&why));
                    return tell(Heard { status, at_ms: 0 });
                }
            };
            if opening.closed.get() {
                return;
            }
            if opening.held.get() {
                let status = Status::Live;
                tell(Heard { status, at_ms: 0 });
            }
            let told = Closure::new(move |said: String, at_ms: f64| {
                let status = match said.as_str() {
                    "live" => Status::Live,
                    "gone" => Status::Gone(Phrase::default()),
                    _ => Status::Failed(unplayed(&Phrase::as_is(said))),
                };
                let at_ms = at_ms as u64;
                tell(Heard { status, at_ms });
            });
            let file = SoundFile::new(&Uint8Array::from(&bytes[..]), &told);
            if !opening.held.get() {
                file.go();
            }
            *opening.open.borrow_mut() = Some(Open { file, _tell: told });
        });
        Self(shared)
    }

    pub(super) fn hold(&self, held: bool) {
        self.0.held.set(held);
        if let Some(open) = &*self.0.open.borrow() {
            match held {
                true => open.file.hold(),
                false => open.file.go(),
            }
        }
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.0.closed.set(true);
        self.0.open.borrow_mut().take();
    }
}
