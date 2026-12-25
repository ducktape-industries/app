//! What a test asks of the allocator on its own thread; every other ask passes straight to the
//! system's.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Asked {
    /// Blocks taken, made longer and given back.
    pub(crate) blocks: usize,
    pub(crate) largest: usize,
}

thread_local! {
    static ASKED: Cell<Option<Asked>> = const { Cell::new(None) };
}

fn asks(size: usize) {
    let _ = ASKED.try_with(|asked| {
        let more = asked.get().map(|seen| Asked {
            blocks: seen.blocks + 1,
            largest: seen.largest.max(size),
        });
        asked.set(more);
    });
}

struct Watched;

// SAFETY: each call is the system allocator's, passed on as it came
unsafe impl GlobalAlloc for Watched {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        asks(layout.size());
        // SAFETY: the caller's contract, passed on
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        asks(layout.size());
        // SAFETY: the caller's contract, passed on
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        asks(new_size);
        // SAFETY: the caller's contract, passed on
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        asks(0);
        // SAFETY: the caller's contract, passed on
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Watched = Watched;

/// `run`, and what it asked for on this thread.
pub(crate) fn watching<T>(run: impl FnOnce() -> T) -> (T, Asked) {
    ASKED.set(Some(Asked::default()));
    let ran = run();
    (ran, ASKED.replace(None).unwrap_or_default())
}
