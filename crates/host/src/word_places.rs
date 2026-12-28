//! The numbered places a recovery phrase is typed into from paper, a word in each: what is in them and where the keys go
//! as a word is done, one for every shell, which draws them its own way. What letters come to and what is said of them
//! is `backend::recovery::typed`'s.

use crate::backend::Retype;
use crate::backend::recovery::typed::{
    self, Before, Change, LENGTH, LENGTH_OF_AN_OLDER_PAPER, Sheet,
};
use crate::contract::Keyboard;
use crate::haptics;
use crate::locale::{Both, Phrase, Tongue, Words, phrase};
use crate::soft_keyboard;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, Focusable as _, Subscription, Window,
};
use view_wire::VirtualKeyboard;
use view_wire::methods::Haptic;

pub const TITLE: Both<&'static str> = Both::new("Type your recovery words", "복구 단어 입력");

pub const PLACE_IDS: [&str; LENGTH_OF_AN_OLDER_PAPER] = [
    "recovery-word-1",
    "recovery-word-2",
    "recovery-word-3",
    "recovery-word-4",
    "recovery-word-5",
    "recovery-word-6",
    "recovery-word-7",
    "recovery-word-8",
    "recovery-word-9",
    "recovery-word-10",
    "recovery-word-11",
    "recovery-word-12",
    "recovery-word-13",
    "recovery-word-14",
    "recovery-word-15",
    "recovery-word-16",
    "recovery-word-17",
    "recovery-word-18",
    "recovery-word-19",
    "recovery-word-20",
    "recovery-word-21",
    "recovery-word-22",
    "recovery-word-23",
    "recovery-word-24",
];

pub fn keyboard() -> Keyboard {
    Keyboard {
        kind: VirtualKeyboard::Text,
        secure: true,
        takes_pictures: false,
    }
}

/// What the shell that draws the places does its part of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacesEvent {
    /// What the places hold has changed.
    Typed,
    /// Typing went on from the last word wanted.
    Filled,
    /// Return, with a word in every place.
    Entered,
}

struct Place {
    input: Entity<InputState>,
    before: Before,
}

/// The places, as many as the paper in hand has words.
pub struct WordPlaces {
    places: Vec<Place>,
    length: usize,
    every_word_was_asked_for: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PlacesEvent> for WordPlaces {}

impl WordPlaces {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let places: Vec<Place> = std::iter::repeat_with(|| Place {
            input: cx.new(|cx| InputState::new(window, cx)),
            before: Before::default(),
        })
        .take(LENGTH_OF_AN_OLDER_PAPER)
        .collect();
        let subscriptions = places
            .iter()
            .enumerate()
            .flat_map(|(nth, place)| {
                let heard = cx.subscribe_in(
                    &place.input,
                    window,
                    move |this, input, event: &InputEvent, window, cx| match event {
                        InputEvent::Change => this.changed(nth, window, cx),
                        InputEvent::PressEnter { .. } => this.entered(nth, window, cx),
                        InputEvent::Focus => {
                            soft_keyboard::raise(input.entity_id(), keyboard(), window);
                            cx.notify()
                        }
                        InputEvent::Blur => this.left(nth, window, cx),
                    },
                );
                let moved = cx.observe(&place.input, move |this, _, cx| {
                    this.selection_moved(nth, cx)
                });
                [heard, moved]
            })
            .collect();
        Self {
            places,
            length: LENGTH,
            every_word_was_asked_for: false,
            _subscriptions: subscriptions,
        }
    }

    pub fn inputs(&self) -> impl ExactSizeIterator<Item = &Entity<InputState>> {
        self.places[..self.length].iter().map(|place| &place.input)
    }

    pub fn all_inputs(&self) -> impl Iterator<Item = &Entity<InputState>> {
        self.places.iter().map(|place| &place.input)
    }

    fn length_of_the_other_paper(&self) -> usize {
        match self.length {
            LENGTH => LENGTH_OF_AN_OLDER_PAPER,
            _ => LENGTH,
        }
    }

    pub fn name_of(nth: usize, t: Tongue) -> Words {
        let number = nth + 1;
        t.says(format!("Word {number}"), format!("{number}번째 단어"))
    }

    pub fn other_paper(&self) -> Phrase {
        let words = self.length_of_the_other_paper();
        phrase(
            format!("Type {words} words"),
            format!("단어 {words}개 입력"),
        )
    }

    pub fn asks(&self, retype: Option<Retype>) -> Phrase {
        let words = self.length;
        match retype {
            None => phrase(
                format!("Type the {words} words on your paper, in order."),
                format!("종이에 적어 둔 단어 {words}개를 순서대로 입력하세요."),
            ),
            Some(Retype::OpenMessages) => phrase(
                format!(
                    "Type your {words} words once more, and they open your old encrypted messages even if you lose every device. They stay the same words, but anyone holding them can then read those messages."
                ),
                format!(
                    "적어 둔 단어 {words}개를 한 번 더 입력하면, 기기를 모두 잃어도 이 단어로 예전 암호화 메시지까지 열 수 있습니다. 단어는 그대로 쓰지만, 단어를 가진 사람은 누구나 메시지를 열 수 있게 됩니다."
                ),
            ),
            Some(Retype::Move) => phrase(
                format!(
                    "Type your {words} words once more. They stay the same words; only the account key they make changes, to one a quantum computer can't forge."
                ),
                format!(
                    "적어 둔 단어 {words}개를 한 번 더 입력하세요. 단어는 그대로 쓰고, 단어로 만드는 계정 키만 양자 컴퓨터도 위조할 수 없는 키로 바뀝니다."
                ),
            ),
        }
    }

    pub fn sheet(&self, window: &Window, cx: &App) -> Sheet {
        Sheet {
            letters: self
                .inputs()
                .map(|input| typed::letters(&input.read(cx).value()))
                .collect(),
            keys: self.keys(window, cx),
            asked: self.every_word_was_asked_for,
        }
    }

    fn keys(&self, window: &Window, cx: &App) -> Option<usize> {
        self.inputs()
            .position(|input| input.read(cx).focus_handle(cx).is_focused(window))
    }

    fn told(&mut self, event: PlacesEvent, cx: &mut Context<Self>) {
        cx.emit(event);
        cx.notify();
    }

    fn set(&mut self, nth: usize, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = self.places[nth].input.clone();
        if *input.read(cx).value() != *text {
            input.update(cx, |input, cx| input.set_value(text.to_owned(), window, cx));
        }
        self.settled(nth, cx);
    }

    fn settled(&mut self, nth: usize, cx: &App) {
        let place = &mut self.places[nth];
        let input = place.input.read(cx);
        place.before = Before {
            text: input.value().to_string(),
            selected: input.selected_range(),
        };
    }

    fn selection_moved(&mut self, nth: usize, cx: &App) {
        let place = &mut self.places[nth];
        let input = place.input.read(cx);
        if *input.value() == *place.before.text {
            place.before.selected = input.selected_range();
        }
    }

    fn complete(&mut self, nth: usize, window: &mut Window, cx: &mut Context<Self>) {
        let letters = typed::letters(&self.places[nth].input.read(cx).value());
        if let Some(word) = typed::completed(&letters) {
            self.set(nth, word, window, cx);
        }
    }

    pub fn focus(&self, nth: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.places[nth]
            .input
            .update(cx, |input, cx| input.focus(window, cx));
    }

    fn go_on(
        &mut self,
        from: usize,
        filled: PlacesEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.complete(from, window, cx);
        match self.sheet(window, cx).next_without_its_word(from + 1) {
            Some(nth) => self.focus(nth, window, cx),
            None => self.told(filled, cx),
        }
    }

    fn changed(&mut self, nth: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.every_word_was_asked_for = false;
        let input = self.places[nth].input.read(cx);
        // a space in what is being composed is the input method's, not the person's
        if input.is_composing() {
            self.told(PlacesEvent::Typed, cx);
            return;
        }
        let now = input.value().to_string();
        let change = Change::of(&self.places[nth].before, &now);
        match change {
            Change::Letters => self.settled(nth, cx),
            Change::Next => {
                let before = self.places[nth].before.text.clone();
                self.set(nth, &before, window, cx);
                if !before.is_empty() {
                    self.go_on(nth, PlacesEvent::Filled, window, cx);
                }
            }
            Change::Pasted(words) => {
                let (first, length) = typed::first_place_and_length(words.len(), nth, self.length);
                self.length = length;
                let mut last = nth;
                for (nth, word) in (first..length).zip(&words) {
                    self.set(nth, word, window, cx);
                    last = nth;
                }
                self.go_on(last, PlacesEvent::Filled, window, cx);
            }
        }
        self.told(PlacesEvent::Typed, cx);
    }

    fn entered(&mut self, nth: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.go_on(nth, PlacesEvent::Entered, window, cx);
    }

    fn left(&mut self, nth: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.complete(nth, window, cx);
        soft_keyboard::let_go(self.places[nth].input.entity_id(), window, cx);
        cx.notify();
    }

    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sheet = self.sheet(window, cx);
        let empty = sheet.keys.filter(|nth| sheet.letters[*nth].is_empty());
        if let Some(before) = empty.and_then(|nth| nth.checked_sub(1)) {
            self.focus(before, window, cx);
        }
    }

    pub fn take(&mut self, word: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(nth) = self.keys(window, cx) {
            self.every_word_was_asked_for = false;
            self.set(nth, word, window, cx);
            self.go_on(nth, PlacesEvent::Filled, window, cx);
            self.told(PlacesEvent::Typed, cx);
        }
    }

    pub fn switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let keys = self.keys(window, cx);
        self.length = self.length_of_the_other_paper();
        self.every_word_was_asked_for = false;
        if keys.is_some_and(|nth| nth >= self.length) {
            window.blur(cx);
        }
        self.told(PlacesEvent::Typed, cx);
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        if let Some(nth) = self.keys(window, cx) {
            self.complete(nth, window, cx);
        }
        let sheet = self.sheet(window, cx);
        let Some(wanted) = sheet.next_without_its_word(0) else {
            return Some(sheet.phrase());
        };
        self.every_word_was_asked_for = true;
        haptics::play(Haptic::Failed);
        self.focus(wanted, window, cx);
        cx.notify();
        None
    }

    pub fn wipe(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_the_keys = self.keys(window, cx).is_some();
        let holds_words =
            (self.places.iter()).any(|place| !place.input.read(cx).value().is_empty());
        if has_the_keys {
            window.blur(cx);
            soft_keyboard::lower(window);
        }
        if holds_words {
            (0..self.places.len()).for_each(|nth| self.set(nth, "", window, cx));
        }
        let was_other = std::mem::replace(&mut self.length, LENGTH) != LENGTH;
        let was_asked = std::mem::take(&mut self.every_word_was_asked_for);
        if holds_words | was_other | was_asked {
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::testing::soft_keyboard_asked_for_test;
    use gpui_kit::base::input::{Backspace, Paste, SelectAll};
    use gpui_kit::component::input::Input;
    use gpui_kit::{
        ClipboardItem, InteractiveElement as _, IntoElement, Modifiers, ParentElement as _, Pixels,
        Point, Render, TestAppContext, VisualTestContext, div,
    };

    const PAPER: &str =
        "legal winner thank year wave sausage worth useful legal winner thank yellow";

    struct Drawn {
        places: Entity<WordPlaces>,
        heard: Vec<PlacesEvent>,
        _subscriptions: [Subscription; 2],
    }

    impl Render for Drawn {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let places = self.places.clone();
            let inputs = self.places.read(cx).inputs().enumerate();
            let fields = inputs
                .map(|(nth, input)| {
                    crate::a11y::text_field(PLACE_IDS[nth], input, Input::new(input))
                        .debug_selector(move || PLACE_IDS[nth].to_owned())
                })
                .collect::<Vec<_>>();
            div()
                .on_action(move |_: &Backspace, window, cx| {
                    places.update(cx, |places, cx| places.back(window, cx))
                })
                .children(fields)
        }
    }

    fn drawn(cx: &mut TestAppContext) -> (Entity<Drawn>, &mut VisualTestContext) {
        cx.update(gpui_kit::init);
        let (drawn, cx) = cx.add_window_view(|window, cx| {
            let places = cx.new(|cx| WordPlaces::new(window, cx));
            let subscriptions = [
                cx.subscribe(&places, |this: &mut Drawn, _, event, _| {
                    this.heard.push(*event)
                }),
                cx.observe(&places, |_, _, cx| cx.notify()),
            ];
            Drawn {
                places,
                heard: Vec::new(),
                _subscriptions: subscriptions,
            }
        });
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        (drawn, cx)
    }

    fn first_place(cx: &mut VisualTestContext) -> Point<Pixels> {
        let first = cx.debug_bounds(PLACE_IDS[0]);
        first.expect("the first place is drawn").center()
    }

    fn told<R>(
        drawn: &Entity<Drawn>,
        cx: &mut VisualTestContext,
        tell: impl FnOnce(&mut WordPlaces, &mut Window, &mut Context<WordPlaces>) -> R,
    ) -> R {
        let answer = drawn.update_in(cx, |drawn, window, cx| {
            drawn
                .places
                .update(cx, |places, cx| tell(places, window, cx))
        });
        cx.run_until_parked();
        answer
    }

    fn sheet(drawn: &Entity<Drawn>, cx: &mut VisualTestContext) -> Sheet {
        told(drawn, cx, |places, window, cx| places.sheet(window, cx))
    }

    fn heard(drawn: &Entity<Drawn>, cx: &mut VisualTestContext) -> Vec<PlacesEvent> {
        drawn.update(cx, |drawn, _| std::mem::take(&mut drawn.heard))
    }

    fn type_letters(letters: &str, cx: &mut VisualTestContext) {
        for letter in letters.chars() {
            match letter {
                ' ' => cx.simulate_keystrokes("space"),
                letter => cx.simulate_keystrokes(&letter.to_string()),
            }
        }
    }

    fn paste(words: &str, cx: &mut VisualTestContext) {
        cx.write_to_clipboard(ClipboardItem::new_string(words.to_owned()));
        cx.dispatch_action(Paste);
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn words_typed_with_a_space_between_them_go_a_word_to_a_place(cx: &mut TestAppContext) {
        let (drawn, cx) = drawn(cx);
        let first = first_place(cx);
        cx.simulate_click(first, Modifiers::none());
        type_letters("legal winner saus ", cx);
        let typed = sheet(&drawn, cx);
        assert_eq!(typed.letters[..4], ["legal", "winner", "sausage", ""]);
        assert_eq!(typed.keys, Some(3));
        assert!(
            !soft_keyboard_asked_for_test().contains(&"hide"),
            "the keyboard went and came between two words"
        );
        cx.simulate_keystrokes("backspace");
        let back = sheet(&drawn, cx);
        assert_eq!(back.keys, Some(2), "back out of an empty place");
        assert_eq!(back.letters[2], "sausage");
        cx.update(|window, cx| window.blur(cx));
        cx.run_until_parked();
        assert_eq!(soft_keyboard_asked_for_test().last(), Some(&"hide"));
    }

    /// A Pinyin input method spaces what it composes: no space parts two words until it is done.
    #[gpui_kit::test]
    fn a_word_being_composed_stays_in_its_place_until_it_is_done(cx: &mut TestAppContext) {
        let (drawn, cx) = drawn(cx);
        let first = first_place(cx);
        cx.simulate_click(first, Modifiers::none());
        for composed in ["le", "le g", "le gal"] {
            cx.with_input_handler(|place| {
                place.replace_and_mark_text_in_range(None, composed, None)
            })
            .expect("the place has the keys");
            cx.run_until_parked();
            let composing = sheet(&drawn, cx);
            assert_eq!(composing.letters[..2], [composed, ""]);
            assert_eq!(composing.keys, Some(0));
        }
        cx.with_input_handler(|place| place.replace_text_in_range(None, "legal"))
            .expect("the place has the keys");
        cx.run_until_parked();
        let done = sheet(&drawn, cx);
        assert_eq!(done.letters[..2], ["legal", ""]);
        assert_eq!(done.keys, Some(0));
        type_letters(" ", cx);
        assert_eq!(sheet(&drawn, cx).keys, Some(1));

        cx.with_input_handler(|place| {
            place.replace_and_mark_text_in_range(None, "winner thank", None);
            place.unmark_text();
        })
        .expect("the place has the keys");
        cx.run_until_parked();
        let pasted = sheet(&drawn, cx);
        assert_eq!(
            pasted.letters[1..3],
            ["winner", "thank"],
            "judged once it is done"
        );
    }

    #[gpui_kit::test]
    fn a_paper_pasted_leads_to_its_wrong_word_and_is_whole_once_that_is_mended(
        cx: &mut TestAppContext,
    ) {
        let (drawn, cx) = drawn(cx);
        let first = first_place(cx);
        cx.simulate_click(first, Modifiers::none());
        paste(&PAPER.replacen("thank", "thnak", 1), cx);
        let pasted = sheet(&drawn, cx);
        assert_eq!(pasted.keys, Some(2));
        assert_eq!(pasted.letters[11], "yellow");
        let sent = told(&drawn, cx, |places, window, cx| places.submit(window, cx));
        assert_eq!(sent, None);

        heard(&drawn, cx);
        cx.dispatch_action(SelectAll);
        type_letters("thank ", cx);
        assert!(heard(&drawn, cx).contains(&PlacesEvent::Filled));
        assert!(sheet(&drawn, cx).problem().is_none());
        cx.simulate_keystrokes("enter");
        assert_eq!(heard(&drawn, cx).last(), Some(&PlacesEvent::Entered));
        let sent = told(&drawn, cx, |places, window, cx| places.submit(window, cx));
        assert_eq!(sent.as_deref(), Some(PAPER));
    }

    #[gpui_kit::test]
    fn a_paper_pasted_again_takes_the_room_of_every_word_wherever_the_keys_are(
        cx: &mut TestAppContext,
    ) {
        let (drawn, cx) = drawn(cx);
        let first = first_place(cx);
        cx.simulate_click(first, Modifiers::none());
        paste(&PAPER.replacen("thank", "thnak", 1), cx);
        assert_eq!(sheet(&drawn, cx).keys, Some(2), "in the wrong word");
        paste(PAPER, cx);
        assert_eq!(sheet(&drawn, cx).phrase(), PAPER);
        cx.simulate_click(first, Modifiers::none());
        cx.dispatch_action(SelectAll);
        paste(PAPER, cx);
        assert_eq!(sheet(&drawn, cx).phrase(), PAPER, "over its own first word");
    }

    #[gpui_kit::test]
    fn sending_with_a_place_empty_says_so_until_something_is_typed_there(cx: &mut TestAppContext) {
        let (drawn, cx) = drawn(cx);
        let first = first_place(cx);
        cx.simulate_click(first, Modifiers::none());
        type_letters("legal winner", cx);
        assert!(sheet(&drawn, cx).problem().is_none(), "not asked for yet");
        let sent = told(&drawn, cx, |places, window, cx| places.submit(window, cx));
        assert_eq!(sent, None);
        let asked = sheet(&drawn, cx);
        assert_eq!(asked.keys, Some(2));
        assert!(asked.problem().is_some());
        type_letters("t", cx);
        assert!(sheet(&drawn, cx).problem().is_none());
    }

    #[gpui_kit::test]
    fn an_older_papers_words_get_their_places_and_nothing_is_kept_once_wiped(
        cx: &mut TestAppContext,
    ) {
        let (drawn, cx) = drawn(cx);
        let first = first_place(cx);
        cx.simulate_click(first, Modifiers::none());
        paste(&[PAPER, PAPER].join("\n"), cx);
        let older = sheet(&drawn, cx);
        assert_eq!(older.phrase(), [PAPER, PAPER].join(" "));
        told(&drawn, cx, |places, window, cx| places.wipe(window, cx));
        let wiped = sheet(&drawn, cx);
        assert_eq!(wiped.letters, vec![String::new(); LENGTH]);
        assert_eq!(wiped.keys, None);
        let left = drawn.read_with(cx, |drawn, cx| {
            let places = drawn.places.read(cx);
            let texts = places.all_inputs().map(|input| input.read(cx).value());
            texts.filter(|text| !text.is_empty()).count()
        });
        assert_eq!(left, 0);
    }
}
