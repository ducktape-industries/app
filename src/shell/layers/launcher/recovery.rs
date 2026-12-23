//! The launcher's recovery-key screens: an account's words typed to add this device, or once more on the
//! account for what they do not do yet (`recover`); a new key's words shown once (`phrase`), then three of
//! them asked back (`phrase_check`).

use super::super::super::entities::{Account, Progress};
use super::super::super::ink::{self, *};
use super::super::fields::TextField;
use super::{Footer, LauncherLayer, LauncherScreen, row, step_rows};
use crate::a11y::Control as _;
use ducktape_host::backend::Retype;
use gpui_kit::*;

impl LauncherLayer {
    pub(super) fn recover(
        &self,
        retype: Option<Retype>,
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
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
                label: t.says("Recovery key", "복구 키"),
                private: true,
                error: failed.then(|| account.error.of(t).clone()),
                size: 15.,
            },
            cx,
        );
        let focused = self.fields.restore.focused(window, cx);
        let network = self.session.read(cx).get().network.clone();
        let doing = match retype {
            Some(Retype::OpenMessages) => t.says(
                format!("Letting your recovery key open messages on {network}"),
                format!("{network}에서 복구 키로 메시지도 열 수 있게 하는 중"),
            ),
            Some(Retype::Move) => t.says(
                format!("Moving your recovery key on {network}"),
                format!("{network}에서 복구 키 옮기는 중"),
            ),
            None => t.says(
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
                failed.then(|| alert("unlock-error", account.error.of(t).clone(), &ink)),
                &ink,
            ))
            .children(step_rows(&adding, &ink));
        let add = ink::button(
            "recover-submit",
            match (retype, account.busy) {
                (Some(Retype::OpenMessages), true) => t.says("Setting up", "설정하는 중"),
                (Some(Retype::OpenMessages), false) => {
                    t.says("Open messages too", "메시지도 열 수 있게 하기")
                }
                (Some(Retype::Move), true) => t.says("Moving", "옮기는 중"),
                (Some(Retype::Move), false) => t.says("Move recovery key", "복구 키 옮기기"),
                (None, true) => t.says("Adding", "추가하는 중"),
                (None, false) => t.says("Add this device", "이 기기 추가"),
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
                label: t.says("Account · recovery key", "계정 · 복구 키"),
                headline: {
                    let network = &self.session.read(cx).get().network;
                    t.says(format!("Your {network} recovery key"), format!("{network} 복구 키"))
                },
                lead: Some(match retype {
                    Some(Retype::OpenMessages) => t.says("Type this account's recovery words once more. The words stay the same. From then on, if you lose every device, they open your old encrypted messages too, and so can anyone holding them.", "이 계정의 복구 단어를 한 번 더 입력하세요. 단어는 그대로입니다. 그다음부터는 기기를 모두 잃어도 이 단어로 예전 암호화 메시지까지 열 수 있고, 단어를 가진 누구라도 그렇게 할 수 있습니다."),
                    Some(Retype::Move) => t.says("Type this account's recovery words once more. They stay the same words; the key they make moves to one a quantum computer can't forge.", "이 계정의 복구 단어를 한 번 더 입력하세요. 단어는 그대로이고, 그 단어로 만드는 키가 양자 컴퓨터도 위조할 수 없는 키로 바뀝니다."),
                    None => t.says("The words you wrote down for this account. They add this device and open the old encrypted messages they were set up for.", "이 계정을 위해 적어 둔 단어입니다. 이 기기를 추가하고, 이 단어로 열 수 있게 해 둔 예전 암호화 메시지도 엽니다."),
                }),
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
                .control(
                    Role::Group,
                    ducktape_host::locale::Words::as_is(phrase.to_owned()),
                )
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
                caption: t.says("Twenty-four words, on paper.", "종이에 적은 24단어."),
                now: None,
                footer: Footer {
                    links: vec![not_now],
                    nudge: Some(t.says("Next: three of them, to check.", "다음: 확인을 위해 그중 세 단어.")),
                    actions: vec![done],
                    ..Footer::default()
                },
                label: t.says("Recovery key", "복구 키"),
                headline: t.says("Write these down", "이 단어들을 적어 두세요"),
                lead: Some({
                    let network = &self.session.read(cx).get().network;
                    match self.account.read(cx).get().recovery.open_messages {
                        true => t.says(
                            format!("In order, on paper. With them a new device joins your {network} account and opens your old encrypted messages when no other is at hand — and so can anyone holding them."),
                            format!("순서대로 종이에 적으세요. 다른 기기가 없을 때 이 단어로 새 기기가 {network} 계정에 들어와 예전 암호화 메시지까지 열 수 있고, 단어를 가진 누구라도 그렇게 할 수 있습니다."),
                        ),
                        false => t.says(
                            format!("In order, on paper. With them a new device joins your {network} account when no other is at hand — and so can anyone holding them."),
                            format!("순서대로 종이에 적으세요. 다른 기기가 없을 때 이 단어로 새 기기가 {network} 계정에 들어올 수 있고, 단어를 가진 누구라도 그렇게 할 수 있습니다."),
                        ),
                    }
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
                        label: t.says(format!("Word {}", nth + 1), format!("{}번째 단어", nth + 1)),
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
                    .then(|| alert("unlock-error", account.error.of(t).clone(), &ink)),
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
                caption: t.says("Twenty-four words, on paper.", "종이에 적은 24단어."),
                now: None,
                footer: Footer {
                    links: vec![again],
                    actions: vec![confirm],
                    ..Footer::default()
                },
                label: t.says("Recovery key · check", "복구 키 · 확인"),
                headline: t.says("Now, three of them", "이제 그중 세 단어"),
                lead: Some(prompt),
                body: vec![form.into_any_element()],
            },
            window,
            cx,
        )
    }
}
