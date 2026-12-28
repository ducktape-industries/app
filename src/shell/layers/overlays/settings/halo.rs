//! Settings › Networks' section for this computer's halo of the current network: the app's, with its switch, state and
//! log (`feed.rs`), or the one this computer's own node runs; then its key, and the way to this computer's page in the
//! network's own view, where what it may do is ruled, or that the network has no such page.
use super::networks::eyebrow;
use super::{beside, setting};
use crate::shell::entities::NetworksShown;
use crate::shell::halo_log::drawn::show_file;
use crate::shell::ink::{self, Ink, sans, words};
use ducktape_host::contract::HaloStop;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::{Halo, HaloRefused, HaloRun, NodeHalo, OwnComputer};
use gpui_kit::*;

mod feed;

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
    let (state, on, network) = (&states.halo, states.halo_on, states.name.as_str());
    let title = eyebrow(t.says("This computer's halo", "이 컴퓨터의 halo"), ink);
    if let Some(stands) = &state.by_node {
        return div()
            .flex()
            .flex_col()
            .child(title)
            .child(of_the_node(halo, stands, network, ink, t))
            .children(on_the_network(halo, states, opens.own_computer, ink, t));
    }
    let run_here = t.says("Run a halo here", "여기서 halo 실행");
    let run = setting(
        run_here.clone(),
        t.says(
            format!("While the app is open, this computer serves {network} as a halo node. Off stops it."),
            format!("앱이 열려 있는 동안 이 컴퓨터가 {network}의 halo 노드로 일합니다. 끄면 멈춥니다."),
        ),
        ink::switch(
            "settings/halo/run",
            run_here,
            on,
            sent(halo, move |halo, cx| halo.set_on(!on, cx)),
            ink,
        ),
        ink,
    );
    let mut rows = vec![title, run];
    if on {
        rows.push(running(halo, states, ink, t));
        rows.push(log_row(&state.run, opens.log, ink, t));
        rows.extend(on_the_network(halo, states, opens.own_computer, ink, t));
    }
    div().flex().flex_col().children(rows)
}

fn on_the_network(
    halo: &Entity<Halo>,
    states: &NetworksShown,
    own_computer: Option<impl Fn(&mut App) + 'static>,
    ink: &Ink,
    t: Tongue,
) -> Vec<Div> {
    let (state, network) = (&states.halo, states.name.as_str());
    let mut rows: Vec<Div> = Vec::new();
    rows.extend(state.key.as_deref().map(|key| key_row(key, ink, t)));
    let doubt = match &state.mine {
        None => return rows,
        Some(Err(HaloRefused::Unreached)) => {
            let hint = t.says(
                "It shows here once the network connects.",
                "연결되면 여기에 나옵니다.",
            );
            rows.push(beside(what_runs_here(t), hint, Empty, ink));
            return rows;
        }
        Some(Err(HaloRefused::Said(why))) => Some(not_mine(halo, network, why, ink, t)),
        Some(Ok(())) => None,
    };
    let is_mine = doubt.is_none();
    rows.extend(doubt);
    rows.extend(match (own_computer, states.own_computer) {
        (Some(open), _) => Some(what_runs(open, ink, t)),
        (None, OwnComputer::Nowhere) if is_mine => Some(asked_for(network, ink, t)),
        (None, _) => None,
    });
    rows
}

fn sent(
    halo: &Entity<Halo>,
    run: impl Fn(&mut Halo, &mut Context<Halo>) + 'static,
) -> impl Fn(&mut App) + 'static {
    let halo = halo.clone();
    move |cx: &mut App| halo.update(cx, |halo, cx| run(halo, cx))
}

fn not_mine(halo: &Entity<Halo>, network: &str, why: &Phrase, ink: &Ink, t: Tongue) -> Div {
    let again = ink::button(
        "settings/halo/again",
        t.says("Try again", "다시 시도"),
        ink::Kind::Small,
        sent(halo, Halo::claim),
        false,
        ink,
    );
    let said = t.says(
        format!(
            "This halo is not confirmed as yours on {network}: {}",
            why.of(t)
        ),
        format!(
            "{network}에서 이 halo가 내 것인지 확인되지 않았습니다: {}",
            why.of(t)
        ),
    );
    let words = ink::note("settings/halo/not-mine", said, ink.danger);
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.))
        .py(px(8.))
        .child(words.min_w_0())
        .child(again)
}

/// Where a listed halo stands, by the halo's own link to the network and never the app's.
fn standing(network: &str, away: bool, t: Tongue) -> Words {
    match away {
        false => t.says(
            format!("Listed on {network}"),
            format!("{network}에 올라 있음"),
        ),
        true => t.says(
            format!("Can't connect to {network} right now"),
            format!("지금 {network}에 연결할 수 없습니다"),
        ),
    }
}

/// What keeps a halo that starts from being listed: its network, while it can't be reached.
fn held_up(network: &str, away: bool, t: Tongue) -> Option<Words> {
    away.then(|| standing(network, away, t))
}

/// Where a halo stands, as a row says it.
struct Said {
    title: Words,
    detail: Option<Words>,
    color: Hsla,
    waits: bool,
}

impl Said {
    fn waiting(title: Words, detail: Option<Words>, ink: &Ink) -> Self {
        Self {
            title,
            detail,
            color: ink.ink,
            waits: true,
        }
    }

    fn settled(title: Words, detail: Words, color: Hsla) -> Self {
        Self {
            title,
            detail: Some(detail),
            color,
            waits: false,
        }
    }

    fn row(self, ink: &Ink) -> Div {
        let color = self.color;
        let title = sans(500, 14.)
            .text_color(color)
            .child(ink::status("settings/halo/state", self.title));
        let spinner = (self.waits).then(|| ink::spinner("settings/halo/waiting", color));
        let detail = self.detail.map(|detail| {
            sans(400, 13.)
                .text_color(ink.muted)
                .child(words("settings/halo/detail", detail))
        });
        let said = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(title)
                    .children(spinner),
            )
            .children(detail);
        div()
            .flex()
            .items_center()
            .gap(px(12.))
            .py(px(12.))
            .border_b_1()
            .border_color(ink.line)
            .child(said)
    }
}

fn running(halo: &Entity<Halo>, states: &NetworksShown, ink: &Ink, t: Tongue) -> Div {
    let state = &states.halo;
    match &state.run {
        HaloRun::Off | HaloRun::Starting => {
            let held_up = held_up(&states.name, state.away, t);
            Said::waiting(t.says("Starting", "시작하는 중"), held_up, ink).row(ink)
        }
        HaloRun::Listed => {
            let detail = standing(&states.name, state.away, t);
            Said::settled(t.says("Running", "실행 중"), detail, ink.ink).row(ink)
        }
        HaloRun::Stopped(stop) => {
            let (title, detail) = stopped(stop, &states.name, t);
            let (color, start, start_named) = match stop {
                HaloStop::TakenOut => (
                    ink.ink,
                    t.says("Add again", "다시 넣기"),
                    t.says("Add this computer again", "이 컴퓨터 다시 넣기"),
                ),
                _ => (
                    ink.danger,
                    t.says("Start", "시작"),
                    t.says("Start the halo", "halo 시작"),
                ),
            };
            let start = ink::button_named(
                "settings/halo/start",
                start,
                start_named,
                ink::Kind::Small,
                sent(halo, |halo, cx| halo.start_again(cx)),
                ink,
            );
            Said::settled(title, detail, color).row(ink).child(start)
        }
    }
}

fn of_the_node(halo: &Entity<Halo>, stands: &NodeHalo, network: &str, ink: &Ink, t: Tongue) -> Div {
    let unsettled = |title: Words, why: Words| {
        let again = ink::button(
            "settings/halo/ask-again",
            t.says("Try again", "다시 시도"),
            ink::Kind::Small,
            sent(halo, Halo::ask_node_again),
            false,
            ink,
        );
        Said::settled(title, why, ink.danger).row(ink).child(again)
    };
    match stands {
        NodeHalo::Runs => {
            let detail = t.says(
                format!("This computer's {network} node runs it, also while the app is closed."),
                format!("이 컴퓨터의 {network} 노드가 함께 돌립니다. 앱을 닫아도 계속 돕니다."),
            );
            Said::settled(t.says("Running", "실행 중"), detail, ink.ink).row(ink)
        }
        NodeHalo::Asked => {
            let detail = t.says(
                format!("This computer's {network} node runs it."),
                format!("이 컴퓨터의 {network} 노드가 함께 돌립니다."),
            );
            Said::waiting(t.says("Starting", "시작하는 중"), Some(detail), ink).row(ink)
        }
        NodeHalo::Down => {
            let detail = t.says(
                format!("It runs with this computer's {network} node, which isn't running."),
                format!(
                    "이 컴퓨터의 {network} 노드와 함께 돕니다. 지금은 노드가 돌고 있지 않습니다."
                ),
            );
            Said::settled(t.says("Not running", "꺼짐"), detail, ink.muted).row(ink)
        }
        NodeHalo::Unlisted(why) => {
            let title = t.says(
                format!("{network} doesn't list it now"),
                format!("지금 {network}에 올라 있지 않습니다"),
            );
            unsettled(title, Words::as_is(why.clone()))
        }
        NodeHalo::Unsaid(why) => {
            let title = t.says(
                format!("This computer's {network} node didn't say which halo it runs"),
                format!("이 컴퓨터의 {network} 노드가 어떤 halo를 돌리는지 확인하지 못했습니다"),
            );
            unsettled(title, why.of(t).clone())
        }
        NodeHalo::Unread(why) => {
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

fn log_row(run: &HaloRun, open_log: impl Fn(&mut App) + 'static, ink: &Ink, t: Tongue) -> Div {
    let title = t.says("Halo log", "halo 로그");
    let halos = ducktape_host::contract::os().halos();
    let log = halos.map_or_else(|| Err(Phrase::default()), |halos| halos.log());
    let row = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .py(px(12.))
        .border_b_1()
        .border_color(ink.line);
    let log = match log {
        Ok(log) => log,
        Err(why) => {
            let title = sans(500, 14.).child(words("settings/halo/log", title));
            return row.child(title).child(ink::note(
                "settings/halo/no-log",
                t.says(
                    format!("The log could not be opened: {}", why.of(t)),
                    format!("로그를 열지 못했습니다: {}", why.of(t)),
                ),
                ink.danger,
            ));
        }
    };
    let path = log.path().display();
    let hint = t.says(
        format!("What the halo does, as it happens. Every line is kept in {path}"),
        format!("halo가 하는 일이 일어나는 대로 이어집니다. 모든 줄은 이 파일에 남습니다: {path}"),
    );
    let head = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            sans(500, 14.)
                .flex_1()
                .child(words("settings/halo/log", title)),
        )
        .child(ink::button_named(
            "settings/halo/log-window",
            t.says("Open in a window", "창으로 열기"),
            t.says("Open the halo log in a window", "halo 로그를 창으로 열기"),
            ink::Kind::Small,
            open_log,
            ink,
        ))
        .child(show_file(&*log, ink, t));
    row.child(head)
        .child(ink::note("settings/halo/log-hint", hint, ink.muted))
        .child(feed::Feed {
            log,
            run: run.clone(),
            ink: *ink,
            t,
        })
}

fn key_row(key: &str, ink: &Ink, t: Tongue) -> Div {
    let copied = key.to_owned();
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(12.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            sans(500, 14.)
                .w(px(120.))
                .flex_shrink_0()
                .child(words("settings/halo/key", t.says("Halo key", "halo 키"))),
        )
        .child(
            sans(400, 13.)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(ink.muted)
                .child(words(
                    "settings/halo/key/value",
                    Words::as_is(key.to_owned()),
                )),
        )
        .child(
            ink::copy_button(
                "settings/halo/key-copy",
                t.says("Copy", "복사"),
                copied,
                ink,
            )
            .named(t.says("Copy the halo key", "halo 키 복사")),
        )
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
        "This computer's page has what may run here, for whom, and what you allow. Your other devices open it too.",
        "여기서 무엇을 누구를 위해 돌릴지, 무엇을 허용할지는 이 컴퓨터의 페이지에서 정합니다. 다른 기기에서도 열 수 있습니다.",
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
mod tests {
    use super::{Tongue, held_up, standing};

    #[test]
    fn a_halo_is_said_to_be_listed_only_while_it_reaches_its_network() {
        let said = |away| standing("testpond", away, Tongue::English);
        assert_eq!(said(false), "Listed on testpond");
        assert_eq!(said(true), "Can't connect to testpond right now");
    }

    #[test]
    fn a_halo_that_starts_says_so_when_its_network_is_out_of_reach() {
        let said = |away| held_up("testpond", away, Tongue::English);
        assert_eq!(said(false), None);
        assert_eq!(
            said(true),
            Some(standing("testpond", true, Tongue::English))
        );
    }
}
