//! Spotlight's rows and the running of one: the one list of what a person can find and run,
//! and the one way a row runs, which Spotlight and the app gateway both use.
use ducktape_host::locale::{Phrase, Words, phrase};
use gpui_kit::{App, AsyncApp, Entity};

use super::{ActSpot, Entities, Overlays, Picked, Spot};
use crate::runtime::acts::Ran;
use crate::shell::WindowKey;
use ducktape_host::session::NetworkAction;

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn rows(app: &Entities, query: &str, cx: &App) -> Vec<super::SpotRow> {
    let can_keep_above = crate::shell::windows::can_keep_above(cx);
    let (offered, chain_in_front) = ducktape_host::session::read_once(
        |reads| {
            let windows = reads.read(&app.windows);
            let console = windows.console().and_then(|key| windows.own(key));
            let framed = console
                .is_some_and(|own| super::overlay_drawn::framed(reads.read(&own.desk).get()));
            let known = reads.read(&app.common.known).get();
            let prefs = reads.read(&app.prefs).get();
            let held = reads.read(&app.nets).held();
            let nets = super::overlay_drawn::spot_networks(windows, &held, known, prefs, reads);
            let t = ducktape_host::locale::read(reads);
            let keeps_above = windows.spotlight_host(None).filter(|_| can_keep_above);
            let offered =
                super::overlay_drawn::offered_on(&nets, windows, prefs, keeps_above, framed, t);
            (offered, windows.chain_in_front(reads))
        },
        cx,
    );
    let recent = &app.prefs.read(cx).get().spotlight_recent;
    super::spotlight::found_for(query, offered, recent, &chain_in_front)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn chain_named(app: &Entities, label: &str, cx: &App) -> Option<String> {
    ducktape_host::session::read_once(
        |reads| {
            let windows = reads.read(&app.windows);
            let known = reads.read(&app.common.known).get();
            let prefs = reads.read(&app.prefs).get();
            let held = reads.read(&app.nets).held();
            let networks = super::overlay_drawn::spot_networks(windows, &held, known, prefs, reads);
            let named = networks.into_iter().find(|network| network.label == label);
            named.and_then(|network| network.reached.map(|reached| reached.chain))
        },
        cx,
    )
}

pub(crate) fn picked(
    overlays: &Entity<Overlays>,
    app: &Entities,
    picked_over: WindowKey,
    picked: Option<Picked>,
    cx: &mut App,
) {
    if let Some(asking) = picked.clone().filter(asks_first) {
        let spotlight = app.windows.read(cx).spotlight().clone();
        spotlight.update(cx, |spotlight, cx| spotlight.fill(asking, cx));
        return;
    }
    let ran = overlays.update(cx, |overlays, cx| overlays.submit(picked, cx));
    let Some(picked) = ran else {
        return;
    };
    let recurs = !matches!(picked.spot, Spot::Act(_));
    if recurs {
        app.prefs.update(cx, |prefs, cx| {
            prefs.note_spotlight(picked.chain.as_deref(), &picked.spot.key(), cx)
        });
    }
    if lands_on_the_console(&picked.spot) {
        (app.windows).update(cx, |windows, cx| {
            windows.lands_on_the_console(picked_over, cx)
        });
    }
    run(app, picked, cx);
}

fn lands_on_the_console(spot: &Spot) -> bool {
    match spot {
        Spot::Open(_)
        | Spot::Link(_)
        | Spot::Help
        | Spot::Account
        | Spot::CreateAccount
        | Spot::Notifications
        | Spot::Lock
        | Spot::FillWindow
        | Spot::HoldWindow
        | Spot::Network(NetworkAction::Switch(_) | NetworkAction::Add) => true,
        Spot::Another(_)
        | Spot::Settings
        | Spot::Appearance(_)
        | Spot::KeepOnTop(_)
        | Spot::Act(_)
        | Spot::Network(
            NetworkAction::Manage
            | NetworkAction::Apart(_)
            | NetworkAction::Move(..)
            | NetworkAction::Forget(_)
            | NetworkAction::Verify(_),
        ) => false,
    }
}

fn asks_first(picked: &Picked) -> bool {
    matches!(&picked.spot, Spot::Act(act) if act.asked().is_some())
}

pub(crate) async fn act(act: ActSpot) -> Ran {
    match crate::runtime::acts::run(&act.chain, act.instance, act.key, act.values) {
        Ok(answered) => answered.await.unwrap_or(Ran::Unconfirmed),
        Err(ended) => ended,
    }
}

pub(crate) fn said(title: &str, ran: &Ran) -> Phrase {
    match ran {
        Ran::Done(said) if said.is_empty() => Phrase::as_is(title.to_owned()),
        Ran::Done(said) => Phrase::as_is(said.clone()),
        Ran::Refused(reason) => {
            Phrase::each(|t| Words::as_is(format!("{title}: {}", reason.of(t))))
        }
        Ran::Cancelled => phrase(format!("{title}: let go"), format!("{title}: 취소됨")),
        Ran::Unconfirmed => phrase(
            format!("{title}: it could not be confirmed done"),
            format!("{title}: 완료 확인 불가"),
        ),
    }
}

fn act_said(app: &Entities, spot: ActSpot, cx: &mut App) {
    let toast = app.common.toast.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let title = spot.title.clone();
        let ran = act(spot).await;
        cx.update(|cx| {
            let said = said(&title, &ran);
            toast.update(cx, |toast, cx| match ran {
                Ran::Done(_) | Ran::Cancelled => toast.done(said, cx),
                Ran::Refused(_) | Ran::Unconfirmed => toast.failed(said, cx),
            });
        });
    })
    .detach();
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
        let index = layout.front()?;
        layout.panes[index].frame.map(|_| (desk, index))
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
        (Spot::Link(link), net) => windows.update(cx, |windows, cx| {
            let on = net.unwrap_or_else(|| windows.home().clone());
            windows.open_link(&on, &link, None, cx)
        }),
        (Spot::Act(spot), _) => act_said(app, spot, cx),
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
        (Spot::KeepOnTop(key), _) => {
            windows.update(cx, |windows, cx| windows.toggle_on_top(key, cx))
        }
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
