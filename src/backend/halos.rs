//! This computer's halo of each network the app is in: the `halo` of the ducktape release this build
//! names, fetched and checked as a founding's node is, run in a process group of its own on the
//! workspace `halos/<network>-<founded>` under the ducktape home.
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

use ducktape_host::contract::{Fetched, HaloAsked, HaloEnd, HaloTold, Halos};
use futures::channel::mpsc::UnboundedSender;

const HALOS: &str = "halos";
const BINARY: &str = "halo";
const KEY: &str = "key ";
const SERVING: &str = "http ";
const ENDPOINT_LOST: i32 = 75;

pub(crate) struct Processes {
    held: Mutex<BTreeMap<PathBuf, Held>>,
    gone: Condvar,
    binary: Mutex<Binary>,
}

struct Held {
    group: Option<libc::pid_t>,
    ended: Option<HaloEnd>,
}

enum Binary {
    Unplaced,
    Placing(Vec<Waiting>),
    Placed(PathBuf),
}

struct Waiting {
    asked: HaloAsked,
    folder: PathBuf,
    told: UnboundedSender<HaloTold>,
}

pub(crate) static PROCESSES: Processes = Processes {
    held: Mutex::new(BTreeMap::new()),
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
            Err(said) => return failed(&told, said),
        };
        let Some((release, platform)) = super::local_node::halo_release() else {
            return failed(
                &told,
                "This build names no ducktape release to run a halo from.".to_owned(),
            );
        };
        let fresh = Held {
            group: None,
            ended: None,
        };
        self.held().insert(folder.clone(), fresh);
        let waiting = Waiting {
            asked,
            folder,
            told,
        };
        let mut binary = self.binary();
        let placed = match &mut *binary {
            Binary::Placed(path) => Some(path.clone()),
            Binary::Placing(waiters) => {
                waiters.push(waiting);
                return;
            }
            Binary::Unplaced => None,
        };
        match placed {
            Some(path) => {
                drop(binary);
                self.fetched(waiting, Ok(path));
            }
            None => {
                *binary = Binary::Placing(vec![waiting]);
                drop(binary);
                place(release, platform);
            }
        }
    }

    fn stop(&self, asked: &HaloAsked) {
        if let Ok(folder) = folder_of(&asked.network, asked.founded) {
            self.ended(&mut self.held(), &folder, HaloEnd::Asked);
        }
    }
}

impl Processes {
    pub(crate) fn stopped(&self, folder: &Path) {
        let mut held = self.held();
        self.ended(&mut held, folder, HaloEnd::Asked);
        while held.contains_key(folder) {
            held = self
                .gone
                .wait(held)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn binary(&self) -> MutexGuard<'_, Binary> {
        self.binary
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn fetching(&self, percent: u8) {
        if let Binary::Placing(waiters) = &*self.binary() {
            for waiting in waiters {
                let _ = waiting.told.unbounded_send(HaloTold::Fetching(percent));
            }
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
        for waiting in waiters {
            self.fetched(waiting, placed.clone());
        }
    }

    fn held(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Held>> {
        self.held
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn ended(&self, held: &mut BTreeMap<PathBuf, Held>, folder: &Path, end: HaloEnd) {
        let Some(running) = held.get_mut(folder) else {
            return;
        };
        running.ended.get_or_insert(end);
        if let Some(group) = running.group {
            unsafe { libc::kill(-group, libc::SIGTERM) };
        }
    }

    fn gone(&self, folder: &Path) -> Option<HaloEnd> {
        let mut held = self.held();
        let ended = held.remove(folder).and_then(|it| it.ended);
        self.gone.notify_all();
        ended
    }

    fn fetched(&self, waiting: Waiting, placed: Result<PathBuf, String>) {
        let Waiting {
            asked,
            folder,
            told,
        } = waiting;
        let asked_to_end = (self.held().get(&folder)).and_then(|it| it.ended.clone());
        let binary = match (placed, asked_to_end) {
            (_, Some(ended)) => {
                self.gone(&folder);
                return tell_end(&told, ended);
            }
            (Err(said), None) => {
                self.gone(&folder);
                return failed(&told, said);
            }
            (Ok(binary), None) => binary,
        };
        let name = format!("halo {}", asked.network);
        let watching = {
            let (folder, told) = (folder.clone(), told.clone());
            std::thread::Builder::new()
                .name(name)
                .spawn(move || PROCESSES.watched(&asked, &binary, folder, told))
        };
        if let Err(error) = watching {
            self.gone(&folder);
            failed(&told, said(error));
        }
    }

    fn watched(
        &self,
        asked: &HaloAsked,
        binary: &Path,
        folder: PathBuf,
        told: UnboundedSender<HaloTold>,
    ) {
        let argv = argv(asked, &folder, binary, std::process::id());
        self.ran(&argv, folder, told);
    }

    fn ran(&self, argv: &[OsString], folder: PathBuf, told: UnboundedSender<HaloTold>) {
        let mut child = match spawned(argv) {
            Ok(child) => child,
            Err(said) => {
                self.gone(&folder);
                return failed(&told, said);
            }
        };
        let group = libc::pid_t::try_from(child.id()).ok();
        let asked_to_end = match self.held().get_mut(&folder) {
            Some(running) => {
                running.group = group;
                running.ended.is_some()
            }
            None => true,
        };
        if asked_to_end {
            self.ended(&mut self.held(), &folder, HaloEnd::Asked);
        }
        let stdout = child.stdout.take();
        let serving = {
            let told = told.clone();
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
                        let _ = told.unbounded_send(HaloTold::Serving { key, http });
                    }
                }
            })
        };
        let last = last_line(&mut child);
        let _ = serving.join();
        let status = child.wait().map_err(said);
        let ended = self.gone(&folder);
        tell_end(&told, end_of(ended, status, last));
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

fn failed(told: &UnboundedSender<HaloTold>, said: String) {
    tell_end(told, HaloEnd::Failed(said));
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
        Err(said) => return HaloEnd::Failed(said),
    };
    match status.code() == Some(ENDPOINT_LOST) {
        true => HaloEnd::EndpointLost,
        false => HaloEnd::Failed(last.unwrap_or_else(|| format!("The halo ended: {status}."))),
    }
}

fn said(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt as _;

    fn exited(code: i32) -> Result<ExitStatus, String> {
        Ok(ExitStatus::from_raw(code << 8))
    }

    #[test]
    fn only_the_endpoint_lost_code_ends_as_lost_and_an_asked_end_is_asked_whatever_its_code() {
        assert_eq!(
            end_of(None, exited(ENDPOINT_LOST), None),
            HaloEnd::EndpointLost
        );
        let said = Some("halo: no owner".to_owned());
        let failed = HaloEnd::Failed("halo: no owner".to_owned());
        assert_eq!(end_of(None, exited(1), said.clone()), failed);
        let asked = end_of(Some(HaloEnd::Asked), exited(ENDPOINT_LOST), said);
        assert_eq!(asked, HaloEnd::Asked);
        let killed = Ok(ExitStatus::from_raw(libc::SIGTERM));
        assert!(matches!(end_of(None, killed, None), HaloEnd::Failed(_)));
        let unwaited = end_of(None, Err("no child".to_owned()), None);
        assert_eq!(unwaited, HaloEnd::Failed("no child".to_owned()));
    }

    fn heard(folder: &str, script: &str) -> Vec<HaloTold> {
        let folder = std::env::temp_dir().join(folder);
        let fresh = Held {
            group: None,
            ended: None,
        };
        PROCESSES.held().insert(folder.clone(), fresh);
        let (told, hearing) = futures::channel::mpsc::unbounded();
        let argv: Vec<OsString> = vec!["sh".into(), "-c".into(), script.into()];
        PROCESSES.ran(&argv, folder.clone(), told);
        assert!(!PROCESSES.held().contains_key(&folder));
        futures::executor::block_on(futures::StreamExt::collect(hearing))
    }

    #[test]
    fn one_placement_answers_every_start_waiting_on_it() {
        let mut hearing = Vec::new();
        let mut waiters = Vec::new();
        for network in ["placing-a", "placing-b"] {
            let folder = std::env::temp_dir().join(network);
            let fresh = Held {
                group: None,
                ended: None,
            };
            PROCESSES.held().insert(folder.clone(), fresh);
            let (told, heard) = futures::channel::mpsc::unbounded();
            let asked = HaloAsked {
                network: network.to_owned(),
                founded: 1,
                join: String::new(),
                owner: 21,
            };
            waiters.push(Waiting {
                asked,
                folder,
                told,
            });
            hearing.push(heard);
        }
        *PROCESSES.binary() = Binary::Placing(waiters);
        PROCESSES.fetching(30);
        PROCESSES.placed(Err("offline".to_owned()));
        assert!(matches!(*PROCESSES.binary(), Binary::Unplaced));
        let failed = HaloTold::Ended(HaloEnd::Failed("offline".to_owned()));
        for heard in hearing {
            let heard: Vec<HaloTold> =
                futures::executor::block_on(futures::StreamExt::collect(heard));
            assert_eq!(heard, vec![HaloTold::Fetching(30), failed.clone()]);
        }
    }

    #[test]
    fn a_halo_is_heard_from_its_key_and_address_to_the_end_its_exit_code_names() {
        let lost = "echo key 0c6f; echo http http://127.0.0.1:1; echo 'halo: lost' >&2; exit 75";
        let serving = HaloTold::Serving {
            key: "0c6f".to_owned(),
            http: "http://127.0.0.1:1".to_owned(),
        };
        let ended = HaloTold::Ended(HaloEnd::EndpointLost);
        assert_eq!(heard("halo-lost", lost), vec![serving, ended]);
        let failed = "echo 'halo: no owner' >&2; exit 1";
        let ended = HaloTold::Ended(HaloEnd::Failed("halo: no owner".to_owned()));
        assert_eq!(heard("halo-failed", failed), vec![ended]);
        let keyless = "echo http http://127.0.0.1:1; exit 1";
        let unsaid = heard("halo-keyless", keyless);
        assert!(matches!(
            unsaid.as_slice(),
            [HaloTold::Ended(HaloEnd::Failed(_))]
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
