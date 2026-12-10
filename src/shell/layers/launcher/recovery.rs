//! The launcher's recovery-key screens: type an account's 24 words to add
//! this device (`recover`); a new key's words shown once (`phrase`), then
//! three of them asked back (`phrase_check`).

use super::super::super::entities::{Account, Progress};
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{Footer, LauncherLayer, LauncherScreen, row, step_rows};
use crate::a11y::Control as _;
use gpui_kit::*;

impl LauncherLayer {
    pub(super) fn recover(&self, window: &mut Window, cx: &App) -> AnyElement {
        let account = self.account.read(cx).get();
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let failed = !account.error.is_empty();
        let phrase = self.fields.restore.input(
            "restore-phrase",
            TextField {
                label: "Recovery key".into(),
                private: true,
                error: failed.then(|| account.error.clone()),
                size: 15.,
            },
            cx,
        );
        let focused = self.fields.restore.focused(window, cx);
        let network = self.session.read(cx).get().network.clone();
        let moving = account.recover_moves_words();
        let doing = match moving {
            true => format!("Moving your recovery key on {network}"),
            false => format!("Adding this device to {network}"),
        };
        let adding = Vec::from_iter(account.busy.then(|| {
            row(
                doing.clone(),
                "With the recovery key you typed",
                Progress::Running,
            )
        }));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(field(
                "restore-phrase-label",
                "Recovery key",
                field_box(
                    phrase,
                    focused,
                    match failed {
                        true => ink.danger,
                        false => ink.field,
                    },
                    44.,
                    &ink,
                )
                .into_any_element(),
                failed.then(|| alert("unlock-error", account.error.clone(), &ink)),
                &ink,
            ))
            .children(step_rows(&adding, &ink));
        let add = ink::button(
            "recover-submit",
            match (moving, account.busy) {
                (true, true) => "Moving…",
                (true, false) => "Move recovery key",
                (false, true) => "Adding…",
                (false, false) => "Add this device",
            },
            Kind::Primary,
            self.with_field(&self.fields.restore, Account::recover_with),
            Press::busy(account.busy),
            &ink,
        );
        self.frame(
            LauncherScreen {
                id: "recover",
                caption: self.node_caption(cx),
                now: account.busy.then_some(doing),
                footer: Footer {
                    back: Some((
                        "recover-back",
                        "Back",
                        Box::new(self.on_account(Account::recover_cancel)),
                    )),
                    actions: vec![add],
                    ..Footer::default()
                },
                label: "Account · recovery key".into(),
                headline: format!("Your {} recovery key", self.session.read(cx).get().network),
                lead: Some(match moving {
                    true => "Type this account's 24 words once more. They stay the same words; the key they make moves to one a quantum computer can't forge.",
                    false => "The 24 words you wrote down for this account. They add this device; nothing else changes.",
                }.into()),
                body: vec![form.into_any_element()],
            },
            window,
            cx,
        )
    }

    pub(super) fn phrase(&self, window: &mut Window, cx: &App) -> AnyElement {
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let phrase = self
            .account
            .read(cx)
            .phrase()
            .map_or("", |phrase| phrase.as_str());
        let words: Vec<&str> = phrase.split_whitespace().collect();
        let per_column = words.len().div_ceil(3).max(1);
        let columns = words.chunks(per_column).enumerate().map(|(column, chunk)| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .children(chunk.iter().enumerate().map(|(row, word)| {
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(10.))
                        .py(px(6.))
                        .border_b_1()
                        .border_color(ink.line)
                        .child(
                            mono(400, 12.)
                                .text_color(ink.muted)
                                .w(px(18.))
                                .child(format!("{}", column * per_column + row + 1)),
                        )
                        .child(sans(400, 15.).child(word.to_string()))
                }))
        });
        let sheet = crate::a11y::private(
            div()
                .id("phrase")
                .control(Role::Group, phrase.to_owned())
                .flex()
                .gap(px(24.))
                .children(columns),
        );
        let done = ink::button(
            "phrase-done",
            "I wrote them down",
            Kind::Primary,
            self.on_account(Account::phrase_written_down),
            false,
            &ink,
        );
        let warning = ink::note(
            "phrase-warning",
            "Nobody can recover them for you.",
            ink.muted,
        );
        let not_now = link_running(
            "phrase-cancel",
            "Not now",
            self.on_account(Account::phrase_cancel),
            true,
            &ink,
        );
        self.frame(
            LauncherScreen {
                id: "recovery",
                caption: "Twenty-four words, on paper.".into(),
                now: None,
                footer: Footer {
                    links: vec![not_now],
                    nudge: Some("Next: three of them, to check.".into()),
                    actions: vec![done],
                    ..Footer::default()
                },
                label: "Recovery key".into(),
                headline: "Write these down".into(),
                lead: Some(format!(
                "In order, on paper. With them a new device joins your {} account when no other is at hand — and so can anyone holding them.",
                self.session.read(cx).get().network
            )),
                body: vec![sheet.into_any_element(), warning.into_any_element()],
            },
            window,
            cx,
        )
    }

    pub(super) fn phrase_check(
        &self,
        asked: [usize; 3],
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
        let account = self.account.read(cx).get();
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let keys = ["phrase-word-1", "phrase-word-2", "phrase-word-3"];
        let [a, b, c] = asked.map(|nth| nth + 1);
        let rows: Vec<_> = (self.fields.words.iter().zip(keys))
            .zip(asked)
            .map(|((word, key), nth)| {
                let input = word.input(
                    key,
                    TextField {
                        label: format!("Word {}", nth + 1).into(),
                        private: true,
                        error: None,
                        size: 15.,
                    },
                    cx,
                );
                let focused = word.focused(window, cx);
                field(
                    SharedString::from(format!("{key}-label")),
                    format!("Word {}", nth + 1),
                    field_box(input, focused, ink.field, 44., &ink).into_any_element(),
                    None,
                    &ink,
                )
                .into_any_element()
            })
            .collect();
        let confirming = Vec::from_iter(account.busy.then(|| {
            row(
                "Adding the recovery key",
                "Signed by this device",
                Progress::Running,
            )
        }));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .children(rows)
            .children(
                (!account.error.is_empty())
                    .then(|| alert("unlock-error", account.error.clone(), &ink)),
            )
            .children(step_rows(&confirming, &ink));
        let confirm = ink::button(
            "phrase-check",
            "Confirm",
            Kind::Primary,
            self.check_phrase(),
            account.busy,
            &ink,
        );
        let again = link_running(
            "phrase-show",
            "See the words again",
            self.on_account(Account::phrase_show_again),
            true,
            &ink,
        );
        let prompt = format!("Type words {a}, {b} and {c} from your paper.");
        self.frame(
            LauncherScreen {
                id: "recovery-check",
                caption: "Twenty-four words, on paper.".into(),
                now: None,
                footer: Footer {
                    links: vec![again],
                    actions: vec![confirm],
                    ..Footer::default()
                },
                label: "Recovery key · check".into(),
                headline: "Now, three of them".into(),
                lead: Some(prompt),
                body: vec![form.into_any_element()],
            },
            window,
            cx,
        )
    }
}
