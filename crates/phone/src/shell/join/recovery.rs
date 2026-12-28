//! The recovery words on a touch screen, over the host's own account steps: an account's words typed to
//! add this device, or once more on the account (`Step::Recover`), and a new key's to write down and check
//! in place (`Step::Phrase`).

use super::*;
use ducktape_host::backend::Retype;
use ducktape_host::backend::recovery::typed::Sheet;
use ducktape_host::word_places::{self, PLACE_IDS, PlacesEvent, WordPlaces};
use gpui_kit::base::input::Backspace;

const HIDDEN: &str = "\u{2022}\u{2022}\u{2022}\u{2022}";
const RECOVERY_WORDS: Both<&'static str> = Both::new("Recovery words", "복구 단어");

pub(super) struct Fields {
    places: Entity<WordPlaces>,
    place_keys: Vec<Entity<TextInput<InputMode>>>,
    page: ScrollHandle,
    words: [Entity<InputState>; 3],
    word_keys: [Entity<TextInput<InputMode>>; 3],
    _subscriptions: Vec<Subscription>,
}

impl Fields {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Join>) -> Self {
        let places = cx.new(|cx| WordPlaces::new(window, cx));
        let inputs: Vec<_> = places.read(cx).all_inputs().cloned().collect();
        let place_keys = inputs
            .iter()
            .map(|input| TextInput::new(input, TextInputConfiguration::default(), cx))
            .collect();
        let words = [
            cx.new(|cx| InputState::new(window, cx)),
            cx.new(|cx| InputState::new(window, cx)),
            cx.new(|cx| InputState::new(window, cx)),
        ];
        let word_keys = [
            TextInput::new(&words[0], TextInputConfiguration::default(), cx),
            TextInput::new(&words[1], TextInputConfiguration::default(), cx),
            TextInput::new(&words[2], TextInputConfiguration::default(), cx),
        ];
        let mut subscriptions = vec![
            cx.subscribe_in(&places, window, |this, _, event, window, cx| {
                this.places_moved(*event, window, cx)
            }),
            cx.observe(&places, |_, _, cx| cx.notify()),
        ];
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
                    InputEvent::PressEnter { .. } => this.confirm(cx),
                    InputEvent::Focus => {
                        soft_keyboard::raise(word.entity_id(), word_places::keyboard(), window)
                    }
                    InputEvent::Blur => soft_keyboard::let_go(word.entity_id(), window, cx),
                },
            ));
        }
        Self {
            places,
            place_keys,
            page: ScrollHandle::new(),
            words,
            word_keys,
            _subscriptions: subscriptions,
        }
    }
}

impl Join {
    fn places_moved(&mut self, event: PlacesEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            PlacesEvent::Typed => self
                .shared
                .account
                .update(cx, |account, cx| account.clear_error(cx)),
            PlacesEvent::Filled => window.blur(cx),
            PlacesEvent::Entered => self.recover(window, cx),
        }
    }

    fn recover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let places = self.recovery.places.clone();
        if let Some(phrase) = places.update(cx, |places, cx| places.submit(window, cx)) {
            self.shared
                .account
                .update(cx, |account, cx| account.recover_with(phrase, cx));
        }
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
        let shown = self.shown(cx);
        if shown != Some(Step::Recover) {
            let places = self.recovery.places.clone();
            places.update(cx, |places, cx| places.wipe(window, cx));
        }
        if !matches!(shown, Some(Step::Recover | Step::Phrase)) {
            self.recovery.page.set_offset(Default::default());
        }
        let quizzing = self.shared.account.read(cx).get().quiz.is_some();
        let left = (self.recovery.words.iter())
            .map(|word| (word, quizzing))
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
        let title = Tongue::of(cx).says("Use recovery words", "복구 단어 사용");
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
        let places = self.recovery.places.read(cx);
        let sheet = places.sheet(window, cx);
        let unsent = (!account.error.is_empty()).then(|| account.error.clone());
        let problem = sheet.problem().or(unsent).map(|said| said.of(t).clone());
        let (above_the_keys, under_the_words) = match sheet.keys {
            Some(_) => (Some(self.over_the_keys(&sheet, problem, palette, cx)), None),
            None => (
                None,
                problem.map(|problem| says_what_is_wrong(problem, palette)),
            ),
        };
        let header = header(session, palette, cx);
        let mut add = button(
            "join/recover-submit",
            match (retype, busy) {
                (Some(Retype::OpenMessages), true) => t.says("Setting up…", "설정하는 중…"),
                (Some(Retype::OpenMessages), false) => {
                    t.says("Open messages too", "메시지도 열 수 있게 하기")
                }
                (Some(Retype::Move), true) => t.says("Registering…", "등록하는 중…"),
                (Some(Retype::Move), false) => t.says("Register again", "다시 등록"),
                (None, true) => t.says("Adding…", "추가하는 중…"),
                (None, false) => t.says("Add this device", "이 기기 추가"),
            },
            Kind::Primary,
            None,
            busy,
            palette,
        );
        if !busy {
            add = add.on_press(cx.listener(|this, _, window, cx| this.recover(window, cx)));
        }
        let other_paper = button(
            "join/recover-other-paper",
            places.other_paper().of(t).clone(),
            Kind::Quiet,
            None,
            false,
            palette,
        )
        .on_press(cx.listener(|this, _, window, cx| {
            let places = this.recovery.places.clone();
            places.update(cx, |places, cx| places.switch(window, cx))
        }));
        let named = word_places::TITLE.said(t);
        let asked = div()
            .flex()
            .flex_col()
            .gap(px(look::gap::SM))
            .child(
                palette
                    .text(look::BIG_TITLE, FontWeight::MEDIUM, palette.foreground())
                    .heads("join/title", 1, named.clone()),
            )
            .child(
                palette
                    .text(look::SECONDARY, FontWeight::NORMAL, palette.muted())
                    .says("join/how", places.asks(retype).of(t).clone()),
            );
        let form = div()
            .p(px(look::GUTTER))
            .flex()
            .flex_col()
            .gap(px(look::gap::LG))
            .child(asked)
            .child(self.places_sheet(&sheet, palette, cx))
            .children(under_the_words)
            .child(add.w_full())
            .child(other_paper.w_full());
        self.page("join/recovering", named, header, form, palette)
            .children(above_the_keys)
    }

    fn page(
        &self,
        id: &'static str,
        named: Words,
        header: Div,
        body: Div,
        palette: Palette,
    ) -> Div {
        let page = look::scrolls(id, named, palette).track_scroll(&self.recovery.page);
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .child(header)
            .child(page.flex_1().child(body))
            .child(look::brings_the_typed_field_into_sight(&self.recovery.page))
    }

    fn places_sheet(&self, sheet: &Sheet, palette: Palette, cx: &Context<Self>) -> Stateful<Div> {
        let t = Tongue::of(cx);
        let places = self.recovery.places.read(cx);
        let cells = places.inputs().zip(&self.recovery.place_keys).enumerate();
        let cells = cells.map(|(nth, (input, keys))| {
            let problem = sheet.problem_of(nth);
            let is_typed_in = sheet.keys == Some(nth);
            let field = Field {
                input,
                keys: word_places::keyboard(),
                id: PLACE_IDS[nth],
                label: WordPlaces::name_of(nth, t),
                placeholder: None,
                mono: false,
                focused: is_typed_in,
                required: true,
                private: true,
                under: problem.map_or(Under::Nothing, |said| {
                    Under::RefusedOnThePage(said.of(t).clone())
                }),
            };
            let ink = match field.under {
                Under::RefusedOnThePage(_) => palette.danger(),
                _ => palette.muted(),
            };
            let number = palette
                .text(look::CAPTION, FontWeight::NORMAL, ink)
                .font_family(ducktape_host::fonts::FAMILY_MONO)
                .min_w(px(24.))
                .flex_none()
                .child((nth + 1).to_string());
            let cell = div()
                .relative()
                .child(field.ruled(number, palette))
                .child(TextInput::element(keys))
                .children(is_typed_in.then(look::asks_for_the_whole_of_its_box));
            field.spoken(cell, cx).into_any_element()
        });
        let across = match palette.stacked() {
            true => 1,
            false => 2,
        };
        let down = sheet.letters.len().div_ceil(across);
        let mut cells = cells.collect::<Vec<_>>().into_iter();
        let columns = (0..across).map(|_| {
            let column = div().flex_1().min_w_0().flex().flex_col().gap(px(1.));
            column.children(cells.by_ref().take(down))
        });
        let columns: Vec<_> = columns.collect();
        div()
            .id("join/recover-words")
            .control(Role::Group, RECOVERY_WORDS.said(t))
            .on_action(cx.listener(|this, _: &Backspace, window, cx| {
                let places = this.recovery.places.clone();
                places.update(cx, |places, cx| places.back(window, cx))
            }))
            .flex()
            .map(|sheet| match palette.stacked() {
                true => sheet.flex_col(),
                false => sheet,
            })
            .gap(px(1.))
            .border_1()
            .border_color(palette.faint())
            .bg(palette.border_strong())
            .children(columns)
    }

    fn over_the_keys(
        &self,
        sheet: &Sheet,
        problem: Option<Words>,
        palette: Palette,
        cx: &Context<Self>,
    ) -> Div {
        let strip = div()
            .min_h(px(look::HIT))
            .flex_none()
            .w_full()
            .flex()
            .items_center()
            .border_t_1()
            .border_color(palette.border());
        let offered = sheet.offered();
        if offered.is_empty() {
            let problem = problem.map(|problem| says_what_is_wrong(problem, palette));
            return strip
                .px(px(look::GUTTER))
                .py(px(look::gap::XS))
                .children(problem);
        }
        strip.children(offered.iter().enumerate().map(|(nth, word)| {
            let ids = [
                "join/recover-offered-1",
                "join/recover-offered-2",
                "join/recover-offered-3",
            ];
            let word = *word;
            let offer = div()
                .id(ids[nth])
                .debug_selector(move || ids[nth].to_owned())
                .control(Role::Button, Words::as_is(word))
                .flex_1()
                .min_w_0()
                .min_h(px(look::HIT))
                .flex()
                .items_center()
                .justify_center()
                .when(nth > 0, |offer| {
                    offer.border_l_1().border_color(palette.border())
                })
                .active(|style| style.opacity(look::PRESSED))
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| {
                    window.prevent_default()
                })
                .on_press(cx.listener(move |this, _, window, cx| {
                    let places = this.recovery.places.clone();
                    places.update(cx, |places, cx| places.take(word, window, cx))
                }))
                .child(
                    palette
                        .line(look::BODY, FontWeight::MEDIUM, palette.foreground())
                        .child(word),
                );
            a11y::private(offer)
        }))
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
        self.page("join/phrase", title, header, body, palette)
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
            .control(Role::Group, RECOVERY_WORDS.said(t))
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
            keys: word_places::keyboard(),
            id: ids[blank],
            label: WordPlaces::name_of(nth, t),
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

fn says_what_is_wrong(problem: Words, palette: Palette) -> Stateful<Div> {
    a11y::live(
        div().id("join/problem"),
        Role::Alert,
        Live::Assertive,
        problem.clone(),
    )
    .debug_selector(|| "join/problem".to_owned())
    .child(
        palette
            .text(look::SECONDARY, FontWeight::NORMAL, palette.danger())
            .child(problem),
    )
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
    use ducktape_host::session::Standing;
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};

    fn a_keyboard_that_learns_nothing() -> SoftKeyboard {
        SoftKeyboard::Show(Keyboard {
            kind: view_wire::VirtualKeyboard::Text,
            secure: true,
            takes_pictures: false,
        })
    }

    const PAPER: &str =
        "legal winner thank year wave sausage worth useful legal winner thank yellow";

    fn typing_the_words(cx: &mut TestAppContext) -> (Entity<Join>, Shared, &mut VisualTestContext) {
        touch_first_for_test(true);
        os_edits_touched_text_for_test(true);
        let (join, shared, cx) = on_the_account_step(cx);
        press(cx, "join/recover");
        assert_eq!(shown(&join, cx), Some(Step::Recover));
        keyboards_asked_for_test();
        press(cx, PLACE_IDS[0]);
        (join, shared, cx)
    }

    fn shown(join: &Entity<Join>, cx: &mut VisualTestContext) -> Option<Step> {
        join.read_with(cx, |join, cx| join.shown(cx))
    }

    fn sheet(join: &Entity<Join>, cx: &mut VisualTestContext) -> Sheet {
        join.update_in(cx, |join, window, cx| {
            join.recovery.places.read(cx).sheet(window, cx)
        })
    }

    fn write(join: &Entity<Join>, words: &str, cx: &mut VisualTestContext) {
        press(cx, PLACE_IDS[0]);
        let first = join.read_with(cx, |join, cx| {
            let places = join.recovery.places.read(cx);
            places.inputs().next().cloned().expect("the first place")
        });
        paste_over(&first, words, cx);
    }

    fn typed(join: &Entity<Join>, cx: &mut VisualTestContext) -> String {
        sheet(join, cx).phrase().trim().to_owned()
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
        let (join, shared, cx) = typing_the_words(cx);
        let (cut_short, _) = PAPER.rsplit_once(' ').expect("twelve words");
        let misspelt = format!("{cut_short} ducktape");
        for wrong in [cut_short, &misspelt] {
            write(&join, wrong, cx);
            press(cx, "join/recover-submit");
            assert!(cx.debug_bounds("join/problem").is_some());
            assert_eq!(sheet(&join, cx).keys, Some(11), "the place to mend");
            assert_eq!(typed(&join, cx), wrong);
            assert!(refused(&shared, cx).is_empty(), "sent as they are");
        }
        let swapped = PAPER.replacen("winner thank", "thank winner", 1);
        write(&join, &swapped, cx);
        assert_eq!(sheet(&join, cx).keys, None, "the last word was typed");
        assert!(cx.debug_bounds("join/problem").is_some());
        press(cx, "join/recover-submit");
        assert_eq!(refused(&shared, cx), not_a_recovery_phrase(&swapped));
        assert_eq!(shown(&join, cx), Some(Step::Recover));
        assert!(!busy(&shared, cx));

        write(&join, PAPER, cx);
        assert!(refused(&shared, cx).is_empty(), "an edit takes it down");
        assert!(cx.debug_bounds("join/problem").is_none());
        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert_eq!(shown(&join, cx), Some(Step::Name));
        assert_eq!(typed(&join, cx), "", "the words outlived their step");
    }

    #[gpui_kit::test]
    fn a_word_offered_over_the_keyboard_is_taken_and_the_keys_go_on(cx: &mut TestAppContext) {
        let (join, _, cx) = typing_the_words(cx);
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        keyboards_asked_for_test();
        let first = cx.debug_bounds(PLACE_IDS[0]).expect("the first place");
        cx.simulate_click(first.center(), Modifiers::none());
        cx.simulate_keystrokes("s a u");
        cx.run_until_parked();
        press(cx, "join/recover-offered-2");
        let taken = sheet(&join, cx);
        assert_eq!(taken.letters[0], "sausage");
        assert_eq!(taken.keys, Some(1));
        assert!(
            !keyboards_asked_for_test().contains(&SoftKeyboard::Hide),
            "the keyboard went as a word was taken"
        );
        assert!(cx.debug_bounds("join/recover-offered-2").is_none());
        write(&join, PAPER, cx);
        assert_eq!(
            keyboards_asked_for_test().last(),
            Some(&SoftKeyboard::Hide),
            "every word is in and the keyboard still covers the button"
        );
    }

    #[gpui_kit::test]
    fn words_whose_network_does_not_answer_stay_to_be_sent_again(cx: &mut TestAppContext) {
        let (join, shared, cx) = typing_the_words(cx);
        (shared.account).update(cx, |account, _| {
            let chain = account.seat().chain().to_owned();
            account.seed_network("", &chain, "")
        });
        write(&join, PAPER, cx);
        for _ in 0..2 {
            press(cx, "join/recover-submit");
            until(cx, |cx| {
                !busy(&shared, cx) && !refused(&shared, cx).is_empty()
            });
            assert_ne!(refused(&shared, cx), not_a_recovery_phrase(PAPER));
            assert!(cx.debug_bounds("join/problem").is_some());
            assert_eq!(shown(&join, cx), Some(Step::Recover));
            assert_eq!(typed(&join, cx), PAPER);
            shared
                .account
                .update(cx, |account, cx| account.clear_error(cx));
        }
    }

    #[gpui_kit::test]
    fn a_second_press_sends_nothing_and_back_lets_go_of_what_was_sent(cx: &mut TestAppContext) {
        let (join, shared, cx) = typing_the_words(cx);
        write(&join, PAPER, cx);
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
        let first = cx.debug_bounds(PLACE_IDS[0]).expect("the first place");
        cx.simulate_click(first.center(), Modifiers::none());
        cx.simulate_keystrokes("enter");
        assert_eq!(let_go.try_recv(), Ok(None), "a second press took its place");
        assert!(busy(&shared, cx));

        join.update(cx, |join, cx| join.back(cx));
        cx.run_until_parked();
        assert!(let_go.try_recv().is_err(), "Back left it going");
        assert_eq!(shown(&join, cx), Some(Step::Name));
        assert!(!busy(&shared, cx));
        assert_eq!(typed(&join, cx), "");
    }

    #[gpui_kit::test]
    fn the_words_leave_the_screen_once_this_device_is_on_the_account(cx: &mut TestAppContext) {
        let (join, shared, cx) = typing_the_words(cx);
        write(&join, PAPER, cx);
        press(cx, PLACE_IDS[0]);
        keyboards_asked_for_test();
        (shared.account).update(cx, |account, cx| {
            account.joined(Ok(Some((7, "mina".into()))), cx)
        });
        cx.run_until_parked();
        assert_ne!(shown(&join, cx), Some(Step::Recover));
        assert_eq!(typed(&join, cx), "");
        assert_eq!(keyboards_asked_for_test().last(), Some(&SoftKeyboard::Hide));
        let stands = (shared.account).read_with(cx, |account, _| account.get().standing());
        assert_eq!(stands, Standing::Account(7, "mina".into()));
    }

    #[gpui_kit::test]
    fn every_recovery_word_is_typed_on_a_keyboard_that_learns_nothing(cx: &mut TestAppContext) {
        let (join, shared, cx) = typing_the_words(cx);
        let secret = a_keyboard_that_learns_nothing();
        assert_eq!(keyboards_asked_for_test().last(), Some(&secret));
        press(cx, PLACE_IDS[0]);
        assert_eq!(keyboards_asked_for_test(), [secret], "a tap in the place");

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
