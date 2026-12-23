//! On the test thread's own run loop, with a stand-in that counts passes as Chromium's pump does.

use std::cell::RefCell;

use objc2_core_foundation::{
    CFRetained, CFRunLoopActivity, CFRunLoopObserver, CFString, kCFRunLoopCommonModes,
};

use super::*;

const UNSEEN: &str = "a pass ended that it had not seen begin";

thread_local! {
    static INSIDE: Cell<usize> = const { Cell::new(0) };
    static HAPPENED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn happened(what: &'static str) {
    HAPPENED.with_borrow_mut(|all| all.push(what));
}

fn this_loop() -> CFRetained<CFRunLoop> {
    CFRunLoop::current().expect("this thread's run loop")
}

fn default_mode() -> Option<&'static CFRunLoopMode> {
    // SAFETY: a constant of CoreFoundation
    unsafe { kCFRunLoopDefaultMode }
}

fn one_pass(mode: Option<&CFRunLoopMode>) -> Vec<&'static str> {
    CFRunLoop::run_in_mode(mode, 0., true);
    HAPPENED.take()
}

unsafe extern "C-unwind" fn count(
    _: *mut CFRunLoopObserver,
    activity: CFRunLoopActivity,
    _: *mut c_void,
) {
    let entry = activity == CFRunLoopActivity::Entry;
    match (entry, INSIDE.get()) {
        (true, inside) => INSIDE.set(inside + 1),
        (false, 0) => happened(UNSEEN),
        (false, inside) => INSIDE.set(inside - 1),
    }
}

fn begin() -> bool {
    happened("began");
    let entries_and_exits = CFRunLoopActivity::Entry | CFRunLoopActivity::Exit;
    // SAFETY: an observer whose callback takes no context, on this thread's own run loop
    unsafe {
        let observer =
            CFRunLoopObserver::new(None, entries_and_exits.0, true, 0, Some(count), null_mut());
        this_loop().add_observer(observer.as_deref(), kCFRunLoopCommonModes);
    }
    true
}

fn turn() {
    for _ in 0..3 {
        CFRunLoop::run_in_mode(default_mode(), 0., true);
    }
    happened("turned");
}

unsafe extern "C-unwind" fn ask(_: *mut c_void) {
    begin_in_a_pass_of(&this_loop(), Engine { begin, turn });
    happened("asked");
}

fn asked_in(mode: Option<&CFRunLoopMode>) {
    perform_once(&this_loop(), mode, ask);
    assert_eq!(one_pass(mode), ["asked"], "the asking pass ends first");
    let next = one_pass(default_mode());
    assert_eq!(
        next,
        ["began", "turned", UNSEEN],
        "the last by this turn, which returns"
    );
}

#[test]
fn a_page_opened_in_a_pass_that_ends_begins_the_engine_in_one_that_does_not() {
    asked_in(default_mode());
}

#[test]
fn a_page_opened_during_a_drag_begins_the_engine_after_it() {
    let drag = CFString::from_static_str("a drag");
    asked_in(Some(&drag));
}
