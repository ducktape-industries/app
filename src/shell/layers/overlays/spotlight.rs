//! ⌘K: search the programs, the networks and the things to do.

use super::super::super::ink::*;
use super::super::fields;
use super::{ASK_PLACEHOLDER, CARD_EDGE, OverlayLayer, card_edge, dialog_fit, scrim};
use crate::a11y::{Control as _, Named as _};
use crate::render::pointer::{Load, lifts};
use crate::shell::entities::{Overlay, Picked, Spot, SpotlightMode, SpotlightState, actions};
use crate::shell::keys;
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::assets::IconName;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

mod ask;

pub(super) use ask::AgentRows;
use ask::AskKeys;

const FIELD: f32 = design::height::CONTROL as f32 + 2. * design::spacing::MD as f32;
const ROW: f32 = design::height::CONTROL as f32 + 2. * design::spacing::XXS as f32;
const LIST_EDGE: f32 = 6.;

fn a_row_shows_over_the_footer(card_tall: f32) -> bool {
    card_tall >= 2. * CARD_EDGE + FIELD + 2. * LIST_EDGE + 2. * ROW
}

/// What stands where no row does: that what people wrote is still being searched, or that nothing was found.
fn none_listed(state: &SpotlightState, ink: &Ink, t: Tongue) -> Div {
    let query = state.query.trim();
    let searching = state.awaits_bodies();
    let missed = !searching & state.missed_bodies();
    let said = match searching {
        true => t.says(
            "Searching messages and pages",
            "메시지와 페이지에서 찾는 중",
        ),
        false => t.says(
            format!("Nothing matches \u{201c}{query}\u{201d}"),
            format!("\u{201c}{query}\u{201d}와(과) 맞는 항목이 없습니다"),
        ),
    };
    let line = div()
        .flex()
        .items_center()
        .gap(px(design::spacing::SM as f32))
        .child(status("spotlight/none", said))
        .when(searching, |line| {
            line.child(spinner("spotlight/searching", ink.muted))
        });
    let missed = missed.then(|| {
        let missed = t.says(
            "Some messages or pages could not be searched.",
            "검색하지 못한 메시지나 페이지가 있습니다.",
        );
        note("spotlight/unsearched", missed, ink.muted)
    });
    sans(400, design::type_scale::BODY as f32)
        .px(px(design::spacing::BLOCK as f32))
        .py(px(design::spacing::LG as f32))
        .flex()
        .flex_col()
        .gap(px(design::spacing::XXS as f32))
        .text_color(ink.muted)
        .child(line)
        .children(missed)
}

fn is_narrower_than_a_pop_out(window: &Window) -> bool {
    f32::from(window.viewport_size().width) < crate::shell::windows::POPOUT_MIN
}

/// A key a hint names: drawn as its cap, said as its name.
#[derive(Clone, Copy)]
pub(in crate::shell) enum Cap {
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

    pub(in crate::shell) fn said(self) -> &'static str {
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
        let ask = self.drawn.read(cx).get().ask.clone();
        let (asks, offers_ask) = (state.mode == SpotlightMode::Ask, ask.is_some());
        let rows = self.rows(cx);
        let count = rows.len();
        let pick = self
            .spotlight
            .read(cx)
            .get()
            .pick
            .min(count.saturating_sub(1));
        let headless = (self.drawn.read(cx).get().framing.as_ref())
            .is_some_and(|framing| framing.layout == crate::backend::Layout::Headless);
        let another = rows
            .get(pick)
            .and_then(|row| match row.spot {
                Spot::Open(program) => Some(Picked {
                    spot: Spot::Another(program),
                    ..row.picked()
                }),
                _ => None,
            })
            .filter(|_| headless);
        let switches = rows.get(pick).is_some_and(|row| {
            let switches_network = matches!(
                row.spot,
                Spot::Network(ducktape_host::session::NetworkAction::Switch(_))
            );
            row.held || switches_network
        });
        let opens = match switches {
            true => t.says("Switch", "전환"),
            false => t.says("Open", "열기"),
        };
        let mut verbs = vec![(opens, vec![Cap::Enter])];
        if another.is_some() {
            verbs.push((
                t.says("New window", "새 창"),
                vec![Cap::Secondary, Cap::Enter],
            ));
        }
        let network = (rows.get(pick))
            .and_then(|row| row.network.as_ref())
            .map(|network| (network.label.clone(), network.connected));
        let (runner, entities, key) = (self.overlays.clone(), self.app.clone(), self.key);
        let alone = self.inset(window, cx).alone;
        let narrow = is_narrower_than_a_pop_out(window);
        let mut list = div()
            .id("spotlight-rows")
            .debug_selector(|| "spotlight-rows".into())
            .scroller_named(Role::ListBox, t.says("Results", "결과"))
            .when(!alone, |list| list.max_h(px(380.)))
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.spotlight_rows)
            .py(px(LIST_EDGE));
        let typed = input.read(cx).focus_handle(cx);
        let mut children = 0;
        let mut at = Vec::with_capacity(count);
        let chords = crate::shell::chords(t);
        let mut section = None;
        for (nth, row) in rows.into_iter().enumerate() {
            if row.section != section {
                section = row.section;
                if let Some(head) = section {
                    children += 1;
                    list = list.child(
                        sans(500, design::type_scale::CAPTION as f32)
                            .text_color(ink.muted)
                            .px(px(design::spacing::BLOCK as f32))
                            .pt(px(design::spacing::SM as f32))
                            .pb(px(design::spacing::XXS as f32))
                            .child(words(("spotlight/section", nth), head.said(t))),
                    );
                }
            }
            let (overlays, app, key) = (self.overlays.clone(), self.app.clone(), self.key);
            let ran = row.picked();
            let carried = address(&ran, &self.app.session.read(cx).get().chain);
            let name = row.title.to_string();
            let held = row.held;
            let picked = nth == pick;
            let chord = chords
                .iter()
                .find(|(name, _)| *name == row.title)
                .map(|(_, chord)| chord.clone());
            let icon = lead(&row.spot);
            let held_open = t.says("Open window", "열린 창");
            let about = [
                Some(row.kind.of(t).clone()),
                Some(row.meta.clone()),
                held.then(|| held_open.clone()),
                row.network
                    .as_ref()
                    .map(|network| Words::as_is(network.label.clone())),
                (row.network.as_ref())
                    .filter(|network| !network.connected)
                    .map(|_| t.says("not connected", "연결되지 않음")),
            ];
            let about = about.into_iter().flatten().filter(|said| !said.is_empty());
            let about = Words::joined(about, ", ");
            at.push(if nth == 0 { 0 } else { children });
            children += 1;
            let line = sans(400, design::type_scale::BODY as f32)
                .id(SharedString::from(format!("spotlight/{nth}")))
                .control(Role::ListBoxOption, row.title.clone())
                .aria_description(about)
                .aria_selected(picked)
                .when(picked, |row| row.aria_active_descendant_of(&typed))
                .when_some(chord.clone(), |row, chord| row.aria_keyshortcuts(chord))
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(px(design::spacing::LG as f32))
                .mx(px(design::spacing::XXS as f32))
                .px(px((design::spacing::BLOCK - design::spacing::XXS) as f32))
                .h(px(ROW))
                .cursor_pointer()
                .when(picked, |row| row.bg(ink.raised))
                .on_click(move |_, _, cx| {
                    actions::picked(&overlays, &app, key, Some(ran.clone()), cx)
                })
                .child(
                    div()
                        .flex_none()
                        .size(px(design::height::HIT as f32))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if picked { ink.bg } else { ink.raised })
                        .text_color(ink.ink)
                        .child(
                            gpui_kit::component::Icon::new(icon)
                                .size(px(design::height::ICON as f32)),
                        ),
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
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.muted)
                        .when(!narrow, |meta| meta.child(row.meta)),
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
                .when_some(row.network, |line, network| {
                    line.child(chip(&ink, Words::as_is(network.label)))
                })
                .when(!narrow, |line| {
                    line.child(
                        sans(400, design::type_scale::CAPTION as f32)
                            .flex_none()
                            .text_color(ink.muted)
                            .child(row.kind.of(t).clone()),
                    )
                });
            list = list.child(match carried {
                Some(address) => lifts(
                    ("spotlight/carried", nth),
                    Load::Address(address.into()),
                    name,
                    line,
                ),
                None => line.into_any_element(),
            });
        }
        if count == 0 {
            list = list.child(none_listed(&state, &ink, t));
        }
        let ask = ask.filter(|_| asks);
        let field_said = match asks {
            true => ASK_PLACEHOLDER.said(t),
            false => t.says("Search", "검색"),
        };
        let sends_to = ask.as_ref().map(|ask| ask::sends_to(ask, t));
        let field = fields::bare("spotlight", &input, design::type_scale::TITLE as f32, false)
            .role_named_by_id(Role::EditableComboBox)
            .aria_label(field_said.clone())
            .when_some(sends_to, |field, agent| field.aria_description(agent))
            .aria_value(input.read(cx).value().to_string())
            .aria_expanded(match asks {
                true => state.menu.is_some(),
                false => count > 0,
            });
        let native = || {
            fields::inspected(
                &input,
                Some(Role::EditableComboBox),
                Some(field_said.into()),
                false,
                cx,
            )
        };
        let field = crate::a11y::inspected(field, native);
        let popped = alone && cfg!(target_os = "macos");
        let focused = typed.is_focused(window);
        let switch =
            offers_ask.then(|| ask::mode_switch(&ink, state.mode, &self.spotlight, &input, t));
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
        let ask_keys = AskKeys {
            asks,
            menu: state.menu,
            rows: ask.as_ref().map_or(0, |ask| ask.menu().len()),
            start: ask.as_ref().map_or(0, |ask| ask.menu_start()),
        };
        let (body, foot) = match &ask {
            Some(ask) => {
                let (body, foot) = self.ask_parts(ask, &state, &ink, &typed, t);
                (body, Some(foot))
            }
            None => (
                list.into_any_element(),
                (count > 0).then(|| footer(&ink, network, verbs)),
            ),
        };
        let spotlight = self.spotlight.clone();
        let (switched, unlisted) = (spotlight.clone(), spotlight.clone());
        let other = match state.mode {
            SpotlightMode::Search => SpotlightMode::Ask,
            SpotlightMode::Ask => SpotlightMode::Search,
        };
        let lists_agents = state.menu.is_some();
        let scroll = self.spotlight_rows.clone();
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
                        .w(px(600.))
                        .max_w_full()
                        .h_auto()
                        .self_start(),
                };
                card.when(offers_ask, |card| {
                    card.key_context(keys::ASKS)
                        .on_action(move |_: &keys::SwitchMode, _, cx| {
                            ask::to_mode(other, &switched, cx)
                        })
                })
                .when(lists_agents, |card| {
                    card.on_action(move |_: &keys::CloseOverlay, _, cx| {
                        unlisted.update(cx, |spotlight, cx| spotlight.hide_menu(cx))
                    })
                })
                .capture_key_down(move |event: &KeyDownEvent, _, cx| {
                    if ask_keys.took(event, &spotlight, cx) {
                        return;
                    }
                    let secondary = event.keystroke.modifiers.secondary(cx);
                    let down = match (event.keystroke.key.as_str(), secondary) {
                        ("enter", true) => match another.clone() {
                            Some(spot) => {
                                cx.stop_propagation();
                                return actions::picked(&runner, &entities, key, Some(spot), cx);
                            }
                            None => return,
                        },
                        ("up", _) => false,
                        ("down", _) => true,
                        _ => return,
                    };
                    let to = match down {
                        false => pick.saturating_sub(1),
                        true => (pick + 1).min(count.saturating_sub(1)),
                    };
                    if let Some(child) = at.get(to) {
                        scroll.scroll_to_item(*child);
                    }
                    cx.stop_propagation();
                    spotlight.update(cx, |spotlight, cx| spotlight.move_pick(down, count, cx));
                })
                .child(div().flex().flex_col().min_h_0().child(header).child(body))
                .children(foot.filter(|_| alone || a_row_shows_over_the_footer(tall)))
                .into_any_element()
            },
        )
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

fn lead(spot: &Spot) -> IconName {
    use crate::backend::Appearance;
    match spot {
        Spot::Open(_) | Spot::Another(_) => IconName::WindowRestore,
        Spot::Network(ducktape_host::session::NetworkAction::Add) => IconName::Plus,
        Spot::Network(ducktape_host::session::NetworkAction::Manage) => IconName::Settings,
        Spot::Network(_) => IconName::Globe,
        Spot::Link(_) => IconName::FileText,
        Spot::Act(_) => IconName::PanelLeft,
        Spot::Settings => IconName::Settings,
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
    }
}
