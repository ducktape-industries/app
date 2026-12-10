//! The app gateway's verbs in the shell: each runs here through the very functions the
//! person's own clicks run, and answers its outcome. Dialogs are no session's to touch.
use gpui_kit::App;

use super::{Entities, SpotRow, WindowEntities};
use crate::gateway::{Action, AppAnswer, AppVerb, Opens, Shown, WindowRow};
use crate::runtime::WindowKey;
use crate::shell::WindowKind;

pub(crate) fn answer(app: &Entities, verb: AppVerb, cx: &mut App) -> AppAnswer {
    match verb {
        AppVerb::Open { link, opens } => {
            app.windows.update(cx, |windows, cx| match opens {
                Opens::Desk => windows.open_link(&link, None, cx),
                Opens::Window => windows.open_link_window(&link, None, cx),
                Opens::Pane => windows.open_link_pane(&link, None, true, cx),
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
        AppVerb::Actions { query } => {
            let rows = super::actions::rows(app, &query, cx);
            AppAnswer::Actions(rows.into_iter().map(action).collect())
        }
        AppVerb::Run { network, key } => {
            let named = (super::actions::rows(app, "", cx).into_iter())
                .find(|row| network_of(row) == network && row.spot.key() == key);
            match named {
                Some(row) => {
                    super::actions::run(app, row.picked(), cx);
                    AppAnswer::Ran
                }
                None => AppAnswer::NoSuchAction,
            }
        }
    }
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
                    program: pane.program.to_string(),
                    item: pane.item.clone(),
                })
                .collect();
            WindowRow {
                id: key.0,
                kind: match own.kind {
                    WindowKind::Console => "console",
                    WindowKind::View { .. } | WindowKind::Dialog(_) => "view",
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
    Action {
        network: network_of(&row),
        key: row.spot.key(),
        kind: row.kind,
        title: row.title,
        meta: row.meta,
    }
}
