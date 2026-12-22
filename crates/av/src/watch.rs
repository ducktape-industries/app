//! Linux: the microphones and speakers coming and going, as the sound server tells its
//! subscribers, or where none runs as ALSA's device files do.
use std::ffi::CString;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::UnixStream;
use std::path::Path;

use crate::changes::devices_changed;
use crate::pulse::{Events, socket_directory};

/// The watch, until dropped.
pub(crate) struct Watch {
    _open_until_dropped: Option<UnixStream>,
}

pub(crate) fn watch_devices() -> Watch {
    let watched = UnixStream::pair().and_then(|(open, closed)| {
        let thread = std::thread::Builder::new().name("av-devices".into());
        thread.spawn(move || watch(&closed))?;
        Ok(open)
    });
    if let Err(error) = &watched {
        tracing::warn!(target: "ducktape::av", %error, "devices coming and going are not heard");
    }
    Watch {
        _open_until_dropped: watched.ok(),
    }
}

fn watch(closed: &UnixStream) {
    let files = Files::watched();
    loop {
        let served = Events::subscribed().is_ok_and(|events| told_until_it_ends(events, closed));
        let Some(files) = &files else { return };
        if served {
            devices_changed();
        }
        match ready([closed.as_raw_fd(), files.0.as_raw_fd()]) {
            [false, true] => files.drain(),
            _ => return,
        }
        devices_changed();
    }
}

fn told_until_it_ends(mut events: Events, closed: &UnixStream) -> bool {
    loop {
        if !events.has_more() {
            let [over, _] = ready([closed.as_raw_fd(), events.as_raw_fd()]);
            if over {
                return false;
            }
        }
        match events.came_or_went() {
            Ok(true) => devices_changed(),
            Ok(false) => {}
            Err(_) => return true,
        }
    }
}

struct Files(OwnedFd);

impl Files {
    fn watched() -> Option<Self> {
        // SAFETY: inotify's documented constructor; the descriptor is ours
        let made = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        if made < 0 {
            return None;
        }
        // SAFETY: the descriptor made above, owned here alone
        let files = Self(unsafe { OwnedFd::from_raw_fd(made) });
        files.watch(Path::new("/dev/snd"));
        if let Some(server) = socket_directory() {
            files.watch(&server);
        }
        Some(files)
    }

    fn watch(&self, directory: &Path) {
        let Ok(path) = CString::new(directory.as_os_str().as_bytes()) else {
            return;
        };
        let events = libc::IN_CREATE | libc::IN_DELETE | libc::IN_ATTRIB;
        // SAFETY: a live inotify descriptor and a C string; a directory not there is not watched
        unsafe { libc::inotify_add_watch(self.0.as_raw_fd(), path.as_ptr(), events) };
    }

    fn drain(&self) {
        let mut told = [0u8; 4096];
        loop {
            // SAFETY: a live descriptor read into a buffer of the length given
            let read =
                unsafe { libc::read(self.0.as_raw_fd(), told.as_mut_ptr().cast(), told.len()) };
            if read <= 0 {
                return;
            }
        }
    }
}

fn ready(sockets: [RawFd; 2]) -> [bool; 2] {
    let mut asked = sockets.map(|fd| libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    });
    loop {
        // SAFETY: two live descriptors, polled into the two entries given
        let polled = unsafe { libc::poll(asked.as_mut_ptr(), 2, -1) };
        let interrupted = std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted;
        if polled >= 0 || !interrupted {
            return asked.map(|asked| asked.revents != 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_file_that_comes_or_goes_is_heard_and_one_opened_is_not() {
        let directory = std::env::temp_dir().join(format!("ducktape-watch-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let files = Files::watched().expect("inotify");
        files.watch(&directory);
        files.drain();
        let (_open, closed) = UnixStream::pair().unwrap();
        let (told, tell) = UnixStream::pair().unwrap();
        let heard = || ready([told.as_raw_fd(), files.0.as_raw_fd()])[1];
        let card = directory.join("pcmC1D0p");
        std::fs::write(&card, []).unwrap();
        assert!(heard());
        files.drain();
        drop(std::fs::File::open(&card).unwrap());
        drop(tell);
        assert!(!heard(), "opening one is no change");
        std::fs::remove_file(&card).unwrap();
        assert!(heard());
        std::fs::remove_dir(&directory).unwrap();
        drop(closed);
    }
}
