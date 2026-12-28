//! Settings › Networks' section for this computer's halo of the current network, with what its person decides here and
//! nothing else: the switch, how the halo stands with the way to its log's own window, and the way to this computer's
//! page in the network's own view, where what it may do is ruled, or that the network has no such page. A halo this
//! computer's own node runs is switched with that node and writes no line of the app's log, so it has neither here.
use super::networks::eyebrow;
use super::{beside, kept, labelled, parted, setting};
use crate::shell::entities::NetworksShown;
use crate::shell::ink::{self, Ink, sans, words};
use ducktape_host::contract::HaloStop;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::motion::loading_circle;
use ducktape_host::session::{Halo, HaloRefused, HaloRun, HaloWaitsFor, NodeHalo, OwnComputer};
use gpui_kit::*;

/// What a press in the section opens beside it: the halo's log, and this computer's page.
pub(super) struct Opens<L, C> {
    pub(super) log: L,
    pub(super) own_computer: Option<C>,
}

pub(super) fn section(
    halo: &Entity<Halo>,
    states: &NetworksShown,
    opens: Opens<impl Fn(&mut App) + 'static, impl Fn(&mut App) + 'static>,
    ink: &Ink,
    t: Tongue,
) -> Div {
    let Opens { log, own_computer } = opens;
    let (switch, stands) = match &states.halo.by_node {
        Some(by_node) => (None, Some(of_the_node(halo, by_node, states, ink, t))),
        None => {
            let stands = (states.halo_on).then(|| of_the_app(halo, states, log, ink, t));
            (Some(switch(halo, states, ink, t)), stands)
        }
    };
    let page = (stands.is_some())
        .then(|| page_row(states, own_computer, ink, t))
        .flatten();
    div()
        .flex()
        .flex_col()
        .child(eyebrow(
            t.says("This computer's halo", "이 컴퓨터의 halo"),
            ink,
        ))
        .children(switch)
        .children(stands.map(|stands| stands.row(ink)))
        .children(page)
}

fn switch(halo: &Entity<Halo>, states: &NetworksShown, ink: &Ink, t: Tongue) -> Div {
    let (on, network) = (states.halo_on, states.name.as_str());
    let run_here = t.says("Run a halo here", "여기서 halo 실행");
    let hint = t.says(
        format!("Lets {network} use this computer for what you allow, while the app is open."),
        format!("앱이 열려 있는 동안, 허용한 일을 이 컴퓨터가 {network}에서 맡아 합니다."),
    );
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
    let away = (state.away).then(|| {
        t.says(
            format!("Can't connect to {network} right now"),
            format!("지금 {network}에 연결할 수 없습니다"),
        )
    });
    let stands = match (&state.run, &state.mine) {
        (HaloRun::Waits(what), _) => {
            return Stands::new(Tone::Idle, waits(*what, network, t), None);
        }
        (HaloRun::Off | HaloRun::Starting, _) => Stands::new(Tone::Waits, starting(t), away),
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
        t.says("Open log", "로그 열기"),
        t.says("Open the halo log", "halo 로그 열기"),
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
        HaloWaitsFor::SignIn => t.says(
            format!("Starts once you sign in to {network}"),
            format!("{network}에 로그인하면 시작합니다"),
        ),
        HaloWaitsFor::Account => t.says(
            format!("Starts once you have an account on {network}"),
            format!("{network}에 계정을 만들면 시작합니다"),
        ),
    }
}

fn starting(t: Tongue) -> Words {
    t.says("Starting", "시작하는 중")
}

fn running(t: Tongue) -> Words {
    t.says("Running", "실행 중")
}

fn not_mine(halo: &Entity<Halo>, network: &str, why: &Phrase, ink: &Ink, t: Tongue) -> Stands {
    let title = t.says(
        format!("Not confirmed as yours on {network}"),
        format!("{network}에서 내 것으로 확인되지 않았습니다"),
    );
    Stands {
        mends: Some(try_again(sent(halo, Halo::claim), ink, t)),
        ..Stands::new(Tone::Wrong, title, Some(why.of(t).clone()))
    }
}

fn try_again(run: impl Fn(&mut App) + 'static, ink: &Ink, t: Tongue) -> AnyElement {
    ink::button(
        "settings/halo/again",
        t.says("Try again", "다시 시도"),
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
            t.says("Add again", "다시 넣기"),
            t.says("Add this computer again", "이 컴퓨터 다시 넣기"),
        ),
        _ => (
            Tone::Wrong,
            t.says("Start", "시작"),
            t.says("Start the halo", "halo 시작"),
        ),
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
            let why = t.says(
                format!("This computer's {network} node runs it, also while the app is closed."),
                format!("이 컴퓨터의 {network} 노드가 함께 돌립니다. 앱을 닫아도 계속 돕니다."),
            );
            Stands::new(Tone::Well, running(t), Some(why))
        }
        (NodeHalo::Asked, _) => {
            let why = t.says(
                format!("This computer's {network} node runs it."),
                format!("이 컴퓨터의 {network} 노드가 함께 돌립니다."),
            );
            Stands::new(Tone::Waits, starting(t), Some(why))
        }
        (NodeHalo::Down, _) => {
            let why = t.says(
                format!("It runs with this computer's {network} node, which isn't running."),
                format!(
                    "이 컴퓨터의 {network} 노드와 함께 돕니다. 지금은 노드가 돌고 있지 않습니다."
                ),
            );
            Stands::new(Tone::Idle, t.says("Not running", "꺼짐"), Some(why))
        }
        (NodeHalo::Unlisted(why), _) => {
            let title = t.says(
                format!("{network} doesn't list it now"),
                format!("지금 {network}에 올라 있지 않습니다"),
            );
            unsettled(title, Words::as_is(why.clone()))
        }
        (NodeHalo::Unsaid(why), _) => {
            let title = t.says(
                format!("This computer's {network} node didn't say which halo it runs"),
                format!("이 컴퓨터의 {network} 노드가 어떤 halo를 돌리는지 확인하지 못했습니다"),
            );
            unsettled(title, why.of(t).clone())
        }
        (NodeHalo::Unread(why), _) => {
            let title = t.says(
                "This computer's nodes could not be read",
                "이 컴퓨터의 노드를 읽지 못했습니다",
            );
            unsettled(title, why.of(t).clone())
        }
    }
}

fn stopped(stop: &HaloStop, network: &str, t: Tongue) -> (Words, Words) {
    match stop {
        HaloStop::Unstarted(why) => (
            t.says("Couldn't start", "시작하지 못했습니다"),
            Words::as_is(why.clone()),
        ),
        HaloStop::Failed(said) => (
            t.says("Stopped on an error", "오류로 멈췄습니다"),
            Words::as_is(said.clone()),
        ),
        HaloStop::Crashed(said) => (
            t.says("The halo crashed", "halo가 비정상 종료했습니다"),
            Words::as_is(said.clone()),
        ),
        HaloStop::Ended => (
            t.says("Stopped by itself", "스스로 멈췄습니다"),
            t.says(
                "It ended without being asked to and without an error. Start runs it again.",
                "요청도 오류도 없이 끝났습니다. 시작을 누르면 다시 돕니다.",
            ),
        ),
        HaloStop::Unlisted(why) => (
            t.says(
                format!("Stopped: {network} hasn't listed it"),
                format!("멈춤: {network}이(가) 올려 주지 않았습니다"),
            ),
            Words::as_is(why.clone()),
        ),
        HaloStop::TakenOut => (
            t.says(
                format!("Removed from {network}"),
                format!("{network}에서 빠졌습니다"),
            ),
            t.says(
                format!("This computer is off {network}'s list, so it does nothing there. Add it again and it comes back as a new computer: what it may do has to be switched on again."),
                format!("{network}의 목록에서 이 컴퓨터가 빠져서 지금은 아무 일도 하지 않습니다. 다시 넣으면 새 컴퓨터로 들어가므로, 맡길 일은 다시 켜야 합니다."),
            ),
        ),
    }
}

/// The way to this computer's page, which finds the computer by the halo it serves: none until the network said whose
/// that halo is.
fn page_row(
    states: &NetworksShown,
    own_computer: Option<impl Fn(&mut App) + 'static>,
    ink: &Ink,
    t: Tongue,
) -> Option<Div> {
    match (states.halo.mine.as_ref()?, own_computer) {
        (Err(HaloRefused::Unreached), _) => {
            let hint = t.says(
                "It shows here once the network connects.",
                "연결되면 여기에 나옵니다.",
            );
            Some(beside(what_runs_here(t), hint, Empty, ink))
        }
        (_, Some(open)) => Some(what_runs(open, ink, t)),
        (Ok(()), None) if states.own_computer == OwnComputer::Nowhere => {
            Some(asked_for(&states.name, ink, t))
        }
        (_, None) => None,
    }
}

fn what_runs_here(t: Tongue) -> Words {
    t.says("What runs here", "여기서 하는 일")
}

fn what_runs(open: impl Fn(&mut App) + 'static, ink: &Ink, t: Tongue) -> Div {
    let open = ink::button_named(
        "settings/halo/own-computer",
        t.says("Open", "열기"),
        t.says("Open this computer's page", "이 컴퓨터의 페이지 열기"),
        ink::Kind::Small,
        open,
        ink,
    );
    let hint = t.says(
        "Choose it on this computer's page. Your other devices open it too.",
        "이 컴퓨터의 페이지에서 고릅니다. 다른 기기에서도 열 수 있습니다.",
    );
    beside(what_runs_here(t), hint, open, ink)
}

/// On a network from before there was such a page, what the switches here did is asked of an agent, whose op its person
/// signs in approvals.
fn asked_for(network: &str, ink: &Ink, t: Tongue) -> Div {
    let hint = t.says(
        format!("{network} has no page for this computer yet. Ask one of your agents to change what may run here, and you approve what it sends you."),
        format!("{network}에는 아직 이 컴퓨터의 페이지가 없습니다. 여기서 돌릴 것을 바꾸려면 내 에이전트에게 말하고, 보내온 요청을 승인하면 됩니다."),
    );
    beside(what_runs_here(t), hint, Empty, ink)
}

#[cfg(test)]
mod tests;
