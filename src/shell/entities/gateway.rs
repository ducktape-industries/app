//! The app gateway's verbs in the shell: each runs here through the very functions the
//! person's own clicks run, and answers its outcome. Dialogs are no session's to touch.
use ducktape_host::locale::Tongue;
use std::collections::BTreeMap;

use futures::channel::oneshot;
use gpui_kit::{App, AsyncApp, Task};

use super::actions::Answers;
use super::{ActSpot, Entities, Spot, SpotRow, WindowEntities, act_of_key};
use crate::gateway::{Acted, Action, ActionInput, AppAnswer, AppVerb, Opens, Shown, WindowRow};
use crate::runtime::acts::Ran;
use crate::runtime::{WindowKey, slot};
use crate::shell::WindowKind;

pub(crate) fn answer(
    app: &Entities,
    verb: AppVerb,
    answer: oneshot::Sender<AppAnswer>,
    cx: &mut App,
) {
    let answered = answered(app, verb, cx);
    cx.spawn(async move |_: &mut AsyncApp| {
        let _ = answer.send(answered.await);
    })
    .detach();
}

fn acted(
    chain: Option<String>,
    instance: u64,
    key: u64,
    named: BTreeMap<String, String>,
    cx: &App,
) -> Task<AppAnswer> {
    let Some(chain) = chain else {
        return Task::ready(AppAnswer::NoSuchAction);
    };
    let Some(inputs) = crate::runtime::acts::inputs(&chain, instance, key) else {
        return Task::ready(AppAnswer::NoSuchAction);
    };
    let values = match valued(&inputs, named) {
        Ok(values) => values,
        Err(refused) => return Task::ready(AppAnswer::Acted(Acted::Refused(refused))),
    };
    let spot = ActSpot {
        chain,
        instance,
        key,
        name: String::new(),
        title: String::new(),
        inputs: Vec::new(),
        values,
    };
    cx.spawn(async move |_: &mut AsyncApp| {
        AppAnswer::Acted(match super::actions::act(spot).await {
            Ran::Done(said) => Acted::Done(said),
            Ran::Refused(reason) => Acted::Refused(reason.of(Tongue::English).to_string()),
            Ran::Cancelled => Acted::Cancelled,
            Ran::Unconfirmed => Acted::Unconfirmed,
        })
    })
}

fn searched(app: &Entities, query: String, cx: &App) -> Task<AppAnswer> {
    let chains = match query.trim() {
        "" => None,
        _ => Some(super::actions::chains_connected(app, cx)),
    };
    let app = app.clone();
    cx.spawn(async move |cx: &mut AsyncApp| {
        let answers = match &chains {
            Some(chains) => slot::find(query.trim(), chains).await,
            None => Answers::new(),
        };
        cx.update(|cx| {
            let rows = super::actions::rows(&app, &query, &answers, cx);
            let missed = chains.map(|_| super::actions::missed(&app, &answers, cx));
            AppAnswer::Actions {
                rows: rows.into_iter().map(action).collect(),
                missed: missed.unwrap_or_default(),
            }
        })
    })
}

fn ran(
    app: &Entities,
    network: Option<String>,
    key: &str,
    values: BTreeMap<String, String>,
    cx: &mut App,
) -> Task<AppAnswer> {
    if let Some((instance, act)) = act_of_key(key) {
        let chain = network.and_then(|label| super::actions::chain_named(app, &label, cx));
        return acted(chain, instance, act, values, cx);
    }
    let listed = (super::actions::rows(app, "", &Answers::new(), cx).into_iter())
        .find(|row| network_of(row) == network && row.spot.key() == key);
    let linked = || super::actions::linked(app, network.as_deref()?, key, cx);
    let picked = listed.map(|row| row.picked()).or_else(linked);
    Task::ready(match (picked, values.is_empty()) {
        (None, _) => AppAnswer::NoSuchAction,
        (Some(_), false) => AppAnswer::Acted(Acted::Refused(TAKES_NONE.to_owned())),
        (Some(picked), true) => {
            super::actions::run(app, picked, cx);
            AppAnswer::Ran
        }
    })
}

fn valued(
    inputs: &[view_wire::methods::ActInput],
    mut named: BTreeMap<String, String>,
) -> Result<Vec<String>, String> {
    let mut values = Vec::new();
    for input in inputs {
        let value = named.remove(&input.name);
        values.push(value.ok_or_else(|| format!("it needs a value named {}", input.name))?);
    }
    match named.into_keys().next() {
        Some(name) => Err(format!("it takes no value named {name}")),
        None => Ok(values),
    }
}

const TAKES_NONE: &str = "this action takes no values";

fn answered(app: &Entities, verb: AppVerb, cx: &mut App) -> Task<AppAnswer> {
    let at_once = match verb {
        AppVerb::Open { link, opens } => {
            app.windows.update(cx, |windows, cx| {
                let front = windows.home().clone();
                match opens {
                    Opens::Desk => windows.open_link(&front, &link, None, cx),
                    Opens::Window => windows.open_link_window(&front, &link, None, cx),
                    Opens::Pane => windows.open_link_pane(&front, &link, None, true, cx),
                }
            });
            let front = app.windows.read(cx).front();
            AppAnswer::Opened {
                window: front.map(|key| key.0),
            }
        }
        AppVerb::Windows => AppAnswer::Windows(listed(app, cx)),
        AppVerb::Focus { window } => match touchable(app, window, cx) {
            Some(key) => {
                app.windows.update(cx, |windows, cx| windows.raise(key, cx));
                AppAnswer::Focused
            }
            None => AppAnswer::NoSuchWindow,
        },
        AppVerb::Close { window } => match touchable(app, window, cx) {
            Some(key) => match super::windows::close(&app.windows, key, cx) {
                true => AppAnswer::Closed,
                false => AppAnswer::KeptOut,
            },
            None => AppAnswer::NoSuchWindow,
        },
        AppVerb::Actions { query } => return searched(app, query, cx),
        AppVerb::Run {
            network,
            key,
            values,
        } => return ran(app, network, &key, values, cx),
    };
    Task::ready(at_once)
}

fn is_a_dialog(own: &WindowEntities) -> bool {
    matches!(own.kind, WindowKind::Dialog(_))
}

fn touchable(app: &Entities, id: u64, cx: &App) -> Option<WindowKey> {
    let key = WindowKey(id);
    let own = app.windows.read(cx).own(key)?;
    (!is_a_dialog(own)).then_some(key)
}

fn listed(app: &Entities, cx: &App) -> Vec<WindowRow> {
    let windows = app.windows.read(cx);
    let front = windows.front();
    (windows.by_window().iter())
        .filter(|(_, own)| !is_a_dialog(own))
        .map(|(key, own)| {
            let panes = (own.desk.read(cx).get().panes.iter())
                .map(|pane| Shown {
                    program: pane.content.word().to_owned(),
                    item: pane.item_here().map(str::to_owned),
                })
                .collect();
            WindowRow {
                id: key.0,
                kind: match own.kind {
                    WindowKind::Console => "console",
                    WindowKind::View(_) | WindowKind::Dialog(_) => "view",
                },
                front: front == Some(*key),
                shown: windows.presented(*key),
                panes,
            }
        })
        .collect()
}

fn network_of(row: &SpotRow) -> Option<String> {
    row.network.as_ref().map(|network| network.label.clone())
}

fn action(row: SpotRow) -> Action {
    let inputs = match &row.spot {
        Spot::Act(act) => (act.inputs.iter())
            .map(|(name, about)| ActionInput {
                name: name.clone(),
                about: about.clone(),
            })
            .collect(),
        _ => Vec::new(),
    };
    Action {
        network: network_of(&row),
        key: row.spot.key(),
        kind: row.kind.of(Tongue::English).to_string(),
        title: row.title.to_string(),
        meta: row.meta.to_string(),
        inputs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use view_wire::methods::ActInput;

    fn input(name: &str) -> ActInput {
        ActInput {
            name: name.into(),
            about: String::new(),
        }
    }

    fn named(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        (pairs.iter())
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect()
    }

    #[test]
    fn a_runs_named_values_land_in_the_order_the_act_asks_them_and_nothing_else_is_taken() {
        let inputs = [input("title"), input("note")];
        assert_eq!(
            valued(&inputs, named(&[("note", "clearer"), ("title", "Roadmap")])),
            Ok(vec!["Roadmap".to_string(), "clearer".to_string()])
        );
        assert_eq!(
            valued(&inputs, named(&[("title", "Roadmap")])),
            Err("it needs a value named note".to_string())
        );
        assert_eq!(
            valued(&[], named(&[("title", "Roadmap")])),
            Err("it takes no value named title".to_string())
        );
        assert_eq!(valued(&[], BTreeMap::new()), Ok(Vec::new()));
    }
}
