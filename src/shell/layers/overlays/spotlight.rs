//! ⌘K: search the programs, the networks and the things to do, or ask an agent (`spotlight/ask.rs`).
//! The field, the footer and each row are the app's; where the rows stand is the view's that lays
//! Spotlight out (`SpotlightView`), drawn between them.

use super::super::super::ink::*;
use super::super::fields;
use super::{ASK_PLACEHOLDER, CARD_EDGE, DIALOG_EDGE, OverlayLayer, card_edge, dialog_fit, scrim};
use crate::a11y::{Control as _, Named as _};
use crate::render::pointer::{Load, lifts};
use crate::shell::entities::{
    ListFor, Overlay, Picked, Spot, SpotRow, SpotlightLaid as Laid, SpotlightList, SpotlightMode,
    SpotlightShown, actions,
};
use crate::shell::keys;
use ducktape_host::backend::SpotlightFrom;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::render::spotlight::{DrawnRow, SpotlightRows};
use ducktape_host::session::NetworkAction;
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::rc::Rc;

mod ask;
#[cfg(test)]
mod tests;

const FIELD: f32 = design::height::CONTROL as f32 + 2. * design::spacing::MD as f32;
const ROW: f32 = design::height::CONTROL as f32 + 2. * design::spacing::XXS as f32;
const LIST_EDGE: f32 = 6.;
const WIDE: f32 = 600.;
const LIST_TALL: f32 = 380.;
/// The least of a row's width that shows what it is.
const ROW_SHOWS: f32 = 160.;
/// The room what a row sits in keeps beside a title as long as the row.
const META_SHOWS: f32 = 160.;

fn a_row_shows_over_the_footer(card_tall: f32) -> bool {
    card_tall >= 2. * CARD_EDGE + FIELD + 2. * LIST_EDGE + 2. * ROW
}

/// Enter pressed over a list: the picked row runs once the list `on` names is drawn, in Search the
/// first one only where the text typed found it, in a window of its own where `another` asks for one.
pub(super) struct Enter {
    on: ListFor,
    another: bool,
}

impl Enter {
    pub(super) fn waits_for(&self, list: &ListFor) -> bool {
        self.on == *list
    }
}

/// What the rows of one list are drawn by.
struct Rows<'a> {
    chords: &'a [(Words, String)],
    /// They are of more than one network, so each says which it is of.
    names_networks: bool,
}

/// One row: what a screen reader is told of it, and what is seen and pressed.
struct Line {
    said: Stateful<Div>,
    seen: AnyElement,
}

/// Notes the place in `list` of the row it is drawn over, in sight or a scroll away, and scrolls to
/// the `picked` one of a list that just came up.
fn noting(laid: Rc<Laid>, number: u64, picked: bool, list: ScrollHandle) -> impl IntoElement {
    let note = canvas(
        move |bounds, window, _| {
            let from = list.bounds().origin + list.offset();
            let place = Bounds::new(bounds.origin - from, bounds.size);
            laid.places.borrow_mut().insert(number, place);
            if picked && laid.comes_up.take() {
                window.on_next_frame(move |window, _| {
                    if reveal(&laid, number, &list) {
                        window.refresh();
                    }
                });
            }
        },
        |_, _, _, _| {},
    );
    note.absolute().inset_0()
}

/// Whether a person sees what a row drawn at `place` is, or does once the list is scrolled to it:
/// one that shows `shown` of the `reached` it holds from its first line to its last.
fn shows(place: Bounds<Pixels>, shown: Size<Pixels>, reached: Pixels) -> bool {
    let across = place.right().min(shown.width) - place.left().max(px(0.));
    let down = (place.top() >= px(0.)) & (place.bottom() <= reached + px(1.));
    down & (across >= px(ROW_SHOWS))
}

/// Scrolls `list` as little as shows the row, or to its first line for its first row, and says
/// whether it had to.
fn reveal(laid: &Laid, number: u64, list: &ScrollHandle) -> bool {
    let Some(place) = laid.places.borrow().get(&number).copied() else {
        return false;
    };
    let (at, tall) = (list.offset(), list.bounds().size.height);
    let above = match laid.at(number) {
        Some(0) => px(0.),
        _ => place.top(),
    };
    let below = place.bottom() + px(LIST_EDGE);
    let shown = -at.y;
    let to = match (above < shown, below > shown + tall) {
        (true, _) => above,
        (false, true) => below - tall,
        (false, false) => return false,
    };
    list.set_offset(point(at.x, -to));
    true
}

/// The view that lays the list out stopped: whose it was, and the way on.
fn stopped(
    whose: Option<&SpotlightFrom>,
    asks: bool,
    on: impl IntoElement,
    ink: &Ink,
    t: Tongue,
) -> Div {
    let title = match whose {
        Some(from) => t.says(
            format!("{}\u{2019}s Spotlight stopped", from.network),
            format!("{}의 Spotlight가 멈췄습니다", from.network),
        ),
        None => t.says("Spotlight stopped", "Spotlight가 멈췄습니다"),
    };
    let said = match asks {
        true => t.says(
            "It can\u{2019}t show whom you can ask.",
            "물어볼 에이전트를 보여 주지 못하고 있습니다.",
        ),
        false => t.says(
            "It can\u{2019}t show what was found.",
            "찾은 결과를 보여 주지 못하고 있습니다.",
        ),
    };
    div()
        .px(px(design::spacing::BLOCK as f32))
        .py(px(design::spacing::LG as f32))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(design::spacing::XXS as f32))
        .child(
            sans(500, design::type_scale::BODY as f32)
                .text_color(ink.ink)
                .child(status("spotlight/stopped", title)),
        )
        .child(note("spotlight/stopped-why", said, ink.muted))
        .child(div().pt(px(design::spacing::SM as f32)).child(on))
}

fn is_narrower_than_a_pop_out(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < crate::shell::windows::POPOUT_MIN
}

/// A key a hint names: drawn as its cap, said as its name.
#[derive(Clone, Copy)]
enum Cap {
    Enter,
    Escape,
    Tab,
    Secondary,
}

impl Cap {
    fn drawn(self) -> &'static str {
        match self {
            Self::Enter => "↵",
            Self::Escape => "esc",
            Self::Tab => "tab",
            Self::Secondary if cfg!(target_os = "macos") => "⌘",
            Self::Secondary => "ctrl",
        }
    }

    fn said(self) -> &'static str {
        match self {
            Self::Enter => "Enter",
            Self::Escape => "Esc",
            Self::Tab => "Tab",
            Self::Secondary if cfg!(target_os = "macos") => "Command",
            Self::Secondary => "Ctrl",
        }
    }
}

impl OverlayLayer {
    pub(super) fn spotlight(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let t = Tongue::of(cx);
        let input = self.field.clone();
        let state = self.spotlight.read(cx).get().clone();
        let (ask, listed) = {
            let drawn = self.drawn.read(cx).get();
            (drawn.ask.clone(), drawn.spotlight.clone())
        };
        let (asks, offers_ask) = (state.mode == SpotlightMode::Ask, ask.is_some());
        let typed = input.read(cx).focus_handle(cx);
        let view = self.spotlight_view.read(cx);
        let laid = view.laid().cloned();
        let by_the_view = matches!(listed, Some(SpotlightList::ByTheView(_)));
        // where the view stopped, the way on is a button under the field: Tab goes to it
        let tab_switches = offers_ask && !(by_the_view && view.stopped(cx).is_some());
        let picked = match &listed {
            Some(SpotlightList::Filling(row)) => Some((**row).clone()),
            Some(SpotlightList::ByTheView(_)) => laid.as_ref().and_then(|laid| {
                let picked = laid.picked(state.pick)?;
                laid.row(picked).cloned()
            }),
            None => None,
        };
        let headless = (self.drawn.read(cx).get().framing.as_ref())
            .is_some_and(|framing| framing.layout == crate::shell::layouts::DrawnLayout::Headless);
        let opens_another =
            headless & (picked.as_ref()).is_some_and(|row| matches!(row.spot, Spot::Open(_)));
        let mut verbs = vec![(enters(picked.as_ref(), t), vec![Cap::Enter])];
        if opens_another {
            verbs.push((
                t.says("New window", "새 창"),
                vec![Cap::Secondary, Cap::Enter],
            ));
        }
        let lists_any = picked.is_some();
        let network =
            (picked.and_then(|row| row.network)).map(|network| (network.label, network.connected));
        let alone = self.inset(window, cx).alone;
        let narrow = is_narrower_than_a_pop_out(window);
        let name = match asks {
            true => t.says("Agents", "에이전트"),
            false => t.says("Results", "결과"),
        };
        let lists_agents = laid.as_ref().is_some_and(|laid| {
            laid.of == ListFor::Ask { choosing: true } || laid.asks() && !laid.order.is_empty()
        });
        let list = div()
            .id("spotlight-rows")
            .debug_selector(|| "spotlight-rows".into())
            .when(!asks | lists_agents, |list| {
                list.scroller_named(Role::ListBox, name).py(px(LIST_EDGE))
            })
            .when(asks & lists_agents, |list| {
                list.border_t_1().border_color(ink.line)
            })
            .when(!alone | asks, |list| list.max_h(px(LIST_TALL)))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(self.scroll_of(asks))
            .child(self.list(listed, window, cx));
        let ask = ask.filter(|_| asks);
        let field_said = match asks {
            true => ASK_PLACEHOLDER.said(t),
            false => t.says("Search", "검색"),
        };
        let sends_to = ask.as_ref().map(|ask| ask::sends_to(ask, t));
        let role = Role::EditableComboBox;
        let size = design::type_scale::TITLE as f32;
        let field = fields::bare("spotlight", &input, size, role, None)
            .role_named_by_id(role)
            .aria_label(field_said.clone())
            .when_some(sends_to, |field, agent| field.aria_description(agent))
            .aria_value(input.read(cx).value().to_string())
            .aria_expanded(match asks {
                true => state.choosing,
                false => lists_any,
            });
        let native = || fields::inspected(&input, Some(role), Some(field_said.into()), false, cx);
        let field = crate::a11y::inspected(field, native);
        let popped = alone && cfg!(target_os = "macos");
        let focused = typed.is_focused(window);
        let switch = offers_ask
            .then(|| ask::mode_switch(&ink, state.mode, tab_switches, &self.spotlight, &input, t));
        let header = div()
            .h(px(FIELD))
            .flex_shrink_0()
            .px(px(16.))
            .flex()
            .items_center()
            .border_b_1()
            .border_color(match popped && focused {
                true => ink.ring(false),
                false => ink.line,
            })
            .gap(px(12.))
            .when(asks, |header| {
                header.child(
                    sans(400, design::type_scale::BODY as f32)
                        .text_color(ink.muted)
                        .child("\u{2726}"),
                )
            })
            .child(div().flex_1().child(field))
            .when(!narrow, |header| {
                header
                    .children(switch)
                    .child(keycap(&ink, Cap::Escape.drawn()))
            });
        let header = crate::a11y::around_field(header, focused && !popped, ink.ring(false));
        let (answers, foot) = match &ask {
            Some(ask) => (
                Some(self.answers(ask, state.choosing, &ink, t)),
                Some(ask::foot(
                    ask,
                    network,
                    state.choosing,
                    tab_switches,
                    &ink,
                    t,
                )),
            ),
            None => (None, lists_any.then(|| footer(&ink, network, verbs))),
        };
        let spotlight = self.spotlight.clone();
        let (switched, put_away) = (spotlight.clone(), spotlight);
        let other = match state.mode {
            SpotlightMode::Search => SpotlightMode::Ask,
            SpotlightMode::Ask => SpotlightMode::Search,
        };
        let layer = cx.entity().downgrade();
        let (top, tall) = dialog_fit(self.room(window).1, self.inset(window, cx), 490., 84.);
        scrim(
            "spotlight",
            Role::Dialog,
            t.says("Search", "검색"),
            Overlay::Spotlight,
            &self.overlays,
            &self.modal,
            self.inset(window, cx),
            &ink,
            |card| {
                let card = match alone {
                    true => card
                        .relative()
                        .w_full()
                        .max_h(px(crate::shell::windows::SPOTLIGHT_SIZE.1))
                        .self_start()
                        .child(fit_window(
                            self.spotlight_fit.clone(),
                            card_edge(Overlay::Spotlight, true),
                        )),
                    false => card
                        .mt(px(top))
                        .max_h(px(tall))
                        .w(px(WIDE))
                        .max_w_full()
                        .h_auto()
                        .self_start(),
                };
                card.when(tab_switches, |card| {
                    card.key_context(keys::ASKS)
                        .on_action(move |_: &keys::SwitchMode, _, cx| {
                            ask::to_mode(other, &switched, cx)
                        })
                })
                .when(state.choosing, |card| {
                    card.on_action(move |_: &keys::CloseOverlay, _, cx| {
                        put_away.update(cx, |spotlight, cx| spotlight.choose(false, cx))
                    })
                })
                .capture_key_down(move |event: &KeyDownEvent, _, cx| {
                    let secondary = event.keystroke.modifiers.secondary(cx);
                    let does: fn(&mut OverlayLayer, &mut Context<OverlayLayer>) =
                        match (event.keystroke.key.as_str(), secondary) {
                            ("enter", true) if opens_another => |layer, cx| layer.enter(true, cx),
                            ("up", _) => |layer, cx| layer.step(false, cx),
                            ("down", _) => |layer, cx| layer.step(true, cx),
                            _ => return,
                        };
                    cx.stop_propagation();
                    let _ = layer.update(cx, does);
                })
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .child(header)
                        .children(answers)
                        .child(list),
                )
                .children(foot.filter(|_| alone || a_row_shows_over_the_footer(tall)))
                .into_any_element()
            },
        )
    }
}

impl OverlayLayer {
    /// Where the list is scrolled to: Search and Ask each keep their own.
    fn scroll_of(&self, asks: bool) -> &ScrollHandle {
        match asks {
            true => &self.agent_rows,
            false => &self.spotlight_rows,
        }
    }

    /// What the view that lays Spotlight out draws, or the act being filled in.
    fn list(
        &self,
        listed: Option<SpotlightList>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let t = Tongue::of(cx);
        if let Some(SpotlightList::Filling(row)) = listed {
            let rows = Rows {
                chords: &crate::shell::chords(t, cx),
                names_networks: false,
            };
            let Line { said, seen } = self.line(0, *row, true, &rows, window, cx);
            return div().relative().child(said).child(seen).into_any_element();
        }
        let view = self.spotlight_view.read(cx);
        let asks = matches!(&listed, Some(SpotlightList::ByTheView(listed)) if listed.asks());
        if let Some(whose) = view.stopped(cx).filter(|_| listed.is_some()) {
            let whose = whose.cloned();
            let (field, prefs) = (self.field.clone(), self.prefs.clone());
            let (view, own) = (self.spotlight_view.clone(), whose.is_none());
            let on = match own {
                true => t.says("Try again", "다시 시도"),
                false => t.says("Switch to the default Spotlight", "기본 Spotlight로 바꾸기"),
            };
            let goes_on = move |window: &mut Window, cx: &mut App| {
                match own {
                    true => view.read(cx).start_over(cx),
                    false => prefs.update(cx, |prefs, cx| prefs.set_spotlight(None, cx)),
                }
                field.update(cx, |field, cx| field.focus(window, cx));
            };
            let id = "spotlight/goes-on";
            let on = button_in_window(id, on, Kind::Small, goes_on, Press::Ready, &ink);
            return stopped(whose.as_ref(), asks, on, &ink, t).into_any_element();
        }
        let is_laid = view.laid().is_some();
        let tree = view.tree(cx).filter(|_| listed.is_some());
        // until the first list of an opening is laid out its tree is drawn where nobody sees it: a
        // view goes on only once what it drew last was drawn
        let list = div().children(tree.map(AnyView::from));
        match is_laid {
            true => list.w_full().into_any_element(),
            false => (list.absolute().size_0().overflow_hidden()).into_any_element(),
        }
    }

    /// What was found, whom the person can ask, or how it is drawn, moved: the view that lays the
    /// list out is handed it while this window shows the list. Nothing found for a syllable that is
    /// still being written, or for a text typed over since, is no answer yet: what stood before stays
    /// until the next letter finds something, or the syllable is done.
    pub(super) fn list_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let over = self.key;
        let list = self.drawn.read(cx).get().spotlight.clone();
        let Some(SpotlightList::ByTheView(listed)) = list else {
            self.enters = None;
            self.list_waits = false;
            (self.spotlight_view).update(cx, |view, cx| view.hide(over, cx));
            return;
        };
        let inset = self.inset(window, cx);
        let (wide, high) = self.room(window);
        let edges = 2. * card_edge(Overlay::Spotlight, inset.alone);
        let body = match inset.alone {
            true => (wide - edges, high),
            false => {
                let room = wide - inset.left - 2. * DIALOG_EDGE;
                (WIDE.min(room) - edges, LIST_TALL.min(high))
            }
        };
        let layer = cx.entity().downgrade();
        let chords = Rc::new(crate::shell::chords(Tongue::of(cx), cx));
        let draws = move |number: u64, window: &mut Window, cx: &mut App| {
            let layer = layer.upgrade()?;
            let layer = layer.read(cx);
            let laid = layer.spotlight_view.read(cx).laid()?.clone();
            let nth = laid.at(number)?;
            let picked = laid.picked(layer.spotlight.read(cx).get().pick) == Some(number);
            let row = laid.row(number)?.clone();
            let rows = Rows {
                chords: match laid.asks() {
                    true => &[],
                    false => &chords,
                },
                names_networks: laid.names_networks,
            };
            let Line { said, seen } = layer.line(nth, row, picked, &rows, window, cx);
            let list = layer.scroll_of(laid.asks()).clone();
            let note = noting(laid, number, picked, list);
            Some(DrawnRow {
                said: said.child(note).into_any_element(),
                seen,
                picked,
            })
        };
        let shown = SpotlightShown {
            over,
            window: window.window_handle(),
            body,
            rows: SpotlightRows {
                tall: px(ROW),
                draws: Rc::new(draws),
            },
        };
        let is_composing = self.field.read(cx).is_composing();
        let is_behind = listed.of() != self.spotlight.read(cx).get().list_for();
        self.list_waits = self.spotlight_view.update(cx, |view, cx| {
            view.show(shown, cx);
            let is_no_answer = (is_composing | is_behind) & listed.finds_nothing();
            let waits = is_no_answer & view.lists_what_was_found();
            if !waits {
                view.feed(&listed, cx);
            }
            waits
        });
    }

    /// Another list stands, or the view that lays it out stopped.
    pub(super) fn laid_out(&mut self, cx: &mut Context<Self>) {
        if self.spotlight_view.read(cx).stopped(cx).is_some() {
            self.enters = None;
        }
        cx.notify();
    }

    /// An arrow: in Ask the first one down brings the agents up.
    fn step(&mut self, down: bool, cx: &mut Context<Self>) {
        self.enters = None;
        let state = self.spotlight.read(cx).get();
        let (pick, asks) = (state.pick, state.mode == SpotlightMode::Ask);
        if asks & !state.choosing {
            if down {
                (self.spotlight).update(cx, |spotlight, cx| spotlight.choose(true, cx));
            }
            return;
        }
        let Some(laid) = self.spotlight_view.read(cx).laid().cloned() else {
            return;
        };
        if let Some(to) = laid.step(pick, down) {
            reveal(&laid, to, self.scroll_of(laid.asks()));
            (self.spotlight).update(cx, |spotlight, cx| spotlight.pick(Some(to), cx));
        }
    }

    pub(super) fn enter(&mut self, another: bool, cx: &mut Context<Self>) {
        let on = self.spotlight.read(cx).get().list_for();
        self.enters = Some(Enter { on, another });
        cx.notify();
    }

    pub(super) fn lists_what_enter_waits_for(&self, cx: &App) -> bool {
        let laid = self.spotlight_view.read(cx).laid();
        let (Some(enter), Some(laid)) = (&self.enters, laid) else {
            return false;
        };
        let pick = self.spotlight.read(cx).get().pick;
        enter.waits_for(&laid.of) & laid.has_the_row_enter_runs(pick)
    }

    /// Enter's row runs only where the person could see it: the view may have put it out of sight.
    pub(super) fn run_what_is_picked(&mut self, cx: &mut Context<Self>) {
        let Some(enter) = self.enters.take() else {
            return;
        };
        let pick = self.spotlight.read(cx).get().pick;
        let ran = self.spotlight_view.read(cx).laid().and_then(|laid| {
            let number = laid.picked(pick)?;
            let place = laid.places.borrow().get(&number).copied()?;
            let list = self.scroll_of(laid.asks());
            let shown = list.bounds().size;
            let shows = shows(place, shown, shown.height + list.max_offset().y);
            laid.row(number).filter(|_| shows).map(SpotRow::picked)
        });
        let ran = ran.map(|ran| match ran.spot {
            Spot::Open(program) if enter.another => Picked {
                spot: Spot::Another(program),
                ..ran
            },
            _ => ran,
        });
        if ran.is_some() {
            actions::picked(&self.overlays, &self.app, self.key, ran, cx);
        }
    }

    fn line(
        &self,
        nth: usize,
        row: SpotRow,
        picked: bool,
        rows: &Rows<'_>,
        window: &Window,
        cx: &App,
    ) -> Line {
        let ink = Ink::of(ducktape_host::theme::chosen(cx), self.dark(cx));
        let t = Tongue::of(cx);
        let typed = self.field.read(cx).focus_handle(cx);
        let narrow = is_narrower_than_a_pop_out(window);
        let (overlays, app, key) = (self.overlays.clone(), self.app.clone(), self.key);
        let ran = row.picked();
        let carried = address(&ran, &self.app.session.read(cx).get().chain);
        let name = row.title.to_string();
        let held = row.held;
        let chord = (rows.chords.iter())
            .find(|(name, _)| *name == row.title)
            .map(|(_, chord)| chord.clone());
        let lead = match lead(&row.spot) {
            Some(icon) => {
                let icon = gpui_kit::component::Icon::new(icon);
                icon.size(px(design::height::ICON as f32))
                    .into_any_element()
            }
            None => ask::letter(&name).into_any_element(),
        };
        let named = (row.network.as_ref())
            .filter(|_| rows.names_networks)
            .map(|network| Words::as_is(network.label.clone()));
        let has_meta = !narrow & !row.meta.is_empty();
        let held_open = t.says("Open window", "열린 창");
        let about = [
            Some(row.kind.of(t).clone()),
            Some(row.meta.clone()),
            held.then(|| held_open.clone()),
            named.clone(),
            (row.network.as_ref())
                .filter(|network| !network.connected)
                .map(|_| t.says("not connected", "연결되지 않음")),
        ];
        let about = about.into_iter().flatten().filter(|said| !said.is_empty());
        let about = Words::joined(about, ", ");
        let runs = move |cx: &mut App| {
            actions::picked(&overlays, &app, key, Some(ran.clone()), cx);
        };
        let pressed = runs.clone();
        let said = div()
            .id(SharedString::from(format!("spotlight/{nth}")))
            .absolute()
            .inset_0()
            .control(Role::ListBoxOption, row.title.clone())
            .aria_description(about)
            .aria_selected(picked)
            .when(picked, |row| row.aria_active_descendant_of(&typed))
            .when_some(chord.clone(), |row, chord| row.aria_keyshortcuts(chord))
            .on_a11y_action(AccessibleAction::Click, move |_, _, cx| pressed(cx));
        let line = sans(400, design::type_scale::BODY as f32)
            .id(("spotlight/seen", nth))
            .debug_selector(|| "spotlight-row".into())
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(px(design::spacing::LG as f32))
            .mx(px(design::spacing::XXS as f32))
            .px(px((design::spacing::BLOCK - design::spacing::XXS) as f32))
            .h(px(ROW))
            .cursor_pointer()
            .when(picked, |row| row.bg(ink.raised))
            .on_click(move |_, _, cx| runs(cx))
            .child(
                div()
                    .flex_none()
                    .size(px(design::height::HIT as f32))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(if picked { ink.bg } else { ink.raised })
                    .text_color(ink.ink)
                    .child(lead),
            )
            .child(
                sans(
                    if picked { 500 } else { 400 },
                    design::type_scale::BODY as f32,
                )
                .min_w_0()
                .truncate()
                .text_color(ink.ink)
                .child(row.title),
            )
            .child(
                sans(400, design::type_scale::SECONDARY as f32)
                    .debug_selector(|| "spotlight-meta".into())
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(ink.muted)
                    .when(has_meta, |meta| meta.min_w(px(META_SHOWS)).child(row.meta)),
            )
            .when(held, |line| {
                line.child(
                    sans(500, 11.)
                        .flex_none()
                        .px(px(6.))
                        .border_1()
                        .border_color(ink.line)
                        .text_color(ink.muted)
                        .child(held_open),
                )
            })
            .when_some(chord.filter(|_| !narrow), |line, chord| {
                line.child(keycap(&ink, chord))
            })
            .children(named.map(|network| chip(&ink, network)))
            .when(!narrow, |line| {
                line.child(
                    sans(400, design::type_scale::CAPTION as f32)
                        .flex_none()
                        .text_color(ink.muted)
                        .child(row.kind.of(t).clone()),
                )
            });
        let seen = match carried {
            Some(address) => lifts(
                ("spotlight/carried", nth),
                Load::Address(address.into()),
                name,
                line,
            ),
            None => line.into_any_element(),
        };
        Line { said, seen }
    }
}

fn fit_window(asked: std::rc::Rc<std::cell::Cell<Option<Pixels>>>, edge: f32) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let tall = (bounds.size.height + px(2. * edge)) * window.zoom();
            if asked.get() == Some(tall) {
                return;
            }
            asked.set(Some(tall));
            window.on_next_frame(move |window, cx| {
                let at = window.bounds();
                let to = Bounds::new(at.origin, size(at.size.width, tall));
                if let Err(error) = crate::shell::windows::set_bounds(window, to, cx) {
                    tracing::warn!(target: "ducktape::app", reason = "set_bounds_failed", %error, "Spotlight kept its height");
                }
            });
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

fn keycap(ink: &Ink, label: impl Into<SharedString>) -> Div {
    crate::a11y::said_otherwise(mono(400, design::type_scale::CAPTION as f32))
        .flex_none()
        .h(px(design::height::AVATAR as f32))
        .min_w(px(design::height::AVATAR as f32))
        .px(px(design::spacing::XS as f32))
        .flex()
        .items_center()
        .justify_center()
        .border_1()
        .border_color(ink.strong)
        .bg(ink.surface)
        .text_color(ink.muted)
        .child(label.into())
}

fn footer(ink: &Ink, network: Option<(String, bool)>, verbs: Vec<(Words, Vec<Cap>)>) -> Div {
    let mut does = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(design::spacing::LG as f32));
    for (nth, (verb, keys)) in verbs.into_iter().enumerate() {
        if nth > 0 {
            does = does.child(
                div()
                    .w(px(1.))
                    .h(px(design::height::ICON as f32))
                    .bg(ink.strong),
            );
        }
        let caps: Vec<&str> = keys.iter().copied().map(Cap::said).collect();
        let said = Words::as_is(format!("{verb}: {}", caps.join(" ")));
        does = does.child(
            crate::a11y::read_as(div().id(("spotlight/verb", nth)), said)
                .flex()
                .items_center()
                .gap(px(design::spacing::XXS as f32))
                .child(
                    sans(500, design::type_scale::SECONDARY as f32)
                        .mr(px(design::spacing::XXS as f32))
                        .text_color(ink.ink)
                        .child(verb),
                )
                .children(keys.into_iter().map(|key| keycap(ink, key.drawn()))),
        );
    }
    sans(400, design::type_scale::CAPTION as f32)
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(design::spacing::LG as f32))
        .h(px(ROW))
        .px(px(design::spacing::BLOCK as f32))
        .border_t_1()
        .border_color(ink.line)
        .bg(ink.surface)
        .text_color(ink.muted)
        .child(connection(ink, network))
        .child(does)
}

fn connection(ink: &Ink, network: Option<(String, bool)>) -> Div {
    let named = div()
        .flex()
        .min_w_0()
        .items_center()
        .gap(px(design::spacing::XS as f32));
    let Some((label, connected)) = network else {
        return named;
    };
    let dot = match connected {
        true => ink.ok,
        false => ink.danger,
    };
    crate::a11y::said_otherwise(named)
        .child(
            div()
                .flex_none()
                .size(px(design::spacing::SM as f32))
                .rounded_full()
                .bg(dot),
        )
        .child(div().min_w_0().truncate().child(label))
}

fn chip(ink: &Ink, label: Words) -> Div {
    sans(400, design::type_scale::CAPTION as f32)
        .flex_none()
        .h(px(design::height::AVATAR as f32))
        .px(px(design::spacing::XS as f32))
        .flex()
        .items_center()
        .border_1()
        .border_color(ink.line)
        .bg(ink.bg)
        .text_color(ink.muted)
        .child(label)
}

/// What a row opens, where a person can carry it to a place on the desk as well.
fn address(picked: &Picked, here: &str) -> Option<String> {
    match &picked.spot {
        Spot::Link(link) => Some(link.clone()),
        Spot::Open(program) => {
            ducklink::mint(picked.chain.as_deref().unwrap_or(here), program, &[])
        }
        _ => None,
    }
}

/// What Enter does to the row picked: an act of a view says it in the act's own word.
fn enters(picked: Option<&SpotRow>, t: Tongue) -> Words {
    let switches = t.says("Switch", "전환");
    match picked.map(|row| (&row.spot, row.held)) {
        Some((Spot::Act(act), _)) => Words::as_is(act.name.clone()),
        Some((Spot::Network(NetworkAction::Switch(_)), _) | (_, true)) => switches,
        Some(_) | None => t.says("Open", "열기"),
    }
}

/// The icon in front of a row; none for an agent, whose letter stands there.
fn lead(spot: &Spot) -> Option<IconName> {
    use crate::backend::Appearance;
    let icon = match spot {
        Spot::Agent(_) => return None,
        Spot::Open(_) | Spot::Another(_) => IconName::WindowRestore,
        Spot::Network(NetworkAction::Add) => IconName::Plus,
        Spot::Network(NetworkAction::Manage) => IconName::Settings,
        Spot::Network(_) => IconName::Globe,
        Spot::Link(_) => IconName::FileText,
        Spot::Act(_) => IconName::PanelLeft,
        Spot::Settings | Spot::Page(_) => IconName::Settings,
        Spot::RecoveryWords => IconName::KeyRound,
        Spot::Notifications => IconName::Bell,
        Spot::Alone(false) => IconName::Maximize,
        Spot::Alone(true) => IconName::Minimize,
        Spot::Side(_) | Spot::KeepOnTop(_) => IconName::PanelLeft,
        Spot::Help => IconName::Info,
        Spot::Account | Spot::CreateAccount => IconName::User,
        Spot::Lock => IconName::EyeOff,
        Spot::Appearance(Appearance::Light) => IconName::Sun,
        Spot::Appearance(Appearance::Dark) => IconName::Moon,
        Spot::Appearance(Appearance::System) => IconName::Palette,
    };
    Some(icon)
}
