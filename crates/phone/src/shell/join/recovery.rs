//! The recovery words on a touch screen, over the host's own account steps: an account's words typed to
//! add this device, or once more on the account (`Step::Recover`), and a new key's to write down and check
//! in place (`Step::Phrase`).

use super::*;
use ducktape_host::backend::Retype;

const HIDDEN: &str = "\u{2022}\u{2022}\u{2022}\u{2022}";
const SPACED: Both<&'static str> = Both::new(
    "Recovery words, separated by spaces",
    "띄어쓰기로 구분한 복구 단어",
);

fn words_keyboard() -> Keyboard {
    Keyboard {
        kind: view_wire::VirtualKeyboard::Text,
        secure: true,
    }
}

pub(super) struct Fields {
    phrase: Entity<InputState>,
    phrase_keys: Entity<TextInput<InputMode>>,
    words: [Entity<InputState>; 3],
    word_keys: [Entity<TextInput<InputMode>>; 3],
    _subscriptions: Vec<Subscription>,
}

impl Fields {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Join>) -> Self {
        let hint = SPACED.said(Tongue::of(cx));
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
            |this, phrase, event: &InputEvent, window, cx| {
                typed(this, phrase, event, Join::recover, window, cx)
            },
        )];
        for word in &words {
            subscriptions.push(cx.subscribe_in(
                word,
                window,
                |this, word, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let answers = this.answers(cx);
                        let account = this.shared.account.clone();
                        account.update(cx, |account, cx| account.recovery_words_typed(answers, cx))
                    }
                    _ => typed(this, word, event, Join::confirm, window, cx),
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
    field: &Entity<InputState>,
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
        InputEvent::Focus => soft_keyboard::raise(field.entity_id(), words_keyboard(), window),
        InputEvent::Blur => soft_keyboard::let_go(field.entity_id(), window, cx),
    }
}

impl Join {
    fn recover(&mut self, cx: &mut Context<Self>) {
        let phrase = self.recovery.phrase.read(cx).value().to_string();
        self.shared
            .account
            .update(cx, |account, cx| account.recover_with(phrase, cx));
    }

    fn answers(&self, cx: &App) -> [String; 3] {
        std::array::from_fn(|nth| self.recovery.words[nth].read(cx).value().to_string())
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let answers = self.answers(cx);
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
        let quizzing = self.shared.account.read(cx).get().quiz.is_some();
        let left = [(&self.recovery.phrase, recovering)]
            .into_iter()
            .chain(self.recovery.words.iter().map(|word| (word, quizzing)))
            .filter(|(_, shown)| !shown)
            .map(|(field, _)| field.clone())
            .collect::<Vec<_>>();
        for field in left {
            if field.read(cx).focus_handle(cx).is_focused(window) {
                window.blur(cx);
                soft_keyboard::lower(window);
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
        Row::new("join/recover", "icons/key-round.svg", title, palette)
            .opens()
            .on_press(cx.listener(|this, _, _, cx| {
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
            add = add.on_press(cx.listener(|this, _, _, cx| this.recover(cx)));
        }
        let named = t.says("Your recovery key", "내 복구 키");
        let form = div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(
                palette.text(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                    .heads("join/title", 1, named.clone()),
            )
            .child(
                palette.text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).says(
                    "join/how",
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
                Field {
                    input: &self.recovery.phrase,
                    keys: words_keyboard(),
                    id: "join/recover-phrase",
                    label: t.says("Recovery key", "복구 키"),
                    placeholder: Some(SPACED.said(t)),
                    mono: false,
                    focused,
                    required: true,
                    private: true,
                    under: (problem.clone()).map_or(Under::Nothing, Under::RefusedOnThePage),
                }
                .drawn(palette, cx)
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
                look::scrolls("join/recovering", named, palette)
                    .flex_1()
                    .child(form),
            )
    }

    pub(super) fn phrase_step(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let palette = look::palette(cx);
        let t = Tongue::of(cx);
        let account = self.shared.account.read(cx).get();
        let checking = account.quiz.is_some();
        let title = match checking {
            true => t.says("Fill in the three blanks", "빈칸 세 개를 채우세요"),
            false => t.says("Write these words down", "이 단어들을 적어 두세요"),
        };
        let says = match (checking, account.recovery.open_messages) {
            (true, _) => t.says(
                "Look at your paper and fill in the three blanks. It finishes by itself once they are right.",
                "적어 둔 종이를 보고 빈칸 세 개를 채우세요. 다 맞으면 저절로 끝납니다.",
            ),
            (false, true) => t.says(
                "Write them on paper, in order. Whoever has these words can get into your account and open its old encrypted messages.",
                "순서대로 종이에 적으세요. 이 단어를 가진 사람은 누구나 내 계정에 들어와 예전 암호화 메시지까지 열 수 있습니다.",
            ),
            (false, false) => t.says(
                "Write them on paper, in order. Whoever has these words can get into your account.",
                "순서대로 종이에 적으세요. 이 단어를 가진 사람은 누구나 내 계정에 들어올 수 있습니다.",
            ),
        };
        let act = match checking {
            true => {
                let again = t.says("See the words again", "단어 다시 보기");
                button("join/phrase-show", again, Kind::Quiet, None, false, palette).on_press(
                    cx.listener(|this, _, _, cx| {
                        this.shared
                            .account
                            .update(cx, |account, cx| account.phrase_show_again(cx))
                    }),
                )
            }
            false => {
                let written = t.says("I wrote them down", "적어 두었습니다");
                button(
                    "join/phrase-done",
                    written,
                    Kind::Primary,
                    None,
                    false,
                    palette,
                )
                .on_press(cx.listener(|this, _, _, cx| {
                    this.shared
                        .account
                        .update(cx, |account, cx| account.phrase_written_down(cx))
                }))
            }
        };
        let later = button(
            "join/phrase-cancel",
            t.says("Not now", "나중에"),
            Kind::Quiet,
            None,
            false,
            palette,
        )
        .on_press(cx.listener(|this, _, _, cx| {
            this.shared
                .account
                .update(cx, |account, cx| account.phrase_cancel(cx))
        }));
        let body = div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(
                palette
                    .text(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                    .heads("join/title", 1, title.clone()),
            )
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says("join/how", says),
            )
            .child(self.words_grid(window, palette, cx))
            .children(self.words_status(palette, cx))
            .child(act.w_full())
            .child(later);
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
                look::scrolls("join/phrase", title, palette)
                    .flex_1()
                    .child(body),
            )
    }

    fn words_grid(&self, window: &Window, palette: Palette, cx: &App) -> Stateful<Div> {
        let t = Tongue::of(cx);
        let account = self.shared.account.read(cx);
        let quiz = account.get().quiz;
        let words: Vec<String> = account
            .phrase()
            .map(|phrase| phrase.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default();
        let half = words.len().div_ceil(2).max(1);
        let columns: Vec<Div> = words
            .chunks(half)
            .enumerate()
            .map(|(column, chunk)| {
                let cells = chunk.iter().enumerate();
                let cells: Vec<AnyElement> = cells
                    .map(|(row, word)| {
                        self.word(column * half + row, word, quiz, window, palette, cx)
                    })
                    .collect();
                div().flex_1().min_w_0().flex().flex_col().children(cells)
            })
            .collect();
        div()
            .id("join/phrase-words")
            .control(Role::Group, t.says("Recovery words", "복구 단어"))
            .flex()
            .map(|grid| match palette.stacked() {
                true => grid.flex_col(),
                false => grid.gap(px(look::gap::LG)),
            })
            .children(columns)
    }

    fn word(
        &self,
        nth: usize,
        word: &str,
        quiz: Option<[usize; 3]>,
        window: &Window,
        palette: Palette,
        cx: &App,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let number = palette
            .text(look::CAPTION, FontWeight::NORMAL, palette.muted())
            .font_family(ducktape_host::fonts::FAMILY_MONO)
            .min_w(px(24.))
            .flex_none()
            .child((nth + 1).to_string());
        let cell = div()
            .min_h(px(look::HIT))
            .flex()
            .items_center()
            .gap(px(look::gap::SM))
            .child(number);
        let blank = quiz.and_then(|asked| asked.iter().position(|asked| *asked == nth));
        let Some(blank) = blank else {
            let (drawn, color, said) = match quiz {
                Some(_) => (HIDDEN.to_owned(), palette.muted(), t.says("hidden", "가림")),
                None => {
                    let word = Words::as_is(word.to_owned());
                    (word.to_string(), palette.foreground(), word)
                }
            };
            let number = Words::as_is((nth + 1).to_string());
            let said = cell
                .id(("join/phrase-said", nth))
                .label(Words::joined([number, said], ". "))
                .child(
                    palette
                        .text(look::BODY, FontWeight::NORMAL, color)
                        .child(drawn),
                );
            return match quiz {
                Some(_) => said.into_any_element(),
                None => a11y::private(said).into_any_element(),
            };
        };
        let ids = [
            "join/phrase-word-1",
            "join/phrase-word-2",
            "join/phrase-word-3",
        ];
        let input = &self.recovery.words[blank];
        let focused = input.read(cx).focus_handle(cx).is_focused(window);
        let field = Field {
            input,
            keys: words_keyboard(),
            id: ids[blank],
            label: t.says(format!("Word {}", nth + 1), format!("{}번째 단어", nth + 1)),
            placeholder: None,
            mono: false,
            focused,
            required: true,
            private: true,
            under: Under::Nothing,
        };
        let keys = TextInput::element(&self.recovery.word_keys[blank]);
        let typed = div()
            .flex_1()
            .min_w_0()
            .child(field.boxed(palette))
            .child(keys);
        field.spoken(cell.child(typed), cx).into_any_element()
    }

    fn words_status(&self, palette: Palette, cx: &mut Context<Self>) -> Option<Div> {
        let t = Tongue::of(cx);
        let account = self.shared.account.read(cx);
        let state = account.get();
        if state.busy {
            let adding = t.says(
                "Adding the words to your account…",
                "내 계정에 복구 단어를 더하는 중…",
            );
            let line = palette.text(look::SECONDARY, FontWeight::NORMAL, palette.muted());
            let line = line.id("join/adding");
            let live = a11y::live(line, Role::Status, Live::Polite, adding.clone());
            return Some(div().child(live.child(adding)));
        }
        if state.error.is_empty() {
            return None;
        }
        let problem = notice("join/problem", state.error.of(t).clone(), palette);
        let again = account.words_match(&self.answers(cx)).then(|| {
            button(
                "join/phrase-check",
                t.says("Try again", "다시 시도"),
                Kind::Small,
                None,
                false,
                palette,
            )
            .on_press(cx.listener(|this, _, _, cx| this.confirm(cx)))
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(look::gap::SM))
                .child(problem)
                .children(again),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{on_the_account_step, paste_over, press, until};
    use super::*;
    use ducktape_host::backend::recovery::{new_recovery_phrase, not_a_recovery_phrase};
    use ducktape_host::contract::SoftKeyboard;
    use ducktape_host::contract::testing::{
        keyboards_asked_for_test, os_edits_touched_text_for_test, touch_first_for_test,
    };
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

    fn a_keyboard_that_learns_nothing() -> SoftKeyboard {
        SoftKeyboard::Show(Keyboard {
            kind: view_wire::VirtualKeyboard::Text,
            secure: true,
        })
    }

    fn typing_the_words(
        cx: &mut TestAppContext,
    ) -> (
        Entity<Join>,
        Shared,
        Entity<InputState>,
        &mut VisualTestContext,
    ) {
        touch_first_for_test(true);
        os_edits_touched_text_for_test(true);
        let (join, shared, cx) = on_the_account_step(cx);
        press(cx, "join/recover");
        assert_eq!(shown(&join, cx), Some(Step::Recover));
        keyboards_asked_for_test();
        press(cx, "join/recover-phrase");
        let phrase = join.read_with(cx, |join, _| join.recovery.phrase.clone());
        (join, shared, phrase, cx)
    }

    fn shown(join: &Entity<Join>, cx: &mut VisualTestContext) -> Option<Step> {
        join.read_with(cx, |join, cx| join.shown(cx))
    }

    fn write(field: &Entity<InputState>, words: &str, cx: &mut VisualTestContext) {
        press(cx, "join/recover-phrase");
        assert_eq!(paste_over(field, words, cx), words);
    }

    fn typed(field: &Entity<InputState>, cx: &mut VisualTestContext) -> String {
        field.read_with(cx, |field, _| field.value().to_string())
    }

    fn refused(shared: &Shared, cx: &mut VisualTestContext) -> Phrase {
        (shared.account).read_with(cx, |account, _| account.get().error.clone())
    }

    fn busy(shared: &Shared, cx: &mut VisualTestContext) -> bool {
        (shared.account).read_with(cx, |account, _| account.get().busy)
    }

    #[gpui_kit::test]
    fn words_that_make_no_key_are_refused_and_stay_to_be_mended_until_back(
        cx: &mut TestAppContext,
    ) {
        let (join, shared, phrase, cx) = typing_the_words(cx);
        let whole = new_recovery_phrase();
        let (cut_short, last) = whole.rsplit_once(' ').expect("twelve words");
        let misspelt = format!("{cut_short} ducktape");
        for wrong in [cut_short, last, &misspelt] {
            write(&phrase, wrong, cx);
            press(cx, "join/recover-submit");
            assert_eq!(refused(&shared, cx), not_a_recovery_phrase());
            assert!(cx.debug_bounds("join/problem").is_some());
            assert_eq!(shown(&join, cx), Some(Step::Recover));
            assert_eq!(typed(&phrase, cx), wrong);
            assert!(!busy(&shared, cx));
        }
        write(&phrase, &whole, cx);
        assert!(refused(&shared, cx).is_empty(), "an edit takes it down");
        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert_eq!(shown(&join, cx), Some(Step::Name));
        assert_eq!(typed(&phrase, cx), "", "the words outlived their step");
    }

    #[gpui_kit::test]
    fn words_whose_network_does_not_answer_stay_to_be_sent_again(cx: &mut TestAppContext) {
        let (join, shared, phrase, cx) = typing_the_words(cx);
        let whole = new_recovery_phrase();
        write(&phrase, &whole, cx);
        for _ in 0..2 {
            press(cx, "join/recover-submit");
            until(cx, |cx| {
                !busy(&shared, cx) && !refused(&shared, cx).is_empty()
            });
            assert_ne!(refused(&shared, cx), not_a_recovery_phrase());
            assert_eq!(shown(&join, cx), Some(Step::Recover));
            assert_eq!(typed(&phrase, cx), whole);
            shared
                .account
                .update(cx, |account, cx| account.clear_error(cx));
        }
    }

    #[gpui_kit::test]
    fn a_second_press_sends_nothing_and_back_lets_go_of_what_was_sent(cx: &mut TestAppContext) {
        let (join, shared, phrase, cx) = typing_the_words(cx);
        write(&phrase, &new_recovery_phrase(), cx);
        let sent = |cx: &mut VisualTestContext| {
            let (held, let_go) = futures::channel::oneshot::channel::<()>();
            shared.account.update(cx, |account, cx| {
                let call = cx.spawn(async move |_, _| {
                    let _held = held;
                    std::future::pending::<()>().await
                });
                account.begin_call(call, cx)
            });
            cx.run_until_parked();
            let_go
        };
        let mut let_go = sent(cx);
        press(cx, "join/recover-submit");
        let field = cx.debug_bounds("join/recover-phrase").expect("the field");
        cx.simulate_click(field.center(), Modifiers::none());
        cx.simulate_keystrokes("enter");
        assert_eq!(let_go.try_recv(), Ok(None), "a second press took its place");
        assert!(busy(&shared, cx));

        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert!(let_go.try_recv().is_err(), "Back left it going");
        assert_eq!(shown(&join, cx), Some(Step::Name));
        assert!(!busy(&shared, cx));
        assert_eq!(typed(&phrase, cx), "");
    }

    #[gpui_kit::test]
    fn the_words_leave_the_screen_once_this_device_is_on_the_account(cx: &mut TestAppContext) {
        let (join, shared, phrase, cx) = typing_the_words(cx);
        write(&phrase, &new_recovery_phrase(), cx);
        keyboards_asked_for_test();
        (shared.account).update(cx, |account, cx| account.joined(Ok(()), cx));
        cx.run_until_parked();
        assert_ne!(shown(&join, cx), Some(Step::Recover));
        assert_eq!(typed(&phrase, cx), "");
        assert_eq!(keyboards_asked_for_test().last(), Some(&SoftKeyboard::Hide));
    }

    #[gpui_kit::test]
    fn every_recovery_word_is_typed_on_a_keyboard_that_learns_nothing(cx: &mut TestAppContext) {
        let (join, shared, _, cx) = typing_the_words(cx);
        let secret = a_keyboard_that_learns_nothing();
        assert_eq!(keyboards_asked_for_test().last(), Some(&secret));
        press(cx, "join/recover-phrase");
        assert_eq!(keyboards_asked_for_test(), [secret], "a tap in the field");

        join.update(cx, |join, cx| join.back(cx));
        shared.account.update(cx, |account, cx| {
            account.recovery_key_start(new_recovery_phrase().into(), cx)
        });
        cx.run_until_parked();
        press(cx, "join/phrase-done");
        for word in [
            "join/phrase-word-1",
            "join/phrase-word-2",
            "join/phrase-word-3",
        ] {
            keyboards_asked_for_test();
            press(cx, word);
            assert_eq!(keyboards_asked_for_test().last(), Some(&secret), "{word}");
        }
    }
}
