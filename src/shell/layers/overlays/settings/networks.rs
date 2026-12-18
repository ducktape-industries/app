//! Settings › Networks: a row for each network this device knows, which opens that network's own
//! page in the same pane (its nodes, this computer's node and halo, checking, leaving it), and what
//! holds for every network. While a network ends here, its sheet takes the pane.
use super::super::OverlayLayer;
use super::{halo, heading, node, setting};
use crate::a11y::Control as _;
use crate::shell::entities::{DialogStates, Overlays, Phase, Session, Windows};
use crate::shell::ink::{self, Ink, sans, words};
use crate::shell::layers::teardown;
use ducktape_host::backend::RecentEndpoint;
use ducktape_host::session::{KnownNetwork, NetworkAction, Surface, networks_of};
use gpui_kit::*;
use std::rc::Rc;

const INTRO: &str =
    "The networks this computer has joined. Choose one to see its nodes and settings.";
const VERIFY_HINT: &str = "On: Ducktape downloads every program in full and checks it itself. Off: it trusts the node and loads only what it shows you.";

#[derive(Clone)]
struct Acts {
    windows: Entity<Windows>,
    from: Entity<Session>,
}

impl Acts {
    fn of(&self, action: NetworkAction) -> impl Fn(&mut App) + 'static {
        let Acts { windows, from } = self.clone();
        move |cx: &mut App| windows.update(cx, |windows, cx| windows.act(action.clone(), &from, cx))
    }
}

impl OverlayLayer {
    pub(super) fn networks_page(&mut self, ink: &Ink, cx: &App) -> Vec<Div> {
        let Some(states) = self.states(cx) else {
            return Vec::new();
        };
        if states.teardown.phase != Phase::Closed {
            let sheet = teardown::sheet(&states.teardown, &self.teardown, ink);
            return vec![div().child(sheet)];
        }
        let acts = Acts {
            windows: self.app.windows.clone(),
            from: self.session.clone(),
        };
        let networks = networks_of(&states.known, &states.session);
        let open = (states.network.as_ref())
            .and_then(|place| networks.iter().find(|network| network.place().is(place)));
        match open {
            Some(network) => self.network_page(network, &states, &acts, ink, cx),
            None => self.network_list(&networks, &states, &acts, ink),
        }
    }

    fn network_list(
        &self,
        networks: &[KnownNetwork],
        states: &DialogStates,
        acts: &Acts,
        ink: &Ink,
    ) -> Vec<Div> {
        let rows = networks.iter().map(|network| {
            let key = (network.name.clone(), network.founded);
            let runs_here = states.nodes.of_network.contains_key(&key);
            listed(network, runs_here, &self.overlays, acts, ink)
        });
        let add = div().pt(px(16.)).child(ink::button(
            "settings/add-network",
            "Add a network…",
            ink::Kind::Secondary,
            acts.of(NetworkAction::Add),
            false,
            ink,
        ));
        let every = node::login(&states.nodes, ink).map(|login| {
            div()
                .flex()
                .flex_col()
                .pt(px(8.))
                .child(eyebrow("Every network", ink))
                .child(login)
        });
        let intro = ink::note("networks-intro", INTRO, ink.muted)
            .pb(px(16.))
            .border_b_1()
            .border_color(ink.line);
        [heading("Networks", ink), intro]
            .into_iter()
            .chain(rows)
            .chain(std::iter::once(add))
            .chain(every)
            .collect()
    }

    fn network_page(
        &self,
        network: &KnownNetwork,
        states: &DialogStates,
        acts: &Acts,
        ink: &Ink,
        cx: &App,
    ) -> Vec<Div> {
        let separable = cfg!(not(target_arch = "wasm32"));
        let offers = network.offers(Surface::Manager, separable);
        let back = {
            let (overlays, hover) = (self.overlays.clone(), ink.ink);
            crate::a11y::keyboard(
                sans(500, 13.)
                    .id("settings/networks/back")
                    .control(Role::Button, SharedString::from("Back to Networks"))
                    .cursor_pointer()
                    .text_color(ink.muted)
                    .hover(move |style| style.text_color(hover))
                    .on_click(move |_, _, cx| Overlays::show_network(&overlays, None, cx))
                    .child("‹ Networks"),
                ink.ink,
            )
        };
        let buttons = offers.iter().filter_map(|action| {
            let (id, label, name) = match action {
                NetworkAction::Switch(url) => (
                    format!("settings/switch/{url}"),
                    "Switch",
                    format!("Switch to {}", network.name),
                ),
                NetworkAction::Apart(url) => (
                    format!("settings/apart/{url}"),
                    "Open separately",
                    format!("Open {} separately", network.name),
                ),
                _ => return None,
            };
            Some(ink::button_named(
                SharedString::from(id),
                label,
                name,
                ink::Kind::Small,
                acts.of(action.clone()),
                ink,
            ))
        });
        let head = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .pt(px(12.))
            .pb(px(8.))
            .child(mark(network, ink))
            .child(titled(network.label(), network.current(), 20., 600, ink).flex_1())
            .children(buttons);
        let logo = network
            .current()
            .then(|| self.net.rail.read(cx).mark_provider())
            .flatten()
            .map(|program| {
                let net = self.net.clone();
                let windows = acts.windows.clone();
                let hover = ink.surface;
                div().child(crate::a11y::keyboard(
                    div()
                        .id("settings/network/logo")
                        .control(Role::Button, SharedString::from("Open network logo"))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .py(px(design::spacing::SM as f32))
                        .border_b_1()
                        .border_color(ink.line)
                        .hover(move |style| style.bg(hover))
                        .child(
                            sans(500, design::type_scale::BODY as f32)
                                .flex_1()
                                .child("Logo"),
                        )
                        .child(sans(400, 18.).text_color(ink.muted).child("›"))
                        .on_click(move |_, _, cx| {
                            windows.update(cx, |windows, cx| windows.select_view(program, &net, cx))
                        }),
                    ink.ink,
                ))
            });
        let nodes = network
            .nodes
            .iter()
            .map(|node| node_row(network, node, acts, ink));
        let nodes = section("Nodes", nodes, ink);
        let here = (states.nodes.of_network)
            .get(&(network.name.clone(), network.founded))
            .map(|(workspace, run)| node::section(workspace, run, ink));
        let verify = offers.iter().find_map(|action| match action {
            NetworkAction::Verify(to) => Some(*to),
            _ => None,
        });
        let checking = verify.map(|to| {
            let flip = Rc::new(acts.of(NetworkAction::Verify(to)));
            let switch = self.switch("settings/verification", "Verify everything", !to, flip, ink);
            let row = setting("Verify everything", VERIFY_HINT, switch, ink);
            section("Checking", [row], ink)
        });
        let halo = (network.current() && ducktape_host::session::Halo::here()).then(|| {
            let on = states.prefs.halo_on(&states.session.chain);
            let name = &states.session.network;
            halo::section(&self.net.halo, &states.halo, on, name, ink)
        });
        let leave = self.leave(network, states, ink);
        [div().child(back), head]
            .into_iter()
            .chain(logo)
            .chain([nodes])
            .chain(here)
            .chain(checking)
            .chain(halo)
            .chain(leave)
            .collect()
    }

    fn leave(&self, network: &KnownNetwork, states: &DialogStates, ink: &Ink) -> Option<Div> {
        let chain = ducktape_teardown::Chain {
            name: network.name.clone(),
            founded: network.founded,
        };
        let ending = states.teardown.offered_for(&chain)?;
        let offer = teardown::offered(ending, &network.name);
        let teardown = self.teardown.clone();
        let button = ink::button_named(
            SharedString::from(format!("settings/end/{}", network.node_in_use().url)),
            offer.label,
            offer.name,
            ink::Kind::Small,
            move |cx: &mut App| {
                let chain = chain.clone();
                teardown.update(cx, |teardown, cx| teardown.open(chain, cx))
            },
            ink,
        );
        let row = setting(offer.title, offer.hint, button, ink);
        Some(section("Leave", [row], ink))
    }
}

fn mark(network: &KnownNetwork, ink: &Ink) -> Div {
    let side = px(design::height::CONTROL as f32);
    let initial: String = network
        .name
        .chars()
        .take(1)
        .flat_map(char::to_uppercase)
        .collect();
    sans(500, design::type_scale::BODY as f32)
        .size(side)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(ducktape_host::render::network_mark(
            network.mark.as_ref(),
            side,
            div().bg(ink.surface).child(initial),
        ))
}

fn listed(
    network: &KnownNetwork,
    runs_here: bool,
    overlays: &Entity<Overlays>,
    acts: &Acts,
    ink: &Ink,
) -> Div {
    let label = network.label();
    let host = network.node_in_use().host().to_owned();
    let through = match runs_here {
        true => format!("Node on this computer · {host}"),
        false => host,
    };
    let open: Rc<dyn Fn(&mut App)> = {
        let (overlays, place) = (overlays.clone(), network.place());
        Rc::new(move |cx: &mut App| Overlays::show_network(&overlays, Some(place.clone()), cx))
    };
    let switch = (network.offers(Surface::Manager, false).into_iter()).find_map(|action| {
        let NetworkAction::Switch(url) = action else {
            return None;
        };
        Some(ink::button_named(
            SharedString::from(format!("settings/switch/{url}")),
            "Switch",
            format!("Switch to {}", network.name),
            ink::Kind::Small,
            acts.of(NetworkAction::Switch(url)),
            ink,
        ))
    });
    let key = network.node().to_owned();
    let named = {
        let open = open.clone();
        crate::a11y::keyboard(
            div()
                .id(SharedString::from(format!("settings/network/{key}")))
                .control(Role::Button, SharedString::from(format!("Open {label}")))
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    open(cx)
                })
                .child(titled(label.clone(), network.current(), 15., 500, ink))
                .child(
                    sans(400, 13.)
                        .text_color(ink.muted)
                        .min_w_0()
                        .truncate()
                        .child(through),
                ),
            ink.ink,
        )
    };
    let hover = ink.surface;
    div().child(
        div()
            .id(SharedString::from(format!("settings/network/{key}/row")))
            .flex()
            .items_center()
            .gap(px(12.))
            .py(px(12.))
            .border_b_1()
            .border_color(ink.line)
            .cursor_pointer()
            .hover(move |style| style.bg(hover))
            .on_click(move |_, _, cx| open(cx))
            .child(mark(network, ink))
            .child(named)
            .children(switch)
            .child(sans(400, 18.).text_color(ink.muted).child("›")),
    )
}

fn node_row(network: &KnownNetwork, node: &RecentEndpoint, acts: &Acts, ink: &Ink) -> Div {
    let in_use = network.in_hand.as_deref() == Some(node.url.as_str());
    let actions = network.node_offers(node).into_iter().map(|action| {
        let (id, name, label) = match &action {
            NetworkAction::Switch(url) => {
                (format!("settings/use/{url}"), format!("Use {url}"), "Use")
            }
            _ => (
                format!("settings/forget/{}", node.url),
                format!("Forget {}", node.url),
                "Forget",
            ),
        };
        ink::button_named(
            SharedString::from(id),
            label,
            name,
            ink::Kind::Small,
            acts.of(action),
            ink,
        )
    });
    let marked = in_use.then(|| {
        sans(500, 12.)
            .text_color(ink.muted)
            .flex_shrink_0()
            .child("In use")
    });
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_baseline()
                .gap(px(8.))
                .child(
                    sans(400, 14.)
                        .text_color(ink.ink)
                        .min_w_0()
                        .truncate()
                        .child(node.host().to_owned()),
                )
                .children(marked),
        )
        .children(actions)
}

fn titled(label: String, current: bool, size: f32, weight: u16, ink: &Ink) -> Div {
    let mark = current.then(|| {
        sans(500, 12.)
            .text_color(ink.muted)
            .flex_shrink_0()
            .child("Current")
    });
    div()
        .min_w_0()
        .flex()
        .items_baseline()
        .gap(px(8.))
        .child(
            sans(weight, size)
                .text_color(ink.ink)
                .min_w_0()
                .truncate()
                .child(label),
        )
        .children(mark)
}

fn section(title: &'static str, rows: impl IntoIterator<Item = Div>, ink: &Ink) -> Div {
    div()
        .flex()
        .flex_col()
        .child(eyebrow(title, ink))
        .children(rows)
}

pub(super) fn eyebrow(title: &'static str, ink: &Ink) -> Div {
    sans(600, 11.)
        .text_color(ink.muted)
        .pt(px(24.))
        .pb(px(8.))
        .border_b_1()
        .border_color(ink.line)
        .child(words(title, title.to_uppercase()))
}
