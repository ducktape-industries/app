//! One running copy per profile, the config directory every file of the person's lives under:
//! the copy holding `<config>/lock`. A later launch hands its arguments to it over a socket named
//! for the profile in a short private directory; a watch there is held open until the copy quits.

use std::fs::{File, TryLockError};
use std::io::{Read as _, Write as _};
use std::net::Shutdown;
use std::os::fd::FromRawFd as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use tracing::{info, warn};

const TARGET: &str = "ducktape::app";
const LOCK: &str = "lock";
const TAKEN: &[u8] = b"taken";
const TAKEN_WHOLE: &[u8] = b"taken whole";
const WATCH: &str = "watch";
const WATCHING: &[u8] = b"watching";
pub(crate) const READY: &[u8] = b"ready";
pub(crate) const READY_FD: &str = "DUCKTAPE_READY_FD";
pub(crate) const PROFILE_FLAG: &str = "--profile";
pub(crate) const NODE_FLAG: &str = "--node";

static HELD: Mutex<Vec<File>> = Mutex::new(Vec::new());
static READY_PIPE: Mutex<Option<File>> = Mutex::new(None);

type Watchers = Arc<Mutex<Vec<UnixStream>>>;

pub(crate) enum Claim {
    Held(Profile),
    HandedOver,
    Busy(Busy),
}

pub(crate) enum Start {
    Now(Option<Profile>, Launch),
    WhenFree(Busy, Launch),
}

pub(crate) struct Busy {
    reason: String,
    activation: Option<String>,
    lock: File,
    socket: PathBuf,
}

impl Busy {
    pub(crate) fn reason(&self) -> &str {
        &self.reason
    }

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
    listener: Result<UnixListener, String>,
    watchers: Watchers,
}

/// What a launch's own flags chose: the profile it runs under and the node it starts on.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Chosen {
    pub(crate) profile: Option<String>,
    pub(crate) node: Option<String>,
}

/// A copy of a profile as a watch finds it.
pub(crate) enum Watch {
    /// Nothing listens on its socket.
    Absent,
    /// It answered the watch and holds this connection until it quits.
    Watching(UnixStream),
    /// It closed the watch without a word: a release that can't be watched.
    Unwatchable,
}

pub(crate) use crate::shell::Launch;

pub(crate) const ACTIVATION: [&str; 2] = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"];

pub(crate) fn chosen() -> Chosen {
    split(own_args()).0
}

pub(crate) fn named_flags(profile: Option<&str>) -> Vec<String> {
    profile
        .into_iter()
        .flat_map(|name| [PROFILE_FLAG.to_owned(), name.to_owned()])
        .collect()
}

fn own_args() -> Vec<String> {
    std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect()
}

fn split(args: Vec<String>) -> (Chosen, Vec<String>) {
    let mut chosen = Chosen::default();
    let mut rest = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            PROFILE_FLAG => chosen.profile = args.next(),
            NODE_FLAG => chosen.node = args.next(),
            _ => rest.push(arg),
        }
    }
    (chosen, rest)
}

pub(crate) fn launch() -> Launch {
    Launch {
        args: split(own_args()).1,
        activation: ACTIVATION
            .into_iter()
            .find_map(|name| std::env::var(name).ok().filter(|token| !token.is_empty())),
        notice: None,
    }
}

pub(crate) fn claim(launch: &Launch) -> Result<Claim, String> {
    let config = crate::backend::config_dir()?;
    let sockets = sockets_dir()?;
    claim_at(&config, &sockets, launch).map_err(|error| format!("{}: {error}", config.display()))
}

pub(crate) fn of_chain(chain: &str) -> Result<String, String> {
    chain
        .parse::<ducklink::ChainId>()
        .map(|chain| chain.authority())
        .map_err(|refused| format!("{chain:?} is no chain: {refused}"))
}

pub(crate) fn socket_of_profile(name: &str) -> Result<PathBuf, String> {
    Ok(socket_of(
        &crate::backend::config_dir_of(name)?,
        &sockets_dir()?,
    ))
}

pub(crate) fn watch(socket: &Path) -> Watch {
    let Ok(mut stream) = UnixStream::connect(socket) else {
        return Watch::Absent;
    };
    let mut said = Vec::new();
    let heard = serde_json::to_vec(WATCH)
        .map_err(std::io::Error::other)
        .and_then(|asked| stream.write_all(&asked))
        .and_then(|()| stream.shutdown(Shutdown::Write))
        .and_then(|()| {
            (&mut stream)
                .take(WATCHING.len() as u64)
                .read_to_end(&mut said)
        });
    let watching = heard.is_ok() && said == WATCHING;
    match watching {
        true => Watch::Watching(stream),
        false => Watch::Unwatchable,
    }
}

pub(crate) fn until_closed(mut watch: UnixStream) {
    let _ = std::io::copy(&mut watch, &mut std::io::sink());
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

pub(crate) fn let_ready_go() {
    READY_PIPE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
}

fn tell(pipe: Option<File>, bound: bool) {
    if let Some(mut pipe) = pipe.filter(|_| bound) {
        let _ = pipe.write_all(READY);
    }
}

pub(crate) fn seed(fresh: bool, node: Option<&str>) {
    let original = fresh.then(crate::backend::original_prefs).flatten();
    if let Some(prefs) = original {
        crate::backend::edit_prefs(|kept| *kept = prefs);
    }
    if let Some(node) = node {
        crate::backend::note_endpoint(started_on(crate::backend::recent_endpoints(), node));
    }
}

fn started_on(
    recent: Vec<crate::backend::RecentEndpoint>,
    node: &str,
) -> crate::backend::RecentEndpoint {
    recent
        .into_iter()
        .find(|known| known.url == node)
        .unwrap_or_else(|| crate::backend::RecentEndpoint {
            url: node.to_owned(),
            ..Default::default()
        })
}

fn sockets_dir() -> Result<PathBuf, String> {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        return Ok(PathBuf::from(runtime));
    }
    // SAFETY: getuid(2) takes nothing and cannot fail.
    let uid = unsafe { libc::getuid() };
    let dir = std::env::temp_dir().join(format!("ducktape-{uid}"));
    own_private(&dir, uid).map_err(|error| format!("{}: {error}", dir.display()))?;
    Ok(dir)
}

fn own_private(dir: &Path, uid: u32) -> std::io::Result<()> {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
    crate::os::private_dir(dir)?;
    let meta = std::fs::symlink_metadata(dir)?;
    match meta.is_dir() && meta.uid() == uid && meta.permissions().mode() & 0o777 == 0o700 {
        true => Ok(()),
        false => Err(std::io::Error::other(
            "not a directory of this user's alone",
        )),
    }
}

fn kept_sticky(socket: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = std::fs::metadata(socket)?.permissions().mode();
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(mode | 0o1000))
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
    match hand_over(&socket, launch) {
        Ok(()) => {
            info!(target: TARGET, event = "profile_handed_over", "the copy running this profile took this launch");
            Ok(Claim::HandedOver)
        }
        Err(reason) => {
            warn!(target: TARGET, event = "profile_busy", socket = %socket.display(), %reason, "another copy holds this profile and took nothing: this launch waits for it to quit");
            Ok(Claim::Busy(Busy {
                reason,
                activation: launch.activation.clone(),
                lock,
                socket,
            }))
        }
    }
}

pub(crate) fn hand_over(socket: &Path, launch: &Launch) -> Result<(), String> {
    let said = match ask(socket, launch)? {
        said if said == TAKEN => ask(socket, &launch.args)?,
        said => said,
    };
    match said == TAKEN || said == TAKEN_WHOLE {
        true => Ok(()),
        false => Err("it did not take this launch".into()),
    }
}

fn ask(socket: &Path, asked: &impl serde::Serialize) -> Result<Vec<u8>, String> {
    let mut stream = UnixStream::connect(socket).map_err(|error| error.to_string())?;
    let asked = serde_json::to_vec(asked).map_err(|error| error.to_string())?;
    let mut said = Vec::new();
    stream
        .write_all(&asked)
        .and_then(|()| stream.shutdown(Shutdown::Write))
        .and_then(|()| stream.read_to_end(&mut said))
        .map_err(|error| error.to_string())?;
    Ok(said)
}

fn a_watch(asked: &[u8]) -> bool {
    serde_json::from_slice::<String>(asked).is_ok_and(|word| word == WATCH)
}

fn hold(watchers: &Watchers, stream: UnixStream) {
    watchers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(stream);
}

fn read_launch(asked: &[u8]) -> Option<(Launch, &'static [u8])> {
    if let Ok(launch) = serde_json::from_slice::<Launch>(asked) {
        return Some((launch, TAKEN_WHOLE));
    }
    let args = serde_json::from_slice::<Vec<String>>(asked).ok()?;
    Some((
        Launch {
            args,
            activation: None,
            notice: None,
        },
        TAKEN,
    ))
}

impl Profile {
    fn bind(socket: &Path, lock: File) -> Self {
        let listener = match std::fs::remove_file(socket) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
        .and_then(|()| UnixListener::bind(socket))
        .map_err(|error| format!("{}: {error}", socket.display()));
        let pipe = READY_PIPE
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        tell(pipe, listener.is_ok());
        if listener.is_ok()
            && let Err(error) = kept_sticky(socket)
        {
            warn!(target: TARGET, event = "profile_socket_unsticky", socket = %socket.display(), %error, "a runtime-dir cleanup may remove this copy's socket");
        }
        if let Err(error) = &listener {
            warn!(target: TARGET, event = "profile_unbound", %error, "a later launch of this profile can't hand over to this copy");
        }
        Self {
            lock,
            listener,
            watchers: Watchers::default(),
        }
    }

    pub(crate) fn unbound(&self) -> Option<&str> {
        self.listener.as_ref().err().map(String::as_str)
    }

    pub(crate) fn serve(self, deliver: impl Fn(Launch) -> bool + Send + 'static) {
        let Self {
            lock,
            listener,
            watchers,
        } = self;
        HELD.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(lock);
        let Ok(listener) = listener else {
            return;
        };
        let served = std::thread::Builder::new()
            .name("profile".into())
            .spawn(move || serve_on(&listener, &watchers, &deliver));
        if let Err(error) = served {
            warn!(target: TARGET, event = "profile_unserved", %error, "a later launch of this profile can't hand over to this copy");
        }
    }
}

fn serve_on(listener: &UnixListener, watchers: &Watchers, deliver: &dyn Fn(Launch) -> bool) {
    for stream in listener.incoming() {
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                warn!(target: TARGET, event = "profile_unserved", %error, "a later launch of this profile can't hand over to this copy");
                return;
            }
        };
        let mut asked = Vec::new();
        if stream.read_to_end(&mut asked).is_err() {
            continue;
        }
        if a_watch(&asked) {
            if stream.write_all(WATCHING).is_ok() {
                hold(watchers, stream);
            }
            continue;
        }
        let Some((launch, answer)) = read_launch(&asked) else {
            warn!(target: TARGET, event = "profile_unread", bytes = asked.len(), "a later launch said what this copy can't read: the console comes forward, and the launch is not taken");
            deliver(Launch::default());
            continue;
        };
        if deliver(launch) {
            let _ = stream.write_all(answer);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn held(claim: Claim) -> Profile {
        match claim {
            Claim::Held(profile) => profile,
            Claim::HandedOver => panic!("handed over"),
            Claim::Busy(busy) => panic!("busy: {}", busy.reason),
        }
    }

    fn serving(profile: &Profile, deliver: impl Fn(Launch) -> bool + Send + 'static) {
        let listener = profile.listener.as_ref().unwrap().try_clone().unwrap();
        let watchers = profile.watchers.clone();
        std::thread::spawn(move || serve_on(&listener, &watchers, &deliver));
    }

    #[test]
    fn a_launchs_own_flags_choose_its_profile_and_node_and_are_not_handed_on() {
        let args = [
            "--profile",
            "duckpond-725bcad1",
            "--node",
            "https://node.test",
            "duck://duckpond-725bcad1/chat",
        ];
        let (chosen, rest) = split(args.map(String::from).into());
        let named = Chosen {
            profile: Some("duckpond-725bcad1".into()),
            node: Some("https://node.test".into()),
        };
        assert_eq!(chosen, named);
        assert_eq!(rest, ["duck://duckpond-725bcad1/chat"]);
    }

    #[test]
    fn a_chain_opened_apart_is_named_by_its_link_spelling_and_a_non_chain_by_nothing() {
        for spelled in ["duckpond#725bcad1", "duckpond-725bcad1"] {
            assert_eq!(of_chain(spelled).as_deref(), Ok("duckpond-725bcad1"));
        }
        assert_eq!(
            of_chain("my-net#0a1b2c3d").as_deref(),
            Ok("my-net-0a1b2c3d")
        );
        for refused in ["", "duckpond", "../x#725bcad1"] {
            assert!(of_chain(refused).is_err(), "{refused:?}");
        }
    }

    #[test]
    fn a_named_profile_is_passed_on_as_its_flag_and_none_as_nothing() {
        assert_eq!(
            named_flags(Some("duckpond-725bcad1")),
            ["--profile", "duckpond-725bcad1"]
        );
        assert!(named_flags(None).is_empty());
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
    fn a_node_named_at_launch_heads_the_recent_list_and_a_known_one_keeps_what_it_knew() {
        let known = crate::backend::RecentEndpoint {
            url: "https://known.test".into(),
            network: "known".into(),
            genesis: Some([1; 32]),
            ..Default::default()
        };
        assert_eq!(started_on(vec![known.clone()], "https://known.test"), known);
        let fresh = started_on(vec![known], "https://fresh.test");
        assert_eq!(fresh.url, "https://fresh.test");
        assert_eq!(fresh.genesis, None);
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_watch_is_answered_held_off_the_loop_and_closes_as_the_copy_quits() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        let (arrived, arrivals) = std::sync::mpsc::channel();
        serving(&first, move |launch| arrived.send(launch).is_ok());
        let socket = socket_of(config.path(), sockets.path());
        let Watch::Watching(watching) = watch(&socket) else {
            panic!("the watch was not answered");
        };
        let Watch::Watching(another) = watch(&socket) else {
            panic!("a second watch was not answered");
        };
        watching.set_nonblocking(true).unwrap();
        let held = (&watching).read(&mut [0]);
        assert!(
            matches!(&held, Err(error) if error.kind() == std::io::ErrorKind::WouldBlock),
            "a second watch closed the first: {held:?}"
        );
        watching.set_nonblocking(false).unwrap();
        let launch = Launch {
            args: vec!["duck://garage/chat".into()],
            activation: None,
            notice: None,
        };
        let second = claim_at(config.path(), sockets.path(), &launch).unwrap();
        assert!(
            matches!(second, Claim::HandedOver),
            "a launch is handed over while a watch is held"
        );
        assert_eq!(
            arrivals.recv().unwrap(),
            launch,
            "the watch raised the console"
        );
        let ended = std::thread::spawn(move || until_closed(watching));
        let also = std::thread::spawn(move || until_closed(another));
        first.watchers.lock().unwrap().clear();
        ended.join().unwrap();
        also.join().unwrap();
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_copy_that_closes_a_watch_without_a_word_cannot_be_watched_and_none_is_absent() {
        let sockets = tempfile::tempdir().unwrap();
        let socket = sockets.path().join("earlier.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            stream.read_to_end(&mut asked).unwrap();
        });
        assert!(matches!(watch(&socket), Watch::Unwatchable));
        assert!(matches!(
            watch(&sockets.path().join("none.sock")),
            Watch::Absent
        ));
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
    fn an_earlier_releases_launch_hands_its_link_over() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        let (arrived, arrivals) = std::sync::mpsc::channel();
        serving(&first, move |launch| arrived.send(launch).is_ok());
        let socket = socket_of(config.path(), sockets.path());
        assert_eq!(said(&socket, br#"["duck://garage/chat"]"#), TAKEN);
        let launch = arrivals.recv().unwrap();
        assert_eq!(launch.args, ["duck://garage/chat"]);
        assert_eq!(launch.activation, None);
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_launch_hands_its_link_to_an_earlier_release() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        let (arrived, arrivals) = std::sync::mpsc::channel();
        let listener = first.listener.as_ref().unwrap().try_clone().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let mut asked = Vec::new();
                stream.read_to_end(&mut asked).unwrap();
                let args: Vec<String> = serde_json::from_slice(&asked).unwrap_or_default();
                arrived.send(args).unwrap();
                stream.write_all(TAKEN).unwrap();
            }
        });
        let launch = Launch {
            args: vec!["duck://garage/chat".into()],
            activation: Some("x_TIME1".into()),
            notice: None,
        };
        let claim = claim_at(config.path(), sockets.path(), &launch).unwrap();
        assert!(matches!(claim, Claim::HandedOver));
        assert_eq!(arrivals.recv().unwrap(), Vec::<String>::new());
        assert_eq!(arrivals.recv().unwrap(), launch.args);
    }

    #[test]
    #[ignore = "needs a unix socket, which the pods sandbox refuses: integration.toml runs it"]
    fn a_launch_this_copy_cannot_read_raises_it_and_is_not_taken() {
        let (config, sockets) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let first = held(claim_at(config.path(), sockets.path(), &Launch::default()).unwrap());
        let (arrived, arrivals) = std::sync::mpsc::channel();
        serving(&first, move |launch| arrived.send(launch).is_ok());
        let socket = socket_of(config.path(), sockets.path());
        assert_ne!(said(&socket, b"{\"args\": 7}"), TAKEN_WHOLE);
        assert_eq!(arrivals.recv().unwrap(), Launch::default());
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
        let mode = std::fs::metadata(&socket).unwrap().permissions().mode();
        assert_eq!(mode & 0o1000, 0o1000, "mode {mode:o}");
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
        assert!(own_private(&dir, uid + 1).is_err(), "another user's");
        let file = root.path().join("file");
        std::fs::write(&file, b"").unwrap();
        assert!(own_private(&file, uid).is_err());
    }
}
