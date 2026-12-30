//! Settings › Networks' section for this computer's halo of the current network, with what its person decides here and
//! nothing else: the switch, how the halo stands with the way to its log's own window, and the rows the network's
//! programs put here, which open where what it may do is ruled, or that the network has no such page. A halo this
//! computer's own node runs is switched with that node and writes no line of the app's log, so it has neither here.
use super::networks::eyebrow;
use super::{beside, kept, labelled, parted, setting};
use crate::shell::entities::NetworksShown;
use crate::shell::ink::{self, Ink, sans, words};
use ducktape_host::contract::HaloStop;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::motion::loading_circle;
use ducktape_host::session::{Halo, HaloRefused, HaloRun, HaloWaitsFor, NodeHalo};
use gpui_kit::*;

/// A page of this computer's that a program of the network puts here.
pub(super) struct Page {
    pub(super) id: String,
    pub(super) name: Words,
    pub(super) about: Option<Words>,
    pub(super) open: Box<dyn Fn(&mut App)>,
}

/// What a press in the section opens beside it: the halo's log, and this computer's pages, none while
/// the network's programs are still to be read.
pub(super) struct Opens<L> {
    pub(super) log: L,
    pub(super) pages: Option<Vec<Page>>,
}

pub(super) fn section(
    halo: &Entity<Halo>,
    states: &NetworksShown,
    opens: Opens<impl Fn(&mut App) + 'static>,
    ink: &Ink,
    t: Tongue,
) -> Div {
    let Opens { log, pages } = opens;
    let (switch, stands) = match &states.halo.by_node {
        Some(by_node) => (None, Some(of_the_node(halo, by_node, states, ink, t))),
        None => {
            let stands = (states.halo_on).then(|| of_the_app(halo, states, log, ink, t));
            (Some(switch(halo, states, ink, t)), stands)
        }
    };
    let pages = (stands.is_some()).then(|| page_rows(states, pages, ink, t));
    div()
        .flex()
        .flex_col()
        .child(eyebrow(say!(t, this_computers_halo), ink))
        .children(switch)
        .children(stands.map(|stands| stands.row(ink)))
        .children(pages.into_iter().flatten())
}

fn switch(halo: &Entity<Halo>, states: &NetworksShown, ink: &Ink, t: Tongue) -> Div {
    let (on, network) = (states.halo_on, states.name.as_str());
    let run_here = say!(t, run_halo_here);
    let hint = say!(t, lets_network_use_this_computer, network);
    let switch = ink::switch(
        "settings/halo/run",
        run_here.clone(),
        on,
        sent(halo, move |halo, cx| halo.set_on(!on, cx)),
        ink,
    );
    setting(run_here, hint, switch, ink)
}

fn sent(
    halo: &Entity<Halo>,
    run: impl Fn(&mut Halo, &mut Context<Halo>) + 'static,
) -> impl Fn(&mut App) + 'static {
    let halo = halo.clone();
    move |cx: &mut App| halo.update(cx, |halo, cx| run(halo, cx))
}

const MARK: f32 = 16.;
const DOT: f32 = 8.;
const CIRCLE: f32 = 12.;

#[derive(Clone, Copy)]
enum Tone {
    Well,
    Away,
    Waits,
    Idle,
    Wrong,
}

impl Tone {
    fn mark(self, ink: &Ink) -> AnyElement {
        let lit = match self {
            Self::Waits => {
                return loading_circle(px(CIRCLE), ink.muted).into_any_element();
            }
            Self::Well => ink.ok,
            Self::Away => ink.warning,
            Self::Idle => ink.muted,
            Self::Wrong => ink.danger,
        };
        div()
            .size(px(DOT))
            .rounded_full()
            .bg(lit)
            .into_any_element()
    }
}

/// How the halo stands, whole in one row: a mark and a word, why where there is a why, the way to its log and what
/// mends it.
struct Stands {
    tone: Tone,
    title: Words,
    why: Option<Words>,
    log: Option<AnyElement>,
    mends: Option<AnyElement>,
}

impl Stands {
    fn new(tone: Tone, title: Words, why: Option<Words>) -> Self {
        Self {
            tone,
            title,
            why,
            log: None,
            mends: None,
        }
    }

    fn row(self, ink: &Ink) -> Div {
        let lit = match self.tone {
            Tone::Wrong => ink.danger,
            Tone::Well | Tone::Away | Tone::Waits | Tone::Idle => ink.ink,
        };
        let title = sans(500, 14.)
            .flex_1()
            .min_w_0()
            .text_color(lit)
            .child(ink::status("settings/halo/state", self.title));
        let mark = div()
            .flex()
            .flex_none()
            .w(px(MARK))
            .child(self.tone.mark(ink));
        let why = self.why.map(|why| {
            sans(400, 13.)
                .line_height(px(13. * 1.5))
                .pl(px(MARK))
                .text_color(ink.muted)
                .child(words("settings/halo/why", why))
        });
        let said = div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().flex().items_center().child(mark).child(title))
            .children(why);
        let acts: Vec<AnyElement> = [self.log, self.mends].into_iter().flatten().collect();
        let acts = (!acts.is_empty())
            .then(|| kept(div().flex().items_center().gap(px(12.)).children(acts)));
        parted()
            .py(px(16.))
            .border_b_1()
            .border_color(ink.line)
            .child(labelled(said))
            .children(acts)
    }
}

fn of_the_app(
    halo: &Entity<Halo>,
    states: &NetworksShown,
    open_log: impl Fn(&mut App) + 'static,
    ink: &Ink,
    t: Tongue,
) -> Stands {
    let (state, network) = (&states.halo, states.name.as_str());
    let away = (state.away).then(|| say!(t, cant_connect_to_network_right, network));
    let stands = match (&state.run, &state.mine) {
        (HaloRun::Waits(what), _) => {
            return Stands::new(Tone::Idle, waits(*what, network, t), None);
        }
        (HaloRun::Off | HaloRun::Starting, _) => match state.away {
            true => Stands::new(
                Tone::Idle,
                say!(t, starts_once_it_can_connect_to, network),
                None,
            ),
            false => Stands::new(Tone::Waits, starting(t), None),
        },
        (HaloRun::Stopped(stop), _) => at_a_stop(halo, stop, network, ink, t),
        (HaloRun::Listed, Some(Err(HaloRefused::Said(why)))) => {
            not_mine(halo, network, why, ink, t)
        }
        (HaloRun::Listed, _) => {
            let tone = match away {
                Some(_) => Tone::Away,
                None => Tone::Well,
            };
            Stands::new(tone, running(t), away)
        }
    };
    let log = ink::link_named(
        "settings/halo/log",
        say!(t, open_log),
        say!(t, open_halo_log),
        open_log,
        ink,
    );
    Stands {
        log: Some(log),
        ..stands
    }
}

fn waits(what: HaloWaitsFor, network: &str, t: Tongue) -> Words {
    match what {
        HaloWaitsFor::SignIn => say!(t, starts_once_you_sign_in_to, network),
        HaloWaitsFor::Account => say!(t, starts_once_you_have_account, network),
    }
}

fn starting(t: Tongue) -> Words {
    say!(t, starting)
}

fn running(t: Tongue) -> Words {
    say!(t, running)
}

fn not_mine(halo: &Entity<Halo>, network: &str, why: &Phrase, ink: &Ink, t: Tongue) -> Stands {
    let title = say!(t, not_confirmed_as_yours_on, network);
    Stands {
        mends: Some(try_again(sent(halo, Halo::claim), ink, t)),
        ..Stands::new(Tone::Wrong, title, Some(why.said(t)))
    }
}

fn try_again(run: impl Fn(&mut App) + 'static, ink: &Ink, t: Tongue) -> AnyElement {
    ink::button(
        "settings/halo/again",
        say!(t, try_again),
        ink::Kind::Small,
        run,
        false,
        ink,
    )
}

fn at_a_stop(halo: &Entity<Halo>, stop: &HaloStop, network: &str, ink: &Ink, t: Tongue) -> Stands {
    let (title, why) = stopped(stop, network, t);
    let (tone, start, start_named) = match stop {
        HaloStop::TakenOut => (
            Tone::Idle,
            say!(t, add_again),
            say!(t, add_this_computer_again),
        ),
        _ => (Tone::Wrong, say!(t, start), say!(t, start_halo)),
    };
    let start = ink::button_named(
        "settings/halo/start",
        start,
        start_named,
        ink::Kind::Small,
        sent(halo, Halo::start_again),
        ink,
    );
    Stands {
        mends: Some(start),
        ..Stands::new(tone, title, Some(why))
    }
}

fn of_the_node(
    halo: &Entity<Halo>,
    by_node: &NodeHalo,
    states: &NetworksShown,
    ink: &Ink,
    t: Tongue,
) -> Stands {
    let network = states.name.as_str();
    let unsettled = |title: Words, why: Words| Stands {
        mends: Some(try_again(sent(halo, Halo::ask_node_again), ink, t)),
        ..Stands::new(Tone::Wrong, title, Some(why))
    };
    match (by_node, &states.halo.mine) {
        (NodeHalo::Runs, Some(Err(HaloRefused::Said(why)))) => not_mine(halo, network, why, ink, t),
        (NodeHalo::Runs, _) => {
            let why = say!(t, this_computers_network_node_runs, network);
            Stands::new(Tone::Well, running(t), Some(why))
        }
        (NodeHalo::Asked, _) => {
            let why = say!(t, this_computers_network_node_runs_it, network);
            Stands::new(Tone::Waits, starting(t), Some(why))
        }
        (NodeHalo::Down, _) => {
            let why = say!(t, it_runs_with_this_computers, network);
            Stands::new(Tone::Idle, say!(t, not_running), Some(why))
        }
        (NodeHalo::Unlisted(why), _) => {
            let title = say!(t, network_doesnt_list_it_now, network);
            unsettled(title, Words::as_is(why.clone()))
        }
        (NodeHalo::Unsaid(why), _) => {
            let title = say!(t, this_computers_network_node_didnt, network);
            unsettled(title, why.said(t))
        }
        (NodeHalo::Unread(why), _) => {
            let title = say!(t, this_computers_nodes_could_not);
            unsettled(title, why.said(t))
        }
    }
}

fn stopped(stop: &HaloStop, network: &str, t: Tongue) -> (Words, Words) {
    match stop {
        HaloStop::Unstarted(why) => (say!(t, couldnt_start), Words::as_is(why.clone())),
        HaloStop::Failed(said) => (say!(t, stopped_on_error), Words::as_is(said.clone())),
        HaloStop::Crashed(said) => (say!(t, halo_crashed), Words::as_is(said.clone())),
        HaloStop::Ended => (
            say!(t, stopped_by_itself),
            say!(t, it_ended_without_being_asked),
        ),
        HaloStop::Unlisted(why) => (
            say!(t, stopped_network_hasnt_listed_it, network),
            Words::as_is(why.clone()),
        ),
        HaloStop::TakenOut => (
            say!(t, removed_from, network),
            say!(t, this_computer_is_off_the_list, network),
        ),
    }
}

/// The ways to this computer's pages, which find the computer by the halo it serves: none until the network said whose
/// that halo is.
fn page_rows(states: &NetworksShown, pages: Option<Vec<Page>>, ink: &Ink, t: Tongue) -> Vec<Div> {
    let Some(mine) = &states.halo.mine else {
        return Vec::new();
    };
    match (mine, pages) {
        (Err(HaloRefused::Unreached), _) => {
            let hint = say!(t, it_shows_here_once_network);
            vec![beside(what_runs_here(t), hint, Empty, ink)]
        }
        (_, None) => Vec::new(),
        (Ok(()), Some(pages)) if pages.is_empty() => vec![asked_for(&states.name, ink, t)],
        (_, Some(pages)) => pages.into_iter().map(|page| page.row(ink, t)).collect(),
    }
}

fn what_runs_here(t: Tongue) -> Words {
    say!(t, what_runs_here)
}

impl Page {
    fn row(self, ink: &Ink, t: Tongue) -> Div {
        let name = &self.name;
        let open = ink::button_named(
            SharedString::from(format!("settings/halo/{}", self.id)),
            say!(t, open),
            say!(t, open_name, name),
            ink::Kind::Small,
            self.open,
            ink,
        );
        beside(self.name, self.about.unwrap_or_default(), open, ink)
    }
}

/// On a network from before there was such a page, what the switches here did is asked of an agent, whose op its person
/// signs in approvals.
fn asked_for(network: &str, ink: &Ink, t: Tongue) -> Div {
    let hint = say!(t, network_has_no_page_for, network);
    beside(what_runs_here(t), hint, Empty, ink)
}

#[cfg(test)]
mod tests;
