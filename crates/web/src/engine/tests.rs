use super::*;

type Told = unsafe extern "C" fn(*mut c_void) -> c_int;
type Readable = unsafe extern "C" fn(c_int, c_int, *mut c_void) -> c_int;

#[link(name = "glib-2.0")]
unsafe extern "C" {
    fn g_timeout_add(ms: u32, told: Told, data: *mut c_void) -> u32;
    fn g_unix_fd_add(fd: c_int, condition: c_int, told: Readable, data: *mut c_void) -> u32;
    fn g_source_remove(id: u32) -> c_int;
}

const HOUR: Duration = Duration::from_secs(3600);

unsafe extern "C" fn keep(_: *mut c_void) -> c_int {
    1
}

unsafe extern "C" fn read(fd: c_int, _: c_int, _: *mut c_void) -> c_int {
    let mut byte = 0u8;
    // SAFETY: one byte of room
    unsafe { libc::read(fd, (&raw mut byte).cast(), 1) };
    1
}

fn work() {
    while unsafe { g_main_context_iteration(DEFAULT, 0) } != 0 {}
}

// one test: the default context is the process's, owned by one thread at a time
#[test]
fn an_idle_context_waits_for_its_sources_alone_and_never_for_a_clock() {
    // SAFETY: glib called on the thread that owns its default context
    unsafe {
        g_main_context_set_poll_func(DEFAULT, Some(poll));
        assert_eq!(
            idle_after(work).due,
            None,
            "nothing is due, so no time is set"
        );

        let timer = g_timeout_add(HOUR.as_millis() as u32, keep, null_mut());
        let due = idle_after(work).due.expect("the timer's time");
        assert!(due > Instant::now() && due <= Instant::now() + HOUR);
        assert_eq!(g_source_remove(timer), 1);

        let mut pipe = [0; 2];
        assert_eq!(libc::pipe(pipe.as_mut_ptr()), 0);
        g_unix_fd_add(pipe[0], libc::POLLIN.into(), read, null_mut());
        let wait = idle_after(work);
        assert_eq!(wait.due, None);
        assert!(wait.fds.iter().any(|fd| fd.fd == pipe[0]));
        let writer = std::thread::spawn(move || libc::write(pipe[1], [1u8].as_ptr().cast(), 1));
        wait.block();
        assert_eq!(writer.join().expect("the writer"), 1);
        let wait = idle_after(work);
        assert_eq!(wait.due, None, "the byte is read and nothing is due again");
    }
}
