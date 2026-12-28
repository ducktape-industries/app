//! Spotlight's rows and the running of one: the one list of what a person can find and run,
//! and the one way a row runs, which Spotlight and the app gateway both use. The gateway's list is
//! the app's own: which view lays Spotlight out never moves it.
use ducktape_host::locale::Phrase;
use gpui_kit::{App, AsyncApp, Entity};

#[cfg(not(target_arch = "wasm32"))]
use super::Reads;
#[cfg(not(target_arch = "wasm32"))]
use super::spotlight::{Arranges, SpotNetwork};
use super::{ActSpot, Entities, Net, Overlays, Picked, Spot};
use crate::runtime::acts::Ran;
use crate::shell::WindowKey;
use ducktape_host::session::NetworkAction;
#[cfg(not(target_arch = "wasm32"))]
use view_wire::methods::SlotFound;

/// What the finders of the networks asked answered, by the chain of each.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type Answers = std::collections::HashMap<String, SlotFound>;

#[cfg(not(target_arch = "wasm32"))]
fn networks<'a>(app: &Entities, reads: &Reads<'a>) -> Vec<SpotNetwork<'a>> {
    let windows = reads.read(&app.windows);
    let known = reads.read(&app.common.known).get();
    let prefs = reads.read(&app.prefs).get();
    let held = reads.read(&app.nets).held();
    super::overlay_drawn::spot_networks(windows, &held, known, prefs, reads)
}

/// What the finder of each network connected finds of `text`. One still on its way is asked as well, once
/// it listens.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn find(app: &Entities, text: &str, cx: &App) -> impl Future<Output = Answers> + use<> {
    let mut nets = app.nets.read(cx).held();
    nets.retain(|net| net.session.read(cx).get().connected);
    let chains = nets
        .iter()
        .map(|net| net.session.read(cx).get().chain.clone());
    let chains: Vec<String> = chains.collect();
    let settle = nets.iter().map(|net| net.network.finder_settles());
    let settle = futures::future::join_all(settle);
    let text = text.to_owned();
    async move {
        settle.await;
        crate::runtime::slot::find(&text, &chains).await
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn missed(app: &Entities, answers: &Answers, cx: &App) -> Vec<String> {
    let is_whole = |on: &SpotNetwork<'_>| {
        let answer = (on.reached.as_ref()).and_then(|reached| answers.get(&reached.chain));
        answer.is_some_and(|answer| !answer.missed)
    };
    ducktape_host::session::read_once(
        |reads| {
            let missed = networks(app, reads).into_iter().filter(|on| !is_whole(on));
            missed.map(|on| on.label).collect()
        },
        cx,
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn rows(
    app: &Entities,
    query: &str,
    answers: &Answers,
    cx: &App,
) -> Vec<super::SpotRow> {
    let can_keep_above = crate::shell::windows::can_keep_above(cx);
    let offered = ducktape_host::session::read_once(
        |reads| {
            let windows = reads.read(&app.windows);
            let console = windows.console().and_then(|key| windows.own(key));
            let desk = console.and_then(|own| Arranges::of(reads.read(&own.desk).get()));
            let prefs = reads.read(&app.prefs).get();
            let mut nets = networks(app, reads);
            for reached in nets.iter_mut().filter_map(|on| on.reached.as_mut()) {
                reached.found = answers.get(&reached.chain).cloned();
            }
            let t = ducktape_host::locale::read(reads);
            let keeps_above = windows.spotlight_host(None).filter(|_| can_keep_above);
            super::overlay_drawn::offered_on(&nets, windows, prefs, keeps_above, desk, t)
        },
        cx,
    );
    super::spotlight::best_first(query, offered)
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn chain_named(app: &Entities, label: &str, cx: &App) -> Option<String> {
    ducktape_host::session::read_once(
        |reads| {
            let named = (networks(app, reads).into_iter()).find(|on| on.label == label);
            named.and_then(|on| on.reached.map(|reached| reached.chain))
        },
        cx,
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn linked(app: &Entities, label: &str, key: &str, cx: &App) -> Option<Picked> {
    let chain = chain_named(app, label, cx)?;
    let link = ducklink::Link::parse(key).ok()?;
    (link.chain.to_string() == chain).then(|| Picked {
        chain: Some(chain),
        spot: Spot::Link(key.to_owned()),
    })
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
    if let Some((chain, agent)) = picked.as_ref().and_then(asked_from_now_on) {
        let spotlight = app.windows.read(cx).spotlight().clone();
        spotlight.update(cx, |spotlight, cx| spotlight.chose_agent(chain, agent, cx));
        return;
    }
    if let Some(picked) = submitted(overlays, app, picked_over, picked, cx) {
        run(app, picked, cx);
    }
}

/// A row picked with the key held that opens a link to the right of what is read: `link` is the row's.
pub(crate) fn picked_aside(
    overlays: &Entity<Overlays>,
    app: &Entities,
    picked_over: WindowKey,
    (picked, link): (Picked, &str),
    cx: &mut App,
) {
    let Some(picked) = submitted(overlays, app, picked_over, Some(picked), cx) else {
        return;
    };
    let net = brought(app, &picked, cx);
    app.windows.update(cx, |windows, cx| {
        let on = net.unwrap_or_else(|| windows.home().clone());
        windows.open_link_aside(&on, link, None, cx)
    });
}

/// Search is put away and the pick is kept for the next one; none where it asks for more first.
fn submitted(
    overlays: &Entity<Overlays>,
    app: &Entities,
    picked_over: WindowKey,
    picked: Option<Picked>,
    cx: &mut App,
) -> Option<Picked> {
    let picked = overlays.update(cx, |overlays, cx| overlays.submit(picked, cx))?;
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
    Some(picked)
}

fn lands_on_the_console(spot: &Spot) -> bool {
    match spot {
        Spot::Open(_)
        | Spot::Link(_)
        | Spot::Help
        | Spot::Account
        | Spot::CreateAccount
        | Spot::RecoveryWords
        | Spot::Notifications
        | Spot::Lock
        | Spot::Alone(_)
        | Spot::Side(_)
        | Spot::Network(NetworkAction::Switch(_) | NetworkAction::Add) => true,
        Spot::Another(_)
        | Spot::Settings
        | Spot::Page(_)
        | Spot::Appearance(_)
        | Spot::KeepOnTop(_)
        | Spot::Act(_)
        | Spot::Agent(_)
        | Spot::Network(
            NetworkAction::Manage
            | NetworkAction::Apart(_)
            | NetworkAction::Move(..)
            | NetworkAction::Forget(_)
            | NetworkAction::Leave(_)
            | NetworkAction::Verify(_),
        ) => false,
    }
}

fn asks_first(picked: &Picked) -> bool {
    matches!(&picked.spot, Spot::Act(act) if act.asked().is_some())
}

fn asked_from_now_on(picked: &Picked) -> Option<(String, u64)> {
    match picked.spot {
        Spot::Agent(agent) => Some((picked.chain.clone()?, agent)),
        _ => None,
    }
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
        Ran::Refused(reason) => phrase!(what_and_why, what = title, why = reason),
        Ran::Cancelled => phrase!(title_let_go, title),
        Ran::Unconfirmed => phrase!(title_it_could_not_be, title),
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

/// The network the pick is of, in front.
fn brought(app: &Entities, picked: &Picked, cx: &mut App) -> Option<Net> {
    let chain = picked.chain.as_deref()?;
    let net = app.nets.read(cx).of_chain(chain, cx)?;
    app.windows
        .update(cx, |windows, cx| windows.bring(&net, cx));
    Some(net)
}

pub(crate) fn run(app: &Entities, picked: Picked, cx: &mut App) {
    let net = brought(app, &picked, cx);
    let arranged = |cx: &App| {
        let windows = app.windows.read(cx);
        let own = windows.console().and_then(|key| windows.own(key))?;
        Some(own.desk.clone())
    };
    let windows = &app.windows;
    match (picked.spot, net) {
        (Spot::Settings, _) => windows.update(cx, |windows, cx| windows.open_settings(None, cx)),
        (Spot::Page(page), _) => {
            windows.update(cx, |windows, cx| windows.open_settings(Some(page), cx))
        }
        (Spot::RecoveryWords, Some(net)) => {
            windows.update(cx, |windows, cx| windows.show_recovery_words(&net, cx))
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
        (Spot::Alone(_), _) => {
            if let Some(desk) = arranged(cx) {
                desk.update(cx, |desk, cx| desk.toggle_the_front_alone(cx));
            }
        }
        (Spot::Side(side), _) => {
            if let Some(desk) = arranged(cx) {
                desk.update(cx, |desk, cx| desk.carry(side, cx));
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
        (
            Spot::Open(_)
            | Spot::Another(_)
            | Spot::Account
            | Spot::CreateAccount
            | Spot::RecoveryWords,
            None,
        )
        | (Spot::Agent(_), _) => {}
    }
}
