//! The page engine `phone/ios/InlinePages.swift` runs: a WKWebView per web piece, made, placed and
//! steered through its `@_cdecl` entries, and what each view hears told back to its page.
#![allow(
    unsafe_code,
    reason = "the C ABI entries the Swift pages call and answer on"
)]

use super::ffi::text_from_optional_nul_terminated_pointer as text;
use ducktape_web::{Engine, Go, Heard, Loaded, PageState, Placed, SocketHeard, Steer, Told};
use std::ffi::{CString, c_char};

unsafe extern "C" {
    fn ducktape_pages_open(page: u64, address: *const c_char);
    fn ducktape_pages_place(page: u64, shown: u8, x: f64, y: f64, width: f64, height: f64);
    fn ducktape_pages_go(page: u64, to: u8, address: *const c_char);
    fn ducktape_pages_new_windows_out(page: u64, out: u8);
    fn ducktape_pages_appearance(dark: u8, zoom: f64);
    fn ducktape_pages_close(page: u64);
    fn ducktape_pages_keep_clear(rects: *const f64, count: usize);
    fn ducktape_pages_serve(page: u64, prefixes: *const c_char);
    fn ducktape_pages_steer(page: u64, socket: u32, kind: u8, text: *const c_char);
}

struct Pages;

pub(crate) fn install() {
    ducktape_web::install(Box::new(Pages));
}

pub(crate) fn keep_clear(rects: &[gpui_kit::Bounds<gpui_kit::Pixels>]) {
    let numbers: Vec<f64> = rects
        .iter()
        .flat_map(|rect| [rect.left(), rect.top(), rect.size.width, rect.size.height])
        .map(|number| f64::from(f32::from(number)))
        .collect();
    // SAFETY: a Swift `@_cdecl` entry copying `count` rects of four numbers each, any thread.
    unsafe { ducktape_pages_keep_clear(numbers.as_ptr(), rects.len()) }
}

fn said(text: &str) -> CString {
    CString::new(text).unwrap_or_default()
}

impl Engine for Pages {
    fn open(&self, page: u64, address: &str) {
        let address = said(address);
        // SAFETY: a Swift `@_cdecl` entry copying the C string, any thread.
        unsafe { ducktape_pages_open(page, address.as_ptr()) }
    }

    fn place(&self, page: u64, at: Option<Placed>) {
        let (shown, [x, y, width, height]) = match at {
            Some(at) => (1, [at.x, at.y, at.width, at.height].map(f64::from)),
            None => (0, [0.; 4]),
        };
        // SAFETY: a Swift `@_cdecl` entry taking numbers, any thread.
        unsafe { ducktape_pages_place(page, shown, x, y, width, height) }
    }

    fn go(&self, page: u64, to: Go) {
        let (to, address) = match to {
            Go::Load(address) => (0, said(&address)),
            Go::Back => (1, said("")),
            Go::Forward => (2, said("")),
            Go::Reload => (3, said("")),
            Go::Stop => (4, said("")),
            Go::Find { .. } | Go::StopFinding | Go::Zoom(_) | Go::Print => return,
        };
        // SAFETY: a Swift `@_cdecl` entry copying the C string, any thread.
        unsafe { ducktape_pages_go(page, to, address.as_ptr()) }
    }

    fn new_windows_out(&self, page: u64, out: bool) {
        // SAFETY: a Swift `@_cdecl` entry taking numbers, any thread.
        unsafe { ducktape_pages_new_windows_out(page, u8::from(out)) }
    }

    fn appearance(&self, dark: bool, zoom: f64) {
        // SAFETY: a Swift `@_cdecl` entry taking numbers, any thread.
        unsafe { ducktape_pages_appearance(u8::from(dark), zoom) }
    }

    fn close(&self, page: u64) {
        // SAFETY: a Swift `@_cdecl` entry taking a number, any thread.
        unsafe { ducktape_pages_close(page) }
    }

    fn serve(&self, page: u64, prefixes: &[String]) {
        let prefixes = said(&prefixes.join("\n"));
        // SAFETY: a Swift `@_cdecl` entry copying the C string, any thread.
        unsafe { ducktape_pages_serve(page, prefixes.as_ptr()) }
    }

    fn steer(&self, page: u64, socket: u32, steer: Steer) {
        let (kind, text) = match steer {
            Steer::Accept => (0, said("")),
            Steer::Send(text) => (1, said(&text)),
            Steer::Close => (2, said("")),
        };
        // SAFETY: a Swift `@_cdecl` entry copying the C string, any thread.
        unsafe { ducktape_pages_steer(page, socket, kind, text.as_ptr()) }
    }

    fn reads_duck_pages(&self) -> bool {
        true
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_pages_loads(address: *const c_char) -> u8 {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    let address = unsafe { text(address) }.unwrap_or_default();
    u8::from(ducktape_web::loads(&address))
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_pages_state(
    page: u64,
    url: *const c_char,
    title: *const c_char,
    loading: u8,
    back: u8,
    forward: u8,
    status: i32,
) {
    // SAFETY: Swift passes NUL-terminated strings alive for the call.
    let (url, title) = unsafe { (text(url), text(title)) };
    let loaded = match status {
        ..0 => None,
        0 => Some(Loaded::Failed),
        status => Some(Loaded::Answered(u16::try_from(status).unwrap_or(0))),
    };
    let state = PageState {
        url: url.unwrap_or_default(),
        title: title.unwrap_or_default(),
        loading: loading != 0,
        can_go_back: back != 0,
        can_go_forward: forward != 0,
        height: None,
        loaded,
        icon_png: Vec::new(),
        found: None,
    };
    ducktape_web::tell(page, Told::State(state));
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_pages_leave(page: u64, address: *const c_char) {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    if let Some(address) = unsafe { text(address) } {
        ducktape_web::tell(page, Told::Leave(address));
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_pages_new_window(page: u64, address: *const c_char) {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    if let Some(address) = unsafe { text(address) } {
        ducktape_web::tell(page, Told::NewWindow(address));
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ducktape_pages_socket(page: u64, socket: u32, kind: u8, said: *const c_char) {
    // SAFETY: Swift passes a NUL-terminated string alive for the call.
    let said = unsafe { text(said) }.unwrap_or_default();
    let heard = match kind {
        0 => Heard::Opened(said),
        1 => Heard::Text(said),
        _ => Heard::Closed,
    };
    ducktape_web::tell(page, Told::Socket(SocketHeard { socket, heard }));
}
