//! The launcher's recovery screens: an account's words typed to add this device, or once more on the account
//! for what they do not do yet (`recover`), and a new key's words to write down (`phrase`), whose sheet
//! (`words_sheet`) a founding draws too.

use super::super::super::entities::{Account, Progress};
use super::super::super::ink::{self, *};
use super::super::fields::{TextField, typed_in};
use super::{Footer, LauncherLayer, LauncherScreen, narrow, row, step_rows};
use crate::a11y::Control as _;
use ducktape_host::backend::Retype;
use ducktape_host::backend::recovery::typed::Sheet;
use ducktape_host::locale::{Tongue, Words};
use ducktape_host::word_places::{self, PLACE_IDS, PlacesEvent, WordPlaces};
use gpui_kit::base::input::Backspace;
use gpui_kit::component::input::InputState;
use gpui_kit::*;

const PLACE_H: f32 = 38.;

const WORD_H: f32 = 36.;

const HIDDEN: &str = "\u{2022}\u{2022}\u{2022}\u{2022}";

impl LauncherLayer {
    pub(super) fn places_moved(
        &mut self,
        event: PlacesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PlacesEvent::Typed => {
                let account = self.account.entity().clone();
                account.update(cx, |account, cx| account.clear_error(cx))
            }
            PlacesEvent::Entered => self.recover_with_the_places()(window, cx),
            PlacesEvent::Filled => {}
        }
    }

    fn recover_with_the_places(&self) -> impl Fn(&mut Window, &mut App) + 'static {
        let account = self.account.entity().clone();
        let places = self.fields.places.clone();
        move |window, cx| {
            if let Some(phrase) = places.update(cx, |places, cx| places.submit(window, cx)) {
                account.update(cx, |account, cx| account.recover_with(phrase, cx));
            }
        }
    }

    pub(super) fn recover(
        &self,
        retype: Option<Retype>,
        window: &mut Window,
        cx: &App,
    ) -> AnyElement {
        let t = Tongue::of(cx);
        let account = self.account.read(cx).get();
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let places = self.fields.places.read(cx);
        let sheet = places.sheet(window, cx);
        let unsent = (!account.error.is_empty()).then(|| account.error.clone());
        let problem = sheet.problem().or(unsent).map(|said| said.of(t).clone());
        let network = self.session.read(cx).get().network.clone();
        let doing = match retype {
            Some(Retype::OpenMessages) => t.says(
                format!("Letting your recovery words open messages on {network}"),
                format!("{network}에서 복구 단어로 메시지도 열 수 있게 하는 중"),
            ),
            Some(Retype::Move) => t.says(
                format!("Registering your recovery words again on {network}"),
                format!("{network}에 복구 단어 다시 등록하는 중"),
            ),
            None => t.says(
                format!("Adding this device to {network}"),
                format!("{network}에 이 기기 추가하는 중"),
            ),
        };
        let adding = Vec::from_iter(account.busy.then(|| {
            row(
                doing.clone(),
                t.says("With the recovery words you typed", "입력한 복구 단어로"),
                Progress::Running,
            )
        }));
        let form = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(self.places_sheet(&sheet, window, cx, &ink))
            .children(problem.map(|problem| alert("recover-error", problem, &ink)))
            .children(step_rows(&adding, &ink, t));
        let other_paper = {
            let places = self.fields.places.clone();
            move |window: &mut Window, cx: &mut App| {
                places.update(cx, |places, cx| places.switch(window, cx))
            }
        };
        let other_paper = ink::button_in_window(
            "recover-other-paper",
            places.other_paper().of(t).clone(),
            Kind::Secondary,
            other_paper,
            false,
            &ink,
        );
        let add = ink::button_in_window(
            "recover-submit",
            match (retype, account.busy) {
                (Some(Retype::OpenMessages), true) => t.says("Setting up", "설정하는 중"),
                (Some(Retype::OpenMessages), false) => {
                    t.says("Open messages too", "메시지도 열 수 있게 하기")
                }
                (Some(Retype::Move), true) => t.says("Registering", "등록하는 중"),
                (Some(Retype::Move), false) => t.says("Register again", "다시 등록"),
                (None, true) => t.says("Adding", "추가하는 중"),
                (None, false) => t.says("Add this device", "이 기기 추가"),
            },
            Kind::Primary,
            self.recover_with_the_places(),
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
                    links: vec![other_paper],
                    actions: vec![add],
                    ..Footer::default()
                },
                label: t.says("Account · recovery words", "계정 · 복구 단어"),
                headline: word_places::TITLE.said(t),
                lead: Some(places.asks(retype).of(t).clone()),
                body: vec![form.into_any_element()],
            },
            window,
            cx,
        )
    }

    fn places_sheet(&self, sheet: &Sheet, window: &Window, cx: &App, ink: &Ink) -> Stateful<Div> {
        let t = Tongue::of(cx);
        let places = self.fields.places.read(cx);
        let across = match narrow(window) {
            true => 2,
            false => 4,
        };
        let down = sheet.letters.len().div_ceil(across);
        let mut cells = (places.inputs().enumerate())
            .map(|(nth, input)| self.place(nth, input, sheet, cx, ink))
            .collect::<Vec<_>>()
            .into_iter();
        let columns = (0..across).map(|_| {
            let column = div().flex_1().min_w_0().flex().flex_col().gap(px(1.));
            column.children(cells.by_ref().take(down))
        });
        let columns: Vec<_> = columns.collect();
        let places = self.fields.places.clone();
        div()
            .id("recovery-words")
            .control(Role::Group, t.says("Recovery words", "복구 단어"))
            .on_action(move |_: &Backspace, window, cx| {
                places.update(cx, |places, cx| places.back(window, cx))
            })
            .flex()
            .gap(px(1.))
            .border_1()
            .border_color(ink.field)
            .bg(ink.strong)
            .children(columns)
    }

    fn place(
        &self,
        nth: usize,
        input: &Entity<InputState>,
        sheet: &Sheet,
        cx: &App,
        ink: &Ink,
    ) -> Div {
        let t = Tongue::of(cx);
        let problem = sheet.problem_of(nth).map(|said| said.of(t).clone());
        let is_marked = problem.is_some() | (sheet.keys == Some(nth));
        let (lit, quiet) = match problem {
            Some(_) => (ink.danger, ink.danger),
            None => (ink.ink, ink.muted),
        };
        let number = crate::a11y::said_otherwise(mono(400, 12.))
            .text_color(quiet)
            .w(px(24.))
            .flex_none()
            .child((nth + 1).to_string());
        let field = TextField {
            label: WordPlaces::name_of(nth, t),
            hint: None,
            private: true,
            error: problem,
            size: 15.,
        };
        let field = typed_in(PLACE_IDS[nth], input, Role::TextInput, Some(lit), field, cx);
        let input = input.clone();
        let place = sans(400, 15.)
            .h(px(PLACE_H))
            .px(px(11.))
            .flex()
            .items_center()
            .border_1()
            .border_color(ink.bg)
            .bg(ink.bg)
            .text_color(lit)
            .cursor_text()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                input.update(cx, |input, cx| input.focus(window, cx));
                window.prevent_default()
            })
            .child(number)
            .child(div().flex_1().min_w_0().child(field));
        crate::a11y::around_field(place, is_marked, lit)
    }

    pub(super) fn phrase(&self, window: &mut Window, cx: &App) -> AnyElement {
        let t = Tongue::of(cx);
        let ink = Ink::of(
            ducktape_host::theme::chosen(cx),
            self.prefs.read(cx).get().dark(),
        );
        let checking = self.account.read(cx).get().quiz.is_some();
        let (headline, kind) = match checking {
            true => (
                t.says("Fill in the three blanks", "빈칸 세 개를 채우세요"),
                Kind::Secondary,
            ),
            false => (
                t.says("Write these words down", "이 단어들을 적어 두세요"),
                Kind::Primary,
            ),
        };
        let not_now = ink::button(
            "phrase-cancel",
            t.says("Not now", "나중에"),
            Kind::Secondary,
            self.on_account(Account::phrase_cancel),
            false,
            &ink,
        );
        let footer = Footer {
            links: vec![not_now],
            actions: vec![self.words_act(kind, cx, &ink)],
            ..Footer::default()
        };
        self.frame(
            LauncherScreen {
                id: "recovery",
                caption: Words::as_is(self.session.read(cx).get().network.clone()),
                now: None,
                footer,
                label: t.says("Recovery words", "복구 단어"),
                headline,
                lead: Some(self.words_lead(cx)),
                body: self.words_sheet(window, cx, &ink).into_iter().collect(),
            },
            window,
            cx,
        )
    }

    pub(super) fn words_lead(&self, cx: &App) -> Words {
        let t = Tongue::of(cx);
        let account = self.account.read(cx).get();
        match (account.quiz, account.recovery.open_messages) {
            (Some(_), _) => t.says(
                "Look at your paper and fill in the three blanks. It finishes by itself once they are right.",
                "적어 둔 종이를 보고 빈칸 세 개를 채우세요. 다 맞으면 저절로 끝납니다.",
            ),
            (None, true) => t.says(
                "Write them on paper, in order. Whoever has these words can get into your account and open its old encrypted messages.",
                "순서대로 종이에 적으세요. 이 단어를 가진 사람은 누구나 내 계정에 들어와 예전 암호화 메시지까지 열 수 있습니다.",
            ),
            (None, false) => t.says(
                "Write them on paper, in order. Whoever has these words can get into your account.",
                "순서대로 종이에 적으세요. 이 단어를 가진 사람은 누구나 내 계정에 들어올 수 있습니다.",
            ),
        }
    }

    pub(super) fn words_act(&self, kind: Kind, cx: &App, ink: &Ink) -> AnyElement {
        let t = Tongue::of(cx);
        let account = self.account.read(cx).get();
        match account.quiz {
            Some(_) => ink::button(
                "phrase-show",
                t.says("See the words again", "단어 다시 보기"),
                Kind::Secondary,
                self.on_account(Account::phrase_show_again),
                Press::from(account.busy),
                ink,
            ),
            None => ink::button(
                "phrase-done",
                t.says("I wrote them down", "적어 두었습니다"),
                kind,
                self.on_account(Account::phrase_written_down),
                false,
                ink,
            ),
        }
    }

    pub(super) fn words_sheet(
        &self,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> Option<AnyElement> {
        let t = Tongue::of(cx);
        let account = self.account.read(cx);
        let error = &account.get().error;
        let phrase = account.phrase().map(|phrase| phrase.as_str());
        let Some(phrase) = phrase else {
            let failed = !error.is_empty();
            return failed.then(|| alert("words-error", error.of(t).clone(), ink));
        };
        let quiz = account.get().quiz;
        let words: Vec<&str> = phrase.split_whitespace().collect();
        let across = match narrow(window) {
            true => 2,
            false => 4,
        };
        let down = words.len().div_ceil(across).max(1);
        let columns = words.chunks(down).enumerate().map(|(column, chunk)| {
            let cells: Vec<_> = chunk
                .iter()
                .enumerate()
                .map(|(row, word)| self.word(column * down + row, word, quiz, window, cx, ink))
                .collect();
            div().flex_1().min_w_0().flex().flex_col().children(cells)
        });
        let columns: Vec<_> = columns.collect();
        let grid = div()
            .id("phrase")
            .control(Role::Group, t.says("Recovery words", "복구 단어"))
            .flex()
            .gap(px(20.))
            .children(columns);
        let sheet = div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(grid)
            .children(self.words_status(cx, ink));
        Some(sheet.into_any_element())
    }

    fn word(
        &self,
        nth: usize,
        word: &str,
        quiz: Option<[usize; 3]>,
        window: &mut Window,
        cx: &App,
        ink: &Ink,
    ) -> Stateful<Div> {
        let t = Tongue::of(cx);
        let label = t.says(format!("Word {}", nth + 1), format!("{}번째 단어", nth + 1));
        let number = crate::a11y::said_otherwise(mono(400, 12.))
            .text_color(ink.muted)
            .w(px(20.))
            .flex_none()
            .child((nth + 1).to_string());
        let cell = div()
            .id(("phrase-cell", nth))
            .h(px(WORD_H))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(number);
        let blank = quiz.and_then(|asked| asked.iter().position(|asked| *asked == nth));
        let Some(blank) = blank else {
            let cell = cell.border_b_1().border_color(ink.line);
            return match quiz {
                Some(_) => {
                    let hidden = t.says("hidden", "가려짐");
                    crate::a11y::read_as(cell, Words::joined([label, hidden], ", "))
                        .child(sans(400, 15.).text_color(ink.muted).child(HIDDEN))
                }
                None => {
                    let word = Words::as_is(word.to_owned());
                    let said = Words::joined([label, word.clone()], ", ");
                    crate::a11y::private(crate::a11y::read_as(cell, said))
                        .child(sans(400, 15.).truncate().child(word))
                }
            };
        };
        let keys = ["phrase-word-1", "phrase-word-2", "phrase-word-3"];
        let field = &self.fields.words[blank];
        let typed = TextField {
            label,
            hint: None,
            private: true,
            error: None,
            size: 15.,
        };
        let input = field.input(keys[blank], typed, cx);
        let focused = field.focused(window, cx);
        cell.child(
            field_box(input, focused, false, 38., ink)
                .px(px(8.))
                .flex_1()
                .min_w_0(),
        )
    }

    fn words_status(&self, cx: &App, ink: &Ink) -> Option<AnyElement> {
        let t = Tongue::of(cx);
        let account = self.account.read(cx);
        let state = account.get();
        if state.busy {
            let adding = t.says(
                "Adding the words to your account",
                "내 계정에 복구 단어를 더하는 중",
            );
            let status = div().id("words-adding").flex().items_center().gap(px(8.));
            let status = crate::a11y::live(
                status,
                Role::Status,
                accesskit::Live::Polite,
                adding.clone(),
            )
            .child(spinner("adding", ink.muted))
            .child(sans(400, 13.).text_color(ink.muted).child(adding));
            return Some(status.into_any_element());
        }
        if state.error.is_empty() {
            return None;
        }
        let right = account.words_match(&self.answers(cx));
        let again = right.then(|| {
            ink::button(
                "words-again",
                t.says("Try again", "다시 시도"),
                Kind::Small,
                self.check_phrase(),
                false,
                ink,
            )
        });
        let status = div()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(8.))
            .child(alert("words-error", state.error.of(t).clone(), ink))
            .children(again);
        Some(status.into_any_element())
    }
}
