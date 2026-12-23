//! The bell's panel: the notification centre's rows as a list that lays
//! out only the rows on screen, each read off the centre as it is drawn. Emptied by the person, it
//! goes as `ducktape_host::emptied` has it.

use super::{Chrome, Cleared};
use crate::a11y::Control as _;
use crate::clock::{compact_notification_age, local_midnight};
use crate::runtime::notify::{EntriesRev, Entry, OpensIn};
use crate::shell::entities::{
    MenuStates, Net, Notifications, Overlay, Overlays, Popover, SettingsPage, Windows,
};
use crate::shell::ink::{Ink, mono, sans, tall};
use ducktape_host::emptied::{self, Emptied, Moment};
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) struct BellRows {
    list: ListState,
    rev: EntriesRev,
    ids: Vec<u64>,
    emptied: Option<Emptied>,
}

fn rows_of(count: usize, window: &Window) -> ListState {
    ListState::new(count, ListAlignment::Top, window.viewport_size().height)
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
                    list: rows_of(ids.len(), window),
                    rev: notifications.entries_rev().clone(),
                    ids,
                    emptied: None,
                });
            }
            (false, true) => self.bell_rows = None,
            _ => {}
        }
    }

    pub(super) fn bell_cleared(&mut self, cleared: &Cleared, window: &Window, cx: &App) {
        let Some(rows) = &mut self.bell_rows else {
            return;
        };
        let animations = self.prefs.read(cx).get().motion;
        let shown = rows.ids.iter().copied();
        if let Some(emptied) = Emptied::of(cleared, shown, &rows.list, animations, cx) {
            rows.list = rows_of(0, window);
            rows.ids.clear();
            rows.emptied = Some(emptied);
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
        rows.emptied = None;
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
        let drawn = || Drawn {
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
        let shown = match count {
            0 => {
                let emptied = rows.emptied.as_ref();
                let moment = emptied.map_or(Moment::STILL, |emptied| emptied.moment(window, cx));
                let leaving = emptied.and_then(|emptied| {
                    let drawn = drawn();
                    emptied.leaving(moment, move |rows, ix, _| {
                        let above = ix.checked_sub(1).map(|above| rows[above].at);
                        let face = face(&rows[ix], &drawn, t);
                        under_its_day(&rows[ix], above, &drawn, t).child(face)
                    })
                });
                let [quiet, here] = emptied::words(t);
                let lines = [
                    sans(500, 14.).child(quiet.clone()),
                    sans(400, 13.).text_color(ink.muted).child(here),
                ];
                crate::a11y::live(
                    div().id("notif-empty"),
                    Role::Status,
                    accesskit::Live::Polite,
                    quiet,
                )
                .relative()
                .flex()
                .flex_col()
                .justify_center()
                .py(px(44.))
                .when_some(emptied, |shown, emptied| shown.min_h(emptied.height()))
                .child(emptied::quiet(px(72.), ink.agent_ground, lines, moment))
                .children(leaving)
                .into_any_element()
            }
            _ => {
                let drawn = drawn();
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
    let (ink, stays) = (drawn.ink, drawn.stays);
    let (net, windows, notifications, overlays) = (
        drawn.net.clone(),
        drawn.windows.clone(),
        drawn.notifications.clone(),
        drawn.overlays.clone(),
    );
    let id = entry.id;
    let surface = ink.surface;
    let (title, body) = entry.said(t);
    let unread = match entry.read {
        true => Words::default(),
        false => t.says("Unread. ", "읽지 않음. "),
    };
    let said = Words::joined([unread, Words::joined([title, body], ": ")], "");
    let age = compact_notification_age(entry.at, drawn.now, t);
    let about = format!("{age} · {}", source(&entry));
    let shown = crate::a11y::keyboard(
        face(&entry, drawn, t)
            .id(SharedString::from(format!("notif/{id}")))
            .control(Role::MenuItem, said)
            .aria_description(about)
            .cursor_pointer()
            .hover(move |style| style.bg(surface))
            .on_click(move |event, _, cx| {
                cx.stop_propagation();
                let apart = event.modifiers().secondary(cx);
                let opens_in = apart.then_some(OpensIn::NewWindow);
                if !stays {
                    overlays.update(cx, |overlays, cx| {
                        overlays.close(Overlay::Menu(Popover::Notifications), cx)
                    });
                }
                let entry =
                    notifications.update(cx, |notifications, cx| notifications.open(id, cx));
                if let Some(entry) = entry {
                    windows.update(cx, |windows, cx| {
                        windows.open_notice(&net, &entry, opens_in, cx)
                    });
                }
            }),
        ink.ink,
    );
    under_its_day(&entry, above, drawn, t)
        .child(shown)
        .into_any_element()
}

fn source(entry: &Entry) -> String {
    match entry.tag.is_empty() {
        true => entry.program.clone(),
        false => format!("{} · {}", entry.program, entry.tag),
    }
}

fn under_its_day(entry: &Entry, above: Option<i64>, drawn: &Drawn, t: Tongue) -> Div {
    let (ink, midnight) = (drawn.ink, drawn.midnight);
    let today = entry.at >= midnight;
    let opens = above.is_none_or(|above| (above >= midnight) != today);
    div().w_full().flex().flex_col().when(opens, |item| {
        item.child(
            mono(400, 12.)
                .text_color(ink.muted)
                .px(px(16.))
                .pt(px(12.))
                .pb(px(6.))
                .border_b_1()
                .border_color(ink.line)
                .child(match today {
                    true => t.says("Today", "오늘"),
                    false => t.says("Earlier", "이전"),
                }),
        )
    })
}

fn face(entry: &Entry, drawn: &Drawn, t: Tongue) -> Div {
    let (ink, now) = (drawn.ink, drawn.now);
    let (title, body) = entry.said(t);
    let initial: AnyElement = match mark(&drawn.marks, &entry.program) {
        Some(icon) => gpui_kit::component::Icon::empty()
            .path(icon)
            .size(px(14.))
            .into_any_element(),
        None => title
            .chars()
            .next()
            .into_iter()
            .flat_map(char::to_uppercase)
            .collect::<String>()
            .into_any_element(),
    };
    let line = |text: String, color: Hsla| {
        sans(400, 13.)
            .text_color(color)
            .whitespace_nowrap()
            .truncate()
            .child(text)
    };
    div()
        .flex()
        .gap(px(10.))
        .pl(px(8.))
        .pr(px(16.))
        .py(px(10.))
        .border_b_1()
        .border_color(ink.line)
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
                                .child(compact_notification_age(entry.at, now, t)),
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
                .child(mono(400, 11.).text_color(ink.muted).child(source(entry))),
        )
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
