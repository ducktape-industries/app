//! Spotlight's rows and the running of one: the one list of what a person can find and run,
//! and the one way a row runs, which Spotlight and the app gateway both use.
use ducktape_host::session::NetworkAction;
use gpui_kit::{App, Entity};

use super::{Entities, Overlays, Picked, Spot};

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn rows(app: &Entities, query: &str, cx: &App) -> Vec<super::SpotRow> {
    let keeps_above = crate::shell::windows::can_keep_above(cx);
    let offered = ducktape_host::session::read_once(
        |reads| {
            let windows = reads.read(&app.windows);
            let console = windows.console().and_then(|key| windows.own(key));
            let framed = console
                .is_some_and(|own| super::overlay_drawn::framed(reads.read(&own.desk).get()));
            let known = reads.read(&app.common.known).get();
            let prefs = reads.read(&app.prefs).get();
            let held = reads.read(&app.nets).held();
            let networks = super::overlay_drawn::spot_networks(windows, &held, known, prefs, reads);
            super::overlay_drawn::offered_on(&networks, windows, prefs, keeps_above, framed)
        },
        cx,
    );
    let recent = &app.prefs.read(cx).get().spotlight_recent;
    super::spotlight::found_for(query, offered, recent)
}

pub(crate) fn picked(
    overlays: &Entity<Overlays>,
    app: &Entities,
    picked: Option<Picked>,
    cx: &mut App,
) {
    let ran = overlays.update(cx, |overlays, cx| overlays.submit(picked, cx));
    let Some(picked) = ran else {
        return;
    };
    app.prefs.update(cx, |prefs, cx| {
        prefs.note_spotlight(picked.chain.as_deref(), &picked.spot.key(), cx)
    });
    run(app, picked, cx);
}

pub(crate) fn run(app: &Entities, picked: Picked, cx: &mut App) {
    let Picked { chain, spot } = picked;
    let framed_pane = |cx: &App| {
        let windows = app.windows.read(cx);
        let desk = windows
            .console()
            .and_then(|key| windows.own(key))?
            .desk
            .clone();
        let layout = desk.read(cx).get();
        let index = layout.focused;
        layout.panes.get(index)?.frame.map(|_| (desk, index))
    };
    let net = match chain.as_deref() {
        Some(chain) => app.nets.read(cx).of_chain(chain, cx),
        None => None,
    };
    if let Some(net) = &net {
        app.windows.update(cx, |windows, cx| windows.bring(net, cx));
    }
    let windows = &app.windows;
    match (spot, net) {
        (Spot::Settings, _) => windows.update(cx, |windows, cx| windows.open_settings(None, cx)),
        (Spot::Network(NetworkAction::Switch(node)), _) => {
            windows.update(cx, |windows, cx| windows.front_network(node, cx))
        }
        (Spot::Network(action), _) => {
            let from = app.session.clone();
            windows.update(cx, |windows, cx| windows.act(action, &from, cx))
        }
        (Spot::Lock, _) => {
            let nets = app.nets.read(cx).held();
            for net in nets {
                net.account.update(cx, |account, cx| account.lock(cx));
            }
        }
        (Spot::Appearance(mode), _) => app
            .prefs
            .update(cx, |prefs, cx| prefs.set_appearance(mode, cx)),
        (Spot::Help, _) => windows.update(cx, |windows, cx| windows.help_asked(cx)),
        (Spot::Link(link), _) => {
            windows.update(cx, |windows, cx| windows.open_link(&link, None, cx))
        }
        #[cfg(not(target_arch = "wasm32"))]
        (Spot::Notifications, _) => {
            windows.update(cx, |windows, cx| windows.show_notifications(cx))
        }
        #[cfg(target_arch = "wasm32")]
        (Spot::Notifications, _) => {}
        (Spot::FillWindow, _) => {
            if let Some((desk, _)) = framed_pane(cx) {
                desk.update(cx, |desk, cx| desk.fill(cx));
            }
        }
        (Spot::HoldWindow, _) => {
            if let Some((desk, index)) = framed_pane(cx) {
                desk.update(cx, |desk, cx| desk.hold(index, cx));
            }
        }
        (Spot::KeepOnTop, _) => windows.update(cx, |windows, cx| {
            if let Some(key) = windows.console() {
                windows.toggle_on_top(key, cx);
            }
        }),
        (Spot::Open(program), Some(net)) => {
            windows.update(cx, |windows, cx| windows.select_view(program, &net, cx))
        }
        (Spot::Another(program), Some(net)) => windows.update(cx, |windows, cx| {
            windows.open_another(program, &net, None, cx)
        }),
        (Spot::Account, Some(net)) => {
            windows.update(cx, |windows, cx| windows.show_account_of(&net, cx))
        }
        (Spot::CreateAccount, Some(net)) => net
            .account
            .update(cx, |account, cx| account.create_account(cx)),
        (Spot::Open(_) | Spot::Another(_) | Spot::Account | Spot::CreateAccount, None) => {}
    }
}
