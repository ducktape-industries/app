//! The boot step, before gpui starts: it runs [`step`] on [`Event::Boot`], performs the flip or rollback it is told and
//! makes sure the image that goes on is the release the install path names: `exec` on Linux, a new launch on macOS.
//! It never strands the user: what it cannot do stops the updater for this start alone, and the app goes on.

use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Command as Process;

use ducktape_updater::{Command, Event, Phase, Sha, SwapState, step};
use tracing::{debug, info, warn};

use super::{Layout, Refusal, TARGET};

const CONTRADICTED: [&str; 2] = ["install_path_unknown", "install_path_mismatch"];

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Boot {
    Off,
    Elsewhere,
    Run(Phase),
    Exec(PathBuf),
}

pub(crate) fn boot() {
    let (Some(layout), Ok(own)) = (Layout::host(), std::env::current_exe()) else {
        return;
    };
    let own_id = match super::file_id(&own) {
        Ok(own_id) => own_id,
        Err(refusal) => return super::channel::stopped(&refusal),
    };
    let booted = match boot_at(&layout, &own) {
        Ok(Boot::Exec(exe)) => {
            let refusal = start(&layout, &exe);
            warn!(target: TARGET, event = "app_update_refused", reason = refusal.reason, detail = %refusal.detail, "the release did not start");
            match start_refused_at(&layout, own_id) {
                Ok(Boot::Exec(_)) => Err(refusal),
                went_back => went_back,
            }
        }
        booted => booted,
    };
    match booted {
        Ok(Boot::Off | Boot::Exec(_)) => {
            debug!(target: TARGET, event = "app_update_off", "not an installed copy: the updater is off");
        }
        Ok(Boot::Elsewhere) => {
            debug!(target: TARGET, event = "app_update_held", "another process runs this install's updater");
            super::channel::elsewhere();
            take_over(layout, own, own_id);
        }
        Ok(Boot::Run(phase)) => super::channel::arm(layout, phase),
        Err(refusal) => stop(&layout, &refusal),
    }
}

fn stop(layout: &Layout, refusal: &Refusal) {
    super::let_go_install(layout);
    super::channel::stopped(refusal);
}

fn start(layout: &Layout, exe: &Path) -> Refusal {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if cfg!(target_os = "macos") {
        let bundle = layout.installed_bundle();
        info!(target: TARGET, event = "app_update_launch", bundle = %bundle.display());
        super::let_go_install(layout);
        return match super::macos::open_new(&bundle, &args) {
            Ok(()) => std::process::exit(0),
            Err(said) => Refusal::new("launch_failed", said),
        };
    }
    info!(target: TARGET, event = "app_update_exec", exe = %exe.display());
    let error = Process::new(exe).args(args).exec();
    Refusal::io("exec_failed", exe, &error)
}

pub(super) fn start_refused_at(layout: &Layout, own_id: (u64, u64)) -> Result<Boot, Refusal> {
    if !super::hold_install(layout)? {
        return Ok(Boot::Elsewhere);
    }
    let phase = super::read_state(&layout.state_path())?.ok_or_else(|| state_missing(layout))?;
    settle(layout, own_id, phase, Event::StartRefused)
}

fn state_missing(layout: &Layout) -> Refusal {
    Refusal::new(
        "state_missing",
        format!("{} does not exist", layout.state_path().display()),
    )
}

fn take_over(layout: Layout, own: PathBuf, own_id: (u64, u64)) {
    let waiting = std::thread::Builder::new()
        .name("updater-wait".into())
        .spawn(move || {
            let taken =
                super::wait_install(&layout).and_then(|()| takeover_at(&layout, &own, own_id));
            match taken {
                Ok(Some(phase)) => {
                    info!(target: TARGET, event = "app_update_taken_over");
                    super::channel::took_over(layout, phase);
                }
                Ok(None) => stop(
                    &layout,
                    &Refusal::new(
                        "another_release_installed",
                        "the install names another release than the one that runs",
                    ),
                ),
                Err(refusal) => stop(&layout, &refusal),
            }
        });
    if let Err(error) = waiting {
        super::channel::stopped(&Refusal::new("no_thread", error.to_string()));
    }
}

pub(super) fn takeover_at(
    layout: &Layout,
    own: &Path,
    own_id: (u64, u64),
) -> Result<Option<Phase>, Refusal> {
    let runs_what_is_installed = super::file_id(&layout.app_exe())? == own_id;
    if !runs_what_is_installed {
        return Ok(None);
    }
    let read = super::read_state(&layout.state_path())?;
    phase_of_this_install(layout, own, read).map(Some)
}

fn phase_of_this_install(
    layout: &Layout,
    own: &Path,
    read: Option<Phase>,
) -> Result<Phase, Refusal> {
    if cfg!(not(target_os = "macos")) {
        return read.ok_or_else(|| state_missing(layout));
    }
    let running = super::digest_file(own)?;
    match read.filter(|phase| super::macos::describes(layout, phase, running)) {
        Some(phase) => Ok(phase),
        None => super::install::adopt(layout, own),
    }
}

pub(super) fn boot_at(layout: &Layout, own: &Path) -> Result<Boot, Refusal> {
    let has_state = std::fs::symlink_metadata(layout.state_path()).is_ok();
    if !(layout.owns(own) && (has_state || cfg!(target_os = "macos"))) {
        return Ok(Boot::Off);
    }
    if !super::hold_install(layout)? {
        return Ok(Boot::Elsewhere);
    }
    let own_id = super::file_id(own)?;
    let read = match super::read_state(&layout.state_path()) {
        Err(refusal) if refusal.reason == "state_invalid" => Some(rebuilt(layout, own, &refusal)?),
        read => read?,
    };
    let phase = phase_of_this_install(layout, own, read)?;
    let first = match &phase {
        Phase::Staged(staged) if staged.channel != super::channel::read_channel(layout).name() => {
            warn!(target: TARGET, event = "app_update_refused", reason = "other_channel", staged = %staged.staged, channel = %staged.channel, "the device follows another channel now; not flipped");
            Event::ChannelChanged
        }
        Phase::Staged(staged) if !staged.asked && !super::channel::read_automatic(layout) => {
            info!(target: TARGET, event = "app_update_dropped", reason = "not_automatic", staged = %staged.staged, "updating automatically is off and nobody asked for it; not flipped");
            Event::AutomaticOff
        }
        _ => Event::Boot,
    };
    match settle(layout, own_id, phase, first) {
        Err(refusal) if CONTRADICTED.contains(&refusal.reason) => {
            let phase = rebuilt(layout, own, &refusal)?;
            settle(layout, own_id, phase, Event::Boot)
        }
        settled => settled,
    }
}

fn rebuilt(layout: &Layout, own: &Path, refusal: &Refusal) -> Result<Phase, Refusal> {
    warn!(target: TARGET, event = "app_update_state_rebuilt", reason = refusal.reason, detail = %refusal.detail, "rebuilt from the install on disk");
    super::install::rebuild(layout, own)
}

fn settle(
    layout: &Layout,
    own_id: (u64, u64),
    phase: Phase,
    first: Event,
) -> Result<Boot, Refusal> {
    let phase = drive(layout, phase, first)?;
    if cfg!(not(target_os = "macos")) {
        let points_at = super::read_link(&layout.current_link())?;
        let names = Layout::link_target(phase.current());
        if points_at.as_deref() != Some(names.as_path()) {
            return Err(Refusal::new(
                "install_path_mismatch",
                format!(
                    "{} points at {points_at:?}, not {}",
                    layout.current_link().display(),
                    names.display()
                ),
            ));
        }
    }
    let exe = layout.app_exe();
    super::require_executable(&exe)?;
    match super::file_id(&exe)? == own_id {
        true => Ok(Boot::Run(phase)),
        false => Ok(Boot::Exec(exe)),
    }
}

fn drive(layout: &Layout, mut phase: Phase, first: Event) -> Result<Phase, Refusal> {
    let mut next = Some(first);
    while let Some(event) = next.take() {
        let (_, commands) = step(phase.clone(), event);
        next = perform(layout, commands, &mut phase)?;
    }
    Ok(phase)
}

fn perform(
    layout: &Layout,
    commands: Vec<Command>,
    phase: &mut Phase,
) -> Result<Option<Event>, Refusal> {
    for command in commands {
        match command {
            Command::Persist(written) => {
                super::persist_phase(layout, &written)?;
                *phase = written;
            }
            Command::Flip { from, to } => {
                if let Err(refusal) = flip(layout, from, to) {
                    warn!(target: TARGET, event = "app_update_refused", stage = "flip", %to, reason = refusal.reason, detail = %refusal.detail);
                    return Ok(Some(Event::SwapRefused {
                        reason: refusal.reason.into(),
                    }));
                }
                info!(target: TARGET, event = "app_update_flipped", %from, %to);
            }
            Command::ResolveSwap { from, to } => {
                return resolve(layout, from, to).map(|side| Some(Event::SwapResolved(side)));
            }
            Command::Exec(sha) => {
                debug!(target: TARGET, release = %sha, "the install path names it")
            }
            Command::Banner(banner) => super::channel::note_banner(&banner),
            Command::Gc { keep } => super::collect(layout, &keep),
            command @ (Command::Fetch
            | Command::Download { .. }
            | Command::Verify(_)
            | Command::Qualify(_)) => {
                return Err(Refusal::new(
                    "app_only_command",
                    format!("a boot was told to {command:?}; that is the running app's"),
                ));
            }
        }
    }
    Ok(None)
}

fn flip(layout: &Layout, from: Sha, to: Sha) -> Result<(), Refusal> {
    if cfg!(target_os = "macos") {
        return super::macos::flip(layout, from, to);
    }
    super::require_release(layout, to)?;
    super::replace_symlink(&layout.current_link(), &Layout::link_target(to))?;
    name_previous(layout, from);
    Ok(())
}

fn name_previous(layout: &Layout, from: Sha) {
    if let Err(refusal) =
        super::replace_symlink(&layout.previous_link(), &Layout::link_target(from))
    {
        warn!(target: TARGET, event = "app_update_previous_unnamed", reason = refusal.reason, detail = %refusal.detail);
    }
}

fn resolve(layout: &Layout, from: Sha, to: Sha) -> Result<SwapState, Refusal> {
    if cfg!(target_os = "macos") {
        return super::macos::resolve_swap(layout, from, to);
    }
    let points_at = super::read_link(&layout.current_link())?;
    if points_at.as_deref() == Some(Layout::link_target(to).as_path()) {
        name_previous(layout, from);
        return Ok(SwapState::Landed);
    }
    if points_at.as_deref() == Some(Layout::link_target(from).as_path()) {
        return Ok(SwapState::Untouched);
    }
    Err(Refusal::new(
        "install_path_unknown",
        format!(
            "{} points at {points_at:?}, neither side of the swap",
            layout.current_link().display()
        ),
    ))
}
