//! App start: the gpui application, the entities and the console window,
//! with every outside source of events wired to the entity it moves:
//! open-URL requests and the links a banner posts (`Windows::open_link`),
//! the tray (it follows `Session`, `Chain` and `Notifications`; its picks
//! go through `tray::picked`), a window closing (`Windows::forget_closed`), the
//! AX door with Debug mode (`ax::follow`, `Windows::served`), quitting
//! (`Windows::quit`). Fonts and the theme are registered here too.

use super::*;
use crate::profile::Start;
use ducktape_host::contract::OsServices;
use futures::StreamExt as _;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use gpui_kit::AsyncApp;
use std::sync::Arc;

/// What the first window is: the console (the launcher, then the desk),
/// or, in a debug build's `--live`, one view on a node already named.
enum Boot {
    Console,
    #[cfg(debug_assertions)]
    Live(super::Live),
}

pub(crate) fn run(os: Arc<dyn OsServices>, start: Start) {
    started(Boot::Console, os, start)
}

/// `ducktape-app --live`: the app as [`run`] starts it, with the one
/// view's window in place of the console.
#[cfg(debug_assertions)]
pub(crate) fn run_live(live: super::Live, os: Arc<dyn OsServices>, start: Start) {
    started(Boot::Live(live), os, start)
}

#[cfg(target_os = "linux")]
pub(super) fn application() -> gpui_kit::Application {
    gpui_kit::Application::with_platform(door(ducktape_gpui_linux::current_platform(false)))
}

#[cfg(target_os = "macos")]
pub(super) fn application() -> gpui_kit::Application {
    gpui_kit::Application::with_platform(door(std::rc::Rc::new(gpui_macos::MacPlatform::new(
        false,
    ))))
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn door(platform: std::rc::Rc<dyn gpui_kit::Platform>) -> std::rc::Rc<dyn gpui_kit::Platform> {
    crate::ax::wrap(platform)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn application() -> gpui_kit::Application {
    gpui_kit::application()
}

fn started(boot: Boot, os: Arc<dyn OsServices>, start: Start) {
    let application = application().with_assets(gpui_kit::assets::AllAssets);
    let (url_sender, urls) = futures::channel::mpsc::unbounded::<Vec<String>>();
    application.on_open_urls(move |urls| {
        let _ = url_sender.unbounded_send(urls);
    });
    let (handed, launches) = futures::channel::mpsc::unbounded::<crate::profile::Launch>();
    let started_again = handed.clone();
    application.on_reopen(move |_| {
        let _ = started_again.unbounded_send(crate::profile::Launch::default());
    });
    let later = Later {
        urls,
        handed,
        launches,
    };
    application.run(move |cx| {
        crate::perf::mark("gpui");
        gpui_kit::init(cx);
        initialize_rendering(cx);
        crate::perf::mark("fonts");
        match start {
            Start::Now(profile, launch) => booted(boot, os, profile, launch, later, cx),
            Start::WhenFree(busy, launch) => super::busy::wait(busy, cx, move |profile, cx| {
                crate::update::boot();
                booted(boot, os, profile, launch, later, cx)
            }),
        }
    });
}

struct Later {
    urls: UnboundedReceiver<Vec<String>>,
    handed: UnboundedSender<crate::profile::Launch>,
    launches: UnboundedReceiver<crate::profile::Launch>,
}

fn booted(
    boot: Boot,
    os: Arc<dyn OsServices>,
    profile: crate::profile::Profile,
    launch: crate::profile::Launch,
    later: Later,
    cx: &mut gpui_kit::App,
) {
    let Later {
        mut urls,
        handed,
        mut launches,
    } = later;
    keys::bind(cx);
    keys::menus(false, cx);
    let posted = entities::posted();
    let (moving, mut moved) = futures::channel::mpsc::unbounded::<crate::migrate::Moved>();
    let moves = crate::migrate::start(move |one| {
        let _ = moving.unbounded_send(one);
    });
    #[cfg(target_os = "macos")]
    crate::backend::login_item::carry_over();
    // the host's stores and the shared entities; what the OS feeds in
    // after this goes through `inbound` (the desktop: banner clicks)
    let (host, inbound) = ducktape_host::start::start(
        ducktape_host::contract::Boot {
            os: os.clone(),
            // Cranelift, signal-based traps, compiled code kept across
            // launches under the cache and compiled in a child of this
            // binary
            runner: Arc::new(ducktape_host::runner::WasmtimeRunner::with_view_threads(
                ducktape_host::contract::RunnerConfig {
                    signals_based_traps: true,
                    cache_dir: Some(os.dirs().cache.join("view-code")),
                    // Linux: the running binary even once an update
                    // replaced or removed its file
                    compile_apart: match cfg!(target_os = "linux") {
                        true => Some("/proc/self/exe".into()),
                        false => std::env::current_exe().ok(),
                    },
                },
            )),
            open: entities::open_banner,
        },
        cx,
    );
    crate::os::install_inbound(inbound);
    let consent = host.consent;
    let entities = super::boot::entities(host.shared, cx);
    let (tray, mut tray_events) = crate::tray::init(&entities, cx);
    let windows = entities.windows.clone();
    let url_windows = windows.downgrade();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(urls) = urls.next().await {
            let result = url_windows.update(cx, |windows, cx| windows.hold_links(urls, cx));
            if result.is_err() {
                break;
            }
        }
    })
    .detach();
    if let Some(error) = profile.unbound() {
        let said = noded_client::words::because(
            "A second launch of Ducktape can't hand over to this one",
            "두 번째로 실행한 Ducktape가 이쪽으로 넘겨주지 못합니다",
            error,
        );
        entities
            .toast
            .update(cx, |toast, cx| toast.failed(said, cx));
    }
    let gateway = profile.serve(move |launch| handed.unbounded_send(launch).is_ok());
    let (gateway_asks, mut gateway_asked) =
        futures::channel::mpsc::unbounded::<crate::gateway::Asked>();
    let gateway = gateway.and_then(|listener| {
        let config = crate::backend::config_dir().map_err(crate::backend::no_home)?;
        crate::gateway::serve(listener, crate::gateway::grants_file(&config), gateway_asks)
    });
    if let Err(error) = gateway {
        let said = noded_client::words::because(
            "Sessions outside the app can't reach it",
            "앱 밖의 세션이 앱에 닿지 못합니다",
            &error,
        );
        entities
            .toast
            .update(cx, |toast, cx| toast.failed(said, cx));
    }
    let gateway_app = entities.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(asked) = gateway_asked.next().await {
            cx.update(|cx| match asked {
                crate::gateway::Asked::Verb { verb, answer } => {
                    super::entities::gateway::answer(&gateway_app, verb, answer, cx)
                }
                crate::gateway::Asked::GrantsChanged => gateway_app
                    .sessions
                    .update(cx, |sessions, cx| sessions.changed(cx)),
            });
        }
    })
    .detach();
    let launch_windows = windows.downgrade();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(launch) = launches.next().await {
            if launch_windows
                .update(cx, |windows, cx| windows.launched(launch, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    let moved_windows = windows.downgrade();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(one) = moved.next().await {
            if moved_windows
                .update(cx, |windows, cx| windows.moved(one, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    super::boot::hear(&entities, consent, posted, cx);
    let (tray_windows, tray_item) = (windows.downgrade(), tray.downgrade());
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(id) = tray_events.next().await {
            let Some(pick) = crate::tray::Pick::of(&id) else {
                continue;
            };
            let acted = cx.update(|cx| {
                let (Some(tray), Some(windows)) = (tray_item.upgrade(), tray_windows.upgrade())
                else {
                    return false;
                };
                crate::tray::picked(pick, &tray, &windows, cx);
                true
            });
            if !acted {
                break;
            }
        }
    })
    .detach();
    entities::Windows::forget_closed(&windows, cx);
    windows.update(cx, |windows, cx| {
        for one in moves {
            windows.take_move(one, cx);
        }
    });
    first_present(cx);
    match boot {
        Boot::Console => {
            let named = entities::Session::rpc_named_at_launch();
            super::boot::console(&entities, named, launch, cx)
        }
        #[cfg(debug_assertions)]
        Boot::Live(live) => super::live::boot(live, &entities, cx),
    }
    let (door_windows, door_nets) = (windows.downgrade(), entities.nets.downgrade());
    let serve_door = move |calls: crate::ax::Calls, cx: &mut gpui_kit::App| {
        let (door_windows, door_nets) = (door_windows.clone(), door_nets.clone());
        cx.spawn(async move |cx: &mut AsyncApp| {
            let views_nets = door_nets.clone();
            let stopped_nets = door_nets.clone();
            let settle_nets = door_nets;
            let windows = move |cx: &gpui_kit::App| {
                door_windows
                    .upgrade()
                    .map(|windows| windows.read(cx).served())
                    .unwrap_or_default()
            };
            let views = move |cx: &gpui_kit::App| {
                let Some(nets) = views_nets.upgrade() else {
                    return Vec::new();
                };
                let nets = nets.read(cx).held();
                nets.iter()
                    .flat_map(|net| net.seats.read(cx).seated(cx))
                    .collect()
            };
            let stopped = move |cx: &gpui_kit::App| {
                let Some(nets) = stopped_nets.upgrade() else {
                    return Vec::new();
                };
                let nets = nets.read(cx).held();
                nets.iter()
                    .flat_map(|net| net.seats.read(cx).stopped(cx))
                    .collect()
            };
            let working_nets = settle_nets.clone();
            let working = move |cx: &gpui_kit::App| {
                let Some(nets) = working_nets.upgrade() else {
                    return Vec::new();
                };
                let nets = nets.read(cx).held();
                nets.iter()
                    .flat_map(|net| net.seats.read(cx).working(cx))
                    .collect()
            };
            let settle = move |cx: &mut gpui_kit::App| {
                let nets = settle_nets
                    .upgrade()
                    .map(|nets| nets.read(cx).held())
                    .unwrap_or_default();
                let landings: Vec<_> = nets
                    .iter()
                    .map(|net| net.seats.update(cx, |seats, cx| seats.settle(cx)))
                    .collect();
                landings.into_iter().flatten().next()
            };
            let keep = super::kept_restore;
            let english_chords = || {
                let said = chords(ducktape_host::locale::Tongue::English).into_iter();
                said.map(|(name, chord)| (String::from(name), chord))
                    .collect()
            };
            let door = crate::ax::Door {
                windows: &windows,
                settle: &settle,
                keep: &keep,
                chords: &english_chords,
                views: &views,
                reach: &crate::ax::reach,
                stopped: &stopped,
                working: &working,
            };
            crate::ax::serve(calls, door, cx).await;
        })
    };
    crate::ax::follow(0, &entities.prefs, serve_door, cx);
    // the only strong handles to the entities and the tray: they live
    // until the app quits
    let mut kept = Some((tray, entities));
    cx.on_app_quit(move |cx| {
        // the one hook every quit path reaches
        let nets = (kept.as_ref()).map(|(_, entities)| entities.nets.read(cx).held());
        let left = (nets.into_iter().flatten())
            .flat_map(|net| net.seats.update(cx, |seats, cx| seats.quit(cx)))
            .collect();
        let drained = crate::runtime::quitting(crate::runtime::notify::center(), left, kept.take());
        crate::perf::summary();
        drained
    })
    .detach();
}

/// With perf on: gpui's first present as the `first_present` mark, read
/// off the foreground journal after each frame of the first window until it
/// lands.
fn first_present(cx: &mut gpui_kit::App) {
    use std::time::Duration;
    if !crate::perf::on() {
        return;
    }
    // only its first-present latch is read; the thresholds are its hang
    // rules, which nothing here reports
    let detector = gpui_kit::hang::HangDetector::new(
        cx.foreground_journal(),
        Duration::from_millis(100),
        Duration::from_millis(16),
    );
    let detector = std::cell::Cell::new(Some(detector));
    cx.observe_new(move |_: &mut super::layers::WindowRoot, window, _| {
        if let Some(window) = window
            && let Some(detector) = detector.take()
        {
            read_after_a_frame(detector, window);
        }
    })
    .detach();
}

fn read_after_a_frame(mut detector: gpui_kit::hang::HangDetector, window: &gpui_kit::Window) {
    window.on_next_frame(move |window, cx| {
        let handle = window.window_handle();
        cx.spawn(async move |cx| {
            detector.poll();
            if let Some(at) = detector.first_present_at() {
                crate::perf::mark_at("first_present", at);
                return;
            }
            let _ = handle.update(cx, |_, window, _| read_after_a_frame(detector, window));
        })
        .detach();
    });
}

/// The bundled fonts into gpui's text system, then the product theme.
pub(super) fn initialize_rendering(cx: &mut gpui_kit::App) {
    let fonts: Vec<std::borrow::Cow<'static, [u8]>> = BUNDLED_FACES
        .iter()
        .copied()
        .map(std::borrow::Cow::Borrowed)
        .collect();
    // CoreGraphics cannot load Noto's CBDT color font; macOS supplies emoji.
    #[cfg(not(target_os = "macos"))]
    let fonts = {
        let mut fonts = fonts;
        fonts.push(std::borrow::Cow::Borrowed(EMOJI_FACE));
        fonts
    };
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        tracing::error!(target: "ducktape::app", reason = "font_registration_failed", %error, "bundled desktop fonts could not be registered");
    }
    configure_native_theme(cx);
}
