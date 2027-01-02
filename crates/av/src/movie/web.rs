//! The browser's player: a video element no page shows plays the file, its sound and its time, reading its bytes through
//! the page's service worker (`movie/<id>` ranges), which this page answers from [`MovieBytes`]; its picture is read each frame.

use ducktape_locale::Phrase;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use futures_lite::StreamExt as _;
use js_sys::Uint8Array;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

use super::{MovieBytes, Reached, unread};
use crate::backend::Picture;
use crate::feed::in_english;

#[wasm_bindgen(module = "/src/movie/web.js")]
extern "C" {
    type Film;
    #[wasm_bindgen(constructor)]
    fn new(id: f64, changed: &Closure<dyn FnMut()>) -> Film;
    #[wasm_bindgen(method)]
    fn play(this: &Film);
    #[wasm_bindgen(method)]
    fn pause(this: &Film);
    #[wasm_bindgen(method)]
    fn finish(this: &Film);
    #[wasm_bindgen(method)]
    fn go_to(this: &Film, at: f64);
    #[wasm_bindgen(method, getter)]
    fn there(this: &Film) -> bool;
    #[wasm_bindgen(method, getter)]
    fn at(this: &Film) -> f64;
    #[wasm_bindgen(method, getter)]
    fn lasts(this: &Film) -> f64;
    #[wasm_bindgen(method, getter)]
    fn ended(this: &Film) -> bool;
    #[wasm_bindgen(method, getter)]
    fn stopped(this: &Film) -> bool;
    #[wasm_bindgen(method, getter)]
    fn unfed(this: &Film) -> bool;
    #[wasm_bindgen(method, getter)]
    fn failure(this: &Film) -> Option<String>;
    #[wasm_bindgen(method)]
    fn picture(this: &Film, fresh: bool) -> Option<Uint8Array>;
    #[wasm_bindgen(method, getter)]
    fn width(this: &Film) -> u32;
    #[wasm_bindgen(method, getter)]
    fn height(this: &Film) -> u32;
    #[wasm_bindgen(method)]
    fn close(this: &Film);

    fn fed_by(registering: &js_sys::Promise);
    fn listen(ask: &Closure<dyn FnMut(f64, f64, f64, JsValue)>);
    fn head(port: &JsValue, length: f64, start: f64, end: f64, mime: &str);
    fn piece(port: &JsValue, bytes: &[u8]);
    fn ended_with(port: &JsValue, failure: Option<String>);
    fn on_cancel(port: &JsValue, cancel: &Closure<dyn FnMut()>);
}

static NEXT: AtomicU64 = AtomicU64::new(1);

struct Played {
    film: Film,
    bytes: Arc<dyn MovieBytes>,
    mime: &'static str,
    refused: Refused,
    _changed: Closure<dyn FnMut()>,
}

type Refused = Rc<RefCell<Option<Phrase>>>;

thread_local! {
    static PLAYED: RefCell<HashMap<u64, Played>> = RefCell::default();
    static ASKED: Closure<dyn FnMut(f64, f64, f64, JsValue)> = Closure::new(asked);
}

/// The page's service worker feeds the films it plays, once `registering` has it: a film fails where that fails.
pub fn movies_fed_by(registering: &js_sys::Promise) {
    fed_by(registering);
}

pub(super) struct Player {
    id: u64,
}

impl Player {
    pub(super) fn open(
        bytes: Arc<dyn MovieBytes>,
        name: &str,
        _paused: bool,
        told: Box<dyn Fn() + Send + Sync>,
    ) -> Result<Self, Phrase> {
        ASKED.with(listen);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let changed = Closure::<dyn FnMut()>::new(told);
        let film = Film::new(id as f64, &changed);
        if film.unfed() {
            film.close();
            return Err(phrase!(this_browser_runs_no_service));
        }
        let played = Played {
            film,
            bytes,
            mime: mime_of(name),
            refused: Rc::default(),
            _changed: changed,
        };
        PLAYED.with_borrow_mut(|all| all.insert(id, played));
        Ok(Self { id })
    }

    fn with<T>(&self, each: impl FnOnce(&Film) -> T) -> Option<T> {
        PLAYED.with_borrow(|all| all.get(&self.id).map(|played| each(&played.film)))
    }

    pub(super) fn play(&mut self) -> Result<(), Phrase> {
        self.with(Film::play);
        Ok(())
    }

    pub(super) fn finish(&mut self) {
        self.with(Film::finish);
    }

    pub(super) fn pause(&self) {
        self.with(Film::pause);
    }

    pub(super) fn go_to(&mut self, at_ms: u64) -> Result<(), Phrase> {
        self.with(|film| film.go_to(at_ms as f64 / 1000.));
        Ok(())
    }

    /// The page's element reads by itself, so it starts as it is asked.
    pub(super) fn goes_on(&mut self) -> Result<(), Phrase> {
        Ok(())
    }

    /// Whether it gave the picture of where it was sent last.
    pub(super) fn is_there(&self) -> bool {
        self.with(Film::there).unwrap_or(true)
    }

    pub(super) fn reached(&self) -> Reached {
        let milliseconds = |seconds: f64| (seconds * 1000.) as u64;
        let reached = self.with(|film| Reached {
            at_ms: milliseconds(film.at()),
            length_ms: milliseconds(film.lasts()),
        });
        reached.unwrap_or_default()
    }

    pub(super) fn poster(&self) -> Option<Picture> {
        self.drawn(false)
    }

    pub(super) fn picture(&self) -> Option<Picture> {
        self.drawn(true)
    }

    pub(super) fn failure(&self) -> Option<Phrase> {
        PLAYED.with_borrow(|all| {
            let played = all.get(&self.id)?;
            let why = played.film.failure()?;
            let refused = played.refused.borrow();
            Some(refused.as_ref().map_or_else(|| unplayed(why), unread))
        })
    }

    pub(super) fn ended(&self) -> bool {
        self.with(Film::ended).unwrap_or(false)
    }

    pub(super) fn was_stopped(&self) -> bool {
        self.with(Film::stopped).unwrap_or(false)
    }

    fn drawn(&self, fresh: bool) -> Option<Picture> {
        self.with(|film| {
            let rgba = film.picture(fresh)?;
            Some(crate::web::picture(
                rgba.to_vec(),
                film.width(),
                film.height(),
                false,
            ))
        })
        .flatten()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        if let Some(played) = PLAYED.with_borrow_mut(|all| all.remove(&self.id)) {
            played.film.close();
        }
    }
}

fn unplayed(why: String) -> Phrase {
    match why.as_str() {
        "" => phrase!(this_browser_cant_play_this),
        "untaken" => phrase!(this_pages_service_worker_does),
        _ => phrase!(this_browser_cant_play_this_video, why),
    }
}

fn mime_of(name: &str) -> &'static str {
    let kind = name
        .rsplit_once('.')
        .map(|(_, kind)| kind.to_ascii_lowercase());
    match kind.as_deref() {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("ogv" | "ogg") => "video/ogg",
        Some("mkv") => "video/x-matroska",
        _ => "application/octet-stream",
    }
}

fn asked(id: f64, start: f64, end: f64, port: JsValue) {
    let found = PLAYED.with_borrow(|all| {
        all.get(&(id as u64))
            .map(|played| (played.bytes.clone(), played.mime, played.refused.clone()))
    });
    let Some((bytes, mime, refused)) = found else {
        return ended_with(&port, Some("No movie plays at this address.".into()));
    };
    let end = (end >= 0.).then_some(end as u64);
    spawn_local(answered(bytes, mime, refused, start as u64, end, port));
}

enum Heard {
    Piece(Vec<u8>),
    End(Result<(), Phrase>),
    Cancelled,
}

async fn answered(
    bytes: Arc<dyn MovieBytes>,
    mime: &'static str,
    refused: Refused,
    start: u64,
    end: Option<u64>,
    port: JsValue,
) {
    let stopped = || phrase!(movies_file_stopped_being_read);
    let ended = |end: Result<(), Phrase>| {
        refused.replace(end.clone().err());
        ended_with(&port, end.err().map(in_english));
    };
    let (tell, told) = futures_channel::oneshot::channel();
    bytes.length(Box::new(move |length| {
        let _ = tell.send(length);
    }));
    let length = match told.await.unwrap_or_else(|_| Err(stopped())) {
        Ok(length) => length,
        Err(why) => return ended(Err(why)),
    };
    let last = end.unwrap_or(u64::MAX).min(length.saturating_sub(1));
    head(&port, length as f64, start as f64, last as f64, mime);
    let past_the_end = start >= length;
    if past_the_end {
        return;
    }
    let (cancels, mut cancelled) = futures_channel::mpsc::unbounded();
    let cancel = Closure::<dyn FnMut()>::new(move || {
        let _ = cancels.unbounded_send(Heard::Cancelled);
    });
    on_cancel(&port, &cancel);
    let (tell, mut heard) = futures_channel::mpsc::unbounded();
    let pieces = tell.clone();
    let reading = bytes.read(
        start,
        last - start + 1,
        Box::new(move |bytes: &[u8]| {
            let _ = pieces.unbounded_send(Heard::Piece(bytes.to_vec()));
        }),
        Box::new(move |end| {
            let _ = tell.unbounded_send(Heard::End(end));
        }),
    );
    loop {
        match futures_lite::future::or(cancelled.next(), heard.next()).await {
            Some(Heard::Piece(bytes)) => piece(&port, &bytes),
            Some(Heard::End(end)) => break ended(end),
            Some(Heard::Cancelled) => break,
            None => break ended(Err(stopped())),
        }
    }
    drop(reading);
    drop(cancel);
}
