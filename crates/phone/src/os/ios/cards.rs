//! iOS's Live Activities as this phone's cards (`phone/ios/Cards.swift`), from iOS 16.2 on. What a view asks for goes to
//! its network as this device's enrollment does (`push::raise`), and what that asks of the OS goes to ActivityKit, whose
//! own list of them is what is up.
#![allow(
    unsafe_code,
    reason = "the C ABI entries the Swift cards call and answer on"
)]

use std::collections::BTreeMap;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

use ducktape_host::contract::{self, CardOf, CardRefused};
use ducktape_host::locale::{Phrase, phrase};
use futures::channel::oneshot;
use push::{Address, Last, Shown, Up};
use serde::Deserialize;
use tokio::sync::watch;
use wake::Card;

use super::ffi::text_from_optional_nul_terminated_pointer;
use crate::device::Handset;

unsafe extern "C" {
    fn ducktape_phone_cards_kept() -> u8;
    fn ducktape_phone_cards_allowed() -> u8;
    fn ducktape_phone_cards() -> *mut c_char;
    fn ducktape_phone_card_raise(
        card: *const c_char,
        face: *const c_char,
        at: u32,
        words: *const c_char,
        most: usize,
        ticket: u64,
    );
    fn ducktape_phone_card_show(id: *const c_char, at: u32, words: *const c_char);
    fn ducktape_phone_card_lower(id: *const c_char, at: u32, words: *const c_char, stays: u64);
    fn free(pointer: *mut c_void);
}

type Reached = Result<(String, String), Phrase>;

static ASKED: Mutex<BTreeMap<u64, oneshot::Sender<Reached>>> = Mutex::new(BTreeMap::new());
static TICKETS: AtomicU64 = AtomicU64::new(0);
static MOVED: LazyLock<watch::Sender<u64>> = LazyLock::new(|| watch::channel(0).0);

fn asked() -> MutexGuard<'static, BTreeMap<u64, oneshot::Sender<Reached>>> {
    ASKED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn refused(why: &str) -> Phrase {
    phrase(
        format!("this phone did not put the card up: {why}"),
        format!("이 휴대폰이 카드를 띄우지 않았습니다: {why}"),
    )
}

fn reached_at(token: String) -> Address {
    let sandbox = super::apns_environment() == "sandbox";
    Address::AppleCard { token, sandbox }
}

#[derive(Deserialize)]
struct Listed {
    id: String,
    card: String,
    token: String,
}

fn listed() -> Vec<Listed> {
    // SAFETY: a Swift `@_cdecl` entry taking nothing, any thread; it answers a string from `strdup`, or null.
    let text = unsafe { ducktape_phone_cards() };
    if text.is_null() {
        return Vec::new();
    }
    // SAFETY: non-null, from `strdup`: NUL-terminated and ours to free.
    let json = unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned();
    // SAFETY: allocated by `strdup` (malloc), freed once, here.
    unsafe { free(text.cast()) };
    serde_json::from_str(&json).unwrap_or_default()
}

fn up() -> Vec<Up> {
    let read = |listed: Listed| {
        let card = serde_json::from_str(&listed.card).ok()?;
        let known = !listed.token.is_empty();
        Some(Up {
            id: listed.id,
            card,
            address: known.then(|| reached_at(listed.token)),
        })
    };
    listed().into_iter().filter_map(read).collect()
}

pub(crate) struct Activities;

pub(crate) fn kept() -> Option<&'static Activities> {
    // SAFETY: a Swift `@_cdecl` entry taking nothing, any thread.
    let kept = unsafe { ducktape_phone_cards_kept() } != 0;
    kept.then_some(&Activities)
}

impl push::Cards for Activities {
    fn allowed(&self) -> bool {
        // SAFETY: a Swift `@_cdecl` entry taking nothing, any thread.
        unsafe { ducktape_phone_cards_allowed() != 0 }
    }

    fn up(&self) -> Vec<Up> {
        up()
    }

    fn raise(
        &self,
        card: Card,
        shown: Shown,
        most: usize,
        face: Option<PathBuf>,
    ) -> rt::Fut<'static, Result<Up, Phrase>> {
        let (tell, told) = oneshot::channel();
        let ticket = TICKETS.fetch_add(1, Ordering::Relaxed);
        asked().insert(ticket, tell);
        let face = face.unwrap_or_default().to_string_lossy().into_owned();
        let kept = serde_json::to_string(&card).map_err(|error| error.to_string());
        let texts = kept.and_then(|card| {
            let spelled = |text: String| CString::new(text).map_err(|error| error.to_string());
            Ok((spelled(card)?, spelled(face)?, spelled(shown.words)?))
        });
        match texts {
            // SAFETY: a Swift `@_cdecl` entry taking C strings alive for the call, any thread.
            Ok((card, face, words)) => unsafe {
                ducktape_phone_card_raise(
                    card.as_ptr(),
                    face.as_ptr(),
                    shown.at,
                    words.as_ptr(),
                    most,
                    ticket,
                );
            },
            Err(why) => answered(ticket, Err(refused(&why))),
        }
        Box::pin(async move {
            let told = told
                .await
                .unwrap_or_else(|lost| Err(refused(&lost.to_string())));
            let (id, token) = told?;
            Ok(Up {
                id,
                card,
                address: Some(reached_at(token)),
            })
        })
    }

    fn show(&self, id: &str, shown: Shown) {
        if let (Ok(id), Ok(words)) = (CString::new(id), CString::new(shown.words)) {
            // SAFETY: a Swift `@_cdecl` entry taking C strings alive for the call, any thread.
            unsafe { ducktape_phone_card_show(id.as_ptr(), shown.at, words.as_ptr()) }
        }
    }

    fn lower(&self, id: &str, last: Option<Last>) {
        let Ok(id) = CString::new(id) else {
            return;
        };
        let said = last.and_then(|last| {
            let words = CString::new(last.shown.words).ok()?;
            Some((last.shown.at, words, last.stays))
        });
        let (at, words, stays) = match &said {
            Some((at, words, stays)) => (*at, words.as_ptr(), *stays),
            None => (0, std::ptr::null(), 0),
        };
        // SAFETY: a Swift `@_cdecl` entry taking a C string alive for the call and one that is that or null, any
        // thread.
        unsafe { ducktape_phone_card_lower(id.as_ptr(), at, words, stays) }
    }
}

impl contract::Cards for Activities {
    fn raise(&self, card: CardOf) -> rt::Fut<'static, Result<(), CardRefused>> {
        Box::pin(async move {
            let (tell, told) = oneshot::channel();
            rt::task::spawn(async move {
                let raised = push::raise(&Handset, &Activities, &card).await;
                tell.send(raised).ok();
            });
            let lost = |lost: oneshot::Canceled| CardRefused::Failed(refused(&lost.to_string()));
            told.await.map_err(lost)?
        })
    }

    fn lower(&self, chain: &str, address: &str) {
        push::lower(self, chain, address);
    }

    fn up(&self, chain: &str) -> Vec<String> {
        let here = up().into_iter().filter(|up| up.card.chain == chain);
        here.map(|up| up.card.address).collect()
    }

    fn moved(&self) -> watch::Receiver<u64> {
        MOVED.subscribe()
    }
}

fn answered(ticket: u64, reached: Reached) {
    let tell = asked().remove(&ticket);
    if let Some(tell) = tell {
        tell.send(reached).ok();
    }
}

/// # Safety
/// `id`, `token` and `error` are null or NUL-terminated strings alive for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ducktape_phone_card_up(
    ticket: u64,
    id: *const c_char,
    token: *const c_char,
    error: *const c_char,
) {
    // SAFETY: the caller's contract above.
    let [id, token, error] =
        [id, token, error].map(|text| unsafe { text_from_optional_nul_terminated_pointer(text) });
    let reached = match (id, token, error) {
        (Some(id), Some(token), None) => Ok((id, token)),
        (_, _, Some(error)) if !error.is_empty() => Err(refused(&error)),
        _ => Err(phrase(
            "the card was taken down before its network could move it",
            "네트워크가 카드를 움직이기 전에 카드가 내려갔습니다",
        )),
    };
    answered(ticket, reached);
}

#[unsafe(no_mangle)]
pub extern "C" fn ducktape_phone_cards_moved(network: u8) {
    MOVED.send_modify(|moves| *moves += 1);
    if network != 0 {
        crate::os::push_moved().0.try_send(()).ok();
    }
}
