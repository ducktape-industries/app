//! Linux: Chromium's own pump, a source on glib's default main context, turned by CEF's
//! `do_message_loop_work` until it is idle. It shows glib everything it waits for: descriptors, and
//! at each iteration when its next task is due, which no CEF call tells. README.md has the rest.

use std::cell::Cell;
use std::os::raw::{c_int, c_void};
use std::ptr::null_mut;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc::unbounded;
use gpui_kit::App;

type Poll = unsafe extern "C" fn(*mut libc::pollfd, u32, c_int) -> c_int;

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_main_context_iteration(context: *mut c_void, may_block: c_int) -> c_int;
    fn g_main_context_set_poll_func(context: *mut c_void, poll: Option<Poll>);
    fn g_main_context_acquire(context: *mut c_void) -> c_int;
    fn g_main_context_release(context: *mut c_void);
    fn g_main_context_prepare(context: *mut c_void, priority: *mut c_int) -> c_int;
    fn g_main_context_query(
        context: *mut c_void,
        max_priority: c_int,
        timeout: *mut c_int,
        fds: *mut libc::pollfd,
        n_fds: c_int,
    ) -> c_int;
}

const DEFAULT: *mut c_void = null_mut();
const MAX_DISPATCHES_PER_TURN: usize = 64;

thread_local! {
    static NEXT_DUE: Cell<Option<Instant>> = const { Cell::new(None) };
}

unsafe extern "C" fn poll(fds: *mut libc::pollfd, n_fds: u32, timeout: c_int) -> c_int {
    let mut due = -1;
    // SAFETY: glib polls from the thread that owns the context, unlocked; no room asks for no fds
    unsafe { g_main_context_query(DEFAULT, c_int::MAX, &mut due, null_mut(), 0) };
    let due = u64::try_from(due).ok().map(Duration::from_millis);
    NEXT_DUE.set(due.map(|due| Instant::now() + due));
    // SAFETY: glib's own arguments, for the poll it would have made
    unsafe { libc::poll(fds, n_fds.into(), timeout) }
}

/// What the context waits for once it is idle.
struct Wait {
    fds: Vec<libc::pollfd>,
    due: Option<Instant>,
}

impl Wait {
    fn block(mut self) {
        loop {
            let left = self.due.map_or(-1, |due| {
                let left = due.saturating_duration_since(Instant::now());
                c_int::try_from(left.as_micros().div_ceil(1000)).unwrap_or(c_int::MAX)
            });
            // SAFETY: the vector's own descriptors, for its length
            let ready = unsafe { libc::poll(self.fds.as_mut_ptr(), self.fds.len() as _, left) };
            let interrupted = ready < 0
                && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
            if !interrupted {
                return;
            }
        }
    }
}

fn descriptors() -> Vec<libc::pollfd> {
    let empty = libc::pollfd {
        fd: -1,
        events: 0,
        revents: 0,
    };
    let mut fds = Vec::new();
    // SAFETY: the default context, owned by this thread between acquire and release; `fds` has the
    // room the query is told of
    unsafe {
        if g_main_context_acquire(DEFAULT) == 0 {
            return fds;
        }
        let (mut priority, mut timeout) = (0, -1);
        g_main_context_prepare(DEFAULT, &mut priority);
        loop {
            let room = fds.len();
            let wanted = g_main_context_query(
                DEFAULT,
                c_int::MAX,
                &mut timeout,
                fds.as_mut_ptr(),
                room as c_int,
            );
            fds.resize(usize::try_from(wanted).unwrap_or(0), empty);
            if fds.len() <= room {
                break;
            }
        }
        g_main_context_release(DEFAULT);
    }
    fds
}

fn idle_after(work: impl FnOnce()) -> Wait {
    NEXT_DUE.set(None);
    work();
    let due = NEXT_DUE.take();
    Wait {
        fds: descriptors(),
        due,
    }
}

pub(crate) fn run(cx: &mut App, begin: fn() -> bool) {
    if !begin() {
        return;
    }
    // SAFETY: `poll` answers as glib's own does
    unsafe { g_main_context_set_poll_func(DEFAULT, Some(poll)) };
    gpui_linux::set_clipboard_wait(clipboard_turn);
    let (idle, waits) = std::sync::mpsc::channel::<Wait>();
    let (woke, mut wakes) = unbounded();
    std::thread::spawn(move || {
        for wait in waits {
            wait.block();
            if woke.unbounded_send(()).is_err() {
                return;
            }
        }
    });
    cx.spawn(async move |_| {
        while crate::running() {
            let told = idle.send(idle_after(cef::do_message_loop_work));
            if told.is_err() || wakes.next().await.is_none() {
                return;
            }
        }
    })
    .detach();
}

pub(crate) fn turn_until(mut done: impl FnMut() -> bool) {
    loop {
        let wait = idle_after(cef::do_message_loop_work);
        if done() {
            break;
        }
        wait.block();
    }
}

/// gpui's clipboard read, waiting on this thread for an answer Chromium may owe: its X events and
/// descriptors are served and none of its tasks, since its pump has none outside CEF's work.
fn clipboard_turn() {
    for _ in 0..MAX_DISPATCHES_PER_TURN {
        // SAFETY: the default context; 0 never blocks
        if unsafe { g_main_context_iteration(DEFAULT, 0) } == 0 {
            return;
        }
    }
}

#[cfg(test)]
mod tests;
