//! The recovery key on a touch screen, over the host's own account steps: the 24 words typed to add this
//! device (`Step::Recover`), and a new key's words shown once, then three of them asked back (`Step::Phrase`).

use super::*;

pub(super) struct Fields {
    phrase: Entity<InputState>,
    phrase_keys: Entity<TextInput<InputMode>>,
    words: [Entity<InputState>; 3],
    word_keys: [Entity<TextInput<InputMode>>; 3],
    _subscriptions: Vec<Subscription>,
}

impl Fields {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Join>) -> Self {
        let phrase =
            cx.new(|cx| InputState::new(window, cx).placeholder("24 words, separated by spaces"));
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
        account::row(
            "join/recover",
            "icons/key-round.svg",
            "Use a recovery key",
            None,
            palette,
        )
        .control(Role::Button, "Use a recovery key")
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
        let session = self.shared.session.read(cx).get();
        let account = self.shared.account.read(cx).get();
        let busy = account.busy;
        let moving = account.recover_moves_words();
        let problem = (!account.error.is_empty()).then(|| account.error.clone());
        let focused = self
            .recovery
            .phrase
            .read(cx)
            .focus_handle(cx)
            .is_focused(window);
        let header = header(session, palette, cx);
        let mut add = button(
            "join/recover-submit",
            match (moving, busy) {
                (true, true) => "Moving…",
                (true, false) => "Move recovery key",
                (false, true) => "Adding…",
                (false, false) => "Add this device",
            }
            .to_owned(),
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
                    .child("Your recovery key"),
            )
            .child(
                look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(
                    match moving {
                        true => {
                            "Type this account's 24 words once more. They stay the same words; \
                             the key they make moves to one a quantum computer can't forge."
                        }
                        false => {
                            "The 24 words you wrote down for this account. They add this device; \
                              nothing else changes."
                        }
                    },
                ),
            )
            .child(
                field(
                    &self.recovery.phrase,
                    Keyboard::default(),
                    "join/recover-phrase",
                    "Recovery key",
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
        let words: Vec<String> = self
            .shared
            .account
            .read(cx)
            .phrase()
            .map(|phrase| phrase.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default();
        let network = self.shared.session.read(cx).get().network.clone();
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
            .control(Role::Group, "Recovery key")
            .flex()
            .gap(px(look::gap::LG))
            .children(columns);
        let done = button(
            "join/phrase-done",
            "I wrote them down".to_owned(),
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
            "Not now".to_owned(),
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
                    .child("Write these down"),
            )
            .child(
                look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted()).child(format!(
                    "In order, on paper. With them a new device joins your {network} account \
                     when no other is at hand — and so can anyone holding them."
                )),
            )
            .child(sheet)
            .child(
                look::text(look::CAPTION, FontWeight::NORMAL, palette.muted())
                    .child("Nobody can recover them for you."),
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
        let account = self.shared.account.read(cx).get();
        let busy = account.busy;
        let problem = (!account.error.is_empty()).then(|| account.error.clone());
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
                    format!("Word {}", asked[nth] + 1),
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
            "Confirm".to_owned(),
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
            "See the words again".to_owned(),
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
                    .child("Now, three of them"),
            )
            .child(
                look::text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .child(format!("Type words {a}, {b} and {c} from your paper.")),
            )
            .children(rows)
            .children(problem.map(|problem| notice("join/problem", problem, palette)))
            .child(confirm.w_full())
            .child(again)
    }
}
