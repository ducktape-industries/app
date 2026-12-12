//! Settings › Networks' section for this computer's halo of the current network: the one local
//! switch, its state and node key, and what its owner rules for it, each switch the owner's op.
use super::networks::eyebrow;
use super::setting;
use crate::shell::ink::{self, Ink, sans};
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
    let mut rows = vec![eyebrow("This computer's halo", ink), run];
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
    let muted = ink.muted;
    let said = |title: String, color: Hsla, detail: Option<String>| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap(px(2.))
            .child(sans(500, 14.).text_color(color).child(title))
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
        HaloRun::Off | HaloRun::Starting => row.child(said("Starting…".to_owned(), ink.ink, None)),
        HaloRun::Fetching(percent) => {
            row.child(said(format!("Getting the halo… {percent}%"), ink.ink, None))
        }
        HaloRun::Listed => row.child(said(
            "Running".to_owned(),
            ink.ink,
            Some(format!("Listed on {network}")),
        )),
        HaloRun::Stopped(stop) => {
            let (title, detail) = stopped(stop, network);
            let start = ink::button_named(
                "settings/halo/start",
                "Start",
                "Start the halo",
                ink::Kind::Small,
                sent(halo, |halo, cx| halo.start_again(cx)),
                ink,
            );
            row.child(said(title, ink.danger, Some(detail)))
                .child(start)
        }
    }
}

fn stopped(stop: &HaloStop, network: &str) -> (String, String) {
    match stop {
        HaloStop::Unstarted(why) => ("Couldn't start".to_owned(), why.clone()),
        HaloStop::Exited(said) => ("Stopped unexpectedly".to_owned(), said.clone()),
        HaloStop::Unlisted(why) => (format!("Stopped: {network} hasn't listed it"), why.clone()),
    }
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
            sans(400, 13.)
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
