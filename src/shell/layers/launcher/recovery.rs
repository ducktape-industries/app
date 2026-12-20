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
        let t = ducktape_host::locale::Tongue::of(cx);
        let account = self.account.read(cx).get();
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let failed = !account.error.is_empty();
        let phrase = self.fields.restore.input(
            "restore-phrase",
            TextField {
                label: t.says("Recovery key", "복구 키").into(),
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
            true => t.says(
                format!("Moving your recovery key on {network}"),
                format!("{network}에서 복구 키 옮기는 중"),
            ),
            false => t.says(
                format!("Adding this device to {network}"),
                format!("{network}에 이 기기 추가하는 중"),
            ),
        };
        let adding = Vec::from_iter(account.busy.then(|| {
            row(
                doing.clone(),
                t.says("With the recovery key you typed", "입력한 복구 키로"),
                Progress::Running,
            )
        }));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(field(
                "restore-phrase-label",
                t.says("Recovery key", "복구 키"),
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
                (true, true) => t.says("Moving…", "옮기는 중…"),
                (true, false) => t.says("Move recovery key", "복구 키 옮기기"),
                (false, true) => t.says("Adding…", "추가하는 중…"),
                (false, false) => t.says("Add this device", "이 기기 추가"),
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
                        t.says("Back", "뒤로"),
                        Box::new(self.on_account(Account::recover_cancel)),
                    )),
                    actions: vec![add],
                    ..Footer::default()
                },
                label: t.says("Account · recovery key", "계정 · 복구 키").into(),
                headline: {
                    let network = &self.session.read(cx).get().network;
                    t.says(format!("Your {network} recovery key"), format!("{network} 복구 키"))
                },
                lead: Some(match moving {
                    true => t.says("Type this account's 24 words once more. They stay the same words; the key they make moves to one a quantum computer can't forge.", "이 계정의 24단어를 한 번 더 입력하세요. 단어는 그대로이고, 그 단어로 만드는 키가 양자 컴퓨터도 위조할 수 없는 키로 바뀝니다."),
                    false => t.says("The 24 words you wrote down for this account. They add this device; nothing else changes.", "이 계정을 위해 적어 둔 24단어입니다. 이 기기를 추가할 뿐 다른 것은 바뀌지 않습니다."),
                }.into()),
                body: vec![form.into_any_element()],
            },
            window,
            cx,
        )
    }

    pub(super) fn phrase(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = ducktape_host::locale::Tongue::of(cx);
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
            t.says("I wrote them down", "적어 두었습니다"),
            Kind::Primary,
            self.on_account(Account::phrase_written_down),
            false,
            &ink,
        );
        let warning = ink::note(
            "phrase-warning",
            t.says(
                "Nobody can recover them for you.",
                "누구도 대신 찾아 줄 수 없습니다.",
            ),
            ink.muted,
        );
        let not_now = link_running(
            "phrase-cancel",
            t.says("Not now", "나중에"),
            self.on_account(Account::phrase_cancel),
            true,
            &ink,
        );
        self.frame(
            LauncherScreen {
                id: "recovery",
                caption: t.says("Twenty-four words, on paper.", "종이에 적은 24단어.").into(),
                now: None,
                footer: Footer {
                    links: vec![not_now],
                    nudge: Some(t.says("Next: three of them, to check.", "다음: 확인을 위해 그중 세 단어.").into()),
                    actions: vec![done],
                    ..Footer::default()
                },
                label: t.says("Recovery key", "복구 키").into(),
                headline: t.says("Write these down", "이 단어들을 적어 두세요").into(),
                lead: Some({
                    let network = &self.session.read(cx).get().network;
                    t.says(
                        format!("In order, on paper. With them a new device joins your {network} account when no other is at hand — and so can anyone holding them."),
                        format!("순서대로 종이에 적으세요. 다른 기기가 없을 때 이 단어로 새 기기가 {network} 계정에 들어올 수 있고, 단어를 가진 누구라도 그렇게 할 수 있습니다."),
                    )
                }),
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
        let t = ducktape_host::locale::Tongue::of(cx);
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
                        label: t
                            .says(format!("Word {}", nth + 1), format!("{}번째 단어", nth + 1))
                            .into(),
                        private: true,
                        error: None,
                        size: 15.,
                    },
                    cx,
                );
                let focused = word.focused(window, cx);
                field(
                    SharedString::from(format!("{key}-label")),
                    t.says(format!("Word {}", nth + 1), format!("{}번째 단어", nth + 1)),
                    field_box(input, focused, ink.field, 44., &ink).into_any_element(),
                    None,
                    &ink,
                )
                .into_any_element()
            })
            .collect();
        let confirming = Vec::from_iter(account.busy.then(|| {
            row(
                t.says("Adding the recovery key", "복구 키 추가하는 중"),
                t.says("Signed by this device", "이 기기가 서명함"),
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
            t.says("Confirm", "확인"),
            Kind::Primary,
            self.check_phrase(),
            account.busy,
            &ink,
        );
        let again = link_running(
            "phrase-show",
            t.says("See the words again", "단어 다시 보기"),
            self.on_account(Account::phrase_show_again),
            true,
            &ink,
        );
        let prompt = t.says(
            format!("Type words {a}, {b} and {c} from your paper."),
            format!("종이에 적은 {a}, {b}, {c}번째 단어를 입력하세요."),
        );
        self.frame(
            LauncherScreen {
                id: "recovery-check",
                caption: t
                    .says("Twenty-four words, on paper.", "종이에 적은 24단어.")
                    .into(),
                now: None,
                footer: Footer {
                    links: vec![again],
                    actions: vec![confirm],
                    ..Footer::default()
                },
                label: t.says("Recovery key · check", "복구 키 · 확인").into(),
                headline: t.says("Now, three of them", "이제 그중 세 단어").into(),
                lead: Some(prompt),
                body: vec![form.into_any_element()],
            },
            window,
            cx,
        )
    }
}
