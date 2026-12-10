//! Settings › Networks' section for this computer's halo of the current network: the one local
//! switch, its state and node key, and what its owner rules for it, each switch the owner's op.
use super::setting;
use crate::a11y::Control as _;
use crate::shell::ink::{self, Ink, mono, sans};
use ducktape_host::contract::HaloStop;
use ducktape_host::session::{Halo, HaloRun, HaloState, Hosted, Ruled, Switch};
use gpui_kit::*;

pub(super) fn section(
    halo: &Entity<Halo>,
    state: &HaloState,
    on: bool,
    network: &str,
    ink: &Ink,
) -> Div {
    let head = sans(600, 11.)
        .text_color(ink.muted)
        .pt(px(16.))
        .child("THIS COMPUTER'S HALO");
    let run = setting(
        "Run a halo here",
        format!(
            "While the app is open, this computer serves {network} as a halo node. Off stops it."
        ),
        ink::switch(
            "settings/halo/run",
            "Run a halo here",
            on,
            sent(halo, move |halo, cx| halo.set_on(!on, cx)),
            ink,
        ),
        ink,
    );
    let mut rows = vec![head, run];
    if on {
        rows.push(running(halo, state, network, ink));
        rows.extend(state.key.as_deref().map(|key| key_row(key, ink)));
        rows.extend(state.refused.as_deref().map(|why| {
            ink::note(
                "settings/halo/refused",
                format!("Not done: {why}"),
                ink.danger,
            )
            .py(px(8.))
        }));
        match &state.ruled {
            None => {}
            Some(Err(why)) => rows.push(
                ink::note(
                    "settings/halo/unread",
                    format!("What you rule here could not be read: {why}"),
                    ink.danger,
                )
                .py(px(8.)),
            ),
            Some(Ok(ruled)) => rows.extend(ruled_rows(halo, ruled, network, ink)),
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

fn running(halo: &Entity<Halo>, state: &HaloState, network: &str, ink: &Ink) -> Div {
    let line = |text: String, color: Hsla| {
        mono(400, 13.)
            .text_color(color)
            .flex_1()
            .min_w_0()
            .child(text)
    };
    let row = div()
        .flex()
        .items_baseline()
        .gap(px(12.))
        .py(px(12.))
        .border_b_1()
        .border_color(ink.line);
    match &state.run {
        HaloRun::Off | HaloRun::Starting => row.child(line("Starting…".to_owned(), ink.ink)),
        HaloRun::Fetching(percent) => {
            row.child(line(format!("Getting the halo… {percent}%"), ink.ink))
        }
        HaloRun::Listed => row.child(line(format!("Running · listed on {network}"), ink.ink)),
        HaloRun::Stopped(stop) => {
            let start = sent(halo, |halo, cx| halo.start_again(cx));
            let (plain, detail) = stopped(stop, network);
            let told = div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(line(plain, ink.danger))
                .child(mono(400, 12.).text_color(ink.muted).child(detail));
            row.child(told).child(text_link(
                "settings/halo/start",
                "Start the halo",
                "Start",
                start,
                ink,
            ))
        }
    }
}

fn stopped(stop: &HaloStop, network: &str) -> (String, String) {
    match stop {
        HaloStop::Unstarted(why) => (
            "This computer couldn't start its halo.".to_owned(),
            why.clone(),
        ),
        HaloStop::Exited(said) => ("The halo stopped unexpectedly.".to_owned(), said.clone()),
        HaloStop::Unlisted(why) => (
            format!("{network} hasn't listed this halo, so it was stopped."),
            why.clone(),
        ),
    }
}

fn text_link(
    id: &'static str,
    name: &'static str,
    label: &'static str,
    run: impl Fn(&mut App) + 'static,
    ink: &Ink,
) -> impl IntoElement {
    let hover = ink.ink;
    crate::a11y::keyboard(
        sans(400, 14.)
            .id(id)
            .control(Role::Button, name)
            .underline()
            .cursor_pointer()
            .text_color(ink.muted)
            .hover(move |style| style.text_color(hover))
            .on_click(move |_, _, cx| run(cx))
            .child(label),
        ink.ink,
    )
}

fn key_row(key: &str, ink: &Ink) -> Div {
    let copied = key.to_owned();
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(12.))
        .border_b_1()
        .border_color(ink.line)
        .child(sans(500, 14.).w(px(120.)).flex_shrink_0().child("Node key"))
        .child(
            mono(400, 13.)
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(ink.muted)
                .child(key.to_owned()),
        )
        .child(ink::button(
            "settings/halo/key-copy",
            "Copy",
            ink::Kind::Small,
            move |cx: &mut App| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone())),
            false,
            ink,
        ))
}

fn ruled_rows(halo: &Entity<Halo>, ruled: &Ruled, network: &str, ink: &Ink) -> Vec<Div> {
    let attached = ruled.attached;
    let shell = ruled.shell();
    let attach = setting(
        format!("Let {network} place here"),
        format!(
            "On: each program's placers on {network} may also place here. Off: only you decide what runs here."
        ),
        ink::switch(
            "settings/halo/attach",
            format!("Let {network} place here"),
            attached,
            sent(halo, move |halo, cx| {
                halo.switch(Switch::Attach(!attached), cx)
            }),
            ink,
        ),
        ink,
    );
    let shell = setting(
        "Shell",
        "Lets programs placed here run shell commands on this computer.",
        ink::switch(
            "settings/halo/shell",
            "Shell",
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
        .child(sans(500, 14.).child("Programs"))
        .child(
            sans(400, 13.)
                .line_height(px(13. * 1.5))
                .text_color(ink.muted)
                .child(format!("Programs with halo code {network} approved. On places one here; off takes it off.")),
        );
    let rows = (ruled.programs.iter()).map(|hosted| program_row(halo, hosted, network, ink));
    [attach, shell, programs].into_iter().chain(rows).collect()
}

fn program_row(halo: &Entity<Halo>, hosted: &Hosted, network: &str, ink: &Ink) -> Div {
    let placed = hosted.slot.is_some();
    let by = match hosted.slot {
        Some(slot) if slot.by_owner => "placed by you".to_owned(),
        Some(_) => format!("placed by {network}"),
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
            mono(400, 13.)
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
