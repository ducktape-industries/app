//! The one running app: the copy holding `<config>/lock`. A later launch hands its arguments
//! or what `ducktape-app update` asks to it over a socket named for the config folder in a short
//! private directory; a launch the OS made at login leaves the running app as it is. Those words
//! end where their JSON does, since macOS does not always tell that a launch closed its side.

use std::fs::{File, TryLockError};
use std::io::{Read as _, Write as _};
use std::net::Shutdown;
use std::os::fd::FromRawFd as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use ducktape_host::locale::Phrase;
use noded_client::words::{self, Told};
use serde::Deserialize as _;
use serde_json::Value;
use tracing::{info, warn};

const TARGET: &str = "ducktape::app";
const LOCK: &str = "lock";
const TAKEN: &[u8] = b"taken whole";
pub(crate) const READY: &[u8] = b"ready";
pub(crate) const READY_FD: &str = "DUCKTAPE_READY_FD";

static HELD: Mutex<Vec<File>> = Mutex::new(Vec::new());
static READY_PIPE: Mutex<Option<File>> = Mutex::new(None);

pub(crate) enum Claim {
    Held(Profile),
    HandedOver,
    Busy(Busy),
}

pub(crate) enum Start {
    Now(Profile, Launch),
    WhenFree(Busy, Launch),
}

pub(crate) struct Busy {
    activation: Option<String>,
    lock: File,
    socket: PathBuf,
}

impl Busy {
    pub(crate) fn activation(&self) -> Option<&str> {
        self.activation.as_deref()
    }

    pub(crate) fn wait(self) -> std::io::Result<Profile> {
        self.lock.lock()?;
        info!(target: TARGET, event = "profile_freed", "the copy holding this profile quit: this launch goes on");
        Ok(Profile::bind(&self.socket, self.lock))
    }
}

pub(crate) struct Profile {
    lock: File,
    listener: Result<UnixListener, Phrase>,
    gateway: Result<UnixListener, Phrase>,
}

pub(crate) use crate::shell::Launch;

pub(crate) const ACTIVATION: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

fn own_args() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

pub(crate) fn launch() -> Launch {
    Launch {
        args: own_args(),
        activation: ACTIVATION
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|token| !token.is_empty())),
        notice: None,
    }
}

pub(crate) fn claim(launch: &Launch) -> Result<Claim, String> {
    let config = crate::backend::config_dir()?;
    let sockets = sockets_dir().map_err(|why| why.english().to_string())?;
    claim_at(&config, &sockets, launch).map_err(|error| format!("{}: {error}", config.display()))
}

pub(crate) fn take_ready_pipe() {
    let Some(fd) = std::env::var(READY_FD)
        .ok()
        .and_then(|fd| fd.parse::<i32>().ok())
    else {
        return;
    };
    // SAFETY: main's first step, before any thread of this process reads the environment.
    unsafe { std::env::remove_var(READY_FD) };
    // SAFETY: fcntl(2) on the descriptor the copy that started this one handed down.
    let kept = unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    if kept == -1 {
        return;
    }
    // SAFETY: that descriptor is this process's alone from here on, and nothing else takes it.
    let pipe = unsafe { File::from_raw_fd(fd) };
    *READY_PIPE.lock().unwrap_or_else(PoisonError::into_inner) = Some(pipe);
}

fn tell(pipe: Option<File>, bound: bool) {
    if let Some(mut pipe) = pipe.filter(|_| bound) {
        let _ = pipe.write_all(READY);
    }
}

fn sockets_dir() -> Result<PathBuf, Phrase> {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(runtime));
    }
    // SAFETY: getuid(2) takes nothing and cannot fail.
    let uid = unsafe { libc::getuid() };
    let dir = std::env::temp_dir().join(format!("ducktape-{uid}"));
    own_private(&dir, uid).map_err(|error| {
        let why = words::why(&error);
        phrase!(what_and_why, what = dir.display(), why)
    })?;
    Ok(dir)
}

fn own_private(dir: &Path, uid: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    crate::os::private_dir(dir)?;
    let meta = std::fs::symlink_metadata(dir)?;
    match meta.is_dir() && meta.uid() == uid && meta.permissions().mode() & 0o777 == 0o700 {
        true => Ok(()),
        false => Err(std::io::Error::other(Told(phrase!(
            not_directory_of_this_users
        )))),
    }
}

fn kept_sticky(socket: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = std::fs::metadata(socket)?.permissions().mode();
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(mode | 0o1000))
}

pub(crate) fn gateway_socket() -> Result<PathBuf, Phrase> {
    let config = crate::backend::config_dir().map_err(crate::backend::no_home)?;
    let socket = socket_of(&config, &sockets_dir()?);
    Ok(gateway_of(&socket))
}

fn gateway_of(socket: &Path) -> PathBuf {
    socket.with_extension("gateway")
}

pub(crate) fn socket_of(config: &Path, sockets: &Path) -> PathBuf {
    let digest = ducktape_updater::Sha::digest(config.as_os_str().as_encoded_bytes()).to_string();
    sockets.join(format!("ducktape-{}.sock", &digest[..16]))
}

pub(crate) fn claim_at(config: &Path, sockets: &Path, launch: &Launch) -> std::io::Result<Claim> {
    std::fs::create_dir_all(config)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(config.join(LOCK))?;
    let socket = socket_of(config, sockets);
    match lock.try_lock() {
        Ok(()) => return Ok(Claim::Held(Profile::bind(&socket, lock))),
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(error)) => return Err(error),
    }
    if launch.at_login() {
        info!(target: TARGET, event = "profile_running_at_login", "the OS opened the app at login while a copy runs this profile: nothing to hand over");
        return Ok(Claim::HandedOver);
    }
    match hand_over(&socket, launch) {
        Ok(()) => {
            info!(target: TARGET, event = "profile_handed_over", "the copy running this profile took this launch");
            Ok(Claim::HandedOver)
        }
        Err(reason) => {
            warn!(target: TARGET, event = "profile_busy", socket = %socket.display(), reason = %reason.english(), "another copy holds this profile and took nothing: this launch waits for it to quit");
            Ok(Claim::Busy(Busy {
                activation: launch.activation.clone(),
                lock,
                socket,
            }))
        }
    }
}

fn hand_over(socket: &Path, launch: &Launch) -> Result<(), Phrase> {
    let stream = UnixStream::connect(socket).map_err(|error| words::why(&error))?;
    let asked = serde_json::to_vec(launch).map_err(|error| words::why(&error.into()))?;
    let said = answered(stream, &asked).map_err(|error| words::why(&error))?;
    match said == TAKEN {
        true => Ok(()),
        false => Err(phrase!(it_did_not_take_this)),
    }
}

fn answered(mut stream: UnixStream, asked: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut said = Vec::new();
    stream.write_all(asked)?;
    // Only an older running copy waits for this end. One that has answered may have closed already,
    // which macOS makes an error of though the answer is still there to be read.
    let _ = stream.shutdown(Shutdown::Write);
    stream.read_to_end(&mut said)?;
    Ok(said)
}

pub(crate) fn asked_of_the_running_copy(words: &[u8]) -> Result<Option<Vec<u8>>, String> {
    let config = crate::backend::config_dir()?;
    let sockets = sockets_dir().map_err(|why| why.english().to_string())?;
    asked_at(&socket_of(&config, &sockets), words).map_err(|error| error.to_string())
}

fn asked_at(socket: &Path, words: &[u8]) -> std::io::Result<Option<Vec<u8>>> {
    use std::io::ErrorKind::{ConnectionRefused, NotFound};
    match UnixStream::connect(socket) {
        Ok(stream) => answered(stream, words).map(Some),
        Err(error) if matches!(error.kind(), NotFound | ConnectionRefused) => Ok(None),
        Err(error) => Err(error),
    }
}

fn listen(socket: &Path) -> Result<UnixListener, Phrase> {
    let listener = match std::fs::remove_file(socket) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
    .and_then(|()| UnixListener::bind(socket))
    .map_err(|error| words::own(format!("{}: {error}", socket.display())))?;
    if let Err(error) = kept_sticky(socket) {
        warn!(target: TARGET, event = "profile_socket_unsticky", socket = %socket.display(), %error, "a runtime-dir cleanup may remove this copy's socket");
    }
    Ok(listener)
}

impl Profile {
    fn bind(socket: &Path, lock: File) -> Self {
        let listener = listen(socket);
        let pipe = READY_PIPE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        tell(pipe, listener.is_ok());
        if let Err(error) = &listener {
            warn!(target: TARGET, event = "profile_unbound", error = %error.english(), "a later launch of this profile can't hand over to this copy");
        }
        Self {
            lock,
            listener,
            gateway: listen(&gateway_of(socket)),
        }
    }

    pub(crate) fn unbound(&self) -> Option<&Phrase> {
        self.listener.as_ref().err()
    }

    pub(crate) fn serve(
        self,
        deliver: impl Fn(Launch) -> bool + Send + 'static,
    ) -> Result<UnixListener, Phrase> {
        let Self {
            lock,
            listener,
            gateway,
        } = self;
        HELD.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(lock);
        let Ok(listener) = listener else {
            return gateway;
        };
        let served = std::thread::Builder::new()
            .name("profile".into())
            .spawn(move || serve_on(&listener, &deliver));
        if let Err(error) = served {
            warn!(target: TARGET, event = "profile_unserved", %error, "a later launch of this profile can't hand over to this copy");
        }
        gateway
    }
}

fn heard(stream: &UnixStream) -> serde_json::Result<Value> {
    let mut words = serde_json::Deserializer::from_reader(stream).into_iter();
    words.next().unwrap_or(Ok(Value::Null))
}

fn serve_on(listener: &UnixListener, deliver: &dyn Fn(Launch) -> bool) {
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                warn!(target: TARGET, event = "profile_unserved", %error, "a later launch of this profile can't hand over to this copy");
                return;
            }
        };
        let asked = match heard(&stream) {
            Err(error) if error.is_io() => continue,
            asked => asked.unwrap_or_default(),
        };
        if let Some(answer) = crate::update::answer_to_a_shell(&asked) {
            let _ = stream.write_all(&answer);
            continue;
        }
        let Ok(launch) = Launch::deserialize(&asked) else {
            warn!(target: TARGET, event = "profile_unread", "a later launch said what this copy can't read: the console comes forward, and the launch is not taken");
            deliver(Launch::default());
            continue;
        };
        if deliver(launch) {
            let _ = stream.write_all(TAKEN);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ducktape_host::locale::Tongue;

    fn held(claim: Claim) -> Profile {
        match claim {
            Claim::Held(profile) => profile,
            Claim::HandedOver => panic!("handed over"),
            Claim::Busy(_) => panic!("busy"),
        }
    }

    fn serving(profile: &Profile, deliver: impl Fn(Launch) -> bool + Send + 'static) {
        let listener = profile.listener.as_ref().unwrap().try_clone().unwrap();
        std::thread::spawn(move || serve_on(&listener, &deliver));
    }

    #[test]
    fn the_copy_started_says_ready_once_it_listens_and_nothing_when_it_does_not() {
        for (bound, word) in [(true, READY), (false, b"".as_slice())] {
            let (mut ready, said) = std::io::pipe().unwrap();
            tell(Some(File::from(std::os::fd::OwnedFd::from(said))), bound);
            let mut heard = Vec::new();
            ready.read_to_end(&mut heard).unwrap();
            assert_eq!(heard, word, "bound: {bound}");
        }
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_second_launch_hands_its_arguments_to_the_copy_holding_the_profile() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        let (arrived, arrivals) = std::sync::mpsc::channel();
        serving(&first, move |launch| arrived.send(launch).is_ok());
        let launch = Launch {
            args: vec!["duck://garage/chat/dm 1".into()],
            activation: Some("ducktape-1_TIME42".into()),
            notice: None,
        };
        let second = claim_at(config.path(), sockets.path(), &launch).unwrap();
        assert!(matches!(second, Claim::HandedOver));
        assert_eq!(arrivals.recv().unwrap(), launch);
        let lock = File::open(config.path().join(LOCK)).unwrap();
        assert!(
            matches!(lock.try_lock(), Err(TryLockError::WouldBlock)),
            "the first copy still holds the profile"
        );
        drop(first);
        lock.try_lock().unwrap();
    }

    fn said(socket: &Path, asked: &[u8]) -> Vec<u8> {
        let mut stream = UnixStream::connect(socket).unwrap();
        stream.write_all(asked).unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut said = Vec::new();
        stream.read_to_end(&mut said).unwrap();
        said
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_launch_is_taken_where_its_words_end_though_its_side_never_closes() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        serving(&first, |_| true);
        let socket = socket_of(config.path(), sockets.path());
        let mut stream = UnixStream::connect(&socket).unwrap();
        let launch = serde_json::to_vec(&Launch::default()).unwrap();
        stream.write_all(&launch).unwrap();
        let mut said = Vec::new();
        stream.read_to_end(&mut said).unwrap();
        assert_eq!(said, TAKEN);
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_launch_this_copy_cannot_read_raises_it_and_is_not_taken() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        let (arrived, arrivals) = std::sync::mpsc::channel();
        serving(&first, move |launch| arrived.send(launch).is_ok());
        let socket = socket_of(config.path(), sockets.path());
        assert_ne!(said(&socket, b"{\"args\": 7}"), TAKEN);
        assert_eq!(arrivals.recv().unwrap(), Launch::default());
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_shell_that_asks_of_updates_is_answered_and_brings_nothing_forward() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let socket = socket_of(config.path(), sockets.path());
        let words = br#"{"update":{"channel":null,"automatic":null,"now":false}}"#;
        assert_eq!(asked_at(&socket, words).unwrap(), None, "no copy runs");
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        let (arrived, arrivals) = std::sync::mpsc::channel();
        serving(&first, move |launch| arrived.send(launch).is_ok());
        let answer = asked_at(&socket, words).unwrap().unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&answer).unwrap();
        assert_eq!(answer["taken"], false, "a test's copy is not installed");
        assert!(arrivals.try_recv().is_err());
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_profile_deeper_than_a_socket_path_allows_still_hands_over() {
        let (root, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let mut config = root.path().to_owned();
        while config.as_os_str().len() < 131 {
            config.push("a-long-profile-directory");
        }
        let first = held(claim_at(&config, sockets.path(), &Launch::default()).unwrap());
        assert_eq!(first.unbound(), None);
        serving(&first, |_| true);
        let second = claim_at(&config, sockets.path(), &Launch::default()).unwrap();
        assert!(matches!(second, Claim::HandedOver));
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_launch_nothing_takes_is_busy_at_once_and_holds_the_profile_once_it_frees() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        serving(&first, |_| false);
        let refused = claim_at(config.path(), sockets.path(), &Launch::default()).unwrap();
        assert!(matches!(refused, Claim::Busy(_)), "it took nothing");
        drop(first.listener);
        let Claim::Busy(busy) =
            claim_at(config.path(), sockets.path(), &Launch::default()).unwrap()
        else {
            panic!("nothing listens, and it did not say busy");
        };
        let waiting = std::thread::spawn(move || busy.wait().unwrap());
        drop(first.lock);
        let profile = waiting.join().unwrap();
        assert_eq!(profile.unbound(), None, "it serves the launches after it");
        let lock = File::open(config.path().join(LOCK)).unwrap();
        assert!(matches!(lock.try_lock(), Err(TryLockError::WouldBlock)));
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn two_profiles_name_two_sockets_and_a_socket_left_behind_is_replaced() {
        let sockets = tempfile::tempdir().unwrap();
        let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        assert_ne!(
            socket_of(one.path(), sockets.path()),
            socket_of(two.path(), sockets.path())
        );
        let first = held(claim_at(one.path(), sockets.path(), &Launch::default()).unwrap());
        drop(first);
        assert!(socket_of(one.path(), sockets.path()).exists());
        let again = held(claim_at(one.path(), sockets.path(), &Launch::default()).unwrap());
        assert_eq!(again.unbound(), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn the_socket_is_sticky_so_a_runtime_dir_cleanup_keeps_it() {
        use std::os::unix::fs::PermissionsExt as _;
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        assert_eq!(first.unbound(), None);
        let socket = socket_of(config.path(), sockets.path());
        for socket in [gateway_of(&socket), socket] {
            let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
            assert_eq!(mode & 0o1000, 0o1000, "{}: mode {mode:o}", socket.display());
        }
    }

    #[test]
    fn a_shared_temp_directory_is_used_only_when_it_is_this_users_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = tempfile::tempdir().unwrap();
        // SAFETY: getuid(2) takes nothing and cannot fail.
        let uid = unsafe { libc::getuid() };
        let dir = root.path().join("ducktape");
        own_private(&dir, uid).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let anothers = own_private(&dir, uid + 1).unwrap_err();
        assert_eq!(
            words::why(&anothers).said(Tongue::brought("ko")),
            "이 사용자만 쓰는 폴더가 아닙니다"
        );
        let file = root.path().join("file");
        std::fs::write(&file, b"").unwrap();
        assert!(own_private(&file, uid).is_err());
    }

    #[test]
    fn a_launch_at_login_hands_nothing_to_the_copy_that_runs() {
        let config = tempfile::tempdir().unwrap();
        let sockets = tempfile::tempdir().unwrap();
        let running = claim_at(config.path(), sockets.path(), &Launch::default()).unwrap();
        assert!(matches!(running, Claim::Held(_)));
        let at_login = Launch {
            args: vec![crate::shell::AT_LOGIN.to_owned()],
            ..Launch::default()
        };
        assert!(at_login.at_login());
        let later = claim_at(config.path(), sockets.path(), &at_login).unwrap();
        assert!(matches!(later, Claim::HandedOver));
    }
}
