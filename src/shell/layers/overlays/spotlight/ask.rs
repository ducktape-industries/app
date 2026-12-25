//! Spotlight's Ask: the Search | Ask switch, the agent chip under the field, its menu of the
//! agents that answer you network by network, and where the ask stands.

use super::super::super::super::ink::*;
use super::{Cap, OverlayLayer, footer};
use crate::a11y::{Control as _, Named as _};
use crate::shell::entities::{
    AgentRow, AskDrawn, Asking, Spotlight, SpotlightMode, SpotlightState,
};
use ducktape_host::locale::{Tongue, Words};
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// The arrows Ask takes before Search's own rows: they open the chip's menu and walk it.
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
        let down = match event.keystroke.key.as_str() {
            "up" if self.asks => false,
            "down" if self.asks => true,
            _ => return false,
        };
        cx.stop_propagation();
        spotlight.update(cx, |spotlight, cx| match (self.menu, down) {
            (Some(_), _) => spotlight.move_menu(down, self.rows, cx),
            (None, true) => spotlight.show_menu(self.start, cx),
            (None, false) => {}
        });
        true
    }
}

/// Where the menu of agents is scrolled to: its pick is in sight as it opens and as it moves.
#[derive(Default)]
pub(in crate::shell::layers::overlays) struct AgentRows {
    scroll: ScrollHandle,
    shown: std::cell::Cell<Option<usize>>,
}

impl AgentRows {
    fn show(&self, picked: usize, child: usize) {
        if self.shown.replace(Some(picked)) != Some(picked) {
            self.scroll.scroll_to_item(child);
        }
    }

    fn close(&self) {
        self.shown.set(None);
    }
}

/// Picks `row`'s agent: asks go to it, and the chip moves to its network.
fn choose(row: &AgentRow, spotlight: &Entity<Spotlight>, cx: &mut App) {
    let (chain, agent) = (row.chain.clone(), row.agent.agent);
    spotlight.update(cx, |spotlight, cx| spotlight.chose_agent(chain, agent, cx));
}

/// Turns Spotlight to `to`, and says so: the keys stay in the field, whose words alone change.
pub(super) fn to_mode(to: SpotlightMode, spotlight: &Entity<Spotlight>, cx: &mut App) {
    spotlight.update(cx, |spotlight, cx| spotlight.set_mode(to, cx));
    crate::shell::spoken::say(mode_said(to, Tongue::of(cx)), cx);
}

fn mode_said(mode: SpotlightMode, t: Tongue) -> Words {
    match mode {
        SpotlightMode::Search => t.says("Search mode", "검색 모드"),
        SpotlightMode::Ask => t.says("Ask mode", "묻기 모드"),
    }
}

/// The agent an ask goes to, as the chip's name and the field's description say it.
pub(super) fn sends_to(ask: &AskDrawn, t: Tongue) -> Words {
    let words = ask.chip(t);
    t.says(format!("Agent: {words}"), format!("에이전트: {words}"))
}

/// The Search | Ask switch beside the field.
pub(super) fn mode_switch(
    ink: &Ink,
    mode: SpotlightMode,
    spotlight: &Entity<Spotlight>,
    input: &Entity<InputState>,
    t: Tongue,
) -> Stateful<Div> {
    let side = |id: &'static str, name: Words, to: SpotlightMode| {
        let on = mode == to;
        let (spotlight, input) = (spotlight.clone(), input.clone());
        let drawn = sans(
            if on { 500 } else { 400 },
            design::type_scale::SECONDARY as f32,
        )
        .h(px(design::height::AVATAR as f32 - 2.))
        .px(px(design::spacing::MD as f32))
        .flex()
        .items_center()
        .when(on, |side| side.bg(ink.raised).text_color(ink.ink))
        .when(!on, |side| side.text_color(ink.muted))
        .child(name);
        div()
            .id(id)
            .control(Role::Button, mode_said(to, t))
            .aria_toggled(on.into())
            .h(px(design::height::HIT as f32))
            .flex()
            .items_center()
            .cursor_pointer()
            .child(drawn)
            .on_click(move |_, window, cx| {
                to_mode(to, &spotlight, cx);
                input.update(cx, |field, cx| field.focus(window, cx));
            })
    };
    div()
        .id("spotlight/mode")
        .control(Role::Group, t.says("Mode", "모드"))
        .aria_keyshortcuts(Cap::Tab.said())
        .flex_none()
        .h(px(design::height::AVATAR as f32))
        .flex()
        .items_center()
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
        typed: &FocusHandle,
        t: Tongue,
    ) -> (AnyElement, Div) {
        let rows = ask.menu();
        let mut body = div().flex().flex_col().min_h_0().child(
            div()
                .id("spotlight/answers")
                .control(Role::Group, t.says("Who answers", "답하는 에이전트"))
                .aria_keyshortcuts("Down")
                .flex()
                .px(px(design::spacing::BLOCK as f32))
                .py(px(design::spacing::SM as f32))
                .child(chip(ink, ask, state.menu, &self.spotlight, &self.field, t)),
        );
        body = body.children(standing(ink, &state.asking, t));
        let (network, verbs) = match state.menu {
            Some(at) => {
                let (spotlight, stands) = (&self.spotlight, &self.agent_rows);
                body = body.child(menu(ink, ask, &rows, at, stands, spotlight, typed, t));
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
                        (t.says("Choose", "고르기"), vec![Cap::Enter]),
                        (t.says("Close", "닫기"), vec![Cap::Escape]),
                    ],
                )
            }
            None => {
                self.agent_rows.close();
                let network = ask.network();
                let network = Some((network.label.clone(), network.connected));
                let sends = match ask.agent() {
                    Some(_) => t.says("Ask", "묻기"),
                    None => t.says("Choose agent", "에이전트 선택"),
                };
                (
                    network,
                    vec![
                        (sends, vec![Cap::Enter]),
                        (t.says("Search", "검색"), vec![Cap::Tab]),
                    ],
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
    t: Tongue,
) -> Stateful<Div> {
    let words = ask.chip(t);
    let start = ask.menu_start();
    let open = menu.is_some();
    let (spotlight, input) = (spotlight.clone(), input.clone());
    crate::a11y::Patch::default()
        .has_popup(accesskit::HasPopup::Listbox)
        .on(sans(500, design::type_scale::SECONDARY as f32).id("spotlight/agent"))
        .control(Role::Button, sends_to(ask, t))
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

fn standing(ink: &Ink, asking: &Asking, t: Tongue) -> Option<Div> {
    let (said, tone) = match asking {
        Asking::Typing => return None,
        Asking::Sending { .. } => {
            let said = t.says("Sending\u{2026}", "보내는 중\u{2026}");
            return Some(stands(ink.muted).child(status("spotlight/sending", said)));
        }
        Asking::Refused(said) => (
            t.says(format!("Not sent: {}", said.of(t)), format!("보내지 못했습니다: {}", said.of(t))),
            ink.danger,
        ),
        Asking::Unknown { said, .. } => (
            t.says(
                format!(
                    "No answer came back ({}). \u{21b5} sends it again as the same message, \
                     so it is never posted twice.",
                    said.of(t)
                ),
                format!(
                    "응답이 돌아오지 않았습니다({}). \u{21b5}를 누르면 같은 메시지로 다시 보내므로 두 번 올라가지 않습니다.",
                    said.of(t)
                ),
            ),
            ink.danger,
        ),
    };
    Some(stands(tone).child(alerting(div(), "spotlight/not-sent", said)))
}

fn stands(tone: Hsla) -> Div {
    sans(400, design::type_scale::CAPTION as f32)
        .px(px(design::spacing::BLOCK as f32))
        .pb(px(design::spacing::SM as f32))
        .text_color(tone)
}

fn no_agents(ask: &AskDrawn, t: Tongue) -> Words {
    match &ask.network().agents {
        None => t.says(
            "Reading the agents that answer you\u{2026}",
            "나에게 답하는 에이전트를 읽는 중\u{2026}",
        ),
        Some(Err(why)) => t.says(
            format!(
                "The agents that answer you could not be read: {}",
                why.of(t)
            ),
            format!("나에게 답하는 에이전트를 읽지 못했습니다: {}", why.of(t)),
        ),
        Some(Ok(_)) => t.says(
            "No agent answers you yet.",
            "아직 나에게 답하는 에이전트가 없습니다.",
        ),
    }
}

#[allow(clippy::too_many_arguments, reason = "the one menu of agents")]
fn menu(
    ink: &Ink,
    ask: &AskDrawn,
    rows: &[AgentRow],
    at: usize,
    stands: &AgentRows,
    spotlight: &Entity<Spotlight>,
    typed: &FocusHandle,
    t: Tongue,
) -> Stateful<Div> {
    let mut list = div()
        .id("spotlight/agents")
        .scroller_named(Role::ListBox, t.says("Agents", "에이전트"))
        .border_t_1()
        .border_color(ink.line)
        .py(px(6.))
        .max_h(px(380.))
        .min_h_0()
        .overflow_y_scroll()
        .track_scroll(&stands.scroll);
    if rows.is_empty() {
        return list.child(
            sans(400, design::type_scale::BODY as f32)
                .px(px(design::spacing::BLOCK as f32))
                .py(px(design::spacing::LG as f32))
                .text_color(ink.muted)
                .child(words("spotlight/agents/none", no_agents(ask, t))),
        );
    }
    let mut network: Option<&str> = None;
    let mut children = 0;
    for (nth, row) in rows.iter().enumerate() {
        let starts_a_network = network != Some(row.network.as_str());
        if starts_a_network {
            network = Some(row.network.as_str());
            children += 1;
            list = list.child(
                sans(500, design::type_scale::CAPTION as f32)
                    .text_color(ink.muted)
                    .px(px(design::spacing::BLOCK as f32))
                    .pt(px(design::spacing::SM as f32))
                    .pb(px(design::spacing::XXS as f32))
                    .child(words(
                        ("spotlight/agents/network", nth),
                        ducktape_host::locale::Words::as_is(row.network.clone()),
                    )),
            );
        }
        let picked = nth == at;
        if picked {
            stands.show(at, children);
        }
        children += 1;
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
                    ducktape_host::locale::Words::as_is(row.agent.name.clone()),
                )
                .aria_selected(picked)
                .when(row.chosen, |line| {
                    line.aria_description(t.says("Ask sends here", "여기로 보냄"))
                })
                .when(picked, |row| row.aria_active_descendant_of(typed))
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
                    crate::a11y::said_otherwise(div())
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
                    crate::a11y::said_otherwise(sans(400, design::type_scale::CAPTION as f32))
                        .flex_none()
                        .text_color(ink.muted)
                        .child(t.says("Agent", "에이전트")),
                ),
        );
    }
    list
}

#[cfg(test)]
mod tests {
    use super::{AgentRows, AskDrawn, menu};
    use crate::backend::SpotlightRecent;
    use crate::shell::entities::{AskNetwork, Spotlight};
    use crate::shell::ink::Ink;
    use ducktape_host::backend::quickchat::AskableAgent;
    use ducktape_host::locale::Tongue;
    use gpui_kit::{
        AppContext as _, Context, Entity, FocusHandle, IntoElement, Render, TestAppContext, Window,
    };

    struct Menu {
        ask: AskDrawn,
        at: usize,
        stands: AgentRows,
        spotlight: Entity<Spotlight>,
        typed: FocusHandle,
    }

    impl Render for Menu {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let ink = Ink::of(design::Look::default(), false);
            let (rows, stands) = (self.ask.menu(), &self.stands);
            let (spotlight, typed) = (&self.spotlight, &self.typed);
            let t = Tongue::English;
            menu(&ink, &self.ask, &rows, self.at, stands, spotlight, typed, t)
        }
    }

    #[gpui_kit::test]
    fn the_agent_the_arrows_pick_is_in_sight(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let agents = (0..30).map(|agent| AskableAgent {
            agent,
            name: format!("agent {agent}"),
        });
        let network = AskNetwork {
            chain: "asks".into(),
            label: "asks".into(),
            connected: true,
            agents: Some(Ok(agents.collect())),
            picked: None,
        };
        let ask = AskDrawn::of(vec![network], None, &SpotlightRecent::default()).unwrap();
        let (view, native) = cx.add_window_view(|_, cx| Menu {
            ask,
            at: 0,
            stands: AgentRows::default(),
            spotlight: cx.new(|_| Spotlight::default()),
            typed: cx.focus_handle(),
        });
        for at in [29, 3] {
            view.update(native, |view, cx| {
                view.at = at;
                cx.notify();
            });
            native.run_until_parked();
            native.update(|window, cx| window.simulate_next_frame(cx));
            native.run_until_parked();
            let scroll = view.read_with(native, |view, _| view.stands.scroll.clone());
            assert_eq!(
                scroll.children_count(),
                1 + 30,
                "the network's name and its agents"
            );
            let row = scroll.bounds_for_item(at + 1).expect("the row is drawn") + scroll.offset();
            let list = scroll.bounds();
            assert!(
                row.top() >= list.top(),
                "row {at} at {row:?} is above {list:?}"
            );
            assert!(
                row.bottom() <= list.bottom(),
                "row {at} at {row:?} is below {list:?}"
            );
        }
    }
}
