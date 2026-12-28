//! The desk as every platform starts it, once the host is up: the shell's
//! entities over the host's, what it hears, and the console window, which a
//! launch the OS made at login leaves closed until a person opens the app.

use super::entities::{self, Entities, Posted};
use super::{Launch, keys};
use ducktape_host::contract::Signal;
use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::AsyncApp;

pub(crate) fn entities(shared: ducktape_host::session::Shared, cx: &mut gpui_kit::App) -> Entities {
    let entities = entities::Entities::new(shared, cx);
    let windows = entities.windows.clone();
    windows.update(cx, |windows, cx| windows.sync_appearance(None, cx));
    let spotlight = windows.read(cx).spotlight_view().clone();
    spotlight.update(cx, |spotlight, cx| spotlight.start(cx));
    let quitting = windows.downgrade();
    cx.on_action(move |_: &keys::Quit, cx| {
        let _ = quitting.update(cx, |windows, cx| windows.quit(cx));
    });
    entities
}

pub(crate) fn hear(
    entities: &Entities,
    signals: async_channel::Receiver<Signal>,
    mut consent: UnboundedReceiver<()>,
    mut posted: UnboundedReceiver<Posted>,
    cx: &mut gpui_kit::App,
) {
    entities::tell_the_tab(&entities.windows, cx);
    let nets = entities.nets.downgrade();
    let woken = nets.clone();
    cx.on_system_wake(move |cx| {
        if let Some(nets) = woken.upgrade() {
            nets.read(cx).woke(cx);
        }
    })
    .detach();
    let walked = entities.windows.downgrade();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Ok(signal) = signals.recv().await {
            match signal {
                Signal::Lifecycle(phase) => {
                    let told = nets.update(cx, |nets, cx| nets.lifecycle(phase, cx));
                    if told.is_err() {
                        break;
                    }
                }
                Signal::Walked { by, .. } => {
                    let Some(windows) = walked.upgrade() else {
                        break;
                    };
                    cx.update(|cx| entities::walk(&windows, by, cx));
                }
                _ => {}
            }
        }
    })
    .detach();
    let consent_windows = entities.windows.downgrade();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while consent.next().await.is_some() {
            if consent_windows
                .update(cx, |windows, cx| windows.sync_consent(cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
    let posted_windows = entities.windows.downgrade();
    cx.spawn(async move |cx: &mut AsyncApp| {
        while let Some(posted) = posted.next().await {
            if posted_windows
                .update(cx, |windows, cx| windows.posted(posted, cx))
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}

pub(crate) fn console(
    entities: &Entities,
    connect: Option<String>,
    launch: Launch,
    cx: &mut gpui_kit::App,
) {
    let windows = entities.windows.clone();
    let at_login = launch.at_login();
    windows.update(cx, |windows, cx| {
        if !at_login {
            windows.open_with_the_mark(cx);
        }
        windows.started(connect, launch, cx);
    });
    if at_login {
        cx.spawn(async |_: &mut AsyncApp| came_up()).detach();
    }
}

pub(crate) fn came_up() {
    #[cfg(not(target_arch = "wasm32"))]
    crate::update::came_up();
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn web(
    boot: ducktape_host::contract::Boot,
    node: Option<String>,
    args: Vec<String>,
    cx: &mut gpui_kit::App,
) -> (
    ducktape_host::session::Shared,
    ducktape_host::contract::Inbound,
) {
    keys::menus(false, cx);
    let posted = entities::posted();
    let boot = ducktape_host::contract::Boot {
        open: entities::open_banner,
        ..boot
    };
    let (host, inbound) = ducktape_host::start::start(boot, cx);
    let shared = host.shared.clone();
    let entities = entities(host.shared, cx);
    hear(&entities, host.signals, host.consent, posted, cx);
    entities::Windows::forget_closed(&entities.windows, cx);
    let launch = Launch {
        args,
        activation: None,
        notice: None,
    };
    console(&entities, node, launch, cx);
    (shared, inbound)
}
