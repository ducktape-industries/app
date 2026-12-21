//! Settings › Networks' section for this computer's halo of the current network: the one local
//! switch, its state, the halos' newest log lines and the app's log, its node key, and what its
//! owner rules for it, each switch the owner's op.
use super::networks::eyebrow;
use super::setting;
use crate::shell::ink::{self, Ink, mono, sans, words};
use ducktape_host::contract::HaloStop;
use ducktape_host::locale::Tongue;
use ducktape_host::session::{Halo, HaloRun, HaloState, Hosted, Ruled, SAID_LINES, Switch};
use gpui_kit::*;
use std::collections::VecDeque;

pub(super) fn section(
    halo: &Entity<Halo>,
    state: &HaloState,
    on: bool,
    network: &str,
    ink: &Ink,
    t: Tongue,
) -> Div {
    let run_here = t.says("Run a halo here", "여기서 halo 실행");
    let run = setting(
        run_here,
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
    let mut rows = vec![
        eyebrow(t.says("This computer's halo", "이 컴퓨터의 halo"), ink),
        run,
    ];
    if on {
        rows.push(running(halo, state, network, ink, t));
        rows.push(log_row(&state.said, ink, t));
        rows.extend(state.key.as_deref().map(|key| key_row(key, ink, t)));
        rows.extend(state.refused.as_deref().map(|why| {
            ink::note(
                "settings/halo/refused",
                t.says(
                    format!("Not done: {why}"),
                    format!("하지 못했습니다: {why}"),
                ),
                ink.danger,
            )
            .py(px(8.))
        }));
        match &state.ruled {
            None => {}
            Some(Err(why)) => rows.push(
                ink::note(
                    "settings/halo/unread",
                    t.says(
                        format!("What you rule here could not be read: {why}"),
                        format!("여기서 정한 설정을 읽지 못했습니다: {why}"),
                    ),
                    ink.danger,
                )
                .py(px(8.)),
            ),
            Some(Ok(ruled)) => rows.extend(ruled_rows(halo, ruled, network, ink, t)),
        }
    }
    div().flex().flex_col().children(rows)
}

fn sent(
    halo: &Entity<Halo>,
    run: impl Fn(&mut Halo, &mut Context<Halo>) + 'static,
) -> impl Fn(&mut App) + 'static {
    let halo = halo.clone();
    move |cx: &mut App| halo.update(cx, |halo, cx| run(halo, cx))
}

fn running(halo: &Entity<Halo>, state: &HaloState, network: &str, ink: &Ink, t: Tongue) -> Div {
    let muted = ink.muted;
    let waits = matches!(state.run, HaloRun::Off | HaloRun::Starting);
    let said = |title: String, color: Hsla, detail: Option<String>| {
        div()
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
                    .child(sans(500, 14.).text_color(color).child(title))
                    .children(waits.then(|| ink::spinner("settings/halo/waiting", color))),
            )
            .children(detail.map(|detail| sans(400, 13.).text_color(muted).child(detail)))
    };
    let row = div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(12.))
        .border_b_1()
        .border_color(ink.line);
    match &state.run {
        HaloRun::Off | HaloRun::Starting => row.child(said(
            t.says("Starting", "시작하는 중").to_owned(),
            ink.ink,
            None,
        )),
        HaloRun::Listed => row.child(said(
            t.says("Running", "실행 중").to_owned(),
            ink.ink,
            Some(t.says(
                format!("Listed on {network}"),
                format!("{network}에 올라 있음"),
            )),
        )),
        HaloRun::Stopped(stop) => {
            let (title, detail) = stopped(stop, network, t);
            let start = ink::button_named(
                "settings/halo/start",
                t.says("Start", "시작"),
                t.says("Start the halo", "halo 시작"),
                ink::Kind::Small,
                sent(halo, |halo, cx| halo.start_again(cx)),
                ink,
            );
            row.child(said(title, ink.danger, Some(detail)))
                .child(start)
        }
    }
}

fn stopped(stop: &HaloStop, network: &str, t: Tongue) -> (String, String) {
    match stop {
        HaloStop::Unstarted(why) => (
            t.says("Couldn't start", "시작하지 못했습니다").to_owned(),
            why.clone(),
        ),
        HaloStop::Failed(said) => (
            t.says("Stopped on an error", "오류로 멈췄습니다")
                .to_owned(),
            said.clone(),
        ),
        HaloStop::Crashed(said) => (
            t.says("The halo crashed", "halo가 비정상 종료했습니다")
                .to_owned(),
            said.clone(),
        ),
        HaloStop::Ended => (
            t.says("Stopped by itself", "스스로 멈췄습니다").to_owned(),
            t.says(
                "It ended without being asked to and without an error. Start runs it again.",
                "요청도 오류도 없이 끝났습니다. 시작을 누르면 다시 돕니다.",
            )
            .to_owned(),
        ),
        HaloStop::Unlisted(why) => (
            t.says(
                format!("Stopped: {network} hasn't listed it"),
                format!("멈춤: {network}이(가) 올려 주지 않았습니다"),
            ),
            why.clone(),
        ),
    }
}

#[cfg(target_os = "macos")]
const SHOW_LOG: (&str, &str) = ("Show in Finder", "Finder에서 보기");
#[cfg(not(target_os = "macos"))]
const SHOW_LOG: (&str, &str) = ("Show in folder", "폴더에서 보기");

fn log_row(said: &VecDeque<String>, ink: &Ink, t: Tongue) -> Div {
    #[cfg(not(target_arch = "wasm32"))]
    let log = crate::backend::app_log_path().ok();
    #[cfg(target_arch = "wasm32")]
    let log: Option<std::path::PathBuf> = None;
    let shown = log.as_ref().map(|path| path.display().to_string());
    let mut buttons = vec![
        ink::copy_button(
            "settings/halo/lines-copy",
            t.says("Copy lines", "줄 복사"),
            said.iter().cloned().collect::<Vec<_>>().join("\n"),
            ink,
        )
        .into_any_element(),
    ];
    if let Some(path) = log {
        let opened = path.clone();
        buttons.push(ink::button_named(
            "settings/halo/log-open",
            t.says("Open log", "로그 열기"),
            t.says("Open the app's log", "앱 로그 열기"),
            ink::Kind::Small,
            move |cx| cx.open_with_system(&opened),
            ink,
        ));
        let show = t.says(SHOW_LOG.0, SHOW_LOG.1);
        buttons.push(ink::button_named(
            "settings/halo/log-show",
            show,
            show,
            ink::Kind::Small,
            move |cx| cx.reveal_path(&path),
            ink,
        ));
    }
    let head = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(
            sans(500, 14.)
                .flex_1()
                .child(t.says("Halo log", "halo 로그")),
        )
        .children(buttons);
    let hint = match shown {
        Some(log) => t.says(
            format!("The halo runs inside this app and writes into its log, {log}. Its newest {SAID_LINES} lines:"),
            format!("halo는 이 앱 안에서 돌며 앱 로그 {log}에 씁니다. 가장 최근 {SAID_LINES}줄:"),
        ),
        None => t.says(
            format!("The halo's newest {SAID_LINES} lines:"),
            format!("halo의 가장 최근 {SAID_LINES}줄:"),
        ),
    };
    let lines = match said.is_empty() {
        true => ink::note(
            "settings/halo/no-lines",
            t.says("No lines yet", "아직 줄이 없습니다"),
            ink.muted,
        ),
        false => div()
            .flex()
            .flex_col()
            .p(px(12.))
            .rounded(px(6.))
            .border_1()
            .border_color(ink.line)
            .bg(ink.surface)
            .children(said.iter().enumerate().map(|(n, line)| {
                mono(400, 12.)
                    .text_color(ink.ink)
                    .child(words(("settings/halo/line", n), line.clone()))
            })),
    };
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .py(px(12.))
        .border_b_1()
        .border_color(ink.line)
        .child(head)
        .child(ink::note("settings/halo/log-hint", hint, ink.muted))
        .child(lines)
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
                .child(t.says("Node key", "노드 키")),
        )
        .child(
            sans(400, 13.)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(ink.muted)
                .child(key.to_owned()),
        )
        .child(ink::copy_button(
            "settings/halo/key-copy",
            t.says("Copy", "복사"),
            copied,
            ink,
        ))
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
        .child(sans(500, 14.).child(t.says("Programs", "프로그램")))
        .child(
            sans(400, 13.)
                .line_height(px(13. * 1.5))
                .text_color(ink.muted)
                .child(t.says(
                    format!("Programs with halo code {network} approved. On places one here; off takes it off."),
                    format!("{network}이(가) 승인한 halo 코드가 있는 프로그램입니다. 켜면 여기에 배치하고, 끄면 내립니다."),
                )),
        );
    let rows = (ruled.programs.iter()).map(|hosted| program_row(halo, hosted, network, ink, t));
    [attach, shell, programs].into_iter().chain(rows).collect()
}

fn program_row(halo: &Entity<Halo>, hosted: &Hosted, network: &str, ink: &Ink, t: Tongue) -> Div {
    let placed = hosted.slot.is_some();
    let by = match hosted.slot {
        Some(slot) if slot.by_owner => t.says("placed by you", "내가 배치함").to_owned(),
        Some(_) => t.says(
            format!("placed by {network}"),
            format!("{network}이(가) 배치함"),
        ),
        None => String::new(),
    };
    let program = hosted.program.clone();
    let flip = sent(halo, move |halo, cx| {
        halo.switch(Switch::Program(program.clone(), !placed), cx)
    });
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .pl(px(16.))
        .py(px(10.))
        .border_b_1()
        .border_color(ink.line)
        .child(
            sans(400, 14.)
                .w(px(200.))
                .flex_shrink_0()
                .child(hosted.program.clone()),
        )
        .child(
            sans(400, 12.)
                .flex_1()
                .min_w_0()
                .text_color(ink.muted)
                .child(by),
        )
        .child(ink::switch(
            SharedString::from(format!("settings/halo/program/{}", hosted.program)),
            hosted.program.clone(),
            placed,
            flip,
            ink,
        ))
}
