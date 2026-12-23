//! macOS: Chromium's own pump, on the main run loop, works only while CEF's loop is on the stack and
//! ends the process at the end of a pass whose beginning it did not see. So CEF is brought up and
//! turned in one pass, which lasts as long as the process. README.md has the rest.

use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;

use gpui_kit::App;
use objc2_core_foundation::{
    CFRunLoop, CFRunLoopMode, CFRunLoopSource, CFRunLoopSourceContext, kCFRunLoopDefaultMode,
};

/// What brings the engine up, and the loop that turns it if it came up.
struct Engine {
    begin: fn() -> bool,
    turn: fn(),
}

thread_local! {
    static ASKED: Cell<Option<Engine>> = const { Cell::new(None) };
}

pub(crate) fn run(_: &mut App, begin: fn() -> bool) {
    let Some(main) = CFRunLoop::main() else {
        return;
    };
    let turn = cef::run_message_loop;
    begin_in_a_pass_of(&main, Engine { begin, turn });
}

fn begin_in_a_pass_of(run_loop: &CFRunLoop, engine: Engine) {
    ASKED.set(Some(engine));
    // SAFETY: a constant of CoreFoundation
    perform_once(run_loop, unsafe { kCFRunLoopDefaultMode }, enter);
}

fn perform_once(
    run_loop: &CFRunLoop,
    mode: Option<&CFRunLoopMode>,
    perform: unsafe extern "C-unwind" fn(*mut c_void),
) {
    let mut context = CFRunLoopSourceContext {
        version: 0,
        info: null_mut(),
        retain: None,
        release: None,
        copyDescription: None,
        equal: None,
        hash: None,
        schedule: None,
        cancel: None,
        perform: Some(perform),
    };
    // SAFETY: a version 0 context, copied by the call, whose only callback takes no info
    let Some(source) = (unsafe { CFRunLoopSource::new(None, 0, &mut context) }) else {
        return;
    };
    run_loop.add_source(Some(&source), mode);
    source.signal();
    run_loop.wake_up();
}

unsafe extern "C-unwind" fn enter(_: *mut c_void) {
    let Some(engine) = ASKED.take() else {
        return;
    };
    if (engine.begin)() {
        (engine.turn)();
    }
}

#[cfg(test)]
#[path = "macos_tests.rs"]
mod tests;
