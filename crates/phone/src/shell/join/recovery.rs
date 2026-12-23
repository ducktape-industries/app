//! The recovery key on a touch screen, over the host's own account steps: the words typed to add this device, or
//! once more on the account (`Step::Recover`), and a new key's words shown once, then three of them asked back
//! (`Step::Phrase`).

use super::*;
use ducktape_host::backend::Retype;

pub(super) struct Fields {
    phrase: Entity<InputState>,
    phrase_keys: Entity<TextInput<InputMode>>,
    words: [Entity<InputState>; 3],
    word_keys: [Entity<TextInput<InputMode>>; 3],
    _subscriptions: Vec<Subscription>,
}

impl Fields {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Join>) -> Self {
        let hint = Tongue::of(cx).says(
            "Recovery words, separated by spaces",
            "띄어쓰기로 구분한 복구 단어",
        );
        let phrase = cx.new(|cx| InputState::new(window, cx).placeholder(hint));
        let words = [
            cx.new(|cx| InputState::new(window, cx)),
            cx.new(|cx| InputState::new(window, cx)),
            cx.new(|cx| InputState::new(window, cx)),
        ];
        let phrase_keys = TextInput::new(&phrase, TextInputConfiguration::default(), cx);
        let word_keys = [
            TextInput::new(&words[0], TextInputConfiguration::default(), cx),
            TextInput::new(&words[1], TextInputConfiguration::default(), cx),
            TextInput::new(&words[2], TextInputConfiguration::default(), cx),
        ];
        let mut subscriptions = vec![cx.subscribe_in(
            &phrase,
            window,
            |this, _, event: &InputEvent, window, cx| typed(this, event, Join::recover, window, cx),
        )];
        for word in &words {
            subscriptions.push(cx.subscribe_in(
                word,
                window,
                |this, _, event: &InputEvent, window, cx| {
                    typed(this, event, Join::confirm, window, cx)
                },
            ));
        }
        Self {
            phrase,
            phrase_keys,
            words,
            word_keys,
            _subscriptions: subscriptions,
        }
    }
}

fn typed(
    join: &mut Join,
    event: &InputEvent,
    entered: fn(&mut Join, &mut Context<Join>),
    window: &mut Window,
    cx: &mut Context<Join>,
) {
    match event {
        InputEvent::Change => join
            .shared
            .account
            .update(cx, |account, cx| account.clear_error(cx)),
        InputEvent::PressEnter { .. } => entered(join, cx),
        InputEvent::Focus => keyboard(window, Some(Keyboard::default())),
        InputEvent::Blur => keyboard(window, None),
    }
}

impl Join {
    fn recover(&mut self, cx: &mut Context<Self>) {
        let phrase = self.recovery.phrase.read(cx).value().to_string();
        self.shared
            .account
            .update(cx, |account, cx| account.recover_with(phrase, cx));
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let answers: [String; 3] =
            std::array::from_fn(|nth| self.recovery.words[nth].read(cx).value().to_string());
        self.shared
            .account
            .update(cx, |account, cx| account.recovery_key_confirm(answers, cx));
    }

    pub(super) fn recovery_back(&mut self, cx: &mut Context<Self>) -> bool {
        match self.shown(cx) {
            Some(Step::Recover) => self
                .shared
                .account
                .update(cx, |account, cx| account.recover_cancel(cx)),
            Some(Step::Phrase) => self
                .shared
                .account
                .update(cx, |account, cx| account.phrase_cancel(cx)),
            _ => return false,
        }
        true
    }

    pub(super) fn recovery_moved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let recovering = self.shown(cx) == Some(Step::Recover);
        let quizzing = matches!(
            *self.shared.screen.read(cx).get(),
            Screen::Phrase { quiz: Some(_) }
        );
        let left = [(&self.recovery.phrase, recovering)]
            .into_iter()
            .chain(self.recovery.words.iter().map(|word| (word, quizzing)))
            .filter(|(_, shown)| !shown)
            .map(|(field, _)| field.clone())
            .collect::<Vec<_>>();
        for field in left {
            if field.read(cx).focus_handle(cx).is_focused(window) {
                window.blur(cx);
                keyboard(window, None);
            }
            if !field.read(cx).value().is_empty() {
                field.update(cx, |field, cx| field.set_value("", window, cx));
            }
        }
    }

    pub(super) fn use_a_recovery_key(
        &self,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let title = Tongue::of(cx).says("Use a recovery key", "복구 키 사용");
        account::row(
            "join/recover",
            "icons/key-round.svg",
            title.clone(),
            None,
            palette,
        )
        .control(Role::Button, title)
        .active(|style| style.opacity(look::PRESSED))
        .child(
            svg()
                .path("icons/chevron-right.svg")
                .size(px(look::ICON_ROW))
                .flex_none()
                .text_color(palette.faint()),
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.shared
                .account
                .update(cx, |account, cx| account.recover_show(cx))
        }))
    }

    pub(super) fn recover_step(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let session = self.shared.session.read(cx).get();
        let account = self.shared.account.read(cx).get();
        let busy = account.busy;
        let retype = match *self.shared.screen.read(cx).get() {
            Screen::Recover { retype } => retype,
            _ => None,
        };
        let problem = (!account.error.is_empty()).then(|| account.error.of(t).clone());
        let focused = self
            .recovery
            .phrase
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let header = header(session, palette, cx);
        let mut add = button(
            "join/recover-submit",
            match (retype, busy) {
                (Some(Retype::OpenMessages), true) => t.says("Setting up…", "설정하는 중…"),
                (Some(Retype::OpenMessages), false) => {
                    t.says("Open messages too", "메시지도 열 수 있게 하기")
                }
                (Some(Retype::Move), true) => t.says("Moving…", "옮기는 중…"),
                (Some(Retype::Move), false) => t.says("Move recovery key", "복구 키 옮기기"),
                (None, true) => t.says("Adding…", "추가하는 중…"),
                (None, false) => t.says("Add this device", "이 기기 추가"),
            },
            Kind::Primary,
            None,
            busy,
            palette,
        );
        if !busy {
            add = add.on_click(cx.listener(|this, _, _, cx| this.recover(cx)));
        }
        let form = div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(
                look::text(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                    .child(t.says("Your recovery key", "내 복구 키")),
            )
            .child(
                look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(
                    match retype {
                        Some(Retype::OpenMessages) => t.says(
                            "Type this account's recovery words once more. The words stay the same. \
                             From then on, if you lose every device, they open your old encrypted \
                             messages too, and so can anyone holding them.",
                            "이 계정의 복구 단어를 한 번 더 입력하세요. 단어는 그대로입니다. 그다음부터는 기기를 \
                             모두 잃어도 이 단어로 예전 암호화 메시지까지 열 수 있고, 단어를 가진 누구라도 \
                             그렇게 할 수 있습니다.",
                        ),
                        Some(Retype::Move) => t.says(
                            "Type this account's recovery words once more. They stay the same words; \
                             the key they make moves to one a quantum computer can't forge.",
                            "이 계정의 복구 단어를 한 번 더 입력하세요. 단어는 그대로이고, 그 단어로 만드는 키가 \
                             양자 컴퓨터도 위조할 수 없는 키로 바뀝니다.",
                        ),
                        None => t.says(
                            "The words you wrote down for this account. They add this device \
                             and open the old encrypted messages they were set up for.",
                            "이 계정을 위해 적어 둔 단어입니다. 이 기기를 추가하고, 이 단어로 열 수 있게 해 둔 \
                             예전 암호화 메시지도 엽니다.",
                        ),
                    },
                ),
            )
            .child(
                field(
                    &self.recovery.phrase,
                    Keyboard::default(),
                    "join/recover-phrase",
                    t.says("Recovery key", "복구 키"),
                    false,
                    focused,
                    problem.is_some(),
                    palette,
                )
                .child(TextInput::element(&self.recovery.phrase_keys)),
            )
            .children(problem.map(|problem| notice("join/problem", problem, palette)))
            .child(add.w_full());
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("join/recovering")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(form),
            )
    }

    pub(super) fn phrase_step(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let quiz = match *self.shared.screen.read(cx).get() {
            Screen::Phrase { quiz } => quiz,
            _ => None,
        };
        let body = match quiz {
            None => self.phrase_sheet(palette, cx),
            Some(asked) => self.phrase_quiz(asked, window, palette, cx),
        };
        let session = self.shared.session.read(cx).get();
        let header = header(session, palette, cx);
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("join/phrase")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(body),
            )
    }

    fn phrase_sheet(&self, palette: Palette, cx: &mut Context<Self>) -> Div {
        let t = Tongue::of(cx);
        let words: Vec<String> = self
            .shared
            .account
            .read(cx)
            .phrase()
            .map(|phrase| phrase.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default();
        let network = self.shared.session.read(cx).get().network.clone();
        let open_messages = self.shared.account.read(cx).get().recovery.open_messages;
        let half = words.len().div_ceil(2).max(1);
        let columns = words.chunks(half).enumerate().map(|(column, chunk)| {
            div()
                .flex_1()
                .flex()
                .flex_col()
                .children(chunk.iter().enumerate().map(move |(row, word)| {
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(look::gap::MD))
                        .py(px(look::gap::XS))
                        .child(
                            look::text(look::CAPTION, FontWeight::NORMAL, palette.muted())
                                .font_family(ducktape_host::fonts::FAMILY_MONO)
                                .w(px(24.))
                                .child(format!("{}", column * half + row + 1)),
                        )
                        .child(
                            look::text(look::BODY, FontWeight::NORMAL, palette.foreground())
                                .child(word.clone()),
                        )
                }))
        });
        let sheet = div()
            .id("join/phrase-words")
            .control(Role::Group, t.says("Recovery key", "복구 키"))
            .flex()
            .gap(px(look::gap::LG))
            .children(columns);
        let done = button(
            "join/phrase-done",
            t.says("I wrote them down", "적어 두었습니다"),
            Kind::Primary,
            None,
            false,
            palette,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.shared
                .account
                .update(cx, |account, cx| account.phrase_written_down(cx))
        }));
        let later = button(
            "join/phrase-cancel",
            t.says("Not now", "나중에"),
            Kind::Quiet,
            None,
            false,
            palette,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.shared
                .account
                .update(cx, |account, cx| account.phrase_cancel(cx))
        }));
        div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(
                look::text(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                    .child(t.says("Write these down", "이 단어들을 적어 두세요")),
            )
            .child(
                look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(
                    match open_messages {
                        true => t.says(
                            format!(
                                "In order, on paper. With them a new device joins your {network} \
                                 account and opens your old encrypted messages when no other is at \
                                 hand — and so can anyone holding them."
                            ),
                            format!(
                                "순서대로 종이에 적으세요. 다른 기기가 없을 때 이 단어로 새 기기가 {network} 계정에 \
                                 들어와 예전 암호화 메시지까지 열 수 있고, 단어를 가진 누구라도 그렇게 할 수 있습니다."
                            ),
                        ),
                        false => t.says(
                            format!(
                                "In order, on paper. With them a new device joins your {network} \
                                 account when no other is at hand — and so can anyone holding them."
                            ),
                            format!(
                                "순서대로 종이에 적으세요. 다른 기기가 없을 때 이 단어로 새 기기가 {network} 계정에 \
                                 들어올 수 있고, 단어를 가진 누구라도 그렇게 할 수 있습니다."
                            ),
                        ),
                    },
                ),
            )
            .child(sheet)
            .child(
                look::text(look::CAPTION, FontWeight::NORMAL, palette.muted())
                    .child(t.says(
                        "Nobody can recover them for you.",
                        "누구도 대신 찾아 줄 수 없습니다.",
                    )),
            )
            .child(done.w_full())
            .child(later)
    }

    fn phrase_quiz(
        &self,
        asked: [usize; 3],
        window: &Window,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = Tongue::of(cx);
        let account = self.shared.account.read(cx).get();
        let busy = account.busy;
        let problem = (!account.error.is_empty()).then(|| account.error.of(t).clone());
        let [a, b, c] = asked.map(|nth| nth + 1);
        let ids = [
            "join/phrase-word-1",
            "join/phrase-word-2",
            "join/phrase-word-3",
        ];
        let rows: Vec<Div> = (0..3)
            .map(|nth| {
                let word = &self.recovery.words[nth];
                let focused = word.read(cx).focus_handle(cx).is_focused(window);
                field(
                    word,
                    Keyboard::default(),
                    ids[nth],
                    t.says(
                        format!("Word {}", asked[nth] + 1),
                        format!("{}번째 단어", asked[nth] + 1),
                    ),
                    false,
                    focused,
                    false,
                    palette,
                )
                .child(TextInput::element(&self.recovery.word_keys[nth]))
            })
            .collect();
        let mut confirm = button(
            "join/phrase-check",
            t.says("Confirm", "확인"),
            Kind::Primary,
            None,
            busy,
            palette,
        );
        if !busy {
            confirm = confirm.on_click(cx.listener(|this, _, _, cx| this.confirm(cx)));
        }
        let again = button(
            "join/phrase-show",
            t.says("See the words again", "단어 다시 보기"),
            Kind::Quiet,
            None,
            false,
            palette,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.shared
                .account
                .update(cx, |account, cx| account.phrase_show_again(cx))
        }));
        div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(
                look::text(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                    .child(t.says("Now, three of them", "이제 그중 세 단어")),
            )
            .child(
                look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(t.says(
                    format!("Type words {a}, {b} and {c} from your paper."),
                    format!("종이에 적은 {a}, {b}, {c}번째 단어를 입력하세요."),
                )),
            )
            .children(rows)
            .children(problem.map(|problem| notice("join/problem", problem, palette)))
            .child(confirm.w_full())
            .child(again)
    }
}
