//! The copies opened separately as processes: each found by its profile's socket, else started as
//! this executable under that profile on its node, and watched over that socket on a thread.

use super::{Copies, Heard};
use crate::profile::{Launch, Watch};
use futures::channel::mpsc::UnboundedSender;
use std::io::Read as _;
use std::os::fd::AsRawFd as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const TARGET: &str = "ducktape::app";
const NOT_STARTED: &str = "it did not start; the app.log of its profile says why";

pub(crate) struct Processes {
    heard: UnboundedSender<Heard>,
}

impl Processes {
    pub(crate) fn new(heard: UnboundedSender<Heard>) -> Self {
        Self { heard }
    }
}

impl Copies for Processes {
    fn reach(&self, chain: &str, node: &str, link: Option<String>) {
        let (owned, node, heard) = (chain.to_owned(), node.to_owned(), self.heard.clone());
        let reaching = std::thread::Builder::new()
            .name("apart".into())
            .spawn(move || reach(owned, node, link, &heard));
        if let Err(error) = reaching {
            let failed = Heard::Failed {
                chain: chain.to_owned(),
                reason: error.to_string(),
            };
            let _ = self.heard.unbounded_send(failed);
        }
    }

    fn hand(&self, chain: &str, link: Option<String>) {
        let chain = chain.to_owned();
        let handing = std::thread::Builder::new()
            .name("apart".into())
            .spawn(move || {
                let launch = Launch {
                    args: link.into_iter().collect(),
                    activation: None,
                };
                let handed = crate::profile::of_chain(&chain)
                    .and_then(|profile| crate::profile::socket_of_profile(&profile))
                    .and_then(|socket| crate::profile::hand_over(&socket, &launch));
                if let Err(reason) = handed {
                    tracing::warn!(target: TARGET, event = "apart_unhanded", %chain, %reason, "the copy opened separately took nothing");
                }
            });
        if let Err(error) = handing {
            tracing::warn!(target: TARGET, event = "apart_unhanded", %error, "nothing was handed to the copy opened separately");
        }
    }
}

fn reach(chain: String, node: String, link: Option<String>, heard: &UnboundedSender<Heard>) {
    let found = crate::profile::of_chain(&chain).and_then(|profile| {
        crate::profile::socket_of_profile(&profile).map(|socket| (profile, socket))
    });
    let (profile, socket) = match found {
        Ok(found) => found,
        Err(reason) => {
            let _ = heard.unbounded_send(Heard::Failed { chain, reason });
            return;
        }
    };
    let watched = match crate::profile::watch(&socket) {
        Watch::Absent => match start(&profile, &node, link.as_deref()) {
            Ok(()) => crate::profile::watch(&socket),
            Err(reason) => {
                let _ = heard.unbounded_send(Heard::Failed { chain, reason });
                return;
            }
        },
        running => {
            hand_link(&socket, link);
            running
        }
    };
    let last = match watched {
        Watch::Watching(watching) => {
            let answered = Heard::Watching {
                chain: chain.clone(),
                node,
            };
            let _ = heard.unbounded_send(answered);
            crate::profile::until_closed(watching);
            Heard::Ended(chain)
        }
        Watch::Unwatchable => Heard::Unwatchable(chain),
        Watch::Absent => Heard::Failed {
            chain,
            reason: NOT_STARTED.into(),
        },
    };
    let _ = heard.unbounded_send(last);
}

fn hand_link(socket: &Path, link: Option<String>) {
    let Some(link) = link else {
        return;
    };
    let launch = Launch {
        args: vec![link],
        activation: None,
    };
    if let Err(reason) = crate::profile::hand_over(socket, &launch) {
        tracing::warn!(target: TARGET, event = "apart_unhanded", %reason, "the copy opened separately did not take its link");
    }
}

fn start(profile: &str, node: &str, link: Option<&str>) -> Result<(), String> {
    let (mut ready, said) = std::io::pipe().map_err(|error| error.to_string())?;
    let handed = said.as_raw_fd();
    let mut command = Command::new(own_exe()?);
    command
        .args([
            crate::profile::PROFILE_FLAG,
            profile,
            crate::profile::NODE_FLAG,
            node,
        ])
        .args(link)
        .env(crate::profile::READY_FD, handed.to_string())
        .env_remove("DUCKTAPE_RPC")
        .stdin(Stdio::null())
        .process_group(0);
    for name in crate::profile::ACTIVATION {
        command.env_remove(name);
    }
    // SAFETY: the hook runs in the child between fork and exec and calls only fcntl(2), which is
    // async-signal-safe, on the one descriptor the child keeps.
    unsafe {
        command.pre_exec(move || match libc::fcntl(handed, libc::F_SETFD, 0) {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let mut child = command.spawn().map_err(|error| error.to_string())?;
    drop(said);
    let reaped = std::thread::Builder::new()
        .name("apart-reap".into())
        .spawn(move || child.wait());
    if let Err(error) = reaped {
        tracing::warn!(target: TARGET, event = "apart_unreaped", %error, "the copy opened separately is not waited for");
    }
    let mut word = Vec::new();
    let _ = (&mut ready)
        .take(crate::profile::READY.len() as u64)
        .read_to_end(&mut word);
    let listening = word == crate::profile::READY;
    tracing::info!(target: TARGET, event = "apart_started", %profile, listening, "a copy opened separately started");
    Ok(())
}

#[cfg(target_os = "macos")]
fn own_exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|error| error.to_string())
}

#[cfg(not(target_os = "macos"))]
fn own_exe() -> Result<PathBuf, String> {
    Ok(crate::update::Layout::launch_command())
}
