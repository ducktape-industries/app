//! A question or an act that takes a whole screen of the shell: Settings stacks its parts in the pane, the launcher
//! sets them in its own frame. Forgetting a network is asked here; ending one is drawn in `teardown`.

use super::super::entities::{Forgets, Windows};
use super::super::ink::*;
use ducktape_host::locale::{Phrase, Tongue, Words};
use ducktape_host::session::{ForgetAsk, KnownNetwork, NetworkAction, Session};
use gpui_kit::*;

const COMPUTER: Phrase = crate::sentences::computer;

pub(super) struct Sheet {
    pub(super) title: Words,
    pub(super) lead: Words,
    pub(super) body: Vec<AnyElement>,
    pub(super) verbs: Vec<AnyElement>,
}

impl Sheet {
    pub(super) fn stacked(self, id: &'static str, ink: &Ink) -> AnyElement {
        let Sheet {
            title,
            lead,
            body,
            verbs,
        } = self;
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(24.))
            .text_color(ink.ink)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(crate::a11y::heading(
                        sans(600, TITLE).id(SharedString::from(format!("{id}-title"))),
                        2,
                        title,
                    ))
                    .child(
                        crate::a11y::live(
                            note_text(ink.muted).id(SharedString::from(format!("{id}-lead"))),
                            Role::Status,
                            accesskit::Live::Polite,
                            lead.clone(),
                        )
                        .child(lead),
                    ),
            )
            .children(body)
            .child(div().flex().justify_end().gap(px(12.)).children(verbs))
            .into_any_element()
    }
}

/// Where the question before a network is forgotten leads: `kept` once it is cancelled, `gone` as the network goes.
pub(super) struct Answers {
    pub(super) windows: Entity<Windows>,
    pub(super) from: Entity<Session>,
    pub(super) kept: Box<dyn Fn(&mut App)>,
    pub(super) gone: Box<dyn Fn(&mut App)>,
}

pub(super) fn forgetting(
    network: &KnownNetwork,
    forgets: Forgets,
    answers: Answers,
    ink: &Ink,
    t: Tongue,
) -> Sheet {
    let (leaves, t) = (forgets == Forgets::Leaving, t.asking());
    let ForgetAsk {
        title,
        said,
        forget,
    } = network.asks_to_forget(leaves, COMPUTER, t);
    let Answers {
        windows,
        from,
        kept,
        gone,
    } = answers;
    let node = network.node().to_owned();
    let forget = button(
        "forget-yes",
        forget,
        Kind::Danger,
        move |cx| {
            gone(cx);
            let leave = NetworkAction::Leave(node.clone());
            windows.update(cx, |windows, cx| windows.act(leave, &from, cx))
        },
        false,
        ink,
    );
    let cancel = button(
        "forget-cancel",
        say!(t, cancel),
        Kind::Secondary,
        kept,
        false,
        ink,
    );
    Sheet {
        title,
        lead: said,
        body: Vec::new(),
        verbs: vec![cancel, forget],
    }
}
