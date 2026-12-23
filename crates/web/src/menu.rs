//! The page's context menu. CEF says what a right-click offers there
//! (`run_context_menu`: its model); the page keeps what this app allows and
//! draws it with the kit's popup menu, the one the app's own text fields
//! show on a right-click. A choice goes back through CEF's callback
//! (`cont`); a menu closed without one cancels it.

use std::cell::Cell;
use std::os::raw::c_int;
use std::rc::Rc;

use cef::rc::Rc as _;
use cef::sys::cef_menu_id_t::*;
use cef::{
    Browser, CefString, ContextMenuHandler, ContextMenuParams, EventFlags, Frame, ImplBrowser as _,
    ImplContextMenuHandler, ImplContextMenuParams as _, ImplMenuModel as _,
    ImplRunContextMenuCallback as _, MenuItemType, MenuModel, RunContextMenuCallback,
    WrapContextMenuHandler,
};
use ducktape_locale::{Both, Tongue};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, DismissEvent, Entity, Focusable as _,
    IntoElement as _, ParentElement as _, Pixels, Point, Subscription, Window, anchored, deferred,
    point, px,
};

use crate::page::{Page, Shared};

const RELOAD: Both<&'static str> = Both::new("Reload", "새로 고침");

/// The commands kept, each in the app's own words: CEF names them in one language.
const KEPT: [(cef::sys::cef_menu_id_t, Both<&'static str>); 8] = [
    (MENU_ID_BACK, Both::new("Back", "뒤로")),
    (MENU_ID_FORWARD, Both::new("Forward", "앞으로")),
    (MENU_ID_RELOAD, RELOAD),
    (MENU_ID_PRINT, Both::new("Print…", "인쇄…")),
    (MENU_ID_CUT, Both::new("Cut", "잘라내기")),
    (MENU_ID_COPY, Both::new("Copy", "복사")),
    (MENU_ID_PASTE, Both::new("Paste", "붙여넣기")),
    (MENU_ID_SELECT_ALL, Both::new("Select all", "모두 선택")),
];

#[derive(Debug, PartialEq)]
enum Row {
    Separator,
    Command {
        id: c_int,
        label: Both<&'static str>,
        enabled: bool,
    },
    Reload,
    CopyLink(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Entry {
    Separator,
    Command(c_int, bool),
}

fn rows(model: &[Entry], link: &str) -> Vec<Row> {
    let word = |id: c_int| {
        (KEPT.iter())
            .find(|(kept, _)| *kept as c_int == id)
            .map(|(_, word)| *word)
    };
    let reload = !model
        .iter()
        .any(|entry| matches!(entry, Entry::Command(id, ..) if *id == MENU_ID_RELOAD as c_int));
    let mut rows = Vec::new();
    if !link.is_empty() {
        rows.extend([Row::CopyLink(link.to_owned()), Row::Separator]);
    }
    for &entry in model {
        match entry {
            Entry::Separator => rows.push(Row::Separator),
            Entry::Command(id, enabled) => {
                let Some(label) = word(id) else {
                    continue;
                };
                rows.push(Row::Command { id, label, enabled });
                if reload && id == MENU_ID_FORWARD as c_int {
                    rows.push(Row::Reload);
                }
            }
        }
    }
    let mut tidy: Vec<Row> = Vec::with_capacity(rows.len());
    for row in rows {
        let separator = row == Row::Separator;
        if !(separator && tidy.last().is_none_or(|last| *last == Row::Separator)) {
            tidy.push(row);
        }
    }
    if tidy.last() == Some(&Row::Separator) {
        tidy.pop();
    }
    tidy
}

struct Answer(Cell<Option<RunContextMenuCallback>>);

impl Answer {
    fn choose(&self, id: c_int) {
        if let Some(callback) = self.0.take() {
            callback.cont(id, EventFlags::default());
        }
    }

    fn cancel(&self) {
        if let Some(callback) = self.0.take() {
            callback.cancel();
        }
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        self.cancel();
    }
}

pub(crate) struct Asked {
    at: (f32, f32),
    rows: Vec<Row>,
    answer: Rc<Answer>,
}

pub(crate) struct Open {
    menu: Entity<PopupMenu>,
    at: Point<Pixels>,
    answer: Rc<Answer>,
    _closed: Subscription,
}

impl Open {
    pub(crate) fn has_keys(&self, window: &Window, cx: &App) -> bool {
        self.menu.focus_handle(cx).contains_focused(window, cx)
    }

    pub(crate) fn element(&self) -> AnyElement {
        deferred(
            anchored()
                .position(self.at)
                .snap_to_window_with_margin(px(8.))
                .child(self.menu.clone()),
        )
        .with_priority(gpui_kit::base::POPUP_PRIORITY)
        .into_any_element()
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.answer.cancel();
    }
}

pub(crate) fn open(
    asked: Asked,
    shared: &Rc<Shared>,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut Context<Page>,
) -> Open {
    let Asked { at, rows, answer } = asked;
    let t = Tongue::of(cx);
    let menu = PopupMenu::build(window, cx, |mut menu, _, _| {
        for row in rows {
            let (answer, shared) = (answer.clone(), shared.clone());
            menu = match row {
                Row::Separator => menu.separator(),
                Row::Command { id, label, enabled } => menu.item(
                    PopupMenuItem::new(label.said(t))
                        .disabled(!enabled)
                        .on_click(move |_, _, _| answer.choose(id)),
                ),
                Row::Reload => {
                    menu.item(PopupMenuItem::new(RELOAD.said(t)).on_click(move |_, _, _| {
                        if let Some(browser) = shared.browser.borrow().as_ref() {
                            browser.reload();
                        }
                    }))
                }
                Row::CopyLink(link) => menu.item(
                    PopupMenuItem::new(t.says("Copy link address", "링크 주소 복사")).on_click(
                        move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(link.clone()));
                        },
                    ),
                ),
            };
        }
        menu
    });
    let _closed = cx.subscribe(&menu, |page, _, _: &DismissEvent, cx| page.menu_closed(cx));
    let focus = menu.focus_handle(cx);
    cx.defer_in(window, move |_, window, cx| window.focus(&focus, cx));
    Open {
        menu,
        at: origin + point(px(at.0), px(at.1)),
        answer,
        _closed,
    }
}

cef::wrap_context_menu_handler! {
    pub(crate) struct PageMenu {
        shared: Rc<Shared>,
    }

    impl ContextMenuHandler {
        fn run_context_menu(
            &self,
            _browser: Option<&mut Browser>,
            _frame: Option<&mut Frame>,
            params: Option<&mut ContextMenuParams>,
            model: Option<&mut MenuModel>,
            callback: Option<&mut RunContextMenuCallback>,
        ) -> c_int {
            let (Some(params), Some(model), Some(callback)) = (params, model, callback) else {
                return 0;
            };
            let entries: Vec<Entry> = (0..model.count())
                .map(|index| match model.type_at(index) == MenuItemType::SEPARATOR {
                    true => Entry::Separator,
                    false => Entry::Command(
                        model.command_id_at(index),
                        model.is_enabled_at(index) == 1,
                    ),
                })
                .collect();
            let link = CefString::from(&params.link_url()).to_string();
            let rows = rows(&entries, &link);
            if rows.is_empty() {
                callback.cancel();
                return 1;
            }
            let answer = Rc::new(Answer(Cell::new(Some(callback.clone()))));
            let view = self.shared.density().view;
            *self.shared.menu.borrow_mut() = Some(Asked {
                at: (params.xcoord() as f32 / view, params.ycoord() as f32 / view),
                rows,
                answer,
            });
            self.shared.tell();
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Row, rows};
    use cef::sys::cef_menu_id_t::*;
    use ducktape_locale::{Both, Tongue};
    use std::os::raw::c_int;

    fn command(id: cef::sys::cef_menu_id_t) -> Entry {
        Entry::Command(id as c_int, true)
    }

    #[test]
    fn a_page_menu_keeps_what_the_app_allows() {
        let page = [
            command(MENU_ID_BACK),
            command(MENU_ID_FORWARD),
            Entry::Separator,
            command(MENU_ID_PRINT),
            command(MENU_ID_VIEW_SOURCE),
        ];
        let shown = rows(&page, "https://example.com/");
        let label = |id: cef::sys::cef_menu_id_t, english, korean| Row::Command {
            id: id as c_int,
            label: Both::new(english, korean),
            enabled: true,
        };
        assert_eq!(
            shown,
            [
                Row::CopyLink("https://example.com/".into()),
                Row::Separator,
                label(MENU_ID_BACK, "Back", "뒤로"),
                label(MENU_ID_FORWARD, "Forward", "앞으로"),
                Row::Reload,
                Row::Separator,
                label(MENU_ID_PRINT, "Print…", "인쇄…"),
            ]
        );
        let field = [
            command(MENU_ID_UNDO),
            command(MENU_ID_REDO),
            Entry::Separator,
            command(MENU_ID_CUT),
            command(MENU_ID_COPY),
            command(MENU_ID_PASTE),
            command(MENU_ID_DELETE),
            Entry::Separator,
            command(MENU_ID_SELECT_ALL),
            Entry::Separator,
            command(MENU_ID_SPELLCHECK_SUGGESTION_0),
        ];
        let shown = rows(&field, "");
        let labels: Vec<_> = shown
            .iter()
            .map(|row| match row {
                Row::Command { label, .. } => *label.of(Tongue::Korean),
                Row::Separator => "-",
                _ => "?",
            })
            .collect();
        assert_eq!(labels, ["잘라내기", "복사", "붙여넣기", "-", "모두 선택"]);
        assert!(rows(&[command(MENU_ID_VIEW_SOURCE)], "").is_empty());
    }
}
