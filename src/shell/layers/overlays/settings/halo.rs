//! Settings › Networks' section for this computer's halo of the current network: the app's, with the one local switch,
//! its state and the halos' log as it is written (`feed.rs`), or the one this computer's own node runs, as that node
//! stands; then its key and what its owner rules for it, each switch the owner's op.
use super::networks::eyebrow;
use super::{beside, setting};
use crate::shell::entities::NetworksShown;
use crate::shell::halo_log::drawn::show_file;
use crate::shell::ink::{self, Ink, sans, words};
use ducktape_host::contract::HaloStop;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::{Halo, HaloRefused, HaloRun, Hosted, NodeHalo, Ruled, Switch};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

mod feed;

pub(super) fn section(
    halo: &Entity<Halo>,
    states: &NetworksShown,
    open_log: impl Fn(&mut App) + 'static,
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
            .children(rules(halo, states, ink, t));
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
        rows.push(log_row(&state.run, open_log, ink, t));
        rows.extend(rules(halo, states, ink, t));
    }
    div().flex().flex_col().children(rows)
}

fn rules(halo: &Entity<Halo>, states: &NetworksShown, ink: &Ink, t: Tongue) -> Vec<Div> {
    let (state, network) = (&states.halo, states.name.as_str());
    let mut rows: Vec<Div> = Vec::new();
    rows.extend(state.key.as_deref().map(|key| key_row(key, ink, t)));
    rows.extend(state.refused.as_ref().map(|why| {
        ink::undone(
            "settings/halo/refused",
            not_done(why, network, t),
            tone(why, ink),
        )
    }));
    match &state.ruled {
        None => {}
        Some(Err(HaloRefused::Unreached)) => rows.push(beside(
            t.says("What runs here", "배치 설정"),
            t.says(
                "It shows here once the network connects.",
                "연결되면 여기에 나옵니다.",
            ),
            Empty,
            ink,
        )),
        Some(Err(HaloRefused::Said(why))) => rows.push(unread(halo, why, ink, t)),
        Some(Ok(ruled)) => {
            rows.extend(ruled.no_account.as_deref().map(|why| {
                ink::note(
                    "settings/halo/no-account",
                    t.says(
                        format!("This computer cannot write to {network}: {why}"),
                        format!("이 컴퓨터는 {network}에 아무것도 쓸 수 없습니다: {why}"),
                    ),
                    ink.danger,
                )
                .py(px(8.))
            }));
            rows.extend(ruled_rows(halo, ruled, network, ink, t))
        }
    }
    rows
}

fn sent(
    halo: &Entity<Halo>,
    run: impl Fn(&mut Halo, &mut Context<Halo>) + 'static,
) -> impl Fn(&mut App) + 'static {
    let halo = halo.clone();
    move |cx: &mut App| halo.update(cx, |halo, cx| run(halo, cx))
}

fn tone(why: &HaloRefused, ink: &Ink) -> Hsla {
    match why {
        HaloRefused::Unreached => ink.muted,
        HaloRefused::Said(_) => ink.danger,
    }
}

fn not_done(why: &HaloRefused, network: &str, t: Tongue) -> Words {
    match why {
        HaloRefused::Unreached => t.says(
            format!("Can't connect to {network}, so this may not be done. If it was, it shows here by itself."),
            format!("{network}에 연결할 수 없어 바뀌었는지 알 수 없습니다. 바뀌었다면 여기에 저절로 나옵니다."),
        ),
        HaloRefused::Said(why) => t.says(
            format!("Not done: {}", why.of(t)),
            format!("하지 못했습니다: {}", why.of(t)),
        ),
    }
}

fn unread(halo: &Entity<Halo>, why: &Phrase, ink: &Ink, t: Tongue) -> Div {
    let again = ink::button(
        "settings/halo/again",
        t.says("Try again", "다시 시도"),
        ink::Kind::Small,
        sent(halo, Halo::read),
        false,
        ink,
    );
    let said = t.says(
        format!("What you rule here could not be read: {}", why.of(t)),
        format!("여기서 정한 설정을 읽지 못했습니다: {}", why.of(t)),
    );
    let words = ink::note("settings/halo/unread", said, ink.danger);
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
            let start = ink::button_named(
                "settings/halo/start",
                t.says("Start", "시작"),
                t.says("Start the halo", "halo 시작"),
                ink::Kind::Small,
                sent(halo, |halo, cx| halo.start_again(cx)),
                ink,
            );
            Said::settled(title, detail, ink.danger)
                .row(ink)
                .child(start)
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

fn ruled_rows(halo: &Entity<Halo>, ruled: &Ruled, network: &str, ink: &Ink, t: Tongue) -> Vec<Div> {
    let attached = ruled.attached;
    let shell = ruled.shell();
    let let_place = t.says(
        format!("Let {network} place here"),
        format!("{network}이(가) 여기에 배치하도록 허용"),
    );
    let attach = setting(
        let_place.clone(),
        t.says(
            format!("On: each program's placers on {network} may also place here. Off: only you decide what runs here."),
            format!("켜면 {network}에서 각 프로그램을 배치하는 이들도 여기에 배치할 수 있습니다. 끄면 여기서 무엇을 돌릴지 나만 정합니다."),
        ),
        ink::switch(
            "settings/halo/attach",
            let_place,
            attached,
            sent(halo, move |halo, cx| {
                halo.switch(Switch::Attach(!attached), cx)
            }),
            ink,
        ),
        ink,
    );
    let shell = setting(
        t.says("Shell", "셸"),
        t.says(
            "Lets programs placed here run shell commands on this computer.",
            "여기에 배치된 프로그램이 이 컴퓨터에서 셸 명령을 실행하게 합니다.",
        ),
        ink::switch(
            "settings/halo/shell",
            t.says("Shell", "셸"),
            shell,
            sent(halo, move |halo, cx| halo.switch(Switch::Shell(!shell), cx)),
            ink,
        ),
        ink,
    );
    let programs = div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .pt(px(16.))
        .pb(px(8.))
        .child(sans(500, 14.).child(words(
            "settings/halo/programs",
            t.says("Programs", "프로그램"),
        )))
        .child(
            sans(400, 13.)
                .line_height(px(13. * 1.5))
                .text_color(ink.muted)
                .child(words("settings/halo/programs/hint", t.says(
                    format!("Programs with halo code {network} approved. On places one here; off takes it off."),
                    format!("{network}이(가) 승인한 halo 코드가 있는 프로그램입니다. 켜면 여기에 배치하고, 끄면 내립니다."),
                ))),
        );
    let rows = (ruled.programs.iter()).map(|hosted| program_row(halo, hosted, network, ink, t));
    [attach, shell, programs].into_iter().chain(rows).collect()
}

fn program_row(halo: &Entity<Halo>, hosted: &Hosted, network: &str, ink: &Ink, t: Tongue) -> Div {
    let placed = hosted.slot.is_some();
    let by = match hosted.slot {
        Some(slot) if slot.by_owner => Some(t.says("placed by you", "내가 배치함")),
        Some(_) => Some(t.says(
            format!("placed by {network}"),
            format!("{network}이(가) 배치함"),
        )),
        None => None,
    };
    let named =
        |part: &str| SharedString::from(format!("settings/halo/program/{}{part}", hosted.program));
    let program = hosted.program.clone();
    let flip = sent(halo, move |halo, cx| {
        halo.switch(Switch::Program(program.clone(), !placed), cx)
    });
    (div().flex().flex_wrap().items_center())
        .gap_x(px(12.))
        .gap_y(px(4.))
        .pl(px(16.))
        .py(px(10.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            sans(400, 14.)
                .w(px(200.))
                .flex_shrink_0()
                .child(words(named("/name"), Words::as_is(hosted.program.clone()))),
        )
        .child(
            sans(400, 12.)
                .flex_1()
                .min_w(px(80.))
                .text_color(ink.muted)
                .children(by.clone().map(|by| words(named("/by"), by))),
        )
        .child(
            ink::switch(
                named(""),
                t.says(
                    format!("Place {}", hosted.program),
                    format!("{} 배치", hosted.program),
                ),
                placed,
                flip,
                ink,
            )
            .when_some(by, |switch, by| switch.aria_description(by)),
        )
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
