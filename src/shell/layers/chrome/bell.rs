//! The bell's panel: the notification centre's rows as a list that lays
//! out only the rows on screen, each read off the centre as it is drawn.

use super::Chrome;
use crate::a11y::Control as _;
use crate::clock::{compact_notification_age, local_midnight};
use crate::runtime::notify::EntriesRev;
use crate::shell::entities::{
    MenuStates, Net, Notifications, Overlay, Overlays, Popover, SettingsPage, Windows,
};
use crate::shell::ink::{Ink, mono, sans, tall};
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) struct BellRows {
    list: ListState,
    rev: EntriesRev,
    ids: Vec<u64>,
}

struct Drawn {
    net: Net,
    ink: Ink,
    marks: Vec<(&'static str, SharedString)>,
    now: i64,
    midnight: i64,
    stays: bool,
    windows: Entity<Windows>,
    notifications: Entity<Notifications>,
    overlays: Entity<Overlays>,
}

impl Chrome {
    pub(super) fn bell_follows(&mut self, open: &Option<Overlay>, window: &Window, cx: &App) {
        let open = *open == Some(Overlay::Menu(Popover::Notifications));
        match (open, self.bell_rows.is_some()) {
            (true, false) => {
                let notifications = self.notifications.read(cx);
                let ids = notifications.row_ids();
                self.bell_rows = Some(BellRows {
                    list: ListState::new(
                        ids.len(),
                        ListAlignment::Top,
                        window.viewport_size().height,
                    ),
                    rev: notifications.entries_rev().clone(),
                    ids,
                });
            }
            (false, true) => self.bell_rows = None,
            _ => {}
        }
    }

    pub(super) fn bell_rows_moved(&mut self, cx: &App) {
        let Some(rows) = &mut self.bell_rows else {
            return;
        };
        let notifications = self.notifications.read(cx);
        if *notifications.entries_rev() == rows.rev {
            return;
        }
        rows.rev = notifications.entries_rev().clone();
        let ids = notifications.row_ids();
        if ids == rows.ids {
            rows.list.remeasure();
            return;
        }
        let top = rows.list.logical_scroll_top();
        let kept = (top != ListOffset::default())
            .then(|| rows.ids.get(top.item_ix))
            .flatten()
            .and_then(|id| ids.iter().position(|row| row == id));
        rows.list.reset(ids.len());
        if let Some(item_ix) = kept {
            rows.list.scroll_to(ListOffset { item_ix, ..top });
        }
        rows.ids = ids;
    }

    pub(super) fn bell_menu(
        &self,
        rows: &BellRows,
        ink: &Ink,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        const WIDTH: f32 = 400.;
        let viewport = window.viewport_size();
        let wide = f32::from(viewport.width);
        let width = WIDTH.min(wide - 16.).max(0.);
        let now = crate::runtime::notify::wall();
        let drawn = self.drawn.read(cx).get();
        let Some(MenuStates::Notifications { rows: programs, .. }) = &drawn.menu else {
            return div().into_any_element();
        };
        let (unread, count) = (drawn.bar.unread, rows.ids.len());
        let small_link = |id: &'static str, text: Words, run: Box<dyn Fn(&mut App)>| {
            let hover = ink.ink;
            crate::a11y::keyboard(
                sans(400, 13.)
                    .id(id)
                    .control(Role::Button, text)
                    .text_color(ink.muted)
                    .cursor_pointer()
                    .hover(move |style| style.text_color(hover))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        run(cx)
                    }),
                ink.ink,
            )
        };
        let header = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(16.))
            .h(px(tall(46.)))
            .flex_shrink_0()
            .border_b_1()
            .border_color(ink.line)
            .child(sans(500, 14.).child(t.says("Notifications", "알림")))
            .child(
                mono(400, 12.)
                    .flex_1()
                    .text_color(ink.muted)
                    .child(t.says(format!("{unread} unread"), format!("읽지 않음 {unread}개"))),
            )
            .when(unread > 0, |header| {
                header.child(
                    small_link(
                        "notif-mark-all",
                        t.says("Mark all read", "모두 읽음으로 표시"),
                        Box::new(self.on_notifications(Notifications::mark_all_read)),
                    )
                    .child(t.says("Mark all read", "모두 읽음으로 표시"))
                    .text_color(ink.ink)
                    .underline(),
                )
            });
        let shown = match count {
            0 => crate::a11y::live(
                div().id("notif-empty"),
                Role::Status,
                accesskit::Live::Polite,
                t.says("You\u{2019}re all caught up", "모두 확인했습니다"),
            )
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.))
            .py(px(44.))
            .child(sans(500, 14.).child(t.says("You\u{2019}re all caught up", "모두 확인했습니다")))
            .child(sans(400, 13.).text_color(ink.muted).child(t.says(
                "Notices from your programs land here.",
                "프로그램이 보낸 알림이 여기에 모입니다.",
            )))
            .into_any_element(),
            _ => {
                let drawn = Drawn {
                    net: self.net.clone(),
                    ink: *ink,
                    marks: marks(programs),
                    now,
                    midnight: local_midnight(now),
                    stays: self.alone(cx),
                    windows: self.windows.clone(),
                    notifications: self.notifications.clone(),
                    overlays: self.overlays.clone(),
                };
                list(rows.list.clone(), move |ix, _, cx| row(ix, &drawn, cx))
                    .with_sizing_behavior(ListSizingBehavior::Infer)
                    .min_h(px(0.))
                    .into_any_element()
            }
        };
        let list = div()
            .id("notif-rows")
            .control(Role::Menu, t.says("Notifications", "알림"))
            .flex()
            .flex_col()
            .max_h(px(
                (self.menu_room(window, cx) - tall(46.) - tall(38.)).max(80.)
            ))
            .child(shown);
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .px(px(16.))
            .h(px(tall(38.)))
            .flex_shrink_0()
            .border_t_1()
            .border_color(ink.line)
            .when(count > unread, |footer| {
                footer.child(
                    small_link(
                        "notif-clear-read",
                        t.says("Clear read", "읽은 알림 지우기"),
                        Box::new(self.on_notifications(Notifications::clear_read)),
                    )
                    .child(t.says("Clear read", "읽은 알림 지우기")),
                )
            })
            .child(
                small_link(
                    "notif-settings",
                    t.says("Notification settings", "알림 설정"),
                    Box::new({
                        let close = self.overlaying(|overlays, cx| {
                            overlays.close(Overlay::Menu(Popover::Notifications), cx)
                        });
                        let open = self.on_windows(|windows, cx| {
                            windows.open_settings(Some(SettingsPage::Notifications), cx)
                        });
                        move |cx: &mut App| {
                            close(cx);
                            open(cx);
                        }
                    }),
                )
                .ml_auto()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(
                    gpui_kit::component::Icon::new(gpui_kit::assets::IconName::Settings)
                        .size(px(13.)),
                )
                .child(t.says("Notification settings", "알림 설정")),
            );
        let body = div()
            .flex()
            .flex_col()
            .child(header)
            .child(list)
            .child(footer);
        self.popover(Popover::Notifications, width, body, ink, window, cx)
    }
}

fn row(ix: usize, drawn: &Drawn, cx: &App) -> AnyElement {
    let t = Tongue::of(cx);
    let Some((entry, above)) = drawn.notifications.read(cx).row_at(ix) else {
        return div().into_any_element();
    };
    let (ink, now, stays) = (drawn.ink, drawn.now, drawn.stays);
    let today = entry.at >= drawn.midnight;
    let opens = above.is_none_or(|above| (above >= drawn.midnight) != today);
    let (net, windows, notifications, overlays) = (
        drawn.net.clone(),
        drawn.windows.clone(),
        drawn.notifications.clone(),
        drawn.overlays.clone(),
    );
    let id = entry.id;
    let surface = ink.surface;
    let initial: AnyElement = match mark(&drawn.marks, &entry.program) {
        Some(icon) => gpui_kit::component::Icon::empty()
            .path(icon)
            .size(px(14.))
            .into_any_element(),
        None => entry
            .said(t)
            .0
            .chars()
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .collect::<String>()
            .into_any_element(),
    };
    let (title, body) = entry.said(t);
    let source = match entry.tag.is_empty() {
        true => entry.program.clone(),
        false => format!("{} · {}", entry.program, entry.tag),
    };
    let unread = match entry.read {
        true => Words::default(),
        false => t.says("Unread. ", "읽지 않음. "),
    };
    let said = Words::joined(
        [unread, Words::joined([title.clone(), body.clone()], ": ")],
        "",
    );
    let age = compact_notification_age(entry.at, now, t);
    let line = |text: String, color: Hsla| {
        sans(400, 13.)
            .text_color(color)
            .whitespace_nowrap()
            .truncate()
            .child(text)
    };
    let about = format!("{age} · {source}");
    let shown = crate::a11y::keyboard(
        div()
            .id(SharedString::from(format!("notif/{id}")))
            .control(Role::MenuItem, said)
            .aria_description(about)
            .flex()
            .gap(px(10.))
            .pl(px(8.))
            .pr(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(ink.line)
            .cursor_pointer()
            .hover(move |style| style.bg(surface))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                if !stays {
                    overlays.update(cx, |overlays, cx| {
                        overlays.close(Overlay::Menu(Popover::Notifications), cx)
                    });
                }
                let entry =
                    notifications.update(cx, |notifications, cx| notifications.open(id, cx));
                if let Some(entry) = entry {
                    windows.update(cx, |windows, cx| windows.open_notice(&net, &entry, cx));
                }
            })
            .child(
                div()
                    .w(px(8.))
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .when(!entry.read, |dot| {
                        dot.child(div().size(px(5.)).rounded_full().bg(ink.ink))
                    }),
            )
            .child(
                sans(500, 12.)
                    .size(px(28.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(ink.surface)
                    .text_color(ink.muted)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(initial),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(
                                sans(if entry.read { 400 } else { 500 }, 14.)
                                    .min_w_0()
                                    .truncate()
                                    .text_color(match entry.read {
                                        true => ink.muted,
                                        false => ink.ink,
                                    })
                                    .child(title),
                            )
                            .when(entry.count > 1, |row| {
                                row.child(
                                    mono(400, 11.)
                                        .px(px(5.))
                                        .border_1()
                                        .border_color(ink.line)
                                        .text_color(ink.muted)
                                        .child(entry.count.to_string()),
                                )
                            })
                            .child(div().flex_1())
                            .child(
                                mono(400, 12.)
                                    .flex_shrink_0()
                                    .text_color(ink.muted)
                                    .child(age),
                            ),
                    )
                    .when(!body.is_empty(), |text| {
                        text.child(line(
                            body.replace('\n', " "),
                            match entry.read {
                                true => ink.muted,
                                false => ink.figure,
                            },
                        ))
                    })
                    .child(mono(400, 11.).text_color(ink.muted).child(source)),
            ),
        ink.ink,
    );
    div()
        .w_full()
        .flex()
        .flex_col()
        .when(opens, |item| {
            item.child(
                mono(400, 12.)
                    .text_color(ink.muted)
                    .px(px(16.))
                    .pt(px(12.))
                    .pb(px(6.))
                    .border_b_1()
                    .border_color(ink.line)
                    .child(if today {
                        t.says("Today", "오늘")
                    } else {
                        t.says("Earlier", "이전")
                    }),
            )
        })
        .child(shown)
        .into_any_element()
}

fn marks(rows: &[crate::runtime::RailRow]) -> Vec<(&'static str, SharedString)> {
    rows.iter()
        .filter_map(|row| Some((row.program, super::folded_icon(row)?)))
        .collect()
}

fn mark(marks: &[(&'static str, SharedString)], program: &str) -> Option<SharedString> {
    marks
        .iter()
        .find(|(at, _)| *at == program)
        .map(|(_, icon)| icon.clone())
}

#[cfg(test)]
mod tests {
    use crate::runtime::RailRow;

    #[test]
    fn a_notice_is_marked_by_the_icon_its_programs_view_declares_or_its_initial() {
        let row = |program: &'static str, icon: &str| RailRow {
            program,
            label: program.into(),
            icon: icon.into(),
            tint: view_wire::manifest::Tint::None,
            group: None,
            description: String::new(),
            note: None,
            ships: crate::runtime::Ships::View,
            prep: crate::runtime::Prep::Settled,
            door: crate::runtime::Door::Rail,
        };
        let rows = [
            row("ducktape-industries/pages", "icons/file-text.svg"),
            row("ducktape-industries/task", "icons/list-checks.svg"),
            row("chat", "icons/messages-square.svg"),
            row("forge", "icons/hammer.svg"),
            row("unread-manifest", ""),
        ];
        let marks = super::marks(&rows);
        for (program, icon) in [
            ("ducktape-industries/pages", "icons/file-text.svg"),
            ("ducktape-industries/task", "icons/list-checks.svg"),
            ("chat", "icons/messages-square.svg"),
            ("forge", "icons/hammer.svg"),
        ] {
            assert_eq!(super::mark(&marks, program), Some(icon.into()), "{program}");
        }
        assert_eq!(
            super::mark(&marks, "unread-manifest"),
            None,
            "declares none yet"
        );
        assert_eq!(super::mark(&marks, "not-on-the-rail"), None, "no view here");
    }
}
