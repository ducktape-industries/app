//! Settings › Networks: a row for each network this device knows, which opens that network's own
//! page in the same pane (its nodes, this computer's node and halo, checking,
//! leaving it), and what holds for every network. While a network ends here, or is asked to be forgotten, a sheet takes the pane.
use super::super::OverlayLayer;
use super::{halo, heading, node, setting};
use crate::a11y::Control as _;
use crate::shell::entities::{
    DialogShown, Forgets, NetworksShown, Overlays, Phase, Session, Windows,
};
use crate::shell::ink::{self, BODY, Ink, SECONDARY, TITLE, capitals, sans, words};
use crate::shell::layers::sheet::{Answers, forgetting};
use crate::shell::layers::teardown;
use design::type_scale::Step;
use ducktape_host::backend::{NetworkPlace, RecentEndpoint};
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::runtime::menus::ProgramRow;
use ducktape_host::runtime::notify::OpensIn;
use ducktape_host::session::{KnownNetwork, NetworkAction, Surface};
use ducktape_host::teardown::{Chain, Ending};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use noded_client::endpoint::{address_now, has_address};
use std::rc::Rc;

const INTRO: Phrase = crate::sentences::networks_this_computer_has_joined;
const NONE_YET: Phrase = crate::sentences::this_computer_has_joined_no;
const VERIFY_HINT: Phrase = crate::sentences::on_ducktape_downloads_every_program;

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
        let Some(DialogShown::Networks(states)) = self.states(cx).map(|states| states.shown) else {
            return Vec::new();
        };
        let t = Tongue::of(cx);
        if states.teardown.phase() != Phase::Closed {
            let sheet = teardown::sheet(&states.teardown, &self.teardown, ink, t);
            return vec![div().child(sheet.stacked("teardown", ink))];
        }
        let acts = Acts {
            windows: self.app.windows.clone(),
            from: self.session.clone(),
        };
        let networks = &states.networks;
        let open = states.network.as_ref().and_then(|shown| {
            let network = networks
                .iter()
                .find(|network| network.place().is(&shown.place))?;
            let may_forget = states.nodes.may_forget(network);
            Some((network, shown.forgets.filter(|_| may_forget)))
        });
        match open {
            Some((network, Some(forgets))) => {
                let sheet = forgetting(
                    network,
                    forgets,
                    self.forget_answers(network, &acts),
                    ink,
                    t,
                );
                vec![div().child(sheet.stacked("forget", ink))]
            }
            Some((network, None)) => self.network_page(network, &states, &acts, ink, cx),
            None => self.network_list(&states, &acts, ink, t),
        }
    }

    fn forget_answers(&self, network: &KnownNetwork, acts: &Acts) -> Answers {
        let shows = |shown: Option<NetworkPlace>| {
            let overlays = self.overlays.clone();
            Box::new(move |cx: &mut App| Overlays::show_network(&overlays, shown.clone(), cx))
        };
        Answers {
            windows: acts.windows.clone(),
            from: acts.from.clone(),
            kept: shows(Some(network.place())),
            gone: shows(None),
        }
    }

    fn network_list(&self, states: &NetworksShown, acts: &Acts, ink: &Ink, t: Tongue) -> Vec<Div> {
        let rows = states.networks.iter().map(|network| {
            let key = (network.name.clone(), network.founded);
            let runs_here = states.nodes.of_network.contains_key(&key);
            let removes = (network.ended.is_some() && states.nodes.may_forget(network))
                .then(|| remove(network, acts, &self.overlays, ink, t));
            listed(network, runs_here, removes, &self.overlays, ink, t)
        });
        let add = div().pt(px(16.)).child(ink::button(
            "settings/add-network",
            say!(t, add_network_dots),
            ink::Kind::Secondary,
            acts.of(NetworkAction::Add),
            false,
            ink,
        ));
        let every = node::login(&states.nodes, ink, t).map(|login| {
            div()
                .flex()
                .flex_col()
                .pt(px(8.))
                .child(eyebrow(say!(t, every_network), ink))
                .child(login)
        });
        let intro = match states.networks.is_empty() {
            true => NONE_YET.said(t),
            false => INTRO.said(t),
        };
        let intro = ink::note("networks-intro", intro, ink.muted)
            .pb(px(16.))
            .border_b_1()
            .border_color(ink.line);
        [heading(say!(t, networks), ink), intro]
            .into_iter()
            .chain(node::unlisted(&states.nodes, ink, t))
            .chain(node::unnamed(&states.nodes, ink, t))
            .chain(rows)
            .chain(std::iter::once(add))
            .chain(every)
            .collect()
    }

    fn network_page(
        &self,
        network: &KnownNetwork,
        states: &NetworksShown,
        acts: &Acts,
        ink: &Ink,
        cx: &App,
    ) -> Vec<Div> {
        let t = Tongue::of(cx);
        let separable = cfg!(not(target_arch = "wasm32"));
        let offers = network.offers(Surface::Manager, separable);
        let back = {
            let (overlays, hover) = (self.overlays.clone(), ink.ink);
            crate::a11y::keyboard(
                ink::reaching(sans(500, SECONDARY))
                    .id("settings/networks/back")
                    .control(Role::Button, say!(t, back_to_networks_list))
                    .cursor_pointer()
                    .text_color(ink.muted)
                    .hover(move |style| style.text_color(hover))
                    .on_click(move |_, _, cx| Overlays::show_network(&overlays, None, cx))
                    .child(crate::a11y::said_otherwise(div()).child(say!(t, back_to_networks))),
                ink.ink,
            )
        };
        let apart = offers.iter().find_map(|action| {
            let NetworkAction::Apart(url) = action else {
                return None;
            };
            Some(ink::button_named(
                SharedString::from(format!("settings/apart/{url}")),
                OpensIn::NewWindow.said(t),
                say!(t, open_in_new_window_name, name = network.name),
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
            .child(
                titled(
                    crate::a11y::heading(
                        name(TITLE, 600, ink).id("settings/network/title"),
                        2,
                        Words::as_is(network.label()),
                    ),
                    network.current(),
                    ink,
                    t,
                )
                .flex_1(),
            )
            .children(apart);
        let programs = (states.rows.iter())
            .filter(|_| network.current())
            .map(|its| {
                let open = self.opens(its);
                let hover = ink.surface;
                let name = its.row.name.said(t);
                let about = its.row.about.as_ref().map(|about| about.said(t));
                div().child(crate::a11y::keyboard(
                    div()
                        .id(SharedString::from(format!("settings/network/{}", its.id())))
                        .control(Role::Button, name.clone())
                        .when_some(about.clone(), |row, about| row.aria_description(about))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .py(px(design::spacing::SM as f32))
                        .border_b_1()
                        .border_color(ink.line)
                        .hover(move |style| style.bg(hover))
                        .child(div().flex_1().child(sans(500, BODY).child(name)).children(
                            about.map(|about| {
                                sans(400, SECONDARY).text_color(ink.muted).child(about)
                            }),
                        ))
                        .child(sans(400, TITLE).text_color(ink.muted).child("›"))
                        .on_click(move |_, _, cx| open(cx)),
                    ink.ink,
                ))
            });
        let nodes = network
            .nodes
            .iter()
            .map(|node| node_row(network, node, acts, ink, t));
        let nodes = section(say!(t, nodes), nodes, ink);
        let here = (states.nodes.of_network)
            .get(&(network.name.clone(), network.founded))
            .map(|(workspace, run)| {
                let down = states.nodes.down.get(workspace);
                let door = states.nodes.doors.get(workspace);
                node::section(workspace, run, down, door, ink, t)
            });
        let verify = offers.iter().find_map(|action| match action {
            NetworkAction::Verify(to) => Some(*to),
            _ => None,
        });
        let checking = verify.map(|to| {
            let flip = Rc::new(acts.of(NetworkAction::Verify(to)));
            let verify = say!(t, verify_everything);
            let switch = self.switch("settings/verification", verify.clone(), !to, flip, ink);
            let row = setting(verify, VERIFY_HINT.said(t), switch, ink);
            section(say!(t, checking_the_network), [row], ink)
        });
        let halo = (network.current() && ducktape_host::session::Halo::here()).then(|| {
            let windows = self.app.windows.clone();
            let page = |its: &ProgramRow| halo::Page {
                id: its.id(),
                name: its.row.name.said(t),
                about: its.row.about.as_ref().map(|about| about.said(t)),
                open: Box::new(self.opens(its)),
            };
            let pages = (states.computer.as_ref()).map(|rows| rows.iter().map(page).collect());
            let log =
                move |cx: &mut App| windows.update(cx, |windows, cx| windows.open_halo_log(cx));
            let opens = halo::Opens { log, pages };
            halo::section(&self.net.halo, states, opens, ink, t)
        });
        let leave = self.leave(network, states, acts, ink, t);
        [div().child(back), head]
            .into_iter()
            .chain(programs)
            .chain([nodes])
            .chain(here)
            .chain(checking)
            .chain(halo)
            .chain(leave)
            .collect()
    }

    /// Opens the page a program's row leads to, on the network Settings stands on.
    fn opens(&self, its: &ProgramRow) -> impl Fn(&mut App) + 'static {
        let (windows, net) = (self.app.windows.clone(), self.net.clone());
        let key = self.key;
        let (program, route) = (its.program, its.row.route.clone());
        move |cx: &mut App| {
            windows.update(cx, |windows, cx| {
                if !windows.open_menu_card(key, &net, program, route.as_deref(), cx) {
                    windows.open_place(program, route.as_deref(), &net, cx)
                }
            })
        }
    }

    /// The ways out of `network`: ended with the node of it the app keeps here, else forgotten, this computer's key kept
    /// or removed. A node being taken over is ended once it is the app's, so until then there is none.
    fn leave(
        &self,
        network: &KnownNetwork,
        states: &NetworksShown,
        acts: &Acts,
        ink: &Ink,
        t: Tongue,
    ) -> Option<Div> {
        let chain = Chain::from(network);
        let key = (network.name.clone(), network.founded);
        let node_here =
            (states.nodes.of_network.get(&key)).is_some_and(|(_, run)| run.is_the_apps());
        let may_forget = states.nodes.may_forget(network);
        let ending = (states.teardown.offered_for(&chain, node_here))
            .filter(|ending| may_forget | (*ending != Ending::Keys));
        let forget = may_forget.then(|| self.forget(network, acts, ink, t));
        let end = ending.map(|ending| self.end(ending, chain, network, ink, t));
        let rows: Vec<_> = forget.into_iter().chain(end).collect();
        (!rows.is_empty()).then(|| section(say!(t, leave), rows, ink))
    }

    fn forget(&self, network: &KnownNetwork, acts: &Acts, ink: &Ink, t: Tongue) -> Div {
        let asks = asks_to_forget(network, acts, &self.overlays);
        let label = network.label();
        let button = ink::drawn(
            SharedString::from(format!("settings/leave/{}", network.node())).into(),
            say!(t, forget),
            say!(t, forget_label, label),
            ink::Kind::Small,
            move |_, _, cx| asks(cx),
            ink::Press::Ready,
            ink,
        );
        let title = say!(t, forget_this_network);
        let hint = match &network.ended {
            Some(_) => say!(t, takes_it_off_this_computer_it),
            None => say!(t, takes_it_off_this_computer),
        };
        setting(title, hint, button, ink)
    }

    fn end(
        &self,
        ending: Ending,
        chain: Chain,
        network: &KnownNetwork,
        ink: &Ink,
        t: Tongue,
    ) -> Div {
        let offer = teardown::offered(ending, &network.name, t);
        let teardown = self.teardown.clone();
        let button = ink::drawn(
            SharedString::from(format!("settings/end/{}", network.node_in_use().url)).into(),
            offer.label,
            offer.name,
            ink::Kind::Small,
            move |_, _, cx| {
                let chain = chain.clone();
                teardown.update(cx, |teardown, cx| teardown.open(chain, cx))
            },
            ink::Press::Ready,
            ink,
        );
        setting(offer.title, offer.hint, button, ink)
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
    sans(500, BODY)
        .size(side)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .child(crate::a11y::said_otherwise(div().child(
            ducktape_host::render::network_mark(
                &network.mark,
                side,
                div().bg(ink.surface).child(initial),
            ),
        )))
}

fn asks_to_forget(
    network: &KnownNetwork,
    acts: &Acts,
    overlays: &Entity<Overlays>,
) -> impl Fn(&mut App) + 'static {
    let (overlays, windows) = (overlays.clone(), acts.windows.clone());
    let place = network.place();
    move |cx| {
        let forgets = Forgets::of(&place, windows.read(cx), cx);
        Overlays::ask_to_forget(&overlays, place.clone(), forgets, cx)
    }
}

fn remove(
    network: &KnownNetwork,
    acts: &Acts,
    overlays: &Entity<Overlays>,
    ink: &Ink,
    t: Tongue,
) -> AnyElement {
    let node = network.node();
    ink::button_named(
        SharedString::from(format!("settings/remove/{node}")),
        say!(t, remove),
        say!(t, remove_name_from_this_computer, name = network.label()),
        ink::Kind::Small,
        asks_to_forget(network, acts, overlays),
        ink,
    )
}

fn listed(
    network: &KnownNetwork,
    runs_here: bool,
    removes: Option<AnyElement>,
    overlays: &Entity<Overlays>,
    ink: &Ink,
    t: Tongue,
) -> Div {
    let label = network.label();
    let through = match (&network.ended, runs_here) {
        (Some(end), _) => end.says(t),
        (None, true) => say!(
            t,
            node_on_this_computer_host,
            host = network.node_in_use().host()
        ),
        (None, false) => network.beside(t),
    };
    let open: Rc<dyn Fn(&mut App)> = {
        let (overlays, place) = (overlays.clone(), network.place());
        Rc::new(move |cx: &mut App| Overlays::show_network(&overlays, Some(place.clone()), cx))
    };
    let key = network.node().to_owned();
    let told = match network.current() {
        true => say!(t, current_through, through),
        false => through.clone(),
    };
    let named = {
        let open = open.clone();
        crate::a11y::keyboard(
            div()
                .id(SharedString::from(format!("settings/network/{key}")))
                .control(Role::Button, say!(t, open_label, label))
                .aria_description(told)
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    open(cx)
                })
                .child(titled(
                    name(BODY, 500, ink).child(label.clone()),
                    network.current(),
                    ink,
                    t,
                ))
                .child(
                    sans(400, SECONDARY)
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
            .children(removes)
            .child(crate::a11y::said_otherwise(
                sans(400, TITLE).text_color(ink.muted).child("›"),
            )),
    )
}

fn node_row(
    network: &KnownNetwork,
    node: &RecentEndpoint,
    acts: &Acts,
    ink: &Ink,
    t: Tongue,
) -> Div {
    let in_use = network.in_hand.as_deref() == Some(node.url.as_str());
    let actions = network.node_offers(node).into_iter().map(|action| {
        let (id, name, label) = match &action {
            NetworkAction::Switch(url) => (
                format!("settings/use/{url}"),
                say!(t, use_node, node = node.named()),
                say!(t, use_),
            ),
            _ => (
                format!("settings/forget/{}", node.url),
                say!(t, forget_node, node = node.named()),
                say!(t, forget_now),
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
    let in_use = in_use.then(|| say!(t, in_use));
    let id = format!("settings/node/{}", node.url);
    let host = Words::as_is(node.host());
    let named = match has_address(&node.url) {
        true => ink::copyable(id, host, address_now(&node.url), ink)
            .beside(in_use)
            .into_any_element(),
        false => {
            let in_use =
                in_use.map(|in_use| words(SharedString::from(format!("{id}/in-use")), in_use));
            let host = words(SharedString::from(id), host);
            ink::marked(div().min_w_0().truncate().child(host), in_use, ink).into_any_element()
        }
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(10.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            sans(400, BODY)
                .text_color(ink.ink)
                .flex_1()
                .min_w_0()
                .flex()
                .child(named),
        )
        .children(actions)
}

fn name(step: Step, weight: u16, ink: &Ink) -> Div {
    sans(weight, step).text_color(ink.ink).min_w_0().truncate()
}

fn titled(name: impl IntoElement, current: bool, ink: &Ink, t: Tongue) -> Div {
    let current = current.then(|| words("settings/network/current", say!(t, current)));
    ink::marked(name, current, ink)
}

fn section(title: Words, rows: impl IntoIterator<Item = Div>, ink: &Ink) -> Div {
    div()
        .flex()
        .flex_col()
        .child(eyebrow(title, ink))
        .children(rows)
}

pub(super) fn eyebrow(title: Words, ink: &Ink) -> Div {
    sans(600, SECONDARY)
        .text_color(ink.muted)
        .pt(px(24.))
        .pb(px(8.))
        .border_b_1()
        .border_color(ink.line)
        .child(capitals(SharedString::from(title.clone()), title))
}
