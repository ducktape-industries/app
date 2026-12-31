// the host core, shared with the phone: `crate::render`, `crate::runtime`,
// ... name its modules, so the shell reads as it did when they were here
#[macro_use(phrase, say)]
extern crate ducktape_locale as _;

#[cfg(not(target_arch = "wasm32"))]
use ducktape_host::ax;
use ducktape_host::{a11y, fonts, perf, render, runtime};
mod backend;
mod clock;
#[cfg(target_os = "macos")]
mod device;
#[cfg(not(target_arch = "wasm32"))]
mod gateway;
#[cfg(not(target_arch = "wasm32"))]
mod os;
#[cfg(not(target_arch = "wasm32"))]
mod profile;
#[cfg(unix)]
mod shelf;
mod shell;
#[cfg(not(target_arch = "wasm32"))]
mod tray;
mod ui;
#[cfg(not(target_arch = "wasm32"))]
mod update;
#[cfg(unix)]
mod widgets;

pub use shell::address::{ADDRESS_SCHEME, asks_for_a_network, open_web_window};

/// Whether this is the process `test` of `module` has to itself: where it is not, the test runs again in one
/// that is, and fails here if it failed there or no test there has that name.
#[cfg(test)]
fn alone(module: &str, test: &str) -> bool {
    const ALONE: &str = "DUCKTAPE_TEST_ALONE";
    if std::env::var_os(ALONE).is_some() {
        return true;
    }
    let (_, module) = module.split_once("::").expect("a module of this crate");
    let there = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", &format!("{module}::{test}")])
        .env(ALONE, "1")
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&there.stdout);
    let passed = there.status.success() && said.contains("1 passed");
    assert!(passed, "{}: {said}", there.status);
    false
}

#[cfg(not(target_arch = "wasm32"))]
pub fn main() {
    profile::take_ready_pipe();
    noded_client::wire::name_client(client());
    // a CEF child process (feature `web`) is this binary with `--type=...`
    render::web::subprocess();
    #[cfg(debug_assertions)]
    if std::env::args().nth(1).as_deref() == Some("--render-tree") {
        shell::render_tree_fixture();
        return;
    }
    // the view developer's window: parsed before the log, so a usage
    // error says so without an app.log
    #[cfg(debug_assertions)]
    let live = (std::env::args().nth(1).as_deref() == Some("--live")).then(shell::Live::parse);
    match std::env::args().nth(1).as_deref() {
        Some("--version" | "-V") => {
            let build = option_env!("DUCKTAPE_APP_BUILD").unwrap_or("unknown");
            println!("ducktape-app {}+{build}", env!("CARGO_PKG_VERSION"));
            return;
        }
        // the inspector door's client: talks to a running app, opens nothing
        Some("ax") => {
            let _ = install_os();
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(ax::cli(&args));
        }
        // lay down a self-updating install of this binary
        Some("install") => std::process::exit(update::install_cli()),
        Some("update") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let updated = update::cli(&args, || {
                let _ = install_os();
                install_log();
            });
            std::process::exit(updated);
        }
        Some("gateway") => {
            match profile::gateway_socket() {
                Ok(socket) => println!("{}", socket.display()),
                Err(error) => {
                    let error = error.english();
                    eprintln!("ducktape-app gateway: {error}");
                    std::process::exit(1);
                }
            }
            return;
        }
        Some("send") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let sent = backend::send::cli(&args, || {
                let _ = install_os();
                install_log();
            });
            noded_client::fs::settled();
            std::process::exit(sent);
        }
        // a view's compile, in a child so its memory leaves with it
        Some(ducktape_host::runner::COMPILE_APART) => {
            let args: Vec<std::ffi::OsString> = std::env::args_os().skip(2).collect();
            std::process::exit(ducktape_host::runner::compile_child(&args));
        }
        // "Restart to update"'s waiter: starts the app once this one is gone
        Some(update::RESTART_WAITER) => {
            install_log();
            std::process::exit(update::restart_waiter());
        }
        Some("--help" | "-h") => {
            println!("usage: ducktape-app [--version | --help]");
            println!(
                "       ducktape-app [--node <url>] [link...]  (the running app opens that node's network, then the links)"
            );
            println!("       ducktape-app install  (install this binary; it then updates itself)");
            println!(
                "       ducktape-app update [--status | [--channel stable|development] [--automatic on|off]]  (Settings › Updates from a shell; alone, it takes the newest release now)"
            );
            println!(
                "       ducktape-app send <network> <program> <op>  (one transaction, signed with this device's key; the op as JSON, hex or base64)"
            );
            println!(
                "       ducktape-app ax <command...>  (the inspector door's client; Debug mode on)"
            );
            #[cfg(debug_assertions)]
            println!("       ducktape-app --render-tree  (debug build: the render-tree fixture)");
            #[cfg(debug_assertions)]
            println!(
                "       ducktape-app --live <endpoint> <program-id> <seed>  (debug build: one view on a node)"
            );
            return;
        }
        _ => {}
    }
    let os = install_os();
    // the H.264 of a call and of a video file on Linux is Cisco's binary: where it is
    #[cfg(all(feature = "call", target_os = "linux"))]
    backend::openh264::supply();
    // the sampler reads the OS facts: after them
    perf::start();
    install_log();
    perf::mark("log");
    let launch = profile::launch();
    let claimed = profile::claim(&launch);
    let start = match claimed {
        Ok(profile::Claim::HandedOver) => return,
        Ok(profile::Claim::Held(profile)) => profile::Start::Now(profile, launch),
        Ok(profile::Claim::Busy(busy)) => profile::Start::WhenFree(busy, launch),
        Err(error) => {
            tracing::error!(target: "ducktape::app", event = "data_unlocked", %error, "the data folder can't be opened or locked: the app exits");
            eprintln!("ducktape-app: the data folder can't be opened or locked: {error}");
            std::process::exit(1);
        }
    };
    // the self-update's boot step: flip to a staged release, or back from
    // one that never came up, and run the release that should run
    if let profile::Start::Now(..) = start {
        update::boot();
    }
    raise_open_file_limit();
    #[cfg(debug_assertions)]
    if let Some(live) = live {
        shell::run_live(live, os.clone(), start);
        render::web::shutdown();
        return;
    }
    shell::run(os, start);
    render::web::shutdown();
}

#[cfg(not(target_arch = "wasm32"))]
fn client() -> String {
    let build = option_env!("DUCKTAPE_APP_BUILD").unwrap_or("unknown");
    let web = if cfg!(feature = "web") {
        "cef"
    } else {
        "nocef"
    };
    let channel = option_env!("DUCKTAPE_CHANNEL").unwrap_or("local");
    let version = env!("CARGO_PKG_VERSION");
    format!(
        "ducktape-app/{version}+{build} ({}; {web}; {channel})",
        std::env::consts::OS
    )
}

/// The desktop's OS services into the host core, before anything reads a
/// directory (the host's `start` takes the same services again, as its
/// `Boot`). No home to put them in is a refusal with the sentence that
/// names the variable to set, not a GUI that starts and finds nothing.
#[cfg(not(target_arch = "wasm32"))]
fn install_os() -> std::sync::Arc<dyn ducktape_host::contract::OsServices> {
    match os::DesktopOs::new() {
        Ok(os) => {
            let os: std::sync::Arc<dyn ducktape_host::contract::OsServices> =
                std::sync::Arc::new(os);
            ducktape_host::contract::install(os.clone());
            os
        }
        Err(error) => {
            eprintln!("ducktape-app: {error}");
            std::process::exit(2);
        }
    }
}

/// macOS launches a GUI with a 256-fd soft limit; the app's stores and
/// sockets hit that as a bare EMFILE.
#[cfg(not(target_arch = "wasm32"))]
fn raise_open_file_limit() {
    // SAFETY: plain libc calls on a stack-local rlimit.
    unsafe {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) != 0 {
            return;
        }
        let wanted = limit.rlim_max.min(8192);
        if limit.rlim_cur >= wanted {
            return;
        }
        limit.rlim_cur = wanted;
        let raised = libc::setrlimit(libc::RLIMIT_NOFILE, &limit) == 0;
        tracing::info!(target: "ducktape::app", soft_limit = wanted, raised, "open-file limit");
    }
}

/// The app's sink is `app.log` in its platform state directory, plus a
/// panic hook that lands in it, and on macOS and Linux the halos' lines go to
/// `halo.log` beside it. `RUST_LOG` ADDS to `info`. The GUI has a home by now
/// (`install_os` refused without one); the restart waiter, which has no OS
/// services, logs nowhere when it has none.
#[cfg(not(target_arch = "wasm32"))]
fn install_log() {
    let log = backend::app_log_files()
        .ok()
        .and_then(|files| files.resume().ok());
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let shell = backend::halos::own_lines();
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let shell = None;
    ducktape_host::backend::app_log::install(log, false, shell);
}

/// What a crash report calls this build, and where one of this run is kept: beside the app's log.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn this_run() -> ducktape_host::crash::Run {
    use ducktape_host::crash::{Folder, Keeps, Run};
    let log = backend::app_log_files().ok();
    let folder = log.and_then(|log| Some(log.path().parent()?.to_owned()));
    Run {
        commit: option_env!("DUCKTAPE_APP_COMMIT"),
        keeps: folder.map(|folder| Box::new(Folder(folder)) as Box<dyn Keeps>),
    }
}

pub(crate) fn version() -> String {
    match option_env!("DUCKTAPE_APP_BUILD") {
        Some(build) => format!("{} ({build})", env!("CARGO_PKG_VERSION")),
        None => env!("CARGO_PKG_VERSION").into(),
    }
}

#[cfg(target_arch = "wasm32")]
pub fn desk(
    boot: ducktape_host::contract::Boot,
    node: Option<String>,
    args: Vec<String>,
    cx: &mut gpui_kit::App,
) -> (
    ducktape_host::session::Shared,
    ducktape_host::contract::Inbound,
) {
    shell::boot::web(boot, node, args, cx)
}

ducktape_locale::sentences!();
