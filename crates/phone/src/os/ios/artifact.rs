//! The artifact sheet's Rust side: the page `phone/ios/Artifact.swift` shows at
//! a `duck://` address, its reads (`runtime::artifact`), its zip hold and its follower.
#![allow(
    unsafe_code,
    reason = "the C ABI entries the Swift sheet calls and answers on"
)]

use super::super::launcher;
use super::super::sheets::Sheets;
use super::ffi::text_from_optional_nul_terminated_pointer as text;
use ducktape_host::runtime::artifact::{self, Following, Showing};
use futures::StreamExt as _;
use std::ffi::{CString, c_char};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

unsafe extern "C" {
    fn ducktape_phone_artifact_show(ticket: u64, address: *const c_char);
    fn ducktape_phone_artifact_changed(ticket: u64);
    fn ducktape_phone_artifact_served(
        request: u64,
        status: u16,
        mime: *const c_char,
        body: *const u8,
        length: usize,
    );
}

static SHEETS: Mutex<Sheets<Showing, Following>> = Mutex::new(Sheets::new());
static TICKETS: AtomicU64 = AtomicU64::new(0);
static RULES: LazyLock<CString> =
    LazyLock::new(|| CString::new(crate::artifact_content_rules()).unwrap_or_default());
static POLICY: LazyLock<CString> =
    LazyLock::new(|| CString::new(crate::artifact_content_security_policy).unwrap_or_default());
static FRAMED: LazyLock<CString> =
    LazyLock::new(|| CString::new(crate::artifact_framed_policy()).unwrap_or_default());

fn sheets() -> MutexGuard<'static, Sheets<Showing, Following>> {
    SHEETS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn follower(ticket: u64, address: &str) -> Option<Following> {
    artifact::follow(address).map(|(following, mut changed)| {
        rt::task::spawn(async move {
            while changed.next().await.is_some() {
                // SAFETY: a Swift `@_cdecl` entry taking a number, any thread.
                unsafe { ducktape_phone_artifact_changed(ticket) }
            }
        });
        following
    })
}

pub(crate) fn show(address: &str) {
    let Ok(said) = CString::new(address) else {
        tracing::error!(target: "ducktape::phone", %address, "an artifact's address holds a NUL");
        return;
    };
    let ticket = TICKETS.fetch_add(1, Ordering::Relaxed);
    let (held, following) = (artifact::hold(address), follower(ticket, address));
    sheets().opened(ticket, address, held, following);
    // SAFETY: a Swift `@_cdecl` entry copying the C string, any thread.
    unsafe { ducktape_phone_artifact_show(ticket, said.as_ptr()) }
}

#[unsafe(no_mangle)]
extern "C" fn ducktape_phone_artifact_rules() -> *const c_char {
    RULES.as_ptr()
}

#[unsafe(no_mangle)]
extern "C" fn ducktape_phone_artifact_policy(framed: u8) -> *const c_char {
    match framed {
        0 => POLICY.as_ptr(),
        _ => FRAMED.as_ptr(),
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_phone_artifact_read(request: u64, address: *const c_char) {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    let address = unsafe { text(address) }.unwrap_or_default();
    artifact::spawn_read(address, move |read| {
        let mime = CString::new(read.mime).unwrap_or_default();
        // SAFETY: a Swift `@_cdecl` entry copying the C string and the bytes, any thread.
        unsafe {
            ducktape_phone_artifact_served(
                request,
                read.status,
                mime.as_ptr(),
                read.body.as_ptr(),
                read.body.len(),
            )
        }
    });
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_phone_artifact_serves(address: *const c_char) -> u8 {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    let address = unsafe { text(address) }.unwrap_or_default();
    u8::from(artifact::serves(&address))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_phone_artifact_at(ticket: u64, address: *const c_char) {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    let address = unsafe { text(address) }.unwrap_or_default();
    sheets().committed(ticket, &address, |address| {
        (artifact::hold(address), follower(ticket, address))
    });
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_phone_artifact_link(address: *const c_char) {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    match unsafe { text(address) } {
        Some(address) => crate::os::link(address),
        None => {
            tracing::error!(target: "ducktape::phone", "a link tapped in an artifact was not UTF-8")
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_phone_page_asks(
    address: *const c_char,
    camera: u8,
    microphone: u8,
) -> *mut c_char {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    let address = unsafe { text(address) }.unwrap_or_default();
    let tongue = ducktape_host::contract::os().tongue();
    let asked = launcher::page_asks(&address, camera != 0, microphone != 0, tongue);
    CString::new(asked).map_or(std::ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
extern "C" fn ducktape_phone_artifact_closed(ticket: u64) {
    let closed = sheets().closed(ticket);
    drop(closed);
}
