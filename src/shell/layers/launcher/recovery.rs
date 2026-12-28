//! The launcher's recovery screens: an account's words typed to add this device, or once more on the account
//! for what they do not do yet (`recover`), and the account backed up (`phrase`): why, then a new key's words, once.

use super::super::super::entities::{Account, Progress, WayBack};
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
                        Box::new(self.leaves(WayBack::Recovery)),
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
        let account = self.account.read(cx);
        let [headline, lead] = account.back_up_says(t);
        let (footer, body) = match account.phrase() {
            Some(phrase) => {
                let done = ink::button(
                    "phrase-done",
                    t.says("Done", "완료"),
                    Kind::Primary,
                    self.on_account(Account::phrase_close),
                    false,
                    &ink,
                );
                let footer = Footer {
                    actions: vec![done],
                    ..Footer::default()
                };
                (footer, Some(words_sheet(phrase.as_str(), window, &ink, t)))
            }
            None => {
                let not_now = ink::button(
                    "phrase-cancel",
                    t.says("Not now", "나중에"),
                    Kind::Secondary,
                    self.on_account(Account::phrase_close),
                    false,
                    &ink,
                );
                let show = ink::button(
                    "phrase-show",
                    t.says("Show recovery words", "복구 단어 보기"),
                    Kind::Primary,
                    self.on_account(Account::recovery_words_show),
                    false,
                    &ink,
                );
                let footer = Footer {
                    links: vec![not_now],
                    actions: vec![show],
                    ..Footer::default()
                };
                let error = &account.get().error;
                let refused =
                    (!error.is_empty()).then(|| alert("words-error", error.of(t).clone(), &ink));
                (footer, refused)
            }
        };
        self.frame(
            LauncherScreen {
                id: "recovery",
                caption: Words::as_is(self.session.read(cx).get().network.clone()),
                now: None,
                footer,
                label: t.says("Recovery words", "복구 단어"),
                headline,
                lead: Some(lead),
                body: body.into_iter().collect(),
            },
            window,
            cx,
        )
    }
}

fn words_sheet(phrase: &str, window: &Window, ink: &Ink, t: Tongue) -> AnyElement {
    let words: Vec<&str> = phrase.split_whitespace().collect();
    let across = match narrow(window) {
        true => 2,
        false => 4,
    };
    let down = words.len().div_ceil(across).max(1);
    let columns = words.chunks(down).enumerate().map(|(column, chunk)| {
        let cells = chunk.iter().enumerate();
        let cells = cells.map(|(row, word)| word_cell(column * down + row, word, ink, t));
        div().flex_1().min_w_0().flex().flex_col().children(cells)
    });
    let columns: Vec<_> = columns.collect();
    div()
        .id("phrase")
        .control(Role::Group, t.says("Recovery words", "복구 단어"))
        .flex()
        .gap(px(20.))
        .children(columns)
        .into_any_element()
}

fn word_cell(nth: usize, word: &str, ink: &Ink, t: Tongue) -> Stateful<Div> {
    let label = t.says(format!("Word {}", nth + 1), format!("{}번째 단어", nth + 1));
    let word = Words::as_is(word.to_owned());
    let said = Words::joined([label, word.clone()], ", ");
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
        .border_b_1()
        .border_color(ink.line)
        .child(number);
    crate::a11y::private(crate::a11y::read_as(cell, said))
        .child(sans(400, 15.).truncate().child(word))
}
