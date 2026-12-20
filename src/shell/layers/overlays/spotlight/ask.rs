//! Spotlight's Ask: the Search | Ask switch, the agent chip under the field, its menu of the
//! agents that answer you network by network, and where the ask stands.

use super::super::super::super::ink::*;
use super::{OverlayLayer, footer};
use crate::a11y::Control as _;
use crate::shell::entities::{
    AgentRow, AskDrawn, Asking, Spotlight, SpotlightMode, SpotlightState,
};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The keys Spotlight takes before Search's own: Tab switches the mode, and in Ask the arrows
/// walk the chip's menu and Escape closes it.
#[derive(Clone, Copy)]
pub(super) struct AskKeys {
    pub(super) asks: bool,
    pub(super) menu: Option<usize>,
    pub(super) rows: usize,
    pub(super) start: usize,
}

impl AskKeys {
    pub(super) fn took(
        &self,
        event: &KeyDownEvent,
        spotlight: &Entity<Spotlight>,
        cx: &mut App,
    ) -> bool {
        let modifiers = &event.keystroke.modifiers;
        let plain = !modifiers.shift & !modifiers.secondary(cx) & !modifiers.alt;
        let key = event.keystroke.key.clone();
        let took = match key.as_str() {
            "tab" => plain,
            "escape" => self.menu.is_some(),
            "up" | "down" => self.asks,
            _ => false,
        };
        if !took {
            return false;
        }
        cx.stop_propagation();
        let (menu, rows, start) = (self.menu, self.rows, self.start);
        spotlight.update(cx, |spotlight, cx| match (key.as_str(), menu) {
            ("tab", _) => spotlight.switch_mode(cx),
            ("escape", _) => spotlight.hide_menu(cx),
            ("down", None) => spotlight.show_menu(start, cx),
            (_, Some(_)) => spotlight.move_menu(key == "down", rows, cx),
            (_, None) => {}
        });
        true
    }
}

/// Picks `row`'s agent: asks go to it, and the chip moves to its network.
fn choose(row: &AgentRow, spotlight: &Entity<Spotlight>, cx: &mut App) {
    let (chain, agent) = (row.chain.clone(), row.agent.agent);
    spotlight.update(cx, |spotlight, cx| spotlight.chose_agent(chain, agent, cx));
}

/// The Search | Ask switch beside the field.
pub(super) fn mode_switch(
    ink: &Ink,
    mode: SpotlightMode,
    spotlight: &Entity<Spotlight>,
    input: &Entity<InputState>,
    t: ducktape_host::locale::Tongue,
) -> Div {
    let side = |id: &'static str, name: &'static str, to: SpotlightMode| {
        let on = mode == to;
        let (spotlight, input) = (spotlight.clone(), input.clone());
        sans(
            if on { 500 } else { 400 },
            design::type_scale::SECONDARY as f32,
        )
        .id(id)
        .control(Role::Button, name)
        .aria_toggled(on.into())
        .h_full()
        .px(px(design::spacing::MD as f32))
        .flex()
        .items_center()
        .cursor_pointer()
        .when(on, |side| side.bg(ink.raised).text_color(ink.ink))
        .when(!on, |side| side.text_color(ink.muted))
        .child(name)
        .on_click(move |_, window, cx| {
            spotlight.update(cx, |spotlight, cx| spotlight.set_mode(to, cx));
            input.update(cx, |field, cx| field.focus(window, cx));
        })
    };
    div()
        .flex_none()
        .h(px(design::height::AVATAR as f32))
        .flex()
        .border_1()
        .border_color(ink.line)
        .child(side(
            "spotlight/search-mode",
            t.says("Search", "검색"),
            SpotlightMode::Search,
        ))
        .child(side(
            "spotlight/ask-mode",
            t.says("Ask", "묻기"),
            SpotlightMode::Ask,
        ))
}

impl OverlayLayer {
    /// What Ask draws under the field, and its footer.
    pub(super) fn ask_parts(
        &self,
        ask: &AskDrawn,
        state: &SpotlightState,
        ink: &Ink,
        t: ducktape_host::locale::Tongue,
    ) -> (AnyElement, Div) {
        let rows = ask.menu();
        let mut body = div().flex().flex_col().min_h_0().child(
            div()
                .flex()
                .px(px(design::spacing::BLOCK as f32))
                .py(px(design::spacing::SM as f32))
                .child(chip(ink, ask, state.menu, &self.spotlight, &self.field, t)),
        );
        body = body.children(standing(ink, &state.asking, t));
        let (network, verbs) = match state.menu {
            Some(at) => {
                body = body.child(menu(ink, ask, &rows, at, &self.spotlight, t));
                let network = rows.get(at).map(|row| {
                    let on = ask
                        .networks
                        .iter()
                        .find(|network| network.chain == row.chain);
                    (
                        row.network.clone(),
                        on.is_some_and(|network| network.connected),
                    )
                });
                (
                    network,
                    vec![
                        (t.says("Choose", "고르기"), vec!["↵"]),
                        (t.says("Close", "닫기"), vec!["esc"]),
                    ],
                )
            }
            None => {
                let network = ask.network();
                let network = network.map(|network| (network.label.clone(), network.connected));
                let sends = match ask.agent() {
                    Some(_) => t.says("Ask", "묻기"),
                    None => t.says("Choose agent", "에이전트 선택"),
                };
                (
                    network,
                    vec![(sends, vec!["↵"]), (t.says("Search", "검색"), vec!["tab"])],
                )
            }
        };
        (body.into_any_element(), footer(ink, network, verbs))
    }

    /// ↵ in Ask: picks the menu's agent while it is open, sends to the chip's agent, or opens
    /// the menu when the chip's network has none.
    pub(in crate::shell::layers::overlays) fn submit_ask(
        &mut self,
        state: &SpotlightState,
        cx: &mut Context<Self>,
    ) {
        let Some(ask) = self.drawn.read(cx).get().ask.clone() else {
            return;
        };
        let sending = matches!(state.asking, Asking::Sending { .. });
        if sending {
            return;
        }
        if let Some(at) = state.menu {
            let rows = ask.menu();
            if let Some(row) = rows.get(at) {
                choose(row, &self.spotlight, cx);
            }
            return;
        }
        match ask.agent() {
            Some((chain, agent)) => {
                let text = state.query.clone();
                (self.app.windows.clone())
                    .update(cx, |windows, cx| windows.ask(chain, agent, text, cx));
            }
            None => {
                let start = ask.menu_start();
                let spotlight = self.spotlight.clone();
                spotlight.update(cx, |spotlight, cx| spotlight.show_menu(start, cx));
            }
        }
    }
}

fn chip(
    ink: &Ink,
    ask: &AskDrawn,
    menu: Option<usize>,
    spotlight: &Entity<Spotlight>,
    input: &Entity<InputState>,
    t: ducktape_host::locale::Tongue,
) -> Stateful<Div> {
    let words = ask.chip(t);
    let start = ask.menu_start();
    let open = menu.is_some();
    let (spotlight, input) = (spotlight.clone(), input.clone());
    sans(500, design::type_scale::SECONDARY as f32)
        .id("spotlight/agent")
        .control(
            Role::Button,
            SharedString::from(t.says(format!("Agent: {words}"), format!("에이전트: {words}"))),
        )
        .aria_expanded(open)
        .flex()
        .items_center()
        .gap(px(design::spacing::XS as f32))
        .h(px(design::height::CONTROL as f32))
        .px(px(design::spacing::MD as f32))
        .bg(ink.raised)
        .text_color(ink.ink)
        .cursor_pointer()
        .child("\u{2726}")
        .child(words)
        .child(
            sans(400, design::type_scale::CAPTION as f32)
                .text_color(ink.muted)
                .child("\u{25be}"),
        )
        .on_click(move |_, window, cx| {
            spotlight.update(cx, |spotlight, cx| match open {
                true => spotlight.hide_menu(cx),
                false => spotlight.show_menu(start, cx),
            });
            input.update(cx, |field, cx| field.focus(window, cx));
        })
}

fn standing(ink: &Ink, asking: &Asking, t: ducktape_host::locale::Tongue) -> Option<Div> {
    let (said, tone) = match asking {
        Asking::Typing => return None,
        Asking::Sending { .. } => (t.says("Sending\u{2026}", "보내는 중\u{2026}").to_owned(), ink.muted),
        Asking::Refused(said) => (
            t.says(format!("Not sent: {said}"), format!("보내지 못했습니다: {said}")),
            ink.danger,
        ),
        Asking::Unknown { said, .. } => (
            t.says(
                format!(
                    "No answer came back ({said}). \u{21b5} sends it again as the same message, \
                     so it is never posted twice."
                ),
                format!(
                    "응답이 돌아오지 않았습니다({said}). \u{21b5}를 누르면 같은 메시지로 다시 보내므로 두 번 올라가지 않습니다."
                ),
            ),
            ink.danger,
        ),
    };
    Some(
        sans(400, design::type_scale::CAPTION as f32)
            .px(px(design::spacing::BLOCK as f32))
            .pb(px(design::spacing::SM as f32))
            .text_color(tone)
            .child(said),
    )
}

fn no_agents(ask: &AskDrawn, t: ducktape_host::locale::Tongue) -> String {
    let Some(network) = ask.network() else {
        return t
            .says("No network is connected.", "연결된 네트워크가 없습니다.")
            .into();
    };
    match &network.agents {
        None => t
            .says(
                "Reading the agents that answer you\u{2026}",
                "나에게 답하는 에이전트를 읽는 중\u{2026}",
            )
            .into(),
        Some(Err(why)) => t.says(
            format!("The agents that answer you could not be read: {why}"),
            format!("나에게 답하는 에이전트를 읽지 못했습니다: {why}"),
        ),
        Some(Ok(_)) => t
            .says(
                "No agent answers you yet.",
                "아직 나에게 답하는 에이전트가 없습니다.",
            )
            .into(),
    }
}

fn menu(
    ink: &Ink,
    ask: &AskDrawn,
    rows: &[AgentRow],
    at: usize,
    spotlight: &Entity<Spotlight>,
    t: ducktape_host::locale::Tongue,
) -> Stateful<Div> {
    let mut list = div()
        .id("spotlight/agents")
        .control(Role::ListBox, t.says("Agents", "에이전트"))
        .border_t_1()
        .border_color(ink.line)
        .py(px(6.))
        .max_h(px(380.))
        .min_h_0()
        .overflow_y_scroll();
    if rows.is_empty() {
        return list.child(
            sans(400, design::type_scale::BODY as f32)
                .px(px(design::spacing::BLOCK as f32))
                .py(px(design::spacing::LG as f32))
                .text_color(ink.muted)
                .child(no_agents(ask, t)),
        );
    }
    let mut network: Option<&str> = None;
    for (nth, row) in rows.iter().enumerate() {
        let starts_a_network = network != Some(row.network.as_str());
        if starts_a_network {
            network = Some(row.network.as_str());
            list = list.child(
                sans(500, design::type_scale::CAPTION as f32)
                    .text_color(ink.muted)
                    .px(px(design::spacing::BLOCK as f32))
                    .pt(px(design::spacing::SM as f32))
                    .pb(px(design::spacing::XXS as f32))
                    .child(row.network.clone()),
            );
        }
        let picked = nth == at;
        let (spotlight, chosen) = (spotlight.clone(), row.clone());
        let letter: String = (row.agent.name.chars().next())
            .map(|first| first.to_uppercase().collect())
            .unwrap_or_default();
        let id = format!("spotlight/agent/{}/{}", row.chain, row.agent.agent);
        list = list.child(
            sans(400, design::type_scale::BODY as f32)
                .id(SharedString::from(id))
                .control(
                    Role::ListBoxOption,
                    SharedString::from(row.agent.name.clone()),
                )
                .aria_selected(picked)
                .when(picked, |row| row.aria_active_descendant())
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap(px(design::spacing::LG as f32))
                .mx(px(design::spacing::XXS as f32))
                .px(px((design::spacing::BLOCK - design::spacing::XXS) as f32))
                .h(px(
                    design::height::CONTROL as f32 + 2. * design::spacing::XXS as f32
                ))
                .cursor_pointer()
                .when(picked, |row| row.bg(ink.raised))
                .on_click(move |_, _, cx| choose(&chosen, &spotlight, cx))
                .child(
                    div()
                        .flex_none()
                        .size(px(design::height::HIT as f32))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if picked { ink.bg } else { ink.raised })
                        .text_color(ink.ink)
                        .child(letter),
                )
                .child(
                    sans(
                        if picked { 500 } else { 400 },
                        design::type_scale::BODY as f32,
                    )
                    .min_w_0()
                    .truncate()
                    .text_color(ink.ink)
                    .child(row.agent.name.clone()),
                )
                .child(
                    sans(400, design::type_scale::SECONDARY as f32)
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(ink.muted)
                        .when(row.chosen, |caption| {
                            caption.child(t.says("Ask sends here", "여기로 보냄"))
                        }),
                )
                .child(
                    sans(400, design::type_scale::CAPTION as f32)
                        .flex_none()
                        .text_color(ink.muted)
                        .child(t.says("Agent", "에이전트")),
                ),
        );
    }
    list
}
