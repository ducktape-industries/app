//! A pane with no program in it, drawn by the app as a view of its own so
//! its body is cached apart from the window around it. Two places have
//! one: the desk itself while no window is on it (a figure, which `PaneLayer`
//! draws over the well laid out here, and either why
//! the network has nothing to open or the ways to open something; until its
//! programs are read, its logo or the app's mark alone, over why and the press that brings
//! the network back once they could not be), and an empty window on the desk, where the network's
//! sidebar names no page of its own for it (`Rail::empty_tab`): one field that finds a program to open
//! in it, and hands what it doesn't find on to Search.

use super::super::entities::{
    Derived, Desk, Entities, Observed, Overlay, Overlays, Prefs, ProgramsDrawn, Rail, Session,
    Slice, StripDrawn,
};
use super::super::figure::Figure;
use super::super::ink::{self, Ink};
use super::super::shortcuts::{self, Does};
use super::super::spin::Spin;
use super::super::{WindowKey, WindowKind, WindowRoot};
use crate::a11y::{Control as _, Named as _};
use crate::runtime::{ProgramList, RailRow, Ships};
use ducktape_host::letters::Lettered as _;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::render::Landing;
use ducktape_host::session::{Down, Link};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub(in crate::shell) const CONTEXT: &str = "EmptyWindow";

struct CommandLine {
    field: Entity<InputState>,
    pick: usize,
    _changed: Subscription,
    _box_focused: Subscription,
}

/// What a row of the field's list opens.
#[derive(Clone)]
enum Pick {
    Program(&'static str),
    /// Search, with what was typed.
    Search(String),
}

fn matching(rows: Vec<RailRow>, query: &str, t: Tongue) -> Vec<RailRow> {
    let query = query.trim().to_lowercase();
    rows.into_iter()
        .filter(|row| {
            let names = [row.label.said(t), row.label.english()];
            names
                .iter()
                .any(|name| name.to_lowercase().contains(&query))
        })
        .collect()
}

fn empty_panes_message(rail: &[RailRow], list: ProgramList, t: Tongue) -> Option<Words> {
    let nothing_to_open = rail.iter().all(|row| row.ships == Ships::Nothing);
    (list == ProgramList::Read && nothing_to_open).then(|| say!(t, this_network_has_no_program))
}

enum Place {
    Desk {
        spin: Entity<Spin>,
        root: FocusHandle,
        console: bool,
        bare: bool,
    },
    Window {
        instance: u64,
        desk: WeakEntity<WindowRoot>,
        command: CommandLine,
    },
}

pub(in crate::shell) struct EmptyPane {
    key: WindowKey,
    desk: Entity<Desk>,
    overlays: Entity<Overlays>,
    prefs: Entity<Slice<Prefs>>,
    session: Entity<Session>,
    rail: Entity<Rail>,
    programs: Observed<Derived<ProgramsDrawn>>,
    pane: Option<Observed<Derived<StripDrawn>>>,
    index_and_focus_it_stood_with: Option<(usize, bool)>,
    stood_bare: bool,
    place: Place,
    landing: Landing,
    _observing: [Subscription; 3],
}

impl EmptyPane {
    pub(in crate::shell) fn desk(
        app: &Entities,
        key: WindowKey,
        kind: WindowKind,
        root: FocusHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (dark, motion, bare, covered) = {
            let prefs = app.prefs.read(cx).get();
            let own = app.windows.read(cx).own(key).expect("its window");
            (
                prefs.dark(),
                prefs.motion,
                own.desk.read(cx).get().front().is_none(),
                own.overlays.read(cx).get().is_some_and(Overlay::covers),
            )
        };
        let spin = cx.new(|cx| {
            Spin::new(
                Figure::Roll,
                motion,
                Ink::of(ducktape_host::theme::chosen(cx), dark).figure,
                cx,
            )
            .in_window(key, covered)
        });
        let console = kind == WindowKind::Console;
        let place = Place::Desk {
            spin,
            root,
            console,
            bare,
        };
        Self::made(app, key, place, None, window, cx)
    }

    #[allow(clippy::too_many_arguments, reason = "one pane, its slice")]
    pub(in crate::shell) fn window(
        app: &Entities,
        key: WindowKey,
        instance: u64,
        desk: WeakEntity<WindowRoot>,
        own: &FocusHandle,
        pane: &Entity<Derived<StripDrawn>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let t = Tongue::of(cx);
        let field = cx.new(|cx| InputState::new(window, cx).placeholder(say!(t, open_program)));
        let changed = cx.subscribe_in(&field, window, |this, _, event, _, cx| {
            if let InputEvent::Change = event {
                if let Some(command) = this.command() {
                    command.pick = 0;
                }
                cx.notify();
            }
        });
        let box_focused = cx.on_focus(own, window, |this, window, cx| {
            this.box_took_the_keys(window, cx)
        });
        let command = CommandLine {
            field,
            pick: 0,
            _changed: changed,
            _box_focused: box_focused,
        };
        let place = Place::Window {
            instance,
            desk,
            command,
        };
        let pane = Observed::new(pane, cx);
        Self::made(app, key, place, Some(pane), window, cx)
    }

    fn made(
        app: &Entities,
        key: WindowKey,
        place: Place,
        pane: Option<Observed<Derived<StripDrawn>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let own = app.windows.read(cx).own(key).expect("its window").clone();
        let (desk, overlays, prefs) = (own.desk.clone(), own.overlays, app.prefs.clone());
        let observing = [
            cx.observe_in(&desk, window, |this, _, window, cx| this.moved(window, cx)),
            cx.observe_in(&prefs, window, |this, _, window, cx| this.moved(window, cx)),
            cx.observe_in(&overlays, window, |this, _, window, cx| {
                this.moved(window, cx)
            }),
        ];
        Self {
            key,
            desk,
            overlays,
            prefs,
            session: own.net.session,
            rail: own.net.rail,
            programs: Observed::new(&own.programs, cx),
            pane,
            index_and_focus_it_stood_with: None,
            stood_bare: false,
            place,
            landing: own.landing,
            _observing: observing,
        }
    }

    pub(super) fn stood_bare(&self) -> bool {
        self.stood_bare
    }

    fn moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (dark, motion, now_bare, open) = {
            let prefs = self.prefs.read(cx).get();
            (
                prefs.dark(),
                prefs.motion,
                self.desk.read(cx).get().front().is_none(),
                *self.overlays.read(cx).get(),
            )
        };
        if let Place::Desk {
            spin,
            root,
            console,
            bare,
        } = &mut self.place
        {
            spin.update(cx, |spin, cx| {
                spin.set(
                    vec![Figure::Roll],
                    motion,
                    open.is_some_and(Overlay::covers),
                    Ink::of(ducktape_host::theme::chosen(cx), dark).figure,
                    cx,
                )
            });
            let keys_elsewhere = *console && open.is_some();
            if now_bare && !*bare && !keys_elsewhere {
                root.focus(window, cx);
            }
            *bare = now_bare;
        }
    }

    fn box_took_the_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Place::Window {
            instance, command, ..
        } = &self.place
        else {
            return;
        };
        let layout = self.desk.read(cx).get();
        let front = layout
            .front_pane()
            .is_some_and(|pane| pane.instance == *instance);
        if front {
            command
                .field
                .update(cx, |field, cx| field.focus(window, cx));
        }
    }

    fn command(&mut self) -> Option<&mut CommandLine> {
        match &mut self.place {
            Place::Window { command, .. } => Some(command),
            Place::Desk { .. } => None,
        }
    }

    fn on_desk(&self, cx: &mut App, act: impl FnOnce(&mut WindowRoot, &mut Context<WindowRoot>)) {
        if let Place::Window { desk, .. } = &self.place {
            let _ = desk.update(cx, act);
        }
    }

    fn open_here(&self, index: usize, pick: Pick, window: &mut Window, cx: &mut App) {
        self.on_desk(cx, |desk, cx| match pick {
            Pick::Program(program) => desk.open_here(index, program, window, cx),
            Pick::Search(text) => desk.search_from(index, text, window, cx),
        });
    }

    fn desk_body(spin: &Entity<Spin>, programs: &ProgramsDrawn, ink: &Ink, cx: &App) -> AnyElement {
        let message = empty_panes_message(&programs.rows, programs.list, Tongue::of(cx));
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .p(px(12.))
            .gap(px(20.))
            .child(Spin::shown(spin))
            .child(match message {
                Some(message) => ink::mono(400, ink::SECONDARY)
                    .text_center()
                    .text_color(ink.muted)
                    .child(ink::words("empty-desk/message", message))
                    .into_any_element(),
                None => div()
                    .max_w_full()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(12.))
                    .child(desk_button(
                        "empty-desk/new",
                        Does::NewWindow,
                        ink,
                        cx,
                        || Box::new(super::super::keys::NewWindow),
                    ))
                    .child(desk_button(
                        "empty-desk/search",
                        Does::Search,
                        ink,
                        cx,
                        || Box::new(super::super::keys::ToggleSpotlight),
                    ))
                    .child(desk_button("empty-desk/help", Does::Help, ink, cx, || {
                        Box::new(super::super::keys::OpenHelp)
                    }))
                    .into_any_element(),
            })
            .into_any_element()
    }

    fn mark_body(&self, programs: &ProgramsDrawn, ink: &Ink, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let why = programs.why(t);
        let said = match &why {
            Some((why, next)) => Words::joined([why.clone(), next.clone()], ". "),
            None => say!(t, connecting),
        };
        let words = why.map(|why| self.why_unread(why, &programs.link, ink, t));
        let worn = &programs.worn;
        ducktape_host::render::mark_in_the_middle(said, words, worn, &self.landing)
            .into_any_element()
    }

    fn why_unread(
        &self,
        (why, next): (Words, Words),
        link: &Link,
        ink: &Ink,
        t: Tongue,
    ) -> AnyElement {
        let its_own_words = match link {
            Link::Down(Down::Failed(failure)) => told(Some(&failure.said), failure.more(t), ink, t),
            Link::Down(Down::Apart(outside)) => {
                told(outside.said.as_ref(), outside.more(t), ink, t)
            }
            _ => Vec::new(),
        };
        let again = link.press(t).map(|label| {
            let (session, rail) = (self.session.clone(), self.rail.clone());
            let press = move |cx: &mut App| {
                let reads_from_its_node = session.read(cx).reads_from_its_node(cx);
                session.update(cx, |session, cx| session.poll_now(cx));
                if reads_from_its_node {
                    rail.update(cx, |rail, cx| rail.ask_again(cx));
                }
            };
            ink::button(
                "empty-desk/again",
                label,
                ink::Kind::Small,
                press,
                false,
                ink,
            )
        });
        div()
            .px(px(24.))
            .flex()
            .flex_col()
            .items_center()
            .child(ink::sans(500, ink::BODY).text_color(ink.ink).child(why))
            .child(
                ink::sans(400, ink::SECONDARY)
                    .pt(px(6.))
                    .text_color(ink.muted)
                    .child(next),
            )
            .children(its_own_words)
            .children(again.map(|again| div().pt(px(16.)).child(again)))
            .into_any_element()
    }

    fn command_view(
        &mut self,
        index: usize,
        focused: bool,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        use ink::*;
        let (rail, badges, read) = {
            let programs = self.programs.read(cx).get();
            let rail: Vec<RailRow> = (programs.rows.iter())
                .filter(|row| row.ships == Ships::View)
                .filter(|row| row.door != crate::runtime::Door::LinksOnly)
                .cloned()
                .collect();
            let read = programs.list == ProgramList::Read;
            (rail, programs.badges.clone(), read)
        };
        let Some(command) = self.command() else {
            return div().into_any_element();
        };
        let field = command.field.clone();
        let query = match focused {
            true => field.read(cx).value().to_string(),
            false => String::new(),
        };
        let rows = matching(rail, &query, t);
        let typed_text = query.trim();
        let programs = rows.iter().map(|row| Pick::Program(row.program));
        let search = (!typed_text.is_empty()).then(|| Pick::Search(typed_text.to_owned()));
        let picks: Vec<Pick> = programs.chain(search.clone()).collect();
        let pick = command.pick.min(picks.len().saturating_sub(1));
        command.pick = pick;
        let typed = field.read(cx).focus_handle(cx);
        let typing = focused && typed.is_focused(window);
        let bar = div()
            .h(px(tall(52.)))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(12.))
            .pl(px(16.))
            .pr(px(8.))
            .border(px(1.5))
            .border_color(match focused {
                true => ink.ink,
                false => ink.line,
            })
            .child(
                div().flex_1().min_w_0().child(match focused {
                    true => command_field(&field, !picks.is_empty(), cx),
                    false => sans(400, TITLE)
                        .text_color(ink.muted)
                        .child(words("empty-window/unfocused", say!(t, open_program)))
                        .into_any_element(),
                }),
            );
        let bar = crate::a11y::around_field(bar, typing, ink.ink);
        let searches = search.map(|search| {
            let name = say!(t, search_everything_for_typed_text, typed_text);
            ("empty/search".to_owned(), name, None, search)
        });
        let found = !rows.is_empty();
        let programs = rows.iter().map(|row| {
            let program = row.program;
            let unread = badges.get(program).copied().filter(|count| *count > 0);
            let note = unread.map(|count| say!(t, count_unread, count = count.unsigned_abs()));
            let id = format!("empty/{}", crate::runtime::slug(program));
            (id, row.label.said(t), note, Pick::Program(program))
        });
        let lines = programs.chain(searches).enumerate();
        let list = lines.map(|(nth, (id, name, note, opens))| {
            let picked = focused && nth == pick;
            sans(400, BODY)
                .id(SharedString::from(id))
                .control(Role::ListBoxOption, name.clone())
                .aria_selected(picked)
                .when_some(note.clone(), |row, note| row.aria_description(note))
                .when(picked, |row| row.aria_active_descendant_of(&typed))
                .flex()
                .items_baseline()
                .gap(px(12.))
                .px(px(16.))
                .py(px(10.))
                .cursor_pointer()
                .when(picked, |row| row.bg(ink.surface))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_here(index, opens.clone(), window, cx);
                }))
                .child(div().text_color(ink.ink).child(name))
                .child(
                    sans(400, SECONDARY)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.muted)
                        .children(note),
                )
                .child(mono(400, SECONDARY).text_color(ink.muted).child(if picked {
                    "↵"
                } else {
                    ""
                }))
        });
        let none_by_that_name = read && !found;
        let search = (shortcuts::label(Does::Search, cx)).zip(shortcuts::aloud(Does::Search, cx));
        let search = search.map(|(chord, aloud)| {
            (
                say!(t, chord_search_everything, chord),
                say!(t, search_everything_aloud, aloud),
            )
        });
        let hints = [
            (say!(t, pick), say!(t, pick_up_or_down)),
            (say!(t, enter_opens), say!(t, open_enter)),
        ];
        let hints = hints
            .into_iter()
            .chain(search)
            .enumerate()
            .map(|(nth, (hint, said))| {
                let line = div().id(("empty-window/hint", nth)).whitespace_nowrap();
                crate::a11y::read_as(line, said)
                    .child(crate::a11y::said_otherwise(div()).child(hint))
            });
        let rows = div()
            .id("empty-window/rows")
            .control(Role::ListBox, say!(t, programs))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .border_1()
            .border_t_0()
            .border_color(ink.line)
            .when(none_by_that_name, |rows| {
                rows.child(
                    sans(400, SECONDARY)
                        .px(px(16.))
                        .py(px(12.))
                        .text_color(ink.muted)
                        .child(ink::status(
                            "empty-window/none",
                            say!(t, nothing_here_by_that_name),
                        )),
                )
            })
            .children(list);
        div()
            .id("empty-window")
            .control(Role::Group, say!(t, open_in_this_window))
            .size_full()
            .flex()
            .justify_center()
            .px(px(24.))
            .pt(px(40.))
            .pb(px(16.))
            .key_context(CONTEXT)
            .when(focused, |body| {
                body.capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                    let Some(command) = this.command() else {
                        return;
                    };
                    let last = picks.len().saturating_sub(1);
                    match event.keystroke.key.as_str() {
                        "up" => command.pick = command.pick.saturating_sub(1),
                        "down" => command.pick = (command.pick + 1).min(last),
                        "enter" => match picks.get(command.pick.min(last)).cloned() {
                            Some(pick) => this.open_here(index, pick, window, cx),
                            None => return,
                        },
                        _ => return,
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
            })
            .child(
                div()
                    .w_full()
                    .max_w(px(560.))
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(bar)
                            .child(rows),
                    )
                    .child(
                        mono(400, SECONDARY)
                            .flex_shrink_0()
                            .pt(px(12.))
                            .flex()
                            .flex_wrap()
                            .gap_x(px(20.))
                            .gap_y(px(4.))
                            .text_color(ink.muted)
                            .children(hints),
                    ),
            )
            .into_any_element()
    }
}

impl Render for EmptyPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::perf::count(crate::perf::Key::Window(self.key), "renders.empty", 1);
        let programs = self.programs.read(cx).get().clone();
        let ink = Ink::of(ducktape_host::theme::chosen(cx), programs.dark);
        if let Place::Desk { spin, .. } = &self.place {
            self.stood_bare = !programs.unlisted();
            if !self.stood_bare {
                return self.mark_body(&programs, &ink, cx);
            }
            return Self::desk_body(spin, &programs, &ink, cx);
        }
        if programs.tab_is_coming {
            return div().into_any_element();
        }
        let at = (self.pane.as_ref())
            .map(|pane| pane.read(cx).get())
            .filter(|pane| pane.here)
            .map(|pane| (pane.index, pane.focused));
        self.index_and_focus_it_stood_with = at.or(self.index_and_focus_it_stood_with);
        match self.index_and_focus_it_stood_with {
            Some((index, focused)) => self.command_view(index, focused, &ink, window, cx),
            None => div().into_any_element(),
        }
    }
}

fn told(said: Option<&Phrase>, more: Vec<Words>, ink: &Ink, t: Tongue) -> Vec<Div> {
    let said = said.map(|said| ink::note("empty-desk/said", said.said(t), ink.danger));
    let more = more.into_iter().enumerate();
    let more = more.map(|(nth, words)| ink::note(("empty-desk/more", nth), words, ink.muted));
    let lines = said.into_iter().chain(more);
    lines
        .map(|line| line.pt(px(6.)).max_w(px(560.)).text_center())
        .collect()
}

fn desk_button(
    id: &'static str,
    does: Does,
    ink: &Ink,
    cx: &App,
    action: fn() -> Box<dyn Action>,
) -> AnyElement {
    use ink::*;
    let hover = ink.surface;
    let (name, chord) = (does.name().said(Tongue::of(cx)), shortcuts::label(does, cx));
    let button = sans(500, BODY)
        .id(id)
        .control(Role::Button, name.clone())
        .h(px(tall(34.)))
        .px(px(12.))
        .flex()
        .items_center()
        .gap(px(10.))
        .border_1()
        .border_color(ink.line)
        .text_color(ink.ink)
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            window.dispatch_action(action(), cx);
        })
        .children(chord.clone().map(|chord| {
            crate::a11y::said_otherwise(mono(400, SECONDARY))
                .text_color(ink.muted)
                .child(chord)
        }))
        .child(name);
    crate::a11y::keyboard(button, ink.ink)
        .when_some(chord, |button, chord| button.aria_keyshortcuts(chord))
        .into_any_element()
}

fn command_field(field: &Entity<InputState>, lists: bool, cx: &App) -> AnyElement {
    let label = say!(Tongue::of(cx), open_program);
    let input = Input::new(field)
        .appearance(false)
        .set_in(ink::TITLE.pointer())
        .line_height(relative(1.4))
        .py_0()
        .px_0();
    let element = crate::a11y::text_field(
        "empty-window/field",
        field,
        input.role(component::RoleOverride::Presentational),
    )
    .role_named_by_id(Role::EditableComboBox)
    .aria_label(label.clone())
    .aria_value(field.read(cx).value().to_string())
    .aria_expanded(lists);
    let native = || {
        super::fields::inspected(
            field,
            Some(Role::EditableComboBox),
            Some(label.into()),
            false,
            cx,
        )
    };
    crate::a11y::inspected(element, native).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Phrase, Tongue, empty_panes_message, matching};
    use crate::runtime::{ProgramList, RailRow, shown_for_test};

    fn row(program: &'static str, label: &str, empty: bool) -> RailRow {
        RailRow {
            program,
            label: Phrase::as_is(label.to_owned()),
            icon: String::new(),
            tint: view_wire::manifest::Tint::None,
            group: None,
            description: Phrase::default(),
            places: Vec::new(),
            note: None,
            ships: match empty {
                true => crate::runtime::Ships::Nothing,
                false => crate::runtime::Ships::View,
            },
            prep: crate::runtime::Prep::Settled,
            door: crate::runtime::Door::Rail,
        }
    }

    #[test]
    fn the_field_keeps_the_programs_whose_names_hold_its_text() {
        let rows = || {
            vec![
                row("chat", "Chat", false),
                row("forge", "Forge", false),
                row("members", "Members", false),
            ]
        };
        let programs = |query| -> Vec<_> {
            matching(rows(), query, Tongue::ENGLISH)
                .into_iter()
                .map(|row| row.program)
                .collect()
        };
        assert_eq!(programs(""), ["chat", "forge", "members"]);
        assert_eq!(programs("  "), ["chat", "forge", "members"]);
        assert_eq!(programs("OR"), ["forge"]);
        assert_eq!(programs("e"), ["forge", "members"]);
        assert!(programs("zz").is_empty());
        let files = || {
            let label = shown_for_test("Files", "파일");
            vec![RailRow {
                label,
                ..row("files", "", false)
            }]
        };
        let korean = Tongue::brought("ko");
        for query in ["file", "파일"] {
            assert_eq!(matching(files(), query, korean).len(), 1, "{query}");
        }
        assert!(matching(files(), "파일", Tongue::ENGLISH).is_empty());
    }

    #[test]
    fn names_the_network_only_when_the_rail_itself_is_empty() {
        let says = |rail: &[RailRow], list| {
            empty_panes_message(rail, list, Tongue::ENGLISH).map(String::from)
        };
        let nothing = Some("This workspace has no program with a screen.".to_owned());
        let (empty, viewless) = (&[][..], [row("chat", "Chat", true)]);
        assert_eq!(says(empty, ProgramList::Read), nothing);
        assert_eq!(
            says(&viewless, ProgramList::Read),
            nothing,
            "a rail of empty-slot rows still has nothing to open"
        );
        let with_a_view = [row("chat", "Chat", true), row("chat", "Chat", false)];
        assert_eq!(says(&with_a_view, ProgramList::Read), None);
        for not_read in [ProgramList::Coming, ProgramList::Unreached] {
            assert_eq!(
                says(empty, not_read),
                None,
                "what the network runs is unknown"
            );
        }
    }
}
