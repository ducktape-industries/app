//! The bell's panel: the notification centre's rows as a list that lays
//! out only the rows on screen, each read off the centre as it is drawn; the rows are one Tab stop,
//! and the arrows walk them past the fold. Emptied by the person, it goes as `ducktape_host::emptied` has it.

use super::{Chrome, Cleared};
use crate::a11y::Control as _;
use crate::clock::{compact_notification_age, local_midnight, spoken_notification_age};
use crate::render::pointer::{Load, lifts};
use crate::runtime::notify::{EntriesRev, Entry, OpensIn};
use crate::shell::entities::{
    MenuStates, Net, Notifications, Overlay, Overlays, Popover, SettingsPage, Windows,
};
use crate::shell::ink::{Ink, mono, reaching, sans, tall, words};
use ducktape_host::emptied::{self, Emptied, Moment};
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(super) struct BellRows {
    list: ListState,
    rev: EntriesRev,
    ids: Vec<u64>,
    emptied: Option<Emptied>,
    stop: FocusHandle,
    kept: usize,
}

impl BellRows {
    /// The row that takes the keys: the one they were on while it is in sight, else the first that
    /// is, so that Tab always finds one drawn.
    fn active(&self) -> usize {
        let top = self.list.logical_scroll_top();
        let after_the_cut = top.item_ix + usize::from(top.offset_in_item > px(0.));
        let view = self.list.viewport_bounds();
        let is_in_sight = |ix: &usize| match self.list.bounds_for_item(*ix) {
            Some(row) => {
                let most = row.size.height.min(view.size.height);
                row.intersect(&view).size.height + px(1.) > most
            }
            None => (top.item_ix..self.ids.len()).contains(ix),
        };
        let found = [self.kept, after_the_cut].into_iter().find(is_in_sight);
        found.unwrap_or(top.item_ix)
    }

    fn go_to(&mut self, ix: usize) {
        self.kept = ix;
        match self.list.bounds_for_item(ix) {
            Some(_) => self.list.scroll_to_reveal_item(ix),
            None => self.list.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: px(0.),
            }),
        }
    }
}

fn rows_of(count: usize, window: &Window) -> ListState {
    ListState::new(count, ListAlignment::Top, window.viewport_size().height)
}

struct Drawn {
    net: Net,
    ink: Ink,
    programs: Vec<Program>,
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
                    stop: cx.focus_handle().tab_stop(true),
                    kept: 0,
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
            rows.kept = 0;
            rows.emptied = Some(emptied);
        }
    }

    /// Whether the arrow is the rows' to take: they have the keys, and a row further that way. Past
    /// their ends the bell goes on to its other controls.
    pub(super) fn bell_rows_take(&self, event: &KeyDownEvent, down: bool, window: &Window) -> bool {
        let Some(rows) = &self.bell_rows else {
            return false;
        };
        let active = rows.active();
        let has_more = match down {
            true => active + 1 < rows.ids.len(),
            false => active > 0,
        };
        has_more & rows.stop.is_focused(window) & !event.keystroke.modifiers.modified()
    }

    pub(super) fn bell_rows_moved(&mut self, window: &Window, cx: &App) {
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
        let now_at = |ix: usize| {
            let id = rows.ids.get(ix)?;
            ids.iter().position(|row| row == id)
        };
        let has_keys = rows.stop.is_focused(window);
        let under_the_keys = has_keys.then(|| now_at(rows.active())).flatten();
        let top = rows.list.logical_scroll_top();
        let is_scrolled = top != ListOffset::default();
        let scrolled_to = is_scrolled.then(|| now_at(top.item_ix)).flatten();
        rows.kept = under_the_keys.unwrap_or_default();
        rows.list.reset(ids.len());
        if let Some(item_ix) = scrolled_to {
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
        let active = rows.active();
        let small_link = |id: &'static str, text: Words, run: Box<dyn Fn(&mut App)>| {
            let hover = ink.ink;
            crate::a11y::keyboard(
                reaching(sans(400, 13.))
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
        let counted = match (self.is_the_control_center(cx), unread) {
            (true, 1..) => Words::as_is(unread.to_string()),
            _ => t.says(format!("{unread} unread"), format!("읽지 않음 {unread}개")),
        };
        let header = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(10.))
            .px(px(16.))
            .min_h(px(tall(46.)))
            .flex_shrink_0()
            .border_b_1()
            .border_color(ink.line)
            .child(crate::a11y::heading(
                sans(500, 14.).id("notif-title"),
                2,
                t.says("Notifications", "알림"),
            ))
            .child(
                mono(400, 12.)
                    .flex_1()
                    .text_color(ink.muted)
                    .child(words("notif-unread", counted)),
            )
            .when(unread > 0, |header| {
                header.child(
                    small_link(
                        "notif-mark-all",
                        t.says("Mark all read", "모두 읽음으로 표시"),
                        self.says_after(
                            self.on_notifications(Notifications::mark_all_read),
                            t.says("All read", "모두 읽음"),
                        ),
                    )
                    .child(t.says("Mark all read", "모두 읽음으로 표시"))
                    .text_color(ink.ink)
                    .underline(),
                )
            });
        let drawn = || Drawn {
            net: self.net.clone(),
            ink: *ink,
            programs: programs.iter().map(Program::of).collect(),
            now,
            midnight: local_midnight(now),
            stays: self.is_the_control_center(cx),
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
                let said = Words::joined([quiet.clone(), here.clone()], ". ");
                let lines = [
                    sans(500, 14.).child(quiet),
                    sans(400, 13.).text_color(ink.muted).child(here),
                ];
                crate::a11y::live(
                    div().id("notif-empty"),
                    Role::Status,
                    accesskit::Live::Polite,
                    said,
                )
                .relative()
                .flex_shrink_0()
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
                let stop = rows.stop.clone();
                let keys = move |ix| (ix == active).then_some(&stop).cloned();
                list(rows.list.clone(), move |ix, _, cx| {
                    row(ix, keys(ix), &drawn, cx)
                })
                .with_sizing_behavior(ListSizingBehavior::Infer)
                .min_h(px(0.))
                .into_any_element()
            }
        };
        let moved = cx.weak_entity();
        let list = div().id("notif-rows");
        let name = t.says("Notifications", "알림");
        let list = match count {
            0 => crate::a11y::scrolls(list.overflow_y_scroll(), Role::Menu, name, ink.ink),
            _ => crate::a11y::roving(
                list.control(Role::Menu, name),
                &rows.stop,
                accesskit::Orientation::Vertical,
                [active, count],
                move |to, _, cx| {
                    let _ = moved.update(cx, |this, cx| {
                        if let Some(rows) = &mut this.bell_rows {
                            rows.go_to(to);
                        }
                        this.tools_moved(cx);
                    });
                },
            ),
        };
        let list = list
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
                        self.says_after(
                            self.on_notifications(Notifications::clear_read),
                            t.says("Read notifications cleared", "읽은 알림을 지웠습니다"),
                        ),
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

fn row(ix: usize, keys: Option<FocusHandle>, drawn: &Drawn, cx: &App) -> AnyElement {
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
    let carried_as = title.to_string();
    let said = Words::joined([unread, Words::joined([title, body], ": ")], "");
    let age = spoken_notification_age(entry.at, drawn.now, t);
    let folded = (entry.count > 1).then(|| {
        t.says(
            format!("{} notifications", entry.count),
            format!("알림 {}개", entry.count),
        )
    });
    let from = Words::as_is(source(&entry, &drawn.programs));
    let about = Words::joined([age, from].into_iter().chain(folded), " · ");
    let shown = crate::a11y::roving_item(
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
        keys.as_ref(),
        ink.ink,
    );
    let shown = match entry.link.is_empty() {
        true => shown.into_any_element(),
        false => lifts(
            SharedString::from(format!("carried/notif/{id}")),
            Load::Address(entry.link.clone().into()),
            carried_as,
            shown,
        ),
    };
    under_its_day(&entry, above, drawn, t)
        .child(shown)
        .into_any_element()
}

fn source(entry: &Entry, programs: &[Program]) -> String {
    let program = named(programs, &entry.program);
    program.map_or(&entry.view, |program| &program.name).clone()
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
                    true => words("notif-today", t.says("Today", "오늘")),
                    false => words("notif-earlier", t.says("Earlier", "이전")),
                }),
        )
    })
}

fn face(entry: &Entry, drawn: &Drawn, t: Tongue) -> Div {
    let (ink, now) = (drawn.ink, drawn.now);
    let (title, body) = entry.said(t);
    let program = named(&drawn.programs, &entry.program);
    let initial: AnyElement = match program.and_then(|program| program.icon.clone()) {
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
            crate::a11y::said_otherwise(sans(500, 12.))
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
                            crate::a11y::said_otherwise(mono(400, 12.))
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
                .child(
                    mono(400, 11.)
                        .text_color(ink.muted)
                        .child(source(entry, &drawn.programs)),
                ),
        )
}

struct Program {
    id: &'static str,
    name: String,
    icon: Option<SharedString>,
}

impl Program {
    fn of(row: &crate::runtime::RailRow) -> Self {
        Self {
            id: row.program,
            name: super::tab_label(row).into(),
            icon: super::folded_icon(row),
        }
    }
}

fn named<'a>(programs: &'a [Program], id: &str) -> Option<&'a Program> {
    programs.iter().find(|program| program.id == id)
}

#[cfg(test)]
mod tests {
    use super::{Entry, Program, named, source};
    use crate::runtime::RailRow;

    fn row(program: &'static str, label: &str, icon: &str) -> Program {
        Program::of(&RailRow {
            program,
            label: label.into(),
            icon: icon.into(),
            tint: view_wire::manifest::Tint::None,
            group: None,
            description: String::new(),
            places: Vec::new(),
            note: None,
            ships: crate::runtime::Ships::View,
            prep: crate::runtime::Prep::Settled,
            door: crate::runtime::Door::Rail,
        })
    }

    fn rail() -> [Program; 3] {
        [
            row("org/pages", "Pages", "icons/file-text.svg"),
            row("chat", "Chat", "icons/messages-square.svg"),
            row("unread-manifest", "unread-manifest", ""),
        ]
    }

    #[test]
    fn a_notice_is_marked_by_the_icon_its_programs_view_declares_or_its_initial() {
        let rail = rail();
        let icon = |program: &str| named(&rail, program).and_then(|program| program.icon.clone());
        assert_eq!(icon("org/pages"), Some("icons/file-text.svg".into()));
        assert_eq!(icon("chat"), Some("icons/messages-square.svg".into()));
        assert_eq!(icon("unread-manifest"), None, "declares none yet");
        assert_eq!(icon("not-on-the-rail"), None, "no view here");
    }

    #[test]
    fn a_notice_says_the_name_the_rail_gives_its_program_and_never_an_id_or_its_tag() {
        let rail = rail();
        let from = |program: &str, view: &str| {
            let entry = Entry {
                program: program.into(),
                view: view.into(),
                tag: "page/1001/8f2c".into(),
                ..Entry::default()
            };
            source(&entry, &rail)
        };
        assert_eq!(from("org/pages", "org/pages"), "Pages");
        assert_eq!(from("ducktape", "Ducktape"), "Ducktape", "the host's own");
        assert_eq!(from("not-on-the-rail", "Its view"), "Its view");
    }
}
