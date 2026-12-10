//! This computer's halo of each network the app is in: the `halo` of the ducktape release this build
//! names, fetched and checked as a founding's node is, run once per workspace `halos/<network>-<founded>`
//! under the ducktape home in a process group of its own, each step told to everyone hearing it.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use ducktape_host::contract::{Fetched, HaloAsked, HaloEnd, HaloStop, HaloTold, Halos};
use futures::channel::mpsc::UnboundedSender;

const HALOS: &str = "halos";
const BINARY: &str = "halo";
const KEY: &str = "key ";
const SERVING: &str = "http ";
const ENDPOINT_LOST: i32 = 75;

pub(crate) struct Processes {
    folders: Mutex<BTreeMap<PathBuf, Folder>>,
    gone: Condvar,
    binary: Mutex<Binary>,
}

#[derive(Default)]
struct Folder {
    hearing: Vec<UnboundedSender<HaloTold>>,
    run: Option<Running>,
}

#[derive(Default)]
struct Running {
    group: Option<libc::pid_t>,
    ended: Option<HaloEnd>,
    newest: Option<HaloTold>,
}

#[derive(Debug, PartialEq, Eq)]
enum Heard {
    Running,
    Fresh,
}

enum Binary {
    Unplaced,
    Placing(Vec<Placing>),
    Placed(PathBuf),
}

struct Placing {
    asked: HaloAsked,
    folder: PathBuf,
}

pub(crate) static PROCESSES: Processes = Processes {
    folders: Mutex::new(BTreeMap::new()),
    gone: Condvar::new(),
    binary: Mutex::new(Binary::Unplaced),
};

pub(crate) fn here() -> Option<&'static dyn Halos> {
    super::local_node::halo_release().map(|_| &PROCESSES as &dyn Halos)
}

pub(crate) fn folder_of(network: &str, founded: u64) -> Result<PathBuf, String> {
    let home = ducktape_home::root().map_err(said)?;
    Ok(home.join(HALOS).join(format!("{network}-{founded}")))
}

fn binary() -> Result<PathBuf, String> {
    let home = ducktape_home::root().map_err(said)?;
    Ok(home.join(HALOS).join(BINARY))
}

impl Halos for Processes {
    fn start(&self, asked: HaloAsked, told: UnboundedSender<HaloTold>) {
        let folder = match folder_of(&asked.network, asked.founded) {
            Ok(folder) => folder,
            Err(said) => return tell_end(&told, unstarted(said)),
        };
        let Some((release, platform)) = super::local_node::halo_release() else {
            let said = "This build names no ducktape release to run a halo from.".to_owned();
            return tell_end(&told, unstarted(said));
        };
        if self.hear(&folder, told) == Heard::Running {
            return;
        }
        let placing = Placing { asked, folder };
        let mut binary = self.binary();
        let placed = match &mut *binary {
            Binary::Placed(path) => Some(path.clone()),
            Binary::Placing(waiters) => {
                waiters.push(placing);
                return;
            }
            Binary::Unplaced => None,
        };
        match placed {
            Some(path) => {
                drop(binary);
                self.fetched(placing, Ok(path));
            }
            None => {
                *binary = Binary::Placing(vec![placing]);
                drop(binary);
                place(release, platform);
            }
        }
    }

    fn stop(&self, asked: &HaloAsked, end: HaloEnd) {
        if let Ok(folder) = folder_of(&asked.network, asked.founded) {
            self.ended(&mut self.folders(), &folder, end);
        }
    }

    fn leave(&self, asked: &HaloAsked, told: &UnboundedSender<HaloTold>) {
        if let Ok(folder) = folder_of(&asked.network, asked.founded) {
            self.left(&folder, told);
        }
    }
}

impl Processes {
    pub(crate) fn stopped(&self, folder: &Path) {
        let mut folders = self.folders();
        self.ended(&mut folders, folder, HaloEnd::Asked);
        while folders.get(folder).is_some_and(|it| it.run.is_some()) {
            folders = self
                .gone
                .wait(folders)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn folders(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Folder>> {
        self.folders
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn binary(&self) -> MutexGuard<'_, Binary> {
        self.binary
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn hear(&self, folder: &Path, told: UnboundedSender<HaloTold>) -> Heard {
        let mut folders = self.folders();
        let heard = folders.entry(folder.to_owned()).or_default();
        heard
            .hearing
            .retain(|it| !it.is_closed() && !it.same_receiver(&told));
        let run = match &heard.run {
            Some(running) => {
                if let Some(newest) = &running.newest {
                    let _ = told.unbounded_send(newest.clone());
                }
                Heard::Running
            }
            None => {
                heard.run = Some(Running::default());
                Heard::Fresh
            }
        };
        heard.hearing.push(told);
        run
    }

    fn left(&self, folder: &Path, told: &UnboundedSender<HaloTold>) {
        let mut folders = self.folders();
        let Some(heard) = folders.get_mut(folder) else {
            return;
        };
        heard
            .hearing
            .retain(|it| !it.is_closed() && !it.same_receiver(told));
        if !heard.hearing.is_empty() {
            return;
        }
        match heard.run.is_some() {
            true => self.ended(&mut folders, folder, HaloEnd::Asked),
            false => {
                folders.remove(folder);
            }
        }
    }

    fn tell(&self, folder: &Path, told: HaloTold) {
        let mut folders = self.folders();
        let Some(heard) = folders.get_mut(folder) else {
            return;
        };
        if let Some(running) = &mut heard.run {
            running.newest = Some(told.clone());
        }
        heard
            .hearing
            .retain(|it| it.unbounded_send(told.clone()).is_ok());
    }

    fn fetching(&self, percent: u8) {
        let placing: Vec<PathBuf> = match &*self.binary() {
            Binary::Placing(waiters) => waiters.iter().map(|it| it.folder.clone()).collect(),
            Binary::Unplaced | Binary::Placed(_) => Vec::new(),
        };
        for folder in placing {
            self.tell(&folder, HaloTold::Fetching(percent));
        }
    }

    fn placed(&self, placed: Result<PathBuf, String>) {
        let next = match &placed {
            Ok(path) => Binary::Placed(path.clone()),
            Err(_) => Binary::Unplaced,
        };
        let waiters = match std::mem::replace(&mut *self.binary(), next) {
            Binary::Placing(waiters) => waiters,
            Binary::Unplaced | Binary::Placed(_) => Vec::new(),
        };
        for placing in waiters {
            self.fetched(placing, placed.clone());
        }
    }

    fn ended(&self, folders: &mut BTreeMap<PathBuf, Folder>, folder: &Path, end: HaloEnd) {
        let Some(running) = folders.get_mut(folder).and_then(|it| it.run.as_mut()) else {
            return;
        };
        running.ended.get_or_insert(end);
        if let Some(group) = running.group {
            unsafe { libc::kill(-group, libc::SIGTERM) };
        }
    }

    fn finished(&self, folder: &Path, end: impl FnOnce(Option<HaloEnd>) -> HaloEnd) {
        let mut folders = self.folders();
        if let Some(heard) = folders.get_mut(folder) {
            let ended = heard.run.take().and_then(|it| it.ended);
            let told = HaloTold::Ended(end(ended));
            heard
                .hearing
                .retain(|it| it.unbounded_send(told.clone()).is_ok());
            if heard.hearing.is_empty() {
                folders.remove(folder);
            }
        }
        self.gone.notify_all();
    }

    fn fetched(&self, placing: Placing, placed: Result<PathBuf, String>) {
        let Placing { asked, folder } = placing;
        let asked_to_end = (self.folders().get(&folder))
            .and_then(|it| it.run.as_ref())
            .is_some_and(|it| it.ended.is_some());
        let binary = match (placed, asked_to_end) {
            (_, true) => return self.finished(&folder, |ended| ended.unwrap_or(HaloEnd::Asked)),
            (Err(why), false) => return self.finished(&folder, |_| unstarted(why)),
            (Ok(binary), false) => binary,
        };
        let name = format!("halo {}", asked.network);
        let watching = {
            let folder = folder.clone();
            std::thread::Builder::new()
                .name(name)
                .spawn(move || PROCESSES.watched(&asked, &binary, folder))
        };
        if let Err(error) = watching {
            self.finished(&folder, |_| unstarted(said(error)));
        }
    }

    fn watched(&'static self, asked: &HaloAsked, binary: &Path, folder: PathBuf) {
        let argv = argv(asked, &folder, binary, std::process::id());
        self.ran(&argv, folder);
    }

    fn ran(&'static self, argv: &[OsString], folder: PathBuf) {
        let mut child = match spawned(argv) {
            Ok(child) => child,
            Err(why) => return self.finished(&folder, |_| unstarted(why)),
        };
        let group = libc::pid_t::try_from(child.id()).ok();
        let asked_to_end = match self
            .folders()
            .get_mut(&folder)
            .and_then(|it| it.run.as_mut())
        {
            Some(running) => {
                running.group = group;
                running.ended.is_some()
            }
            None => true,
        };
        if let (true, Some(group)) = (asked_to_end, group) {
            unsafe { libc::kill(-group, libc::SIGTERM) };
        }
        let stdout = child.stdout.take();
        let serving = {
            let folder = folder.clone();
            std::thread::spawn(move || {
                let Some(stdout) = stdout else {
                    return;
                };
                let mut key = None;
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if let Some(said) = line.strip_prefix(KEY) {
                        key = Some(said.to_owned());
                    }
                    let Some(http) = line.strip_prefix(SERVING) else {
                        continue;
                    };
                    if let Some(key) = key.clone() {
                        let http = http.to_owned();
                        self.tell(&folder, HaloTold::Serving { key, http });
                    }
                }
            })
        };
        let last = last_line(&mut child);
        let _ = serving.join();
        let status = child.wait().map_err(said);
        self.finished(&folder, |ended| end_of(ended, status, last));
    }
}

fn place(release: &'static str, platform: &'static str) {
    let fetching: Fetched = Arc::new(|percent| PROCESSES.fetching(percent));
    rt::task::spawn(async move {
        let placed = match binary() {
            Ok(binary) => {
                let fetched =
                    super::local_node::halo_placed(release, platform, &binary, &fetching).await;
                fetched.map(|()| binary)
            }
            Err(said) => Err(said),
        };
        PROCESSES.placed(placed);
    });
}

fn spawned(argv: &[OsString]) -> Result<Child, String> {
    let (program, args) = argv.split_first().ok_or("no command")?;
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    dies_with_this_process(&mut command);
    command.spawn().map_err(said)
}

fn last_line(child: &mut Child) -> Option<String> {
    let stderr = child.stderr.take()?;
    let mut last = None;
    for line in BufReader::new(stderr).lines().map_while(Result::ok) {
        let said = line.trim();
        if !said.is_empty() {
            last = Some(said.to_owned());
        }
    }
    last
}

fn unstarted(why: String) -> HaloEnd {
    HaloEnd::Stopped(HaloStop::Unstarted(why))
}

fn tell_end(told: &UnboundedSender<HaloTold>, end: HaloEnd) {
    let _ = told.unbounded_send(HaloTold::Ended(end));
}

fn argv(asked: &HaloAsked, folder: &Path, binary: &Path, parent: u32) -> Vec<OsString> {
    let halo: Vec<OsString> = vec![
        binary.into(),
        "--workspace".into(),
        folder.into(),
        "--join".into(),
        asked.join.clone().into(),
        "--owner".into(),
        asked.owner.to_string().into(),
        "--http".into(),
        "127.0.0.1:0".into(),
        "--halo".into(),
        "0.0.0.0:0".into(),
    ];
    match cfg!(target_os = "macos") {
        true => {
            let keep: Vec<OsString> = vec![
                binary.into(),
                "keep".into(),
                "--parent".into(),
                parent.to_string().into(),
                "--".into(),
            ];
            keep.into_iter().chain(halo).collect()
        }
        false => halo,
    }
}

#[cfg(target_os = "linux")]
fn dies_with_this_process(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
    unsafe {
        command.pre_exec(
            || match libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) {
                0 => Ok(()),
                _ => Err(std::io::Error::last_os_error()),
            },
        );
    }
}

#[cfg(not(target_os = "linux"))]
fn dies_with_this_process(command: &mut Command) {
    use std::os::unix::process::CommandExt as _;
    command.process_group(0);
}

fn end_of(
    ended: Option<HaloEnd>,
    status: Result<ExitStatus, String>,
    last: Option<String>,
) -> HaloEnd {
    if let Some(ended) = ended {
        return ended;
    }
    let status = match status {
        Ok(status) => status,
        Err(said) => return HaloEnd::Stopped(HaloStop::Exited(said)),
    };
    match status.code() == Some(ENDPOINT_LOST) {
        true => HaloEnd::EndpointLost,
        false => {
            let last = last.unwrap_or_else(|| format!("The halo ended: {status}."));
            HaloEnd::Stopped(HaloStop::Exited(last))
        }
    }
}

fn said(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures::channel::mpsc::{UnboundedReceiver, unbounded};
    use std::os::unix::process::ExitStatusExt as _;

    fn exited(code: i32) -> Result<ExitStatus, String> {
        Ok(ExitStatus::from_raw(code << 8))
    }

    fn exit_said(said: &str) -> HaloEnd {
        HaloEnd::Stopped(HaloStop::Exited(said.to_owned()))
    }

    fn told_so_far(hearing: &mut UnboundedReceiver<HaloTold>) -> Vec<HaloTold> {
        let mut told = Vec::new();
        while let Ok(it) = hearing.try_recv() {
            told.push(it);
        }
        told
    }

    fn ended(folder: &Path) -> Option<HaloEnd> {
        let folders = PROCESSES.folders();
        let running = folders.get(folder).and_then(|it| it.run.as_ref());
        running.and_then(|it| it.ended.clone())
    }

    fn serving() -> HaloTold {
        HaloTold::Serving {
            key: "0c6f".to_owned(),
            http: "http://127.0.0.1:1".to_owned(),
        }
    }

    #[test]
    fn only_the_endpoint_lost_code_ends_as_lost_and_an_asked_end_is_asked_whatever_its_code() {
        assert_eq!(
            end_of(None, exited(ENDPOINT_LOST), None),
            HaloEnd::EndpointLost
        );
        let said = Some("halo: no owner".to_owned());
        assert_eq!(
            end_of(None, exited(1), said.clone()),
            exit_said("halo: no owner")
        );
        let asked = end_of(Some(HaloEnd::Asked), exited(ENDPOINT_LOST), said);
        assert_eq!(asked, HaloEnd::Asked);
        let killed = Ok(ExitStatus::from_raw(libc::SIGTERM));
        assert!(matches!(
            end_of(None, killed, None),
            HaloEnd::Stopped(HaloStop::Exited(_))
        ));
        let unwaited = end_of(None, Err("no child".to_owned()), None);
        assert_eq!(unwaited, exit_said("no child"));
    }

    fn heard(folder: &str, script: &str) -> Vec<HaloTold> {
        let folder = std::env::temp_dir().join(folder);
        let (told, mut hearing) = unbounded();
        assert_eq!(PROCESSES.hear(&folder, told), Heard::Fresh);
        let argv: Vec<OsString> = vec!["sh".into(), "-c".into(), script.into()];
        PROCESSES.ran(&argv, folder.clone());
        let ran = PROCESSES.folders().get(&folder).map(|it| it.run.is_some());
        assert_eq!(ran, Some(false));
        told_so_far(&mut hearing)
    }

    #[test]
    fn one_placement_answers_every_start_waiting_on_it() {
        let mut hearing = Vec::new();
        let mut waiters = Vec::new();
        for network in ["placing-a", "placing-b"] {
            let folder = std::env::temp_dir().join(network);
            let (told, heard) = unbounded();
            assert_eq!(PROCESSES.hear(&folder, told), Heard::Fresh);
            let asked = HaloAsked {
                network: network.to_owned(),
                founded: 1,
                join: String::new(),
                owner: 21,
            };
            waiters.push(Placing { asked, folder });
            hearing.push(heard);
        }
        *PROCESSES.binary() = Binary::Placing(waiters);
        PROCESSES.fetching(30);
        PROCESSES.placed(Err("offline".to_owned()));
        assert!(matches!(*PROCESSES.binary(), Binary::Unplaced));
        let offline = HaloTold::Ended(unstarted("offline".to_owned()));
        for mut heard in hearing {
            let heard = told_so_far(&mut heard);
            assert_eq!(heard, vec![HaloTold::Fetching(30), offline.clone()]);
        }
    }

    #[test]
    fn one_halo_per_folder_heard_by_every_start_until_stopped_or_left_by_its_last_hearer() {
        let folder = std::env::temp_dir().join("halo-heard-twice");
        let (first, mut first_heard) = unbounded();
        assert_eq!(PROCESSES.hear(&folder, first.clone()), Heard::Fresh);
        PROCESSES.tell(&folder, serving());
        let (second, mut second_heard) = unbounded();
        assert_eq!(PROCESSES.hear(&folder, second.clone()), Heard::Running);
        assert_eq!(told_so_far(&mut first_heard), vec![serving()]);
        assert_eq!(told_so_far(&mut second_heard), vec![serving()]);
        PROCESSES.left(&folder, &first);
        assert_eq!(ended(&folder), None);
        PROCESSES.left(&folder, &second);
        assert_eq!(ended(&folder), Some(HaloEnd::Asked));
        PROCESSES.finished(&folder, |ended| ended.unwrap_or(HaloEnd::Asked));
        assert!(!PROCESSES.folders().contains_key(&folder));

        let unlisted = HaloEnd::Stopped(HaloStop::Unlisted("503: not listed".to_owned()));
        assert_eq!(PROCESSES.hear(&folder, first.clone()), Heard::Fresh);
        assert_eq!(PROCESSES.hear(&folder, second.clone()), Heard::Running);
        PROCESSES.ended(&mut PROCESSES.folders(), &folder, unlisted.clone());
        PROCESSES.ended(&mut PROCESSES.folders(), &folder, HaloEnd::Asked);
        PROCESSES.finished(&folder, |ended| ended.unwrap_or(HaloEnd::Asked));
        let told = vec![HaloTold::Ended(unlisted)];
        assert_eq!(told_so_far(&mut first_heard), told);
        assert_eq!(told_so_far(&mut second_heard), told);
        assert_eq!(PROCESSES.hear(&folder, first), Heard::Fresh);
    }

    #[test]
    fn a_halo_is_heard_from_its_key_and_address_to_the_end_its_exit_code_names() {
        let lost = "echo key 0c6f; echo http http://127.0.0.1:1; echo 'halo: lost' >&2; exit 75";
        let ended = HaloTold::Ended(HaloEnd::EndpointLost);
        assert_eq!(heard("halo-lost", lost), vec![serving(), ended]);
        let failed = "echo 'halo: no owner' >&2; exit 1";
        let ended = HaloTold::Ended(exit_said("halo: no owner"));
        assert_eq!(heard("halo-failed", failed), vec![ended]);
        let keyless = "echo http http://127.0.0.1:1; exit 1";
        let unsaid = heard("halo-keyless", keyless);
        assert!(matches!(
            unsaid.as_slice(),
            [HaloTold::Ended(HaloEnd::Stopped(HaloStop::Exited(_)))]
        ));
    }

    #[test]
    fn the_halo_runs_the_release_binary_on_its_own_workspace_joined_through_the_apps_node() {
        let asked = HaloAsked {
            network: "duckpond".to_owned(),
            founded: 7,
            join: "https://node.example".to_owned(),
            owner: 21,
        };
        let folder = PathBuf::from("/home/p/.ducktape/halos/duckpond-7");
        let binary = PathBuf::from("/home/p/.ducktape/halos/halo");
        let argv = argv(&asked, &folder, &binary, 99);
        let words: Vec<String> = argv
            .iter()
            .map(|it| it.to_string_lossy().into_owned())
            .collect();
        let halo = [
            "/home/p/.ducktape/halos/halo",
            "--workspace",
            "/home/p/.ducktape/halos/duckpond-7",
            "--join",
            "https://node.example",
            "--owner",
            "21",
            "--http",
            "127.0.0.1:0",
            "--halo",
            "0.0.0.0:0",
        ];
        let kept = [
            "/home/p/.ducktape/halos/halo",
            "keep",
            "--parent",
            "99",
            "--",
        ];
        let expected: Vec<&str> = match cfg!(target_os = "macos") {
            true => kept.iter().chain(halo.iter()).copied().collect(),
            false => halo.to_vec(),
        };
        assert_eq!(words, expected);
    }
}
