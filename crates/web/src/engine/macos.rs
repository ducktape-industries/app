//! macOS: Chromium's own pump, sources and a timer on the main run loop that work only while CEF's
//! loop is on the stack. So once CEF is up its loop runs inside AppKit's for the rest of the
//! process, serving AppKit, gpui and Chromium alike. README.md has the rest.

use std::ffi::c_void;
use std::ptr::null_mut;

use gpui_kit::App;
use objc2_core_foundation::{
    CFRunLoop, CFRunLoopSource, CFRunLoopSourceContext, kCFRunLoopDefaultMode,
};

/// From a source of its own, outside gpui: the main dispatch queue, which gpui runs on, serves
/// nothing from inside one of its own blocks.
/// In the default mode alone: a menu held open or a window dragged runs AppKit's loop in a mode of
/// its own, and a loop entered from inside one would never let it end.
pub(crate) fn run(_: &mut App) {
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
        perform: Some(enter),
    };
    // SAFETY: a version 0 context, copied by the call, whose only callback takes no info
    let source = unsafe { CFRunLoopSource::new(None, 0, &mut context) };
    let (Some(source), Some(main)) = (source, CFRunLoop::main()) else {
        return;
    };
    // SAFETY: a constant of CoreFoundation
    main.add_source(Some(&source), unsafe { kCFRunLoopDefaultMode });
    source.signal();
    main.wake_up();
}

unsafe extern "C-unwind" fn enter(_: *mut c_void) {
    cef::run_message_loop();
}
