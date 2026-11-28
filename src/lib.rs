// the host core, shared with the phone: `crate::render`, `crate::runtime`,
// ... name its modules, so the shell reads as it did when they were here
#[cfg(not(target_arch = "wasm32"))]
#[cfg(any(test, feature = "ax-door"))]
use ducktape_host::ax;
use ducktape_host::{a11y, fonts, perf, render, runtime};
mod backend;
mod clock;
#[cfg(not(target_arch = "wasm32"))]
mod os;
#[cfg(not(target_arch = "wasm32"))]
mod profile;
mod shell;
#[cfg(not(target_arch = "wasm32"))]
mod tray;
mod ui;
#[cfg(not(target_arch = "wasm32"))]
mod update;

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
        // the test door's client: talks to a running app, opens nothing
        #[cfg(feature = "ax-door")]
        Some("ax") => {
            let _ = install_os();
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(ax::cli(&args));
        }
        // a build without the door says so rather than launching the app
        #[cfg(not(feature = "ax-door"))]
        Some("ax") => {
            eprintln!("ax: this build has no AX door (it is built with the `ax-door` feature)");
            std::process::exit(2);
        }
        // lay down a self-updating install of this binary
        Some("install") => std::process::exit(update::install_cli()),
        Some("send") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            std::process::exit(backend::send::cli(&args, || {
                let _ = install_os();
                install_log();
            }));
        }
        // a view's compile, in a child so its memory leaves with it
        Some(ducktape_host::runner::COMPILE_APART) => {
            let args: Vec<std::ffi::OsString> = std::env::args_os().skip(2).collect();
            std::process::exit(ducktape_host::runner::compile_child(&args));
        }
        // "Restart to update"'s waiter: starts the app once this one is gone
        Some(update::RESTART_WAITER) => {
            if let Some(name) = profile::chosen().profile {
                let _ = backend::name_profile(&name);
            }
            install_log();
            std::process::exit(update::restart_waiter());
        }
        Some("--help" | "-h") => {
            println!("usage: ducktape-app [--version | --help]");
            println!(
                "       ducktape-app [--profile <name>] [--node <url>] [link...]  (a copy of its own under that profile, first reaching that node)"
            );
            println!("       ducktape-app install  (install this binary; it then updates itself)");
            println!(
                "       ducktape-app send <network> <program> <op>  (one transaction, signed with this device's key; the op as JSON, hex or base64)"
            );
            #[cfg(feature = "ax-door")]
            println!("       ducktape-app ax <command...>  (the AX door's client)");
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
    let chosen = profile::chosen();
    let named = chosen.profile.as_deref().map(backend::name_profile);
    if let Some(Err(said)) = &named {
        eprintln!("ducktape-app: {said}");
        std::process::exit(2);
    }
    let fresh = named.is_some() && backend::config_dir().is_ok_and(|config| !config.exists());
    let os = install_os();
    // a call's picture codec on Linux is Cisco's binary: where it is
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
        Ok(profile::Claim::Held(profile)) => {
            profile::seed(fresh, chosen.node.as_deref());
            profile::Start::Now(Some(profile), launch)
        }
        Ok(profile::Claim::Busy(busy)) => profile::Start::WhenFree(busy, launch),
        Err(error) => {
            tracing::warn!(target: "ducktape::app", event = "profile_unlocked", %error, "going on with this profile unlocked");
            profile::let_ready_go();
            profile::Start::Now(None, launch)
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
    let version = env!("CARGO_PKG_VERSION");
    format!(
        "ducktape-app/{version}+{build} ({}; {web})",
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
/// panic hook that lands in it. `RUST_LOG` ADDS to `info`. The GUI has a
/// home by now (`install_os` refused without one); the restart waiter, which
/// has no OS services, logs nowhere when it has none.
#[cfg(not(target_arch = "wasm32"))]
fn install_log() {
    let log = backend::app_log_files()
        .ok()
        .and_then(|files| files.resume().ok());
    ducktape_host::backend::app_log::install(log, false);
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
