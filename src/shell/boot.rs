//! The desk as every platform starts it, once the host is up: the shell's
//! entities over the host's, what it hears, and the console window.

use super::entities::{self, Entities, Posted};
use super::{Launch, keys};
use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui_kit::{AppContext as _, AsyncApp};

pub(crate) fn entities(shared: ducktape_host::session::Shared, cx: &mut gpui_kit::App) -> Entities {
    let entities = entities::Entities::new(shared, cx);
    let windows = entities.windows.clone();
    windows.update(cx, |windows, cx| windows.sync_appearance(cx));
    let quitting = windows.downgrade();
    cx.on_action(move |_: &keys::Quit, cx| {
        let _ = quitting.update(cx, |windows, cx| windows.quit(cx));
    });
    entities
}

pub(crate) fn hear(
    entities: &Entities,
    mut consent: UnboundedReceiver<()>,
    mut posted: UnboundedReceiver<Posted>,
    cx: &mut gpui_kit::App,
) {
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
    windows.update(cx, |windows, cx| {
        windows.open(super::WindowKind::Console, None, None, cx);
    });
    if let Some(target) = connect {
        entities
            .session
            .update(cx, |session, cx| session.connect(target, cx));
    }
    let follower =
        cx.new(|cx| super::follow::Follower::new(&entities.session, &entities.account, cx));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let apart = super::apart::by_processes(cx);
        follower.update(cx, |follower, cx| follower.leave_apart(&apart, cx));
        windows.update(cx, |windows, cx| windows.apart_by(apart, cx));
    }
    windows.update(cx, |windows, cx| {
        windows.notified_by(follower, cx);
        windows.started(launch, cx);
    });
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
    keys::bind(cx);
    keys::menus(false, cx);
    let posted = entities::posted();
    let boot = ducktape_host::contract::Boot {
        open: entities::open_banner,
        ..boot
    };
    let (host, inbound) = ducktape_host::start::start(boot, cx);
    let shared = host.shared.clone();
    let entities = entities(host.shared, cx);
    hear(&entities, host.consent, posted, cx);
    entities::Windows::forget_closed(&entities.windows, cx);
    let launch = Launch {
        args,
        activation: None,
        notice: None,
    };
    console(&entities, node, launch, cx);
    (shared, inbound)
}
